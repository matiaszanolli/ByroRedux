//! The legacy specular mask as per-texel roughness and metalness (reference-lighting
//! RLT-IBL-012…015, Phase 4b, #7787).
//!
//! A Fallout 3 / New Vegas NIF that authors no environment map, glossiness or specular
//! colour of its own reaches route `legacy_no_signal`: the translate step gives it one
//! scalar pair (roughness 0.85, metalness 0) over the whole surface. Where the surface is
//! shiny is authored in only one place, the alpha of its normal map (the specular mask).
//! This module turns that alpha into the two maps the renderer already reads, so a worn
//! edge on a rusty motorbike differs from its painted panel without a shader branch:
//! `applyMaterialPbrMaps` replaces the scalar with the map's red channel (SMM-PBR-001,
//! SMM-PBR-002).
//!
//! The derivation is linear in the mask `m`:
//! `roughness = 0.85 + (0.45 - 0.85) m`, `metalness = 0.30 m`. A mask of 0 is exactly the
//! neutral pair, and a mask of 1 stops at the conductor cut (T9), so a derived material is
//! never a conductor. The constants are the engine's choice (Q11), frozen after A20.
//!
//! Each map is a BC4 texture of the source's size and mip count, built with the engine's
//! own encoder (Q12), so the pair costs exactly what the BC3 normal map it comes from costs
//! (a BC4 block is 8 bytes against BC3's 16). It is queued through the registry's DDS path
//! under a key of its own, so every material that names the same normal map shares one
//! handle per role and nothing is generated per frame (RLT-IBL-015).

use std::collections::HashMap;

use byroredux_core::ecs::components::material::{Material, PbrMaterial};
use byroredux_core::ecs::{Resource, World};
use byroredux_menuxml::tex::Rgba8;
use byroredux_nif::import::MaterialTextureSet;
use byroredux_renderer::{TextureColorSpace, VulkanContext};
use byroredux_terrain_height::{bc4, HeightField};

use crate::asset_provider::{normalize_texture_path, TextureProvider};
use crate::components::{MaterialTextureHandles, MaterialTextureSource};

/// Bumps when the constants or the filtering change, so a later build never shares a map an
/// earlier one derived (RLT-IBL-015's "derivation version").
const DERIVATION_VERSION: u32 = 1;

/// Roughness at a mask of 1 (Q11).
pub(crate) const ROUGHNESS_AT_FULL_MASK: f32 = 0.45;
/// Metalness at a mask of 1: the T9 conductor cut, so no derived texel is a conductor (Q11).
pub(crate) const METALNESS_AT_FULL_MASK: f32 = 0.30;

/// The two derived maps as complete `.dds` files (BC4, mips largest first).
pub(crate) struct DerivedMaps {
    pub(crate) roughness: Vec<u8>,
    pub(crate) metalness: Vec<u8>,
}

/// Roughness of a texel whose mask is `mask` in `[0, 1]`.
pub(crate) fn roughness_for_mask(mask: f32) -> f32 {
    let neutral = PbrMaterial::NO_SIGNAL_NEUTRAL.roughness;
    neutral + (ROUGHNESS_AT_FULL_MASK - neutral) * mask
}

/// Metalness of a texel whose mask is `mask` in `[0, 1]`.
pub(crate) fn metalness_for_mask(mask: f32) -> f32 {
    let neutral = PbrMaterial::NO_SIGNAL_NEUTRAL.metalness;
    neutral + (METALNESS_AT_FULL_MASK - neutral) * mask
}

/// `dwMipMapCount` of a DDS header, at least 1.
fn dds_mip_count(dds: &[u8]) -> usize {
    byroredux_core::bytes::le_u32_at(dds, 28).map_or(1, |n| n as usize).max(1)
}

