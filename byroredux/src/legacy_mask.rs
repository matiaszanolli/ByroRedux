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
//! part, 57 ms for one large map, so it runs as a job of the engine's worker pool (kind
//! `legacy_mask`) and never on the thread that records frames (rev 71). A material whose pair is not derived yet is spawned with the route's neutral
//! scalars and a [`PendingLegacyMask`]; [`poll_legacy_mask`] binds the pair when the worker
//! reports it, and a gate that captures an image waits for
//! [`crate::worker_pool::pending_jobs`] to reach zero.

use std::collections::HashSet;

use byroredux_core::ecs::components::material::{Material, PbrMaterial};
use byroredux_core::ecs::{Component, EntityId, Resource, SparseSetStorage, World};
use byroredux_menuxml::tex::Rgba8;
use byroredux_nif::import::MaterialTextureSet;
use byroredux_renderer::{TextureColorSpace, VulkanContext};
use byroredux_terrain_height::{bc4, HeightField};

use crate::worker_pool::{Finished as PoolFinished, JobCtx, JobSpec, Outcome, WorkerPool, LEGACY_MASK};

use crate::asset_provider::{normalize_texture_path, ArchiveSet, TextureProvider};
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

/// Bytes one derivation holds while it runs, per texel of its source plus the source's own size.
/// Measured at 11.1 on a 2048x2048 BC3 source (peak RSS growth 49 MiB, outputs included); 14 leaves
/// a quarter of headroom. `footprint_bytes_per_texel_matches_the_measured_peak` re-measures it.
const FOOTPRINT_BYTES_PER_TEXEL: u64 = 14;

/// The pool's footprint for deriving `normal_dds` (WKP-RES-003): the file plus what its decode needs.
fn footprint(normal_dds: &[u8]) -> u64 {
    let dim = |at| u64::from(byroredux_core::bytes::le_u32_at(normal_dds, at).unwrap_or(0));
    normal_dds.len() as u64 + FOOTPRINT_BYTES_PER_TEXEL * dim(12) * dim(16)
}

/// What `normal_dds`'s pair will occupy once uploaded: two BC4 chains of the source's size and
/// length. The texture budget counts this while the pair is being derived (#7417); the headers are
/// the file's own, so the arithmetic saturates.
fn derived_bytes(normal_dds: &[u8]) -> u64 {
    let dim = |at| u64::from(byroredux_core::bytes::le_u32_at(normal_dds, at).unwrap_or(0));
    byroredux_terrain_height::bc4::chain_bytes(dim(16), dim(12), dds_mip_count(normal_dds)).saturating_mul(2)
}

/// One finished derivation: the derived-map key it ran for and what it found. `maps` is `None`
/// when the alpha is flat or undecodable, so the materials waiting on it can be released.
pub(crate) struct Finished {
    pub(crate) key: String,
    pub(crate) maps: Option<DerivedMaps>,
}

/// The sources found to carry no mask (decoded once, not once per mesh that names them). The
/// derivations themselves run on the [`WorkerPool`] as kind `legacy_mask`.
#[derive(Default)]
pub(crate) struct LegacyMaskWorker {
    no_mask: HashSet<String>,
}
impl Resource for LegacyMaskWorker {}

/// Size of the DDS header (magic and `DDS_HEADER`) ahead of the payload; Fallout 3 and New Vegas
/// textures carry no DX10 extension.
const DDS_HEADER_BYTES: u64 = 128;

/// The source's top-level texels, estimated from its declared size so the read itself can run in the
/// job (#7848). Every normal map with an alpha in vanilla Fallout 3 (1,688 files) and New Vegas (2,998)
/// is DXT5 or DXT3 (census of their texture archives, 2026-12-09): one byte a texel, 4/3 with the chain,
/// so the payload past the header is 4/3 of the top level. A mod's uncompressed source counts more
/// texels than it has, which errs toward room.
fn estimated_texels(declared: u64) -> u64 {
    declared.saturating_sub(DDS_HEADER_BYTES) * 3 / 4
}

/// [`footprint`] from the declared size (see [`estimated_texels`]).
fn estimated_footprint(declared: u64) -> u64 {
    declared.saturating_add(FOOTPRINT_BYTES_PER_TEXEL.saturating_mul(estimated_texels(declared)))
}

