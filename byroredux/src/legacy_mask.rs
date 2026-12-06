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
//!
//! The derivation (decode the alpha, filter the chain, encode two BC4 files) is the costly
//! part, 57 ms for one large map, so it runs on a worker and never on the thread that records
//! frames (rev 71). A material whose pair is not derived yet is spawned with the route's neutral
//! scalars and a [`PendingLegacyMask`]; [`poll_legacy_mask`] binds the pair when the worker
//! reports it, and a gate that captures an image waits for [`pending_derivations`] to reach zero.

use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;

use byroredux_core::ecs::components::material::{Material, PbrMaterial};
use byroredux_core::ecs::{Component, EntityId, Resource, SparseSetStorage, World};
use byroredux_menuxml::tex::Rgba8;
use byroredux_nif::import::MaterialTextureSet;
use byroredux_renderer::{TextureColorSpace, VulkanContext};
use byroredux_terrain_height::{bc4, HeightField};

use crate::asset_provider::{normalize_texture_path, TextureProvider};
use crate::components::{MaterialTextureDebugInfo, MaterialTextureHandles, MaterialTextureSource};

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

/// Derivation threads. Two keep a first-visit burst of maps clear of the cell-stream pool and the
/// frame's parallel stages; a material whose pair is not ready yet draws with the neutral scalars.
const WORKER_THREADS: usize = 2;

/// One finished derivation: the derived-map key it ran for and what it found. `maps` is `None`
/// when the alpha is flat or undecodable, so the materials waiting on it can be released.
pub(crate) struct Finished {
    pub(crate) key: String,
    pub(crate) maps: Option<DerivedMaps>,
}

/// The pool the derivations run on, the sources running now, and the sources found to carry no
/// mask (decoded once, not once per mesh that names them).
pub(crate) struct LegacyMaskWorker {
    pool: rayon::ThreadPool,
    tx: Sender<Finished>,
    rx: Mutex<Receiver<Finished>>,
    in_flight: HashSet<String>,
    no_mask: HashSet<String>,
}
impl Resource for LegacyMaskWorker {}

impl Default for LegacyMaskWorker {
    fn default() -> Self {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(WORKER_THREADS)
            .thread_name(|i| format!("byro-legacy-mask-{i}"))
            .build()
            .expect("legacy-mask pool");
        let (tx, rx) = mpsc::channel();
        Self { pool, tx, rx: Mutex::new(rx), in_flight: HashSet::new(), no_mask: HashSet::new() }
    }
}

impl LegacyMaskWorker {
    /// Derive `normal_dds`'s pair under `key` on the pool, unless that source is already running.
    /// The body runs under `catch_unwind`: the pool has no panic handler and rayon aborts the
    /// process on an unhandled job panic (#6233's class), so a panic reports "no mask" and the
    /// surface keeps the neutral pair.
    pub(crate) fn submit(&mut self, key: String, normal_dds: Vec<u8>) {
        if !self.in_flight.insert(key.clone()) {
            return;
        }
        let tx = self.tx.clone();
        self.pool.spawn(move || {
            let maps = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| derive_maps(&normal_dds)))
                .unwrap_or(None);
            // The receiver outlives the pool's jobs; a closed one means the session is over.
            let _ = tx.send(Finished { key, maps });
        });
    }

    /// Every result reported since the last call; each source is reported once.
    pub(crate) fn drain(&mut self) -> Vec<Finished> {
        let done: Vec<Finished> = self.rx.lock().unwrap_or_else(|e| e.into_inner()).try_iter().collect();
        for finished in &done {
            self.in_flight.remove(&finished.key);
            if finished.maps.is_none() {
                self.no_mask.insert(finished.key.clone());
            }
        }
        done
    }
}