/// The mask of `normal_dds`: its alpha at mip 0 in `[0, 1]`. `None` when the format has no
/// decodable alpha, or the alpha is one value everywhere. A flat alpha is not a mask: a
/// texture authored at 255 would read as "fully shiny" over the whole surface, and V14's
/// census counts only the ones that vary.
fn mask_field(normal_dds: &[u8]) -> Option<HeightField> {
    let image = Rgba8::decode_dds(normal_dds)?;
    let (w, h) = (image.width as usize, image.height as usize);
    let mut mask = HeightField::new(w, h);
    for (dst, px) in mask.data.iter_mut().zip(image.pixels.as_chunks::<4>().0) {
        *dst = px[3] as f32 / 255.0;
    }
    let first = *mask.data.first()?;
    if mask.data.iter().all(|v| *v == first) {
        return None;
    }
    Some(mask)
}

/// One map: `f` applied to every level of the mask's chain, written as a BC4 file.
fn encode_map(chain: &[HeightField], f: fn(f32) -> f32) -> Vec<u8> {
    let levels: Vec<HeightField> = chain
        .iter()
        .map(|level| {
            let mut out = HeightField::new(level.width, level.height);
            for (dst, src) in out.data.iter_mut().zip(&level.data) {
                *dst = f(*src);
            }
            out
        })
        .collect();
    bc4::write_dds(&levels)
}

/// Derive both maps from a normal-map `.dds`, or `None` when it carries no mask.
///
/// The chain is the source's own length. The mask is box-filtered and the derivation is
/// linear, so deriving then filtering equals filtering then deriving: each level is the
/// derivation of the mask's average, which is what the source's own mips hold.
pub(crate) fn derive_maps(normal_dds: &[u8]) -> Option<DerivedMaps> {
    let mut chain = mask_field(normal_dds)?.mip_chain();
    chain.truncate(dds_mip_count(normal_dds));
    Some(DerivedMaps {
        roughness: encode_map(&chain, roughness_for_mask),
        metalness: encode_map(&chain, metalness_for_mask),
    })
}

/// The registry keys of one normal map's two derived maps. The path is normalised, so two
/// spellings of one file share a handle, and the key carries the derivation version.
pub(crate) fn derived_keys(normal: &str) -> [String; 2] {
    let normal = normalize_texture_path(normal).to_ascii_lowercase().replace('/', "\\");
    ["roughness", "metalness"].map(|role| format!("derived:legacy_mask:v{DERIVATION_VERSION}:{role}:{normal}"))
}

/// Per normal map, this session: whether it carries a mask. A texture whose alpha is flat or
/// undecodable is decoded once, not once per mesh that names it.
#[derive(Default)]
pub(crate) struct LegacyMaskVerdicts {
    masked: HashMap<String, bool>,
    derived: usize,
}
impl Resource for LegacyMaskVerdicts {}