/// [`derived_bytes`] from the declared size: two BC4 chains at half a byte a texel hold what a DXT5 or
/// DXT3 payload of the same chain holds (see [`estimated_texels`]).
fn estimated_derived_bytes(declared: u64) -> u64 {
    declared.saturating_sub(DDS_HEADER_BYTES)
}

/// Run `derive` on the pool under `key`, unless that source is already held. A panic in it fails the
/// job, which reads as "no mask": the surface keeps the neutral pair.
fn submit_job(pool: &WorkerPool, key: String, footprint: u64, derive: impl FnOnce() -> Option<DerivedMaps> + Send + 'static) {
    let spec = JobSpec::new(footprint).keyed(key);
    let queued = pool.submit(LEGACY_MASK, spec, move |_: &JobCtx| derive());
    // The kind is declared in `KINDS`; a refusal is a build that dropped it.
    debug_assert!(queued.is_ok(), "the legacy_mask kind is declared");
}

/// Derive the pair of bytes already read under `key` (a source no archive declares a size for).
fn submit_derivation(pool: &WorkerPool, key: String, normal_dds: Vec<u8>) {
    submit_job(pool, key, footprint(&normal_dds), move || derive_maps(&normal_dds));
}

/// Read `path` from `archives` and derive its pair under `key`, both in the job (#7848): the texture
/// resolve has already read the file once on the frame thread, and a second whole-file read and
/// inflate there is what the pool exists to keep off it. A source that does not read is "no mask".
fn submit_read_and_derivation(pool: &WorkerPool, key: String, archives: ArchiveSet, path: String, declared: u64) {
    submit_job(pool, key, estimated_footprint(declared), move || archives.extract_first(&path).as_deref().and_then(derive_maps));
}