/// Marks a spawned material whose derived pair the worker has not delivered yet: the keys of the
/// pair (the first names the source) and the clamp mode its material samples with. The late bind
/// removes it.
#[derive(Debug, Clone)]
pub(crate) struct PendingLegacyMask {
    keys: [String; 2],
    clamp: u8,
}
impl Component for PendingLegacyMask {
    type Storage = SparseSetStorage<Self>;
}

/// How many sources the worker is still deriving. A gate that captures an image waits for zero,
/// so the image does not depend on how fast the worker ran (RLT-IBL-015).
pub(crate) fn pending_derivations(world: &World) -> usize {
    world.try_resource::<LegacyMaskWorker>().map_or(0, |worker| worker.in_flight.len())
}

/// Both derived maps from the registry, if it holds both (a refcount bump each). A half-held pair
/// is a map the registry dropped between the two lookups: the stray reference is given back.
fn acquire_pair(ctx: &mut VulkanContext, keys: &[String; 2], clamp: u8) -> Option<(u32, u32)> {
    let held = keys.each_ref().map(|key| {
        ctx.texture_registry.acquire_by_path_with_clamp_and_color_space(key, clamp, TextureColorSpace::Linear)
    });
    if let [Some(roughness), Some(metalness)] = held {
        return Some((roughness, metalness));
    }
    for handle in held.into_iter().flatten() {
        ctx.texture_registry.drop_texture(&ctx.device, handle);
    }
    None
}

/// Spawn hook, before the entity exists: for a Fallout 3 / New Vegas material in route
/// `legacy_no_signal` whose normal map carries a mask (RLT-IBL-012), bind the derived roughness
/// and metalness maps now if the registry already holds them, otherwise queue the derivation on
/// the worker and return the wait the caller attaches to the entity ([`poll_legacy_mask`] binds
/// the pair when it lands).
///
/// A no-op for every other material, which is how RLT-IBL-014 holds: only a material the
/// translate step left with no signal of its own, no authored map in either role, and a normal
/// map with an alpha channel is read. Oblivion, Skyrim and the BGSM titles are out of scope (V14).
pub(crate) fn bind_legacy_mask_maps(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    material: &Material,
    textures: &MaterialTextureSet<Option<String>>,
    handles: &mut MaterialTextureHandles,
    sources: &mut MaterialTextureSet<MaterialTextureSource>,
) -> Option<PendingLegacyMask> {
    if !byroredux_scripting::ScriptGame::is_fallout3_nv(world)
        || handles.textures.roughness != 0
        || handles.textures.metalness != 0
        || handles.textures.height != 0
        || handles.textures.normal == 0
        || !handles.normal_has_alpha
        || crate::material_dump::material_route(material) != "legacy_no_signal"
    {
        return None;
    }
    let normal = textures.normal.as_deref()?;
    let keys = derived_keys(normal);
    let clamp = material.texture_clamp_mode;
    if let Some((roughness, metalness)) = acquire_pair(ctx, &keys, clamp) {
        bind_handles(handles, sources, roughness, metalness);
        return None;
    }
    world.init_resource::<LegacyMaskWorker>();
    let mut worker = world.resource_mut::<LegacyMaskWorker>();
    if worker.no_mask.contains(&keys[0]) {
        return None;
    }
    if !worker.in_flight.contains(&keys[0]) {
        let Some(bytes) = tex_provider.extract(normal) else {
            worker.no_mask.insert(keys[0].clone());
            return None;
        };
        worker.submit(keys[0].clone(), bytes);
    }
    Some(PendingLegacyMask { keys, clamp })
}