/// Spawn hook: bind the derived roughness and metalness maps for a Fallout 3 / New Vegas
/// material in route `legacy_no_signal` whose normal map carries a mask (RLT-IBL-012).
///
/// A no-op for every other material, which is how RLT-IBL-014 holds: only a material the
/// translate step left with no signal of its own, no authored map in either role, and a
/// normal map with an alpha channel is read. Oblivion, Skyrim and the BGSM titles are out
/// of scope (V14).
pub(crate) fn bind_legacy_mask_maps(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    material: &Material,
    textures: &MaterialTextureSet<Option<String>>,
    handles: &mut MaterialTextureHandles,
    sources: &mut MaterialTextureSet<MaterialTextureSource>,
) {
    if !byroredux_scripting::ScriptGame::is_fallout3_nv(world)
        || handles.textures.roughness != 0
        || handles.textures.metalness != 0
        || handles.textures.height != 0
        || handles.textures.normal == 0
        || !handles.normal_has_alpha
        || crate::material_dump::material_route(material) != "legacy_no_signal"
    {
        return;
    }
    let Some(normal) = textures.normal.as_deref() else {
        return;
    };
    let keys = derived_keys(normal);
    let clamp = material.texture_clamp_mode;
    let linear = TextureColorSpace::Linear;

    // A map already held by another material: share it (refcount bump).
    let held = keys
        .each_ref()
        .map(|key| ctx.texture_registry.acquire_by_path_with_clamp_and_color_space(key, clamp, linear));
    if let [Some(roughness), Some(metalness)] = held {
        bind(handles, sources, roughness, metalness);
        return;
    }
    // Both are queued together, so a half-held pair is only a map the registry dropped between
    // the two acquires; give the stray reference back before deriving afresh.
    for handle in held.into_iter().flatten() {
        ctx.texture_registry.drop_texture(&ctx.device, handle);
    }

    world.init_resource::<LegacyMaskVerdicts>();
    if world.resource::<LegacyMaskVerdicts>().masked.get(&keys[0]) == Some(&false) {
        return;
    }
    let started = std::time::Instant::now();
    let derived = tex_provider
        .extract(normal)
        .and_then(|bytes| derive_maps(&bytes));
    let mut verdicts = world.resource_mut::<LegacyMaskVerdicts>();
    verdicts.masked.insert(keys[0].clone(), derived.is_some());
    let Some(maps) = derived else {
        return;
    };
    verdicts.derived += 1;
    log::debug!(
        target: "engine::legacy_mask",
        "{normal}: derived roughness and metalness maps ({} ms)",
        started.elapsed().as_millis()
    );
    drop(verdicts);
    let mut queue = |key: &str, dds: Vec<u8>| -> u32 {
        ctx.texture_registry
            .enqueue_dds_with_clamp_and_color_space(&ctx.device, key, dds, clamp, linear)
            .unwrap_or(0)
    };
    let roughness = queue(&keys[0], maps.roughness);
    let metalness = queue(&keys[1], maps.metalness);
    crate::asset_provider::bound_upload_queue(ctx);
    if roughness != 0 && metalness != 0 {
        bind(handles, sources, roughness, metalness);
    }
}