/// Every derivation the pool finished since the last call; each source is reported once. A source
/// that carries no mask (or whose job panicked) is remembered so no mesh decodes it again.
fn drain_finished(world: &mut World) -> Vec<Finished> {
    let mut done = Vec::new();
    if let Some(pool) = world.try_resource::<WorkerPool>() {
        pool.apply(LEGACY_MASK, |f: PoolFinished<Option<DerivedMaps>>| {
            let maps = match f.outcome {
                Outcome::Done(maps) => maps,
                Outcome::Failed => None,
            };
            if let Some(key) = f.key {
                done.push(Finished { key, maps });
            }
        });
    }
    if let Some(mut worker) = world.try_resource_mut::<LegacyMaskWorker>() {
        worker.no_mask.extend(done.iter().filter(|f| f.maps.is_none()).map(|f| f.key.clone()));
    }
    done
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
/// A no-op for every other material ([`reads_specular_mask`]).
#[allow(clippy::too_many_arguments)] // The spawn site's material inputs, its translate provenance and the two outputs it fills.
pub(crate) fn bind_legacy_mask_maps(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    material: &Material,
    mirror_pane_forced: bool,
    textures: &MaterialTextureSet<Option<String>>,
    handles: &mut MaterialTextureHandles,
    sources: &mut MaterialTextureSet<MaterialTextureSource>,
) -> Option<PendingLegacyMask> {
    let fallout3_nv = byroredux_scripting::ScriptGame::is_fallout3_nv(world);
    if !reads_specular_mask(fallout3_nv, material, mirror_pane_forced, handles) {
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
    if world.resource::<LegacyMaskWorker>().no_mask.contains(&keys[0]) {
        return None;
    }
    // A world without the pool (a test, a loose viewer that skipped boot) derives nothing.
    let pool = world.try_resource::<WorkerPool>()?;
    if !pool.holds(LEGACY_MASK, &keys[0]) {
        let archives = tex_provider.texture_archive_snapshot();
        let path = normalize_texture_path(normal).into_owned();
        if let Some(declared) = archives.declared_size(&path) {
            let declared = declared as u64;
            ctx.texture_registry.expect_whole_bytes(&keys[0], estimated_derived_bytes(declared));
            submit_read_and_derivation(&pool, keys[0].clone(), archives, path, declared);
        } else {
            // No archive names the path as given: the provider's fallbacks (a material constant, a
            // FaceGen tool path found by its file name) answer here, on this thread.
            let Some(bytes) = tex_provider.extract(normal) else {
                drop(pool);
                world.resource_mut::<LegacyMaskWorker>().no_mask.insert(keys[0].clone());
                return None;
            };
            ctx.texture_registry.expect_whole_bytes(&keys[0], derived_bytes(&bytes));
            submit_derivation(&pool, keys[0].clone(), bytes);
        }
    }
    Some(PendingLegacyMask { keys, clamp })
}

/// Whether a material's normal-map alpha is read as a specular mask, which is how RLT-IBL-014
/// holds: only a Fallout 3 / New Vegas material the translate step left with no signal of its
/// own, no authored map in either role, and a normal map with an alpha channel. Oblivion,
/// Skyrim and the BGSM titles are out of scope (V14).
///
/// The keyword route alone does not see every signal (#7839): the glass classifier also takes
/// window, bottle, jar and vial paths, the mesh name and the window environment-mapping bit, so a
/// glass kind ([`has_own_optics`](crate::material_translate::has_own_optics)) is excluded here, and
/// so is the classifier's forced mirror pane (#5230), which keeps the generic kind. Derived maps
/// would replace their roughness with the mask's 0.45 to 0.85 and frost clear glass.
///
/// A height map does not disqualify it: on these titles the parallax map is a texture of its own
/// (texture-set slot TX04, apart from TX01's "Normal Map / Specular"), so the alpha is still the
/// mask (RLT-IBL-012, rev 79). Only a height stored in the normal alpha itself
/// (`parallax_height_in_alpha`, Oblivion's `APPLY_HILIGHT2` route) is not a mask.
fn reads_specular_mask(
    fallout3_nv: bool,
    material: &Material,
    mirror_pane_forced: bool,
    handles: &MaterialTextureHandles,
) -> bool {
    fallout3_nv
        && !crate::material_translate::has_own_optics(material.material_kind)
        && !mirror_pane_forced
        && handles.textures.roughness == 0
        && handles.textures.metalness == 0
        && handles.textures.normal != 0
        && handles.normal_has_alpha
        && !material.parallax_height_in_alpha
        && crate::material_dump::material_route(material) == "legacy_no_signal"
}

/// Where derived pairs are held: the texture registry, or a stand-in under test. The registry
/// keys each clamp mode as its own entry; its side of the sharing is pinned by the renderer's
/// `a_derived_map_is_one_slot_per_clamp_mode_shared_by_every_material` (RLT-IBL-015).
trait PairStore {
    fn acquire(&mut self, keys: &[String; 2], clamp: u8) -> Option<(u32, u32)>;
    fn upload(&mut self, keys: &[String; 2], clamp: u8, maps: &DerivedMaps) -> Option<(u32, u32)>;
}

impl PairStore for VulkanContext {
    fn acquire(&mut self, keys: &[String; 2], clamp: u8) -> Option<(u32, u32)> {
        acquire_pair(self, keys, clamp)
    }

    fn upload(&mut self, keys: &[String; 2], clamp: u8, maps: &DerivedMaps) -> Option<(u32, u32)> {
        let mut queue = |key: &str, dds: &[u8]| {
            self.texture_registry
                .enqueue_dds_with_clamp_and_color_space(&self.device, key, dds.to_vec(), clamp, TextureColorSpace::Linear)
                .ok()
        };
        match (queue(&keys[0], &maps.roughness), queue(&keys[1], &maps.metalness)) {
            (Some(roughness), Some(metalness)) => Some((roughness, metalness)),
            _ => None,
        }
    }
}

/// Per frame: bind every finished pair into the live materials still waiting on it, and release
/// the ones whose source carries no mask. Cheap when nothing finished (one lock, one empty swap).
pub(crate) fn poll_legacy_mask(world: &mut World, ctx: &mut VulkanContext) {
    // Take the finished list and release the pool before touching any component storage.
    let finished = drain_finished(world);
    let mut bound = 0usize;
    for Finished { key, maps } in finished {
        // Queued and flushed below, or nothing: either way it is no longer on the way.
        ctx.texture_registry.settle_expected_whole(&key);
        bound += bind_waiting(world, ctx, &key, maps);
    }
    if bound > 0 {
        crate::scene::flush_pending_loose_textures(ctx);
        log::debug!(target: "engine::legacy_mask", "bound derived specular-mask maps on {bound} materials");
    }
}

/// Bind one finished source into every material waiting on it and end their wait. Returns how many
/// were bound.
fn bind_waiting(world: &mut World, store: &mut impl PairStore, key: &str, maps: Option<DerivedMaps>) -> usize {
    let mut bound = 0usize;
    for entity in waiting_entities(world, key) {
        let Some(pending) = world.get::<PendingLegacyMask>(entity).map(|p| (*p).clone()) else {
            continue;
        };
        if let Some(maps) = &maps {
            // The registry holds a pair per clamp mode: the first waiter of each mode queues it,
            // and later ones find it held.
            let pair = store
                .acquire(&pending.keys, pending.clamp)
                .or_else(|| store.upload(&pending.keys, pending.clamp, maps));
            if let Some((roughness, metalness)) = pair {
                bind_entity(world, entity, roughness, metalness);
                bound += 1;
            }
        }
        world.remove::<PendingLegacyMask>(entity);
    }
    bound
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
            // What the texture budget is told to hold room for, before the pair exists (#7417).
            assert_eq!(
                derived_bytes(&source),
                (payload(&maps.roughness, true) + payload(&maps.metalness, true)) as u64,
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

    /// A world with the engine's pool, as boot builds it.
    fn world_with_pool() -> World {
        let mut world = World::new();
        world.init_resource::<WorkerPool>();
        world
    }

    /// Wait for the pool to report `count` results (a derivation is milliseconds; ten seconds is a hang).
    fn drain_until(world: &mut World, count: usize) -> Vec<Finished> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut done = Vec::new();
        while done.len() < count {
            assert!(std::time::Instant::now() < deadline, "the pool never reported");
            done.extend(drain_finished(world));
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        done
    }

    /// Rev 71: the derivation runs on the pool and reports once, the source named twice is one job,
    /// and a flat alpha reports "no mask" so its waiting materials can be released.
    #[test]
    fn the_pool_derives_off_the_calling_thread_and_reports_each_source_once() {
        let mut world = world_with_pool();
        world.init_resource::<LegacyMaskWorker>();
        let mask = bc3_with_alpha(16, 16, &ramp(16, 16), 5);
        let flat = bc3_with_alpha(16, 16, &[0.5; 256], 5);
        {
            let pool = world.resource::<WorkerPool>();
            submit_derivation(&pool, "a".into(), mask.clone());
            submit_derivation(&pool, "a".into(), mask.clone()); // already held: not a second job
            submit_derivation(&pool, "flat".into(), flat);
            assert_eq!(pool.pending(LEGACY_MASK), 2);
        }
        let mut done = drain_until(&mut world, 2);
        done.sort_by(|x, y| x.key.cmp(&y.key));
        assert_eq!(done.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(), ["a", "flat"]);
        let maps = done[0].maps.as_ref().expect("a ramp is a mask");
        let direct = derive_maps(&mask).unwrap();
        assert_eq!(maps.roughness, direct.roughness, "the pool derives exactly what the calling thread would");
        assert_eq!(maps.metalness, direct.metalness);
        assert!(done[1].maps.is_none(), "a flat alpha is not a mask");
        assert_eq!(crate::worker_pool::pending_jobs(&world), 0);
        assert!(drain_finished(&mut world).is_empty(), "a result is reported once");
        assert!(world.resource::<LegacyMaskWorker>().no_mask.contains("flat"), "a flat alpha is remembered");
        assert!(!world.resource::<LegacyMaskWorker>().no_mask.contains("a"));
    }

    /// #7848 — the figures the job is submitted with come from the declared size, since the read runs in
    /// the job: for a DXT5 source (every masked normal map the census found) the derived pair's bytes are
    /// exact, and the footprint is the header-derived one within the chain's block rounding.
    #[test]
    fn the_declared_size_gives_the_header_figures_of_a_dxt5_source() {
        for (w, h, mips) in [(64, 64, 7), (256, 128, 9), (512, 512, 10), (2048, 2048, 12), (64, 64, 3), (16, 64, 7)] {
            let source = bc3_with_alpha(w, h, &ramp(w, h), mips);
            let declared = source.len() as u64;
            assert_eq!(estimated_derived_bytes(declared), derived_bytes(&source), "{w}x{h} with {mips} mips");
            let (estimated, exact) = (estimated_footprint(declared) as f64, footprint(&source) as f64);
            // A truncated chain counts slightly fewer texels; a small chain's block rounding, a few more.
            assert!((0.98..1.05).contains(&(estimated / exact)), "{w}x{h} with {mips} mips: {estimated} vs {exact}");
        }
    }

    /// #7848 — the job reads its source from the archive pool itself: the frame thread hands over the path
    /// and the pool's handles, not the file's bytes, and the pair is what deriving those bytes gives.
    #[test]
    fn the_job_reads_its_source_from_the_archives() {
        let root = tempfile::tempdir().unwrap();
        let source = bc3_with_alpha(32, 32, &ramp(32, 32), 6);
        std::fs::create_dir_all(root.path().join("textures/test")).unwrap();
        std::fs::write(root.path().join("textures/test/ramp_n.dds"), &source).unwrap();
        let mut archives = ArchiveSet::new();
        archives.push(crate::asset_provider::Archive::open_loose(root.path()).expect("a loose tier"));
        let path = normalize_texture_path(r"test\ramp_n.dds").into_owned();
        assert_eq!(archives.declared_size(&path), Some(source.len()), "the pool declares the file's size");

        let mut world = world_with_pool();
        world.init_resource::<LegacyMaskWorker>();
        {
            let pool = world.resource::<WorkerPool>();
            submit_read_and_derivation(&pool, "read".into(), archives.clone(), path, source.len() as u64);
            submit_read_and_derivation(&pool, "missing".into(), archives, r"textures\test\gone_n.dds".into(), 4096);
        }
        let mut done = drain_until(&mut world, 2);
        done.sort_by(|x, y| x.key.cmp(&y.key));
        assert!(done[0].maps.is_none(), "a source that does not read is no mask");
        let maps = done[1].maps.as_ref().expect("a ramp is a mask");
        let direct = derive_maps(&source).unwrap();
        assert_eq!((&maps.roughness, &maps.metalness), (&direct.roughness, &direct.metalness));
    }

    /// WKP-DEL-004: a derivation that panics fails its job only; the surface keeps the neutral pair.
    #[test]
    fn a_source_that_cannot_be_derived_reads_as_no_mask_and_the_pool_survives() {
        let mut world = world_with_pool();
        world.init_resource::<LegacyMaskWorker>();
        {
            let pool = world.resource::<WorkerPool>();
            let panics = pool.submit(LEGACY_MASK, JobSpec::new(0).keyed("bad"), |_: &JobCtx| -> Option<DerivedMaps> {
                panic!("a corrupt source")
            });
            assert!(panics.is_ok());
            submit_derivation(&pool, "good".into(), bc3_with_alpha(16, 16, &ramp(16, 16), 5));
        }
        let mut done = drain_until(&mut world, 2);
        done.sort_by(|x, y| x.key.cmp(&y.key));
        assert!(done[0].maps.is_none(), "the failed job reads as no mask");
        assert!(done[1].maps.is_some(), "the pool kept deriving");
        assert!(world.resource::<LegacyMaskWorker>().no_mask.contains("bad"));
    }

    /// Peak resident growth while one derivation runs, from `VmHWM`, per texel of its source. The
    /// footprint constant must cover it (WKP-RES-003) without being wasteful. Run alone, in a process
    /// of its own: `cargo test -p byroredux --bin byroredux -- --ignored --exact
    /// legacy_mask::tests::footprint_bytes_per_texel_matches_the_measured_peak --nocapture`.
    #[test]
    #[ignore = "reads the process's peak RSS: run alone"]
    fn footprint_bytes_per_texel_matches_the_measured_peak() {
        let (w, h) = (2048usize, 2048usize);
        let source = bc3_with_alpha(w, h, &ramp(w, h), 12);
        let texels = (w * h) as u64;
        let (maps, growth) = crate::memory_report::process::peak_growth(|| derive_maps(&source).expect("a ramp is a mask"));
        let per_texel = growth.saturating_sub(source.len() as u64) as f64 / texels as f64;
        eprintln!(
            "derivation of {w}x{h}: peak growth {} MiB, {per_texel:.1} bytes per texel beyond the {} byte source, outputs {}+{} bytes, constant {}",
            growth >> 20,
            source.len(),
            maps.roughness.len(),
            maps.metalness.len(),
            FOOTPRINT_BYTES_PER_TEXEL
        );
        assert!(footprint(&source) >= growth, "the footprint under-counts the measured peak");
        assert!(per_texel * 2.0 >= FOOTPRINT_BYTES_PER_TEXEL as f64, "the constant is more than twice the measured peak");
    }

    /// Rev 71: a gate that captures an image reads zero only when nothing is in flight.
    #[test]
    fn the_capture_gates_count_the_sources_still_held() {
        let mut world = World::new();
        assert_eq!(crate::worker_pool::pending_jobs(&world), 0, "no pool, nothing pending");
        world.init_resource::<WorkerPool>();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        {
            let pool = world.resource::<WorkerPool>();
            let spec = JobSpec::new(0).keyed("a");
            pool.submit(LEGACY_MASK, spec, move |_: &JobCtx| {
                let _ = rx.recv();
                None::<DerivedMaps>
            })
            .unwrap();
        }
        assert_eq!(crate::worker_pool::pending_jobs(&world), 1);
        tx.send(()).unwrap();
        drain_until(&mut world, 1);
        assert_eq!(crate::worker_pool::pending_jobs(&world), 0);
    }

    /// RLT-IBL-012: a separate height map leaves the normal alpha a mask; a height stored in that
    /// alpha does not, and neither does a material on another title, an authored roughness map,
    /// a normal map without alpha, or a route with a signal of its own.
    #[test]
    fn a_height_map_disqualifies_only_a_height_stored_in_the_normal_alpha() {
        let no_signal = Material {
            texture_path: Some("textures/dungeons/vault/vwall02.dds".to_owned()),
            env_map_scale: 0.0,
            ..Default::default()
        };
        let mut handles = MaterialTextureHandles {
            textures: MaterialTextureSet { normal: 7, ..Default::default() },
            normal_has_alpha: true,
            tint_has_alpha: false,
            parallax_height_scale: 0.04,
            parallax_max_passes: 4.0,
        };
        assert!(reads_specular_mask(true, &no_signal, false, &handles));
        handles.textures.height = 9;
        assert!(reads_specular_mask(true, &no_signal, false, &handles), "a separate height map");

        let height_in_alpha = Material { parallax_height_in_alpha: true, ..no_signal.clone() };
        assert!(!reads_specular_mask(true, &height_in_alpha, false, &handles));
        assert!(!reads_specular_mask(false, &no_signal, false, &handles), "not Fallout 3 / New Vegas");
        let keyword = Material { texture_path: Some("textures/metal/plate.dds".to_owned()), ..no_signal.clone() };
        assert!(!reads_specular_mask(true, &keyword, false, &handles), "a route with a signal");
        for strip in [
            |h: &mut MaterialTextureHandles| h.textures.roughness = 3,
            |h: &mut MaterialTextureHandles| h.textures.metalness = 3,
            |h: &mut MaterialTextureHandles| h.textures.normal = 0,
            |h: &mut MaterialTextureHandles| h.normal_has_alpha = false,
        ] {
            let mut h = handles;
            strip(&mut h);
            assert!(!reads_specular_mask(true, &no_signal, false, &h));
        }
    }

    /// #7839 — the glass classifier promotes a bottle the keyword route still calls `legacy_no_signal`; its masked
    /// normal map must not trade glass roughness for the mask's. Nor may a forced mirror pane, which keeps the
    /// generic kind and is known only from the translate step's provenance.
    #[test]
    fn glass_and_a_forced_mirror_keep_their_own_optics() {
        let bottle = Material {
            texture_path: Some("textures/clutter/food/whiskeybottle01.dds".to_owned()),
            env_map_scale: 0.0,
            ..Default::default()
        };
        assert_eq!(crate::material_dump::material_route(&bottle), "legacy_no_signal");
        let handles = MaterialTextureHandles {
            textures: MaterialTextureSet { normal: 7, ..Default::default() },
            normal_has_alpha: true,
            tint_has_alpha: false,
            parallax_height_scale: 0.04,
            parallax_max_passes: 4.0,
        };
        assert!(reads_specular_mask(true, &bottle, false, &handles), "an ordinary material reads its mask");
        let glass = Material { material_kind: byroredux_renderer::MATERIAL_KIND_GLASS, ..bottle.clone() };
        assert!(!reads_specular_mask(true, &glass, false, &handles), "glass keeps its own roughness");
        assert!(!reads_specular_mask(true, &bottle, true, &handles), "a forced mirror pane keeps its finish");
    }

    /// A spawned material with empty roughness and metalness roles, waiting if `pending` is given.
    fn spawn(world: &mut World, pending: Option<PendingLegacyMask>) -> EntityId {
        use byroredux_nif::import::MaterialTextureSet;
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
    }

    fn bound_pair(world: &World, entity: EntityId) -> (u32, u32) {
        let handles = world.get::<MaterialTextureHandles>(entity).unwrap();
        (handles.textures.roughness, handles.textures.metalness)
    }

    /// Holds one pair per clamp mode, as the registry does.
    #[derive(Default)]
    struct ByClamp {
        held: std::collections::HashMap<u8, (u32, u32)>,
        uploads: Vec<u8>,
    }
    impl PairStore for ByClamp {
        fn acquire(&mut self, _: &[String; 2], clamp: u8) -> Option<(u32, u32)> {
            self.held.get(&clamp).copied()
        }
        fn upload(&mut self, _: &[String; 2], clamp: u8, _: &DerivedMaps) -> Option<(u32, u32)> {
            self.uploads.push(clamp);
            let first = 100 + 2 * u32::from(clamp);
            self.held.insert(clamp, (first, first + 1));
            Some((first, first + 1))
        }
    }

    /// Materials can wait on one source with different clamp modes. Each mode is its own registry
    /// entry, so each needs the derived bytes, not only the first material's.
    #[test]
    fn every_clamp_mode_waiting_on_a_source_is_bound() {
        let normal = r"textures\vehicles\motorcycle01_n.dds";
        let waiting = |clamp| Some(PendingLegacyMask { keys: derived_keys(normal), clamp });
        let mut world = World::new();
        let wrapped = spawn(&mut world, waiting(3));
        let clamped = spawn(&mut world, waiting(0));
        let wrapped_too = spawn(&mut world, waiting(3));

        let mut store = ByClamp::default();
        let maps = DerivedMaps { roughness: vec![1], metalness: vec![2] };
        let bound = bind_waiting(&mut world, &mut store, &derived_keys(normal)[0], Some(maps));

        assert_eq!(bound, 3);
        assert_eq!(bound_pair(&world, wrapped), (106, 107));
        assert_eq!(bound_pair(&world, wrapped_too), (106, 107));
        assert_eq!(bound_pair(&world, clamped), (100, 101));
        store.uploads.sort_unstable();
        assert_eq!(store.uploads, [0, 3], "one upload per clamp mode");
        for entity in [wrapped, clamped, wrapped_too] {
            assert!(world.get::<PendingLegacyMask>(entity).is_none());
        }
    }

    /// Rev 71: the late bind finds the materials waiting for one source and no others, and puts the
    /// pair in the roles and the provenance the dump reads as `legacy_mask_map`.
    #[test]
    fn a_waiting_material_is_found_by_its_source_and_bound_late() {
        let mut world = World::new();
        let waiting = |normal: &str| PendingLegacyMask { keys: derived_keys(normal), clamp: 3 };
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
        assert_eq!(bound_pair(&world, bike), (41, 42));
        assert_eq!(bound_pair(&world, same), (41, 42));
        assert_eq!(bound_pair(&world, other), (0, 0), "a different source is not bound");
        assert_eq!(bound_pair(&world, none), (0, 0));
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