/// Per frame: bind every finished pair into the live materials still waiting on it, and release
/// the ones whose source carries no mask. Cheap when nothing finished (one lock, one empty swap).
pub(crate) fn poll_legacy_mask(world: &mut World, ctx: &mut VulkanContext) {
    // Take the finished list and release the worker before touching any component storage.
    let finished = match world.try_resource_mut::<LegacyMaskWorker>() {
        Some(mut worker) => worker.drain(),
        None => return,
    };
    let mut bound = 0usize;
    for Finished { key, maps } in finished {
        let waiting = waiting_entities(world, &key);
        let derived = maps.is_some();
        let mut maps = maps;
        for entity in waiting {
            let Some(pending) = world.get::<PendingLegacyMask>(entity).map(|p| (*p).clone()) else {
                continue;
            };
            if derived {
                let pair = acquire_pair(ctx, &pending.keys, pending.clamp).or_else(|| {
                    // The first waiter queues the pair; every later one finds it held.
                    let maps = maps.take()?;
                    let linear = TextureColorSpace::Linear;
                    let mut queue = |key: &str, dds: Vec<u8>| {
                        ctx.texture_registry
                            .enqueue_dds_with_clamp_and_color_space(&ctx.device, key, dds, pending.clamp, linear)
                            .ok()
                    };
                    match (queue(&pending.keys[0], maps.roughness), queue(&pending.keys[1], maps.metalness)) {
                        (Some(roughness), Some(metalness)) => Some((roughness, metalness)),
                        _ => None,
                    }
                });
                if let Some((roughness, metalness)) = pair {
                    bind_entity(world, entity, roughness, metalness);
                    bound += 1;
                }
            }
            world.remove::<PendingLegacyMask>(entity);
        }
    }
    if bound > 0 {
        crate::scene::flush_pending_loose_textures(ctx);
        log::debug!(target: "engine::legacy_mask", "bound derived specular-mask maps on {bound} materials");
    }
}

/// The entities waiting on the derivation of the source whose first key is `key`.
fn waiting_entities(world: &World, key: &str) -> Vec<EntityId> {
    world
        .query::<PendingLegacyMask>()
        .map(|pending| pending.iter().filter(|(_, p)| p.keys[0] == key).map(|(entity, _)| entity).collect())
        .unwrap_or_default()
}

/// Put the derived pair in `entity`'s roughness and metalness roles and record its provenance, so
/// the dump reads the material as `legacy_mask_map`. One storage guard at a time.
fn bind_entity(world: &mut World, entity: EntityId, roughness: u32, metalness: u32) {
    if let Some(mut handles) = world.query_mut::<MaterialTextureHandles>()
        && let Some(h) = handles.get_mut(entity)
    {
        h.textures.roughness = roughness;
        h.textures.metalness = metalness;
    }
    if let Some(mut infos) = world.query_mut::<MaterialTextureDebugInfo>()
        && let Some(info) = infos.get_mut(entity)
    {
        info.sources.roughness = MaterialTextureSource::DerivedSpecularMask;
        info.sources.metalness = MaterialTextureSource::DerivedSpecularMask;
    }
}