fn bind(
    handles: &mut MaterialTextureHandles,
    sources: &mut MaterialTextureSet<MaterialTextureSource>,
    roughness: u32,
    metalness: u32,
) {
    handles.textures.roughness = roughness;
    handles.textures.metalness = metalness;
    sources.roughness = MaterialTextureSource::DerivedSpecularMask;
    sources.metalness = MaterialTextureSource::DerivedSpecularMask;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decode a derived map's red channel back to `[0, 1]` through the workspace's codec.
    fn decode(dds: &[u8]) -> (usize, usize, Vec<f32>) {
        let image = Rgba8::decode_dds(dds).expect("a derived map decodes");
        let values = image.pixels.as_chunks::<4>().0.iter().map(|p| p[0] as f32 / 255.0).collect();
        (image.width as usize, image.height as usize, values)
    }

    /// A DXT5 (BC3) `.dds` whose alpha at mip 0 is `mask` (row-major, `w` x `h`) and whose
    /// lower levels are the box-filtered chain, truncated to `mips`: the shape of a Fallout
    /// normal map. Colour blocks are zero; the decoder under test reads only alpha.
    fn bc3_with_alpha(w: usize, h: usize, mask: &[f32], mips: usize) -> Vec<u8> {
        let mut field = HeightField::new(w, h);
        field.data.copy_from_slice(mask);
        let mut chain = field.mip_chain();
        chain.truncate(mips);
        let mut out = Vec::new();
        out.extend_from_slice(b"DDS ");
        let u32le = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
        u32le(&mut out, 124);
        u32le(&mut out, 0x1 | 0x2 | 0x4 | 0x1000 | 0x2_0000 | 0x8_0000);
        u32le(&mut out, h as u32);
        u32le(&mut out, w as u32);
        u32le(&mut out, (w.div_ceil(4) * h.div_ceil(4) * 16) as u32);
        u32le(&mut out, 0);
        u32le(&mut out, chain.len() as u32);
        for _ in 0..11 {
            u32le(&mut out, 0);
        }
        u32le(&mut out, 32);
        u32le(&mut out, 0x4);
        out.extend_from_slice(b"DXT5");
        for _ in 0..5 {
            u32le(&mut out, 0);
        }
        u32le(&mut out, 0x8 | 0x1000 | 0x40_0000);
        for _ in 0..4 {
            u32le(&mut out, 0);
        }
        for level in &chain {
            for by in 0..level.height.div_ceil(4) {
                for bx in 0..level.width.div_ceil(4) {
                    let mut block = [0f32; 16];
                    for (i, v) in block.iter_mut().enumerate() {
                        *v = level.at((bx * 4 + i % 4) as isize, (by * 4 + i / 4) as isize);
                    }
                    out.extend_from_slice(&bc4::encode_block(&block));
                    out.extend_from_slice(&[0u8; 8]);
                }
            }
        }
        out
    }

    /// Bytes of the image data of a `.dds` with a DX10 extension or without.
    fn payload(dds: &[u8], dx10: bool) -> usize {
        dds.len() - 4 - 124 - if dx10 { 20 } else { 0 }
    }

    /// A mask with structure at every scale, so no level is flat.
    fn ramp(w: usize, h: usize) -> Vec<f32> {
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
                (0.5 + 0.5 * (x * 11.0).sin() * (y * 7.0).cos()).clamp(0.0, 1.0)
            })
            .collect()
    }

    /// RLT-IBL-013: mask 0 is the neutral pair exactly, mask 1 the Q11 bounds, mask ½ the midpoint.
    #[test]
    fn derivation_is_linear_between_the_neutral_pair_and_the_q11_bounds() {
        let neutral = PbrMaterial::NO_SIGNAL_NEUTRAL;
        assert_eq!((roughness_for_mask(0.0), metalness_for_mask(0.0)), (neutral.roughness, neutral.metalness));
        assert_eq!((roughness_for_mask(1.0), metalness_for_mask(1.0)), (0.45, 0.30));
        assert!((roughness_for_mask(0.5) - 0.65).abs() < 1e-6);
        assert!((metalness_for_mask(0.5) - 0.15).abs() < 1e-6);
        // The cap: no texel is a conductor (T9), so no derived material adds a traced reflection ray.
        assert!(metalness_for_mask(1.0) <= crate::material_dump::CONDUCTOR_METALNESS);
    }

    /// A flat alpha (255 or any single value) carries no mask and derives nothing (V14).
    #[test]
    fn a_flat_alpha_is_not_a_mask() {
        for value in [1.0, 0.0, 0.4] {
            let dds = bc3_with_alpha(8, 8, &[value; 64], 1);
            assert!(derive_maps(&dds).is_none(), "flat {value}");
        }
    }

    /// RLT-IBL-015: the pair has exactly the source's bytes, at the source's size and mip count.
    #[test]
    fn the_derived_pair_costs_what_the_source_costs() {
        for (w, h, mips) in [(4, 4, 1), (64, 64, 7), (32, 8, 6), (16, 64, 7), (64, 64, 3), (8, 4, 1)] {
            let source = bc3_with_alpha(w, h, &ramp(w, h), mips);
            let maps = derive_maps(&source).expect("a ramp is a mask");
            assert_eq!(dds_mip_count(&maps.roughness), mips, "{w}x{h}");
            assert_eq!(dds_mip_count(&maps.metalness), mips, "{w}x{h}");
            assert_eq!(
                payload(&maps.roughness, true) + payload(&maps.metalness, true),
                payload(&source, false),
                "{w}x{h} with {mips} mips"
            );
            let (dw, dh, _) = decode(&maps.roughness);
            assert_eq!((dw, dh), (w, h));
        }
    }

    /// The decoded maps reproduce the derivation within BC4's own bound: half a palette step of
    /// the block's range (one seventh of it, over two), plus the 8-bit endpoint rounding.
    #[test]
    fn the_decoded_maps_stay_within_the_bc4_bound() {
        let (w, h) = (64, 64);
        let mask = ramp(w, h);
        let maps = derive_maps(&bc3_with_alpha(w, h, &mask, 1)).unwrap();
        for (dds, f, span) in [
            (&maps.roughness, roughness_for_mask as fn(f32) -> f32, 0.40),
            (&maps.metalness, metalness_for_mask as fn(f32) -> f32, 0.30),
        ] {
            let (_, _, decoded) = decode(dds);
            // The source alpha is itself BC4-quantised, so compare against the mask it decodes to.
            let source = bc3_with_alpha(w, h, &mask, 1);
            let exact = mask_field(&source).unwrap();
            for (i, (got, m)) in decoded.iter().zip(&exact.data).enumerate() {
                let (bx, by) = ((i % w) / 4, (i / w) / 4);
                let block = (0..16).map(|j| exact.at((bx * 4 + j % 4) as isize, (by * 4 + j / 4) as isize));
                let range = block.clone().fold(f32::MIN, f32::max) - block.fold(f32::MAX, f32::min);
                let bound = span * range / 14.0 + 3.0 / 255.0;
                assert!((got - f(*m)).abs() <= bound, "texel {i}: {got} vs {} (bound {bound})", f(*m));
            }
        }
    }

    /// Two spellings of one normal map share keys; a different map, role or version never does.
    #[test]
    fn a_normal_map_has_one_key_per_role_however_it_is_spelled() {
        let a = derived_keys(r"Textures\Vehicles\Motorcycle01_n.dds");
        let b = derived_keys("textures/vehicles/motorcycle01_n.dds");
        let c = derived_keys(r"vehicles\motorcycle01_n.dds");
        assert_eq!(a, b);
        assert_eq!(a, c);
        assert_ne!(a[0], a[1]);
        assert_ne!(a, derived_keys(r"textures\vehicles\motorcycle02_n.dds"));
        assert!(a[0].contains(&format!(":v{DERIVATION_VERSION}:")));
        // Never a path an archive could hold, so no streaming promotion looks for it.
        assert!(a.iter().all(|key| key.starts_with("derived:")));
    }

    /// RLT-IBL-015's error bound on the real A20 bike mask: within 0.01 of the exact derivation
    /// at every texel. Needs the New Vegas data.
    #[test]
    #[ignore = "needs the New Vegas data (BYROREDUX_FNV_DATA)"]
    fn the_bike_mask_round_trips_within_one_hundredth() {
        let data = byroredux_plugin::esm::test_paths::fnv_data_dir();
        let args: Vec<String> = ["Fallout - Textures.bsa", "Fallout - Textures2.bsa"]
            .iter()
            .flat_map(|name| ["--textures-bsa".to_owned(), data.join(name).display().to_string()])
            .collect();
        let provider = crate::asset_provider::build_texture_provider(&args);
        let source = provider
            .extract(r"textures\vehicles\motorcycle01_n.dds")
            .expect("motorcycle01_n.dds in the textures archives");
        let exact = mask_field(&source).expect("the bike's normal alpha varies");
        let maps = derive_maps(&source).unwrap();
        let mut worst = 0f32;
        for (dds, f) in [
            (&maps.roughness, roughness_for_mask as fn(f32) -> f32),
            (&maps.metalness, metalness_for_mask as fn(f32) -> f32),
        ] {
            let (_, _, decoded) = decode(dds);
            for (got, m) in decoded.iter().zip(&exact.data) {
                worst = worst.max((got - f(*m)).abs());
            }
        }
        eprintln!("bike mask: worst texel error {worst:.4}");
        assert!(worst <= 0.01, "worst error {worst}");
    }
}