fn bind_handles(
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

    /// Wait for the worker to report `count` results (a derivation is milliseconds; ten seconds is a hang).
    fn drain_until(worker: &mut LegacyMaskWorker, count: usize) -> Vec<Finished> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut done = Vec::new();
        while done.len() < count {
            assert!(std::time::Instant::now() < deadline, "the worker never reported");
            done.extend(worker.drain());
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        done
    }

    /// Rev 71: the derivation runs on the pool and reports once, the source named twice is one job,
    /// and a flat alpha reports "no mask" so its waiting materials can be released.
    #[test]
    fn the_worker_derives_off_the_calling_thread_and_reports_each_source_once() {
        let mut worker = LegacyMaskWorker::default();
        let mask = bc3_with_alpha(16, 16, &ramp(16, 16), 5);
        let flat = bc3_with_alpha(16, 16, &[0.5; 256], 5);
        worker.submit("a".into(), mask.clone());
        worker.submit("a".into(), mask.clone()); // already running: not a second job
        worker.submit("flat".into(), flat);
        assert_eq!(worker.in_flight.len(), 2);
        let mut done = drain_until(&mut worker, 2);
        done.sort_by(|x, y| x.key.cmp(&y.key));
        assert_eq!(done.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(), ["a", "flat"]);
        let maps = done[0].maps.as_ref().expect("a ramp is a mask");
        let direct = derive_maps(&mask).unwrap();
        assert_eq!(maps.roughness, direct.roughness, "the pool derives exactly what the calling thread would");
        assert_eq!(maps.metalness, direct.metalness);
        assert!(done[1].maps.is_none(), "a flat alpha is not a mask");
        assert!(worker.in_flight.is_empty());
        assert!(worker.drain().is_empty(), "a result is reported once");
    }

    /// Rev 71: a gate that captures an image reads zero only when nothing is in flight.
    #[test]
    fn pending_derivations_counts_the_sources_still_running() {
        let mut world = World::new();
        assert_eq!(pending_derivations(&world), 0, "no worker, nothing pending");
        world.init_resource::<LegacyMaskWorker>();
        world.resource_mut::<LegacyMaskWorker>().in_flight.insert("a".into());
        assert_eq!(pending_derivations(&world), 1);
        world.resource_mut::<LegacyMaskWorker>().in_flight.clear();
        assert_eq!(pending_derivations(&world), 0);
    }

    /// Rev 71: the late bind finds the materials waiting for one source and no others, and puts the
    /// pair in the roles and the provenance the dump reads as `legacy_mask_map`.
    #[test]
    fn a_waiting_material_is_found_by_its_source_and_bound_late() {
        use byroredux_nif::import::MaterialTextureSet;
        let mut world = World::new();
        let waiting = |normal: &str| PendingLegacyMask { keys: derived_keys(normal), clamp: 3 };
        let spawn = |world: &mut World, pending: Option<PendingLegacyMask>| {
            let entity = world.spawn();
            world.insert(
                entity,
                MaterialTextureHandles {
                    textures: MaterialTextureSet::default(),
                    normal_has_alpha: true,
                    tint_has_alpha: false,
                    parallax_height_scale: 0.04,
                    parallax_max_passes: 4.0,
                },
            );
            world.insert(
                entity,
                MaterialTextureDebugInfo {
                    paths: MaterialTextureSet::default(),
                    sources: MaterialTextureSet::default(),
                    clamp_mode: 0,
                    opacity_held: None,
                    pbr_sources: [None, None],
                },
            );
            if let Some(pending) = pending {
                world.insert(entity, pending);
            }
            entity
        };
        let bike = spawn(&mut world, Some(waiting(r"textures\vehicles\motorcycle01_n.dds")));
        let same = spawn(&mut world, Some(waiting("textures/Vehicles/Motorcycle01_n.dds")));
        let other = spawn(&mut world, Some(waiting(r"textures\vehicles\motorcycle02_n.dds")));
        let none = spawn(&mut world, None);

        let key = &derived_keys(r"textures\vehicles\motorcycle01_n.dds")[0];
        let mut found = waiting_entities(&world, key);
        found.sort();
        assert_eq!(found, vec![bike, same], "two spellings of one source wait on one derivation");

        for entity in found {
            bind_entity(&mut world, entity, 41, 42);
            world.remove::<PendingLegacyMask>(entity);
        }
        let handles = |world: &World, e| {
            let h = world.get::<MaterialTextureHandles>(e).unwrap();
            (h.textures.roughness, h.textures.metalness)
        };
        assert_eq!(handles(&world, bike), (41, 42));
        assert_eq!(handles(&world, same), (41, 42));
        assert_eq!(handles(&world, other), (0, 0), "a different source is not bound");
        assert_eq!(handles(&world, none), (0, 0));
        let info = world.get::<MaterialTextureDebugInfo>(bike).unwrap();
        assert_eq!(info.sources.roughness, MaterialTextureSource::DerivedSpecularMask);
        assert_eq!(info.sources.metalness, MaterialTextureSource::DerivedSpecularMask);
        assert!(world.get::<PendingLegacyMask>(bike).is_none(), "a bound material is no longer waiting");
        assert!(world.get::<PendingLegacyMask>(other).is_some());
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
