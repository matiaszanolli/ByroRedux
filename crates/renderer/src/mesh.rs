//! Mesh registry — maps MeshHandle IDs to GPU buffers.

use crate::deferred_destroy::{DeferredDestroyQueue, DEFAULT_COUNTDOWN};
use crate::vertex::Vertex;
use crate::vulkan::allocator::SharedAllocator;
use crate::vulkan::buffer::{DeviceLocalBufferUpload, GpuBuffer, StagingPool};
use crate::vulkan::GpuUploadCtx;
use anyhow::{bail, Context, Result};
use ash::vk;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Once;

/// Whether a scene mesh's range is safe to draw against the currently bound
/// global geometry generation. Pure — no `self` — so the rule is unit-testable
/// without a live device, mirroring `plan_rebuild_steps` and the
/// `acceleration/predicates.rs` pattern.
///
/// `deferred_plan_mesh_count` is `Some(n)` while a compaction is computed but
/// unpublished (#3372): the pools have already shrunk, so anything uploaded at
/// or past slot `n` carries a compacted-layout offset that can land *inside*
/// the still-bound uncompacted buffer. The extent check alone would wave it
/// through to read another mesh's bytes, so those latecomers are held out of
/// raster/TLAS until swap-in. Slots are never reused (#372), which is what
/// makes the index an exact test.
fn scene_geometry_resident(
    handle: usize,
    vertex_end: usize,
    index_end: usize,
    ssbo_vertex_count: usize,
    ssbo_index_count: usize,
    deferred_plan_mesh_count: Option<usize>,
) -> bool {
    if deferred_plan_mesh_count.is_some_and(|n| handle >= n) {
        return false;
    }
    vertex_end <= ssbo_vertex_count && index_end <= ssbo_index_count
}

mod geometry_ssbo;
mod geometry_residency;
mod geometry_sharing;
// #6520 — the pool-limit / admission-tier policy and the procedural primitives.
mod pool_limits;
mod primitives;
pub use pool_limits::*;
pub use primitives::*;
use geometry_ssbo::{CompactionPlan, GeometryRebuildInProgress};
use geometry_sharing::GeometryRecord;

static VERTEX_POOL_SOFT_WARNED: Once = Once::new();
static INDEX_POOL_SOFT_WARNED: Once = Once::new();

/// Hard cap on the number of mesh handle slots. Slot IDs are cast to
/// `u32`; this constant keeps that cast safe.
///
/// #2035 / MEM-D3-02 — slots are grow-only and never reused: a dropped
/// slot's entry holds `None` forever ([`MeshRegistry::drop_mesh`]).
/// Reusing a handle would re-enter the same `GpuInstance.mesh_id` for a
/// different mesh and produce silent data corruption, so the 16 M
/// ceiling here — not slot reuse — is what keeps a long streaming
/// session safe: every mesh ever loaded across the session's lifetime
/// gets its own permanent slot, and 16 M is far past any realistic
/// per-session unique-mesh count.
pub const MAX_MESH_SLOTS: u32 = 1 << 24; // 16 M

/// Cache key for the refcounted scene-mesh dedup layer (#879). The
/// `path` is the normalized model path (lowercase, forward slashes, and a
/// guaranteed `meshes/` prefix); `sub_mesh_index` indexes
/// into a multi-mesh NIF so two `chair.nif` placements share the same
/// handle while a `corpse.nif`'s body + helmet sub-meshes get distinct
/// entries. The renderer owns this normalization at the cache boundary so
/// callers cannot accidentally create duplicate GPU uploads by spelling the
/// same authored path differently.
pub type MeshCacheKey = (String, u32);

/// Normalize a scene-mesh path before using it as a GPU-cache key.
///
/// Gamebryo paths arrive from authored records and archive listings with
/// mixed casing, separators, and sometimes without the conventional
/// `meshes\` prefix. The cache keys by the cell loader's model-path identity,
/// `byroredux_core::paths::canonical_mesh_key` (#7145: it used to keep its own
/// copy of the prefix rule, without the #1292 `geometries\` exemption). The
/// work is limited to the cache boundary: it does not rewrite the path used
/// for archive lookup or diagnostics.
fn mesh_cache_key(model_path: &str, sub_mesh_index: u32) -> MeshCacheKey {
    (byroredux_core::paths::canonical_mesh_key(model_path), sub_mesh_index)
}

/// Which engine path uploaded a mesh. Census-only diagnostic — never
/// consulted by admission, sharing, compaction, or drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MeshUploadSource {
    /// Cell placements (`prepare_mesh_uploads`): REFR/STAT model submeshes.
    CellLoader,
    /// Loose-NIF / NPC actor path (`spawn_nif_mesh`).
    NifLoader,
    Terrain,
    Water,
    /// Global-SSBO-only distant terrain/object LOD blocks.
    Lod,
    /// Synthetic fixtures (Cornell) and anything unannotated.
    Other,
}

impl MeshUploadSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CellLoader => "cell_loader",
            Self::NifLoader => "nif_loader",
            Self::Terrain => "terrain",
            Self::Water => "water",
            Self::Lod => "lod",
            Self::Other => "other",
        }
    }
}

/// Opt-in diagnostic record attached to a mesh handle after upload so the
/// geometry census can attribute duplicates to an upload path and asset.
/// Skinning is NOT recorded here: the census derives it from the vertex
/// bytes (`bone_weights` non-zero), which is the ground truth for what
/// sharing would have to match. Morphs cannot be derived from bytes — the
/// mesh-handle-keyed morph-delta cache lives outside the vertex buffer —
/// so the uploader states whether the imported mesh carried targets.
#[derive(Debug, Clone)]
pub struct MeshProvenance {
    pub source: MeshUploadSource,
    pub morphs: bool,
    /// Asset label: NIF mesh name (loose/NPC path) or normalized
    /// `model_path#submesh` (cell path).
    pub label: Option<String>,
}

/// One scene mesh participating in a shared upload submission.
///
/// The destination buffers remain per-mesh (BLAS and lifetime ownership are
/// unchanged); only their staging copies share a command buffer and fence.
pub struct SceneMeshUpload<'a> {
    pub vertices: &'a [Vertex],
    pub indices: &'a [u32],
    pub rt_enabled: bool,
    pub cache_key: Option<(&'a str, u32)>,
}

/// A mesh stored on the GPU: vertex + index buffers and index count.
pub struct GpuMesh {
    /// `None` for global-SSBO-only scene meshes (distant terrain/object LOD,
    /// #1370): they rasterize from the shared vertex/index buffers and carry
    /// no per-mesh allocations. Nearby LOD structure may still build a static
    /// BLAS from its subrange of those shared buffers; the per-mesh draw
    /// fallback continues to skip it. Every other upload path sets `Some`.
    pub vertex_buffer: Option<GpuBuffer>,
    pub index_buffer: Option<GpuBuffer>,
    pub index_count: u32,
    /// Offset into the global vertex SSBO (in vertices). Set after build_geometry_ssbo.
    pub global_vertex_offset: u32,
    /// Offset into the global index SSBO (in indices). Set after build_geometry_ssbo.
    pub global_index_offset: u32,
    /// Number of vertices in this mesh.
    pub vertex_count: u32,
    /// `true` when this mesh's data lives in the global vertex / index pools
    /// (the bound buffers, or the host tail until the next flush) and must be
    /// retained during SSBO compaction.
    /// UI overlays (uploaded via plain [`MeshRegistry::upload`]) are
    /// `false`; scene meshes (terrain, NIF, clutter) are `true`.
    pub is_scene_mesh: bool,
    /// Tier this mesh was admitted as, so dropping it releases that tier's
    /// [`TierUse`] (#7433). Meaningful for scene meshes only.
    admission_class: GeometryAdmissionClass,
    /// Mirrors the `rt_enabled` argument this mesh was uploaded with —
    /// i.e. whether its per-mesh vertex/index buffers carry
    /// `SHADER_DEVICE_ADDRESS | ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR`.
    ///
    /// **Load-bearing**: a BLAS may only be built over a mesh with this
    /// set. Taking the buffer device address of a mesh without it — or
    /// naming it as AS build-input geometry — violates
    /// VUID-VkBufferDeviceAddressInfo-buffer-02601 and
    /// VUID-vkCmdBuildAccelerationStructuresKHR-geometry-03673.
    ///
    /// The upload side deliberately clears this for effect-shader proxy
    /// volumes, decals, water, and global-only LOD because this flag describes
    /// dedicated-buffer eligibility. The bounded LOD shadow path validates and
    /// uses the RT-capable shared buffers separately. The static
    /// BLAS path has always honoured that via its own `for_rt` gate; the
    /// skinned path now reads this flag instead of assuming every
    /// skinned mesh is RT-capable.
    pub rt_capable: bool,
    /// M39 — object-space length one UV unit covers on this mesh
    /// (UV channel 0), the per-mesh texel density the wanted-mip estimate
    /// scales by (docs/engine/texture-streaming.md §5.1). `None` for a mesh
    /// whose UVs are degenerate (no UV area) and for non-scene uploads.
    pub world_per_uv: Option<f32>,
    /// M39 — object-space bounding sphere `[cx, cy, cz, r]` of the mesh's
    /// vertices (the wanted-mip estimate's distance term, §5.2); `None` for
    /// non-scene uploads.
    pub local_bound: Option<[f32; 4]>,
}

impl GpuMesh {
    pub fn destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        if let Some(vb) = self.vertex_buffer.as_mut() {
            vb.destroy(device, allocator);
        }
        if let Some(ib) = self.index_buffer.as_mut() {
            ib.destroy(device, allocator);
        }
    }
}

/// Global-geometry pool lengths and dirty flag captured before an append, so
/// a failed scene-mesh upload can take its geometry back out
/// ([`MeshRegistry::rollback_global_geometry`], #4891).
#[derive(Debug, Clone, Copy)]
struct GlobalGeometryMark {
    vertices: usize,
    indices: usize,
    dirty: bool,
    tier_use: TierUse,
}

/// Where the scene-geometry pools and the mesh slot table stood when a group of related uploads
/// began ([`MeshRegistry::begin_scene_geometry_group`], #6332).
#[derive(Debug, Clone, Copy)]
pub struct SceneGeometryGroup {
    /// `meshes.len()` at the start: every slot at or beyond it belongs to the group.
    mesh_slots: usize,
    pools: GlobalGeometryMark,
}

/// M39 — the object-space length one UV unit covers over a triangle list:
/// the square root of the summed object-space triangle area over the summed
/// UV-space area (UV channel 0), Unreal's "texel world size" per unit UV
/// (docs/engine/texture-streaming.md §5.1). `None` when the UVs span no area.
/// Indices past the vertex count are skipped, as the upload paths clamp them.
pub fn uv_texel_density(vertices: &[Vertex], indices: &[u32]) -> Option<f32> {
    let (mut world, mut uv) = (0.0f64, 0.0f64);
    for tri in indices.as_chunks::<3>().0 {
        let (Some(a), Some(b), Some(c)) = (
            vertices.get(tri[0] as usize),
            vertices.get(tri[1] as usize),
            vertices.get(tri[2] as usize),
        ) else {
            continue;
        };
        let e1 = byroredux_core::math::Vec3::from(b.position)
            - byroredux_core::math::Vec3::from(a.position);
        let e2 = byroredux_core::math::Vec3::from(c.position)
            - byroredux_core::math::Vec3::from(a.position);
        world += f64::from(e1.cross(e2).length()) * 0.5;
        let (u1, v1) = (b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]);
        let (u2, v2) = (c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]);
        uv += f64::from((u1 * v2 - u2 * v1).abs()) * 0.5;
    }
    (uv > 1e-12 && world > 0.0).then(|| (world / uv).sqrt() as f32)
}

/// M39 — object-space bounding sphere `[cx, cy, cz, r]` of `vertices`: the
/// AABB centre and the farthest vertex from it. `None` for no vertices.
pub fn bounding_sphere(vertices: &[Vertex]) -> Option<[f32; 4]> {
    use byroredux_core::math::Vec3;
    let first = Vec3::from(vertices.first()?.position);
    let (min, max) = vertices.iter().fold((first, first), |(lo, hi), v| {
        let p = Vec3::from(v.position);
        (lo.min(p), hi.max(p))
    });
    let centre = (min + max) * 0.5;
    let radius = vertices
        .iter()
        .map(|v| Vec3::from(v.position).distance(centre))
        .fold(0.0f32, f32::max);
    Some([centre.x, centre.y, centre.z, radius])
}

/// One entry of the slot table. Boxed because handles are never reused: a
/// dropped mesh leaves its entry behind for the life of the registry, and
/// unboxed that was a whole [`GpuMesh`] (3,248 bytes, mostly the `ash::Device`
/// tables in its two buffers) for every mesh ever uploaded (#7718).
type MeshSlot = Option<Box<GpuMesh>>;
const _: () = assert!(std::mem::size_of::<MeshSlot>() == std::mem::size_of::<usize>());

/// Registry mapping mesh handle IDs to GPU-side geometry.
///
/// Handles are stable — dropping a mesh leaves a `None` in its slot
/// rather than shifting subsequent handles. This keeps `GpuInstance`
/// and cached handle lookups valid across cell transitions (#372).
pub struct MeshRegistry {
    meshes: Vec<MeshSlot>,
    /// The host tail of the global vertex pool: vertex data appended since the
    /// last flush to the device, and nothing else (MRS-GEO-001). Element `i` of
    /// this vector is global vertex `tail_origin_vertices + i`; everything below
    /// that lives only in `global_vertex_buffer`. A flush (the first build, or a
    /// rebuild's swap) copies the tail into the new buffer and releases it, so a
    /// loaded session holds no host copy of geometry the card already has. See
    /// #258 for why late-loaded meshes append and rebuild, and
    /// `docs/engine/memory-budget.md` "Replacing the host pools".
    tail_vertices: Vec<Vertex>,
    /// The host tail of the global index pool; see `tail_vertices`.
    tail_indices: Vec<u32>,
    /// Global position of `tail_vertices[0]`. Equals `ssbo_vertex_count` except
    /// while a compaction-bearing rebuild is in flight, when it is the compacted
    /// layout's device-resident count (`CompactionPlan::device_vertices`).
    tail_origin_vertices: usize,
    /// Global position of `tail_indices[0]`; see `tail_origin_vertices`.
    tail_origin_indices: usize,
    /// Content records for sharing and the census: a digest of each mesh's
    /// vertex and index bytes with its counts, taken while the bytes are still
    /// in the tail (MRS-GEO-004, MRS-GEO-007). Pruned with the mesh.
    geometry_records: HashMap<u32, GeometryRecord>,
    /// Global geometry SSBO (vertices). Built by `build_geometry_ssbo()`.
    pub global_vertex_buffer: Option<GpuBuffer>,
    /// Global geometry SSBO (indices). Built by `build_geometry_ssbo()`.
    pub global_index_buffer: Option<GpuBuffer>,
    /// #2743 — monotonic counter bumped every time `build_geometry_ssbo`
    /// allocates a new `global_vertex_buffer` / `global_index_buffer` pair
    /// (fresh build or `rebuild_geometry_ssbo`'s destroy-then-recreate).
    /// Vulkan does not guarantee non-dispatchable handle values are
    /// unique or non-recycled — `rebuild_geometry_ssbo`'s low-headroom
    /// `reclaim_before_rebuild` path destroys the old SSBO and allocates
    /// the replacement inside the same call, the max-probability recycle
    /// window. `SkinComputePipeline::dispatch`'s per-FIF descriptor cache
    /// keys on the raw `vk::Buffer` handle alone; folding this generation
    /// into that key lets a same-handle-different-generation rebuild be
    /// told apart from an unchanged buffer. See `Self::geometry_generation`.
    geometry_generation: u64,
    /// Set when `upload_scene_mesh` is called after the initial SSBO
    /// build — signals the frame loop to call `rebuild_geometry_ssbo`.
    geometry_dirty: bool,
    /// Latched after a scene upload reaches the global geometry admission
    /// limit. Cell loading consults this before decoding further fresh meshes,
    /// avoiding a failure/retry/log loop for every remaining placement. A
    /// subsequent compaction reopens admission when cell unload has reclaimed
    /// sufficient space.
    scene_geometry_admission_closed: bool,
    /// The prop tier's own latch (see [`GeometryAdmissionClass`]): set when a
    /// prop upload meets its reserve-reduced ceiling, reopened by the same
    /// compaction that reopens `scene_geometry_admission_closed`. Never closes
    /// admission for essential uploads.
    prop_admission_closed: bool,
    /// The actor tier's latch: same contract as `prop_admission_closed`, for
    /// uploads admitted as [`GeometryAdmissionClass::Actor`].
    actor_admission_closed: bool,
    /// The tree tier's latch: same contract, for [`GeometryAdmissionClass::Tree`].
    tree_admission_closed: bool,
    /// Tree uploads refused for want of room (TREE-GEN-032). Kept apart from
    /// `scene_geometry_admission_rejections`: a refused tree draws its
    /// placeholder, so it is not a refusal the cell must be reloaded for.
    tree_geometry_refusals: u64,
    /// Tree placements drawn as their placeholder because the resident trees
    /// would pass the TREE-GEN-024 cap; apart from `tree_geometry_refusals`,
    /// which TREE-GEN-032 requires to stay at zero.
    tree_cap_refusals: u64,
    /// What a tree BLAS is charged against the cap before it is built; set by
    /// the context from the device ([`Self::set_blas_charge`]).
    blas_charge: BlasCharge,
    /// The resident tree BLAS bytes the acceleration manager last reported,
    /// for the census to set beside the charge ([`Self::note_tree_blas_bytes`]).
    tree_blas_bytes: u64,
    /// Class the next uploads are admitted as; see [`Self::with_admission_class`].
    admission_class: GeometryAdmissionClass,
    /// Live use of the reserved tiers; sets how much of each reserve lower
    /// tiers are still held off (#7433).
    tier_use: TierUse,
    /// Pool ceilings this registry enforces.
    pool_limits: PoolLimits,
    /// Scene uploads refused because the global geometry pool is at its limit
    /// (the hard cap tripped, or admission was already closed), counted for
    /// the life of the registry. A caller that streams geometry in bulk (the
    /// distant-LOD rings) diffs it around its work to learn whether anything
    /// it asked for was turned away, which "settled" must not hide (#6054).
    scene_geometry_admission_rejections: u64,
    /// Set when a *scene* mesh is dropped, leaving its span stranded inside
    /// the global pools; cleared once a compaction has squeezed those spans out.
    ///
    /// Deliberately NOT derivable from `meshes.iter().any(|s| s.is_none())`:
    /// slots are `None` *forever* by design (handle stability, #372), so that
    /// scan latches true on the first drop of any mesh — scene or not — and
    /// never clears, making compaction unconditional from then on (#2678).
    /// Also distinct from `geometry_dirty`, which appends set too and which
    /// therefore cannot express "a hole exists".
    geometry_has_holes: bool,
    /// Vertices / indices of the dropped scene meshes whose spans are still in
    /// the global pools, waiting for the compaction that
    /// runs only between streaming batches. Admission tests the *live* pools
    /// (`pool - dead`), so a crossing's own unload frees room for that
    /// crossing's loads at once instead of after the batch has drained (#6106).
    dead_vertices: usize,
    dead_indices: usize,
    /// Number of vertices in the SSBO at last build. Used to detect
    /// whether a rebuild is needed vs. the current pending state.
    ssbo_vertex_count: usize,
    /// Index-side companion to `ssbo_vertex_count`, used to keep newly
    /// appended meshes out of draws while a streaming transaction batches
    /// one coherent global-geometry rebuild.
    ssbo_index_count: usize,
    /// Old per-mesh GPU buffers awaiting deferred destruction. Each
    /// entry is a `(vertex, index)` pair (both `Option` because some
    /// drop paths take only one buffer at a time). The countdown is
    /// owned by the queue primitive — it survives
    /// MAX_FRAMES_IN_FLIGHT frames before destruction so no in-flight
    /// command buffer can reference the freed memory.
    deferred_destroy: DeferredDestroyQueue<(Option<GpuBuffer>, Option<GpuBuffer>)>,
    /// Refcounted scene-mesh dedup keyed by `(model_path,
    /// sub_mesh_index)` — populated by
    /// [`Self::register_scene_mesh_keyed`] and consulted by
    /// [`Self::acquire_cached`]. Mirror of
    /// `TextureRegistry.path_map` (#524). Pre-#879 every REFR
    /// placement re-uploaded its NIF's vertex/index buffers as a
    /// fresh GPU pair even when the underlying `Arc<CachedNifImport>`
    /// was already shared on the CPU side: 40 chairs in Megaton →
    /// 80 fence-waits per cell load. With this cache, those 40
    /// placements share one upload + one BLAS build, and unloads
    /// only free the GPU resources when the last placement releases.
    mesh_cache: HashMap<MeshCacheKey, u32>,
    /// Exact immutable geometry shared across different model-path keys.
    /// Handles, not offsets, survive global-pool compaction.
    geometry_cache: HashMap<(u64, bool), Vec<u32>>,
    /// Live reference counts, parallel-indexed by mesh handle (slot
    /// `i` of `mesh_ref_counts` holds the refcount for the entry at
    /// `meshes[i]`). Each placement holding a mesh through
    /// `MeshHandle` contributes 1; `drop_mesh` decrements once per
    /// holder and only queues the GPU buffers for deferred
    /// destruction when the count reaches 0. Single-owner uploads
    /// (terrain tiles, CLI single-NIF view, UI overlays) start at
    /// 1 so the legacy "drop once → free" path is preserved.
    /// Refcounted dedup
    /// (`acquire_cached` / `register_scene_mesh_keyed`) bumps the
    /// count per placement.
    ///
    /// Stored as a parallel vec rather than a field on `GpuMesh` so
    /// the `#[cfg(test)] mod refcount_tests` block can exercise the
    /// bookkeeping without synthesising a `GpuMesh` (which contains
    /// `ash::Device` Arc fields whose validity invariants forbid
    /// zero-initialisation). See #879 / CELL-PERF-01.
    mesh_ref_counts: Vec<u32>,
    /// Census-only upload provenance, keyed by mesh handle. Sparsely
    /// populated: upload call sites opt in via
    /// [`Self::note_mesh_provenance`]; unannotated meshes census as
    /// `MeshUploadSource::Other`. A map rather than a parallel vec so
    /// the three slot-creation sites (`upload`,
    /// `upload_scene_mesh_global_only`, `upload_scene_meshes_batched`)
    /// stay untouched — provenance is attached after a successful
    /// upload, exactly where the asset identity is known. Pruned when the
    /// last holder releases the handle (`release_mesh_ref`, #4802) so a
    /// long exterior soak does not accrete a label per mesh ever
    /// uploaded, and cleared in lockstep with `meshes` in
    /// [`Self::destroy_all`] so a post-shutdown handle reuse can never
    /// inherit stale labels.
    mesh_provenance: HashMap<u32, MeshProvenance>,
    /// Staging pool reused across global-geometry-SSBO builds and
    /// rebuilds. Lazy-initialised on the first `build_geometry_ssbo`
    /// call because `MeshRegistry::new()` runs before the device is
    /// available; once created, the pool's retained capacity is
    /// recycled per #242's hit-rate target. Pre-#1055 both
    /// `build_geometry_ssbo` and `rebuild_geometry_ssbo` accepted
    /// `Option<&mut StagingPool>` and the two consumer sites always
    /// passed `None`, leaving the whole large-scene rebuild path on
    /// the per-call create/destroy fallback. Mirrors
    /// `TextureRegistry::staging_pool`.
    geometry_staging_pool: Option<StagingPool>,
    /// #3467 — accumulated wall time in `rebuild_geometry_ssbo`, drained once
    /// per frame by [`Self::take_geometry_rebuild_ns`] into `FrameTimings`.
    geometry_rebuild_ns: u64,
    /// In-flight multi-frame global geometry SSBO rebuild (#3298). `None`
    /// when no rebuild is running. See [`GeometryRebuildInProgress`].
    geometry_rebuild: Option<GeometryRebuildInProgress>,
    /// A compaction whose offsets are computed but **not yet published**,
    /// because the chunked rebuild that will bind the compacted buffer is
    /// still copying. Published — and cleared — at swap-in. #3372.
    deferred_compaction: Option<CompactionPlan>,
}

impl Default for MeshRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// #3406 — reject degenerate geometry BEFORE it reaches `vkCreateBuffer`.
///
/// An empty slice yields `VkBufferCreateInfo.size == 0`, which is a spec
/// violation (`VUID-VkBufferCreateInfo-size-00912`). It only escaped notice
/// because the allocator refuses the zero-sized allocation a moment later —
/// and reports it as `Failed to allocate buffer_staging staging memory`,
/// sending every reader chasing a memory-pressure problem that isn't there
/// (see #3402, which needed an instrumented build for exactly this reason).
///
/// Split out of [`MeshRegistry::upload`] so the guard is testable without a
/// Vulkan device.
fn validate_upload_geometry(vertex_count: usize, index_count: usize) -> Result<()> {
    if vertex_count == 0 || index_count == 0 {
        bail!(
            "refusing to upload degenerate mesh: {vertex_count} vertices, \
             {index_count} indices (a zero-sized VkBuffer is invalid — \
             VUID-VkBufferCreateInfo-size-00912)",
        );
    }
    Ok(())
}

impl MeshRegistry {
    pub fn new() -> Self {
        Self {
            meshes: Vec::new(),
            tail_vertices: Vec::new(),
            tail_indices: Vec::new(),
            tail_origin_vertices: 0,
            tail_origin_indices: 0,
            geometry_records: HashMap::new(),
            global_vertex_buffer: None,
            global_index_buffer: None,
            geometry_generation: 0,
            geometry_dirty: false,
            scene_geometry_admission_closed: false,
            prop_admission_closed: false,
            actor_admission_closed: false,
            tree_admission_closed: false,
            tree_geometry_refusals: 0,
            tree_cap_refusals: 0,
            blas_charge: BlasCharge::default(),
            tree_blas_bytes: 0,
            admission_class: GeometryAdmissionClass::Essential,
            tier_use: TierUse::default(),
            pool_limits: PoolLimits::DEFAULT,
            scene_geometry_admission_rejections: 0,
            geometry_has_holes: false,
            dead_vertices: 0,
            dead_indices: 0,
            ssbo_vertex_count: 0,
            ssbo_index_count: 0,
            deferred_destroy: DeferredDestroyQueue::new(),
            mesh_cache: HashMap::new(),
            geometry_cache: HashMap::new(),
            mesh_ref_counts: Vec::new(),
            mesh_provenance: HashMap::new(),
            geometry_staging_pool: None,
            geometry_rebuild_ns: 0,
            geometry_rebuild: None,
            deferred_compaction: None,
        }
    }

    /// Tick the deferred-destroy list. Call once per frame. Destroys old
    /// SSBOs whose countdown has reached zero (safe because all in-flight
    /// command buffers referencing them have completed).
    pub fn tick_deferred_destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        self.deferred_destroy.tick(|(vb, ib)| {
            if let Some(mut b) = vb {
                b.destroy(device, allocator);
            }
            if let Some(mut b) = ib {
                b.destroy(device, allocator);
            }
        });
    }

    /// Drain `deferred_destroy` synchronously regardless of countdown.
    /// Counterpart of [`Self::tick_deferred_destroy`] for the shutdown
    /// path where no future frames will tick the countdown. Caller must
    /// have already called `device_wait_idle` so the queued buffers
    /// can't be in-flight. See #732 / LIFE-H2.
    pub fn drain_deferred_destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        self.deferred_destroy.drain(|(vb, ib)| {
            if let Some(mut b) = vb {
                b.destroy(device, allocator);
            }
            if let Some(mut b) = ib {
                b.destroy(device, allocator);
            }
        });
    }

    /// Number of pairs currently waiting in `deferred_destroy`. Surfaced
    /// for the [`drain_deferred_destroy`] regression test and shutdown
    /// telemetry. See #732.
    pub fn deferred_destroy_count(&self) -> usize {
        self.deferred_destroy.len()
    }

    /// Upload a mesh to the GPU and return its handle ID.
    ///
    /// Uses a staging buffer to place geometry in DEVICE_LOCAL memory.
    /// The vertex type is generic (`Vertex` for scene meshes, `UiVertex`
    /// for UI overlays) — the GPU buffer is format-agnostic.
    ///
    /// `rt_enabled = false` skips the
    /// `ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR` usage flag on
    /// the vertex/index buffers, which prevents the caller from ever
    /// building a BLAS over this mesh. Water plane meshes are uploaded
    /// with `rt_enabled = false` (see
    /// `byroredux::cell_loader::water::spawn_water_plane`) so they
    /// never enter the BLAS pool — the mesh-side half of the water
    /// TLAS-exclusion contract documented on
    /// `crates/renderer/src/vulkan/context/mod.rs::DrawCommand::is_water`
    /// (#1024 / F-WAT-03). The TLAS-build path enforces the same
    /// contract from the draw side via the `is_water` flag, so a
    /// future code path adding water to BLAS can't silently
    /// reintroduce ray self-hits.
    pub fn upload<V: crate::vulkan::buffer::NoUninit>(
        &mut self,
        ctx: GpuUploadCtx,
        vertices: &[V],
        indices: &[u32],
        rt_enabled: bool,
        mut staging_pool: Option<&mut StagingPool>,
    ) -> Result<u32> {
        // #3406 — degenerate geometry must be rejected BEFORE it reaches
        // `vkCreateBuffer`. An empty slice yields
        // `VkBufferCreateInfo.size == 0`, which is a spec violation
        // (VUID-VkBufferCreateInfo-size-00912) that only escaped notice
        // because the allocator refuses the zero-sized allocation a moment
        // later — and reports it as `Failed to allocate buffer_staging
        // staging memory`, sending every reader chasing a memory-pressure
        // problem that isn't there.
        validate_upload_geometry(vertices.len(), indices.len())?;
        let mut vertex_buffer = GpuBuffer::create_vertex_buffer(
            ctx.device,
            ctx.allocator,
            ctx.queue,
            ctx.command_pool,
            vertices,
            rt_enabled,
            staging_pool.as_deref_mut(),
        )?;
        // #3406 — every failure arm from here on must `destroy()` the buffers
        // already created. Letting them fall out of scope hands them to the
        // #656 `Drop` safety net, which reclaims the memory in release but
        // logs a warning and fires `debug_assert!(false, "GpuBuffer leaked
        // into Drop")` — so a debug build aborts on the first degenerate mesh
        // in a cell. `?` on the two calls below was doing exactly that.
        let mut index_buffer = match GpuBuffer::create_index_buffer(
            ctx.device,
            ctx.allocator,
            ctx.queue,
            ctx.command_pool,
            indices,
            rt_enabled,
            staging_pool,
        ) {
            Ok(buffer) => buffer,
            Err(e) => {
                vertex_buffer.destroy(ctx.device, ctx.allocator);
                return Err(e);
            }
        };
        let index_count = indices.len() as u32;

        if self.meshes.len() >= MAX_MESH_SLOTS as usize {
            // Both buffers are live at this point — the registry never takes
            // ownership on this arm, so this function still owns them.
            vertex_buffer.destroy(ctx.device, ctx.allocator);
            index_buffer.destroy(ctx.device, ctx.allocator);
            bail!(
                "MeshRegistry slot overflow: {} slots used (cap {}). \
                 Likely a cell-unload leak — meshes are uploaded without matching drop_mesh calls.",
                self.meshes.len(),
                MAX_MESH_SLOTS,
            );
        }
        let id = self.meshes.len() as u32;
        self.meshes.push(Some(Box::new(GpuMesh {
            vertex_buffer: Some(vertex_buffer),
            index_buffer: Some(index_buffer),
            index_count,
            global_vertex_offset: 0,
            global_index_offset: 0,
            vertex_count: vertices.len() as u32,
            is_scene_mesh: false,
            admission_class: self.admission_class,
            rt_capable: rt_enabled,
            world_per_uv: None,
            local_bound: None,
        })));
        // Parallel-indexed refcount; lockstep with `meshes` push.
        self.mesh_ref_counts.push(1);

        Ok(id)
    }

    /// Clamp any local index that overshoots this mesh's own vertex block
    /// to the last valid vertex, returning a borrowed slice (no allocation)
    /// when the geometry is already consistent.
    ///
    /// #1532 / #markarth-fragments — at draw time `cmd_draw_indexed` adds
    /// the per-mesh `global_vertex_offset` to each local index; an index
    /// `>= vertex_count` therefore reads PAST this mesh into the next mesh's
    /// vertices in the shared global pool (the "exploding spike" artifact),
    /// and with `robustBufferAccess` off a pool-tail overshoot is an OOB GPU
    /// fetch (UB / potential DEVICE_LOST). The same out-of-range index is
    /// also an invalid BLAS build input (it exceeds the declared
    /// `max_vertex`). The original guard only `log::error!`d and uploaded
    /// the inconsistent geometry anyway; this hard-gates by clamping so the
    /// uploaded (index, vertex) pair stays self-consistent — a degenerate
    /// (collapsed) triangle at worst — for the raster pool AND the per-mesh
    /// BLAS input (both consume the sanitized slice). The error log is
    /// retained for the decode-vs-compaction bisect the diagnostic was added
    /// for: if it fires, the NIF decode emitted a self-inconsistent
    /// (index, vertex) pair; if it never fires, look at pool compaction.
    ///
    /// `vertex_count == 0` can't clamp to a valid vertex, so indices map to
    /// `0`; such a mesh is already degenerate (no vertices of its own) and
    /// the clamp at least keeps the index count consistent and in-range of
    /// the global pool origin rather than producing an OOB fetch.
    fn sanitize_scene_indices(vertex_count: usize, indices: &[u32]) -> Cow<'_, [u32]> {
        let Some(&max_idx) = indices.iter().max() else {
            return Cow::Borrowed(indices);
        };
        if (max_idx as usize) < vertex_count {
            return Cow::Borrowed(indices);
        }
        log::error!(
            "GEOMETRY CORRUPTION (#markarth-fragments): local index {} >= \
             vertex_count {} (overshoot {}, idx_count {}). Clamping to the last \
             valid vertex (degenerate triangle) instead of reading past this \
             mesh's vertex block. NIF decode index/vertex-count mismatch.",
            max_idx,
            vertex_count,
            max_idx as usize + 1 - vertex_count,
            indices.len(),
        );
        let max_valid = vertex_count.saturating_sub(1) as u32;
        Cow::Owned(indices.iter().map(|&i| i.min(max_valid)).collect())
    }

    /// Accumulate scene geometry into the global SSBO pools, returning the
    /// `(vertex, index)` offsets recorded *before* the append and marking the
    /// SSBO dirty when it has already been built. Shared by
    /// [`Self::upload_scene_mesh`] (per-mesh buffers + global) and
    /// [`Self::upload_scene_mesh_global_only`] (global-only, #1370) so the
    /// growth caps + dirty bookkeeping stay in one place.
    fn accumulate_global_geometry(
        &mut self,
        vertices: &[Vertex],
        indices: &[u32],
    ) -> Result<(u32, u32)> {
        let class = self.admission_class;
        if !self.geometry_admission_open(class) {
            self.count_refusal(class);
            bail!(
                "scene geometry admission is closed after reaching the resident pool limit"
            );
        }
        let (vertex_hard, index_hard) = self.pool_limits.for_class(class, self.tier_use);
        // A refusal latches the tier that was refused. A prop turned away at
        // its reserve-reduced ceiling must leave the essential tier open.
        let latch_refusal = |this: &mut Self| match class {
            GeometryAdmissionClass::Essential => this.scene_geometry_admission_closed = true,
            GeometryAdmissionClass::Actor => this.actor_admission_closed = true,
            GeometryAdmissionClass::Prop => this.prop_admission_closed = true,
            GeometryAdmissionClass::Tree => this.tree_admission_closed = true,
        };

        // TREE-GEN-024 — no tree upload may carry the resident trees past
        // their cap. Not latched: a smaller variant may still fit.
        if class == GeometryAdmissionClass::Tree
            && self.tree_fit_against_cap(vertices.len(), indices.len(), 1) == TreeFit::OverCap
        {
            self.tree_cap_refusals += 1;
            bail!(
                "{} tree vertices would pass the resident tree cap (TREE-GEN-024)",
                vertices.len()
            );
        }

        // Record offsets before appending: global positions, so they count what the
        // device already holds ahead of the host tail.
        let (pool_vertices, pool_indices) = (self.pool_vertices(), self.pool_indices());
        let v_offset = pool_vertices as u32;
        let i_offset = pool_indices as u32;

        // Dropped spans awaiting compaction may push the raw pools past the
        // caps only up to the dead-span credit (#6106).
        let (vertex_ceiling, index_ceiling) = self.pool_limits.pool_ceiling();
        if pool_vertices + vertices.len() > vertex_ceiling
            || pool_indices + indices.len() > index_ceiling
        {
            latch_refusal(self);
            self.count_refusal(class);
            bail!(
                "geometry pools hold {} dead vertices / {} dead indices awaiting compaction; \
                 appending {} / {} would pass the pool ceiling ({vertex_ceiling} / {index_ceiling})",
                self.dead_vertices,
                self.dead_indices,
                vertices.len(),
                indices.len(),
            );
        }

        // Defence-in-depth growth caps (#1016 / REN-D2-005). A correct
        // streaming session keeps the global pools
        // bounded via the cell-unload `drop_mesh` path; these caps catch
        // a regression in that path before the allocator OOMs. They test the
        // *live* pools: spans dropped since the last compaction are free room
        // (#6106).
        let live_vertices = pool_vertices.saturating_sub(self.dead_vertices);
        let live_indices = pool_indices.saturating_sub(self.dead_indices);
        let new_v_len = live_vertices + vertices.len();
        let new_i_len = live_indices + indices.len();
        let v_warn = match check_pool_growth(
            live_vertices,
            new_v_len,
            VERTEX_POOL_SOFT_CAP.min(vertex_hard),
            vertex_hard,
            "vertex",
        ) {
            Ok(warn) => warn,
            Err(error) => {
                latch_refusal(self);
                self.count_refusal(class);
                return Err(error);
            }
        };
        let i_warn = match check_pool_growth(
            live_indices,
            new_i_len,
            INDEX_POOL_SOFT_CAP.min(index_hard),
            index_hard,
            "index",
        ) {
            Ok(warn) => warn,
            Err(error) => {
                latch_refusal(self);
                self.count_refusal(class);
                return Err(error);
            }
        };
        if v_warn {
            VERTEX_POOL_SOFT_WARNED.call_once(|| {
                log::warn!(
                    "Global vertex pool crossed soft cap ({VERTEX_POOL_SOFT_CAP} verts \
                     ≈ {} MB). A correct cell-unload flow keeps this bounded; this warn \
                     is a one-shot heads-up that the resident scene grew larger than \
                     expected. Hard cap {VERTEX_POOL_HARD_CAP} returns Err. \
                     See REN-D2-005 / #1016.",
                    VERTEX_POOL_SOFT_CAP * std::mem::size_of::<Vertex>() / 1_000_000,
                );
            });
        }
        if i_warn {
            INDEX_POOL_SOFT_WARNED.call_once(|| {
                log::warn!(
                    "Global index pool crossed soft cap ({INDEX_POOL_SOFT_CAP} indices \
                     ≈ {} MB). See REN-D2-005 / #1016.",
                    INDEX_POOL_SOFT_CAP * 4 / 1_000_000,
                );
            });
        }

        // Index/vertex consistency is enforced by `sanitize_scene_indices`
        // at the `upload_scene_mesh{,_global_only}` entry points (#1532),
        // so any index reaching here is already in-range for `vertices`.
        self.tail_vertices.extend_from_slice(vertices);
        self.tail_indices.extend_from_slice(indices);
        self.tier_use.add(class, vertices.len(), indices.len());

        // If the SSBO has already been built, mark dirty so the frame
        // loop knows to call rebuild_geometry_ssbo. See #258.
        if self.global_vertex_buffer.is_some() && self.pool_vertices() > self.ssbo_vertex_count
        {
            self.geometry_dirty = true;
        }

        Ok((v_offset, i_offset))
    }

    /// Snapshot the global-geometry pool before an append, for
    /// [`Self::rollback_global_geometry`].
    fn global_geometry_mark(&self) -> GlobalGeometryMark {
        GlobalGeometryMark {
            vertices: self.pool_vertices(),
            indices: self.pool_indices(),
            dirty: self.geometry_dirty,
            tier_use: self.tier_use,
        }
    }

    /// Undo every `accumulate_global_geometry` append made since `mark`.
    /// An upload that fails after feeding the pool must call this, or the
    /// appended geometry stays resident in the RT geometry SSBO with no mesh
    /// slot — and so no `drop_mesh` — to ever reclaim it (#4891).
    fn rollback_global_geometry(&mut self, mark: GlobalGeometryMark) {
        // A mark below the tail origin would mean a flush ran between the mark and its
        // rollback, and the device holds those ranges now. Marks are taken and rolled back
        // inside one synchronous upload, and a flush only runs from the frame driver, so this
        // cannot happen; the saturating form keeps a violation from corrupting the pool.
        debug_assert!(
            mark.vertices >= self.tail_origin_vertices && mark.indices >= self.tail_origin_indices,
            "a geometry flush ran between a mark and its rollback"
        );
        self.tail_vertices
            .truncate(mark.vertices.saturating_sub(self.tail_origin_vertices));
        self.tail_indices
            .truncate(mark.indices.saturating_sub(self.tail_origin_indices));
        self.geometry_dirty = mark.dirty;
        self.tier_use = mark.tier_use;
    }

    /// Mark the start of a group of global-only scene uploads that must stand or fall together (a
    /// distant-LOD quad's sub-meshes), for [`Self::abandon_scene_geometry_group`] (#6332).
    pub fn begin_scene_geometry_group(&self) -> SceneGeometryGroup {
        SceneGeometryGroup { mesh_slots: self.meshes.len(), pools: self.global_geometry_mark() }
    }

    /// Take back every mesh uploaded since `group` began, leaving the pools exactly as they were.
    ///
    /// A group the pool refuses part-way used to be unwound with `drop_meshes`, which strands each
    /// uploaded span as a hole; the next geometry rebuild then compacts the pool and reopens
    /// admission, so the same group is retried against the same free space, fails at the same
    /// sub-mesh and unwinds again (#6332). This truncates the pools back instead — no hole, so no
    /// compaction and no reopening until something else frees space. The slots become `None`
    /// forever and the handles are never reused, like any dropped mesh.
    ///
    /// Returns `false` and changes nothing unless every slot since `group` is a live, unshared,
    /// global-only scene mesh whose spans are exactly the pools' tails; the caller then unwinds
    /// with `drop_meshes`.
    pub fn abandon_scene_geometry_group(&mut self, group: SceneGeometryGroup) -> bool {
        let Some(slots) = self.meshes.get(group.mesh_slots..) else {
            return false;
        };
        let (mut vertices, mut indices) = (0usize, 0usize);
        for (offset, slot) in slots.iter().enumerate() {
            let Some(mesh) = slot else { return false };
            let shared = self.mesh_ref_counts.get(group.mesh_slots + offset) != Some(&1);
            if !mesh.is_scene_mesh || mesh.vertex_buffer.is_some() || mesh.index_buffer.is_some() || shared {
                return false;
            }
            vertices += mesh.vertex_count as usize;
            indices += mesh.index_count as usize;
        }
        if group.pools.vertices + vertices != self.pool_vertices()
            || group.pools.indices + indices != self.pool_indices()
        {
            return false;
        }
        // Per slot, not from the mark: a drop of an older mesh inside the
        // group's window has released its own tier use and must stay released.
        let mut tier_use = self.tier_use;
        for mesh in self.meshes[group.mesh_slots..].iter().flatten() {
            tier_use.release(
                mesh.admission_class,
                mesh.vertex_count as usize,
                mesh.index_count as usize,
            );
        }
        for idx in group.mesh_slots..self.meshes.len() {
            self.meshes[idx] = None;
            self.mesh_ref_counts[idx] = 0;
            self.mesh_provenance.remove(&(idx as u32));
        }
        self.rollback_global_geometry(group.pools);
        self.tier_use = tier_use;
        true
    }

    /// Whether fresh scene meshes may still be decoded and uploaded.
    /// Cached meshes remain usable after admission closes, and a later
    /// cell-unload compaction can reopen the gate.
    pub fn scene_geometry_admission_open(&self) -> bool {
        !self.scene_geometry_admission_closed
    }

    /// Whether [`GeometryAdmissionClass::Prop`] uploads may still be decoded
    /// and uploaded. Stricter than [`Self::scene_geometry_admission_open`]:
    /// props stop at the reserve-reduced ceiling, so this closes first, and
    /// reopens with the same compaction.
    pub fn prop_geometry_admission_open(&self) -> bool {
        !self.scene_geometry_admission_closed && !self.prop_admission_closed
    }

    /// Gate a fresh prop upload after cache lookups. Record a refusal when
    /// the latch stops the caller before it reaches the uploader (#7539).
    pub fn admit_uncached_prop_upload(&mut self) -> bool {
        self.admit_uncached_upload(GeometryAdmissionClass::Prop)
    }

    /// [`Self::admit_uncached_prop_upload`] for any class.
    pub fn admit_uncached_upload(&mut self, class: GeometryAdmissionClass) -> bool {
        if self.geometry_admission_open(class) {
            return true;
        }
        self.count_refusal(class);
        false
    }

    /// Whether `class` uploads may still be decoded and uploaded: the global
    /// latch and the class's own.
    pub fn geometry_admission_open(&self, class: GeometryAdmissionClass) -> bool {
        !self.scene_geometry_admission_closed
            && match class {
                GeometryAdmissionClass::Essential => true,
                GeometryAdmissionClass::Actor => !self.actor_admission_closed,
                GeometryAdmissionClass::Prop => !self.prop_admission_closed,
                GeometryAdmissionClass::Tree => !self.tree_admission_closed,
            }
    }

    /// Count a refused upload: a tree's apart from the scene's (see
    /// [`Self::tree_geometry_refusals`]).
    fn count_refusal(&mut self, class: GeometryAdmissionClass) {
        match class {
            GeometryAdmissionClass::Tree => self.tree_geometry_refusals += 1,
            _ => self.scene_geometry_admission_rejections += 1,
        }
    }

    /// Whether `meshes` more generated tree meshes, `vertices` / `indices` in
    /// all, would be admitted now, without uploading anything: the placement
    /// draws its placeholder instead when they would not. The pool's room
    /// (TREE-GEN-032) is tested first, then the resident-tree cap
    /// (TREE-GEN-024).
    pub fn tree_upload_fit(&self, vertices: usize, indices: usize, meshes: usize) -> TreeFit {
        if !self.geometry_admission_open(GeometryAdmissionClass::Tree) {
            return TreeFit::NoRoom;
        }
        let (vertex_hard, index_hard) =
            self.pool_limits.for_class(GeometryAdmissionClass::Tree, self.tier_use);
        let live_vertices = self.pool_vertices().saturating_sub(self.dead_vertices);
        let live_indices = self.pool_indices().saturating_sub(self.dead_indices);
        if live_vertices + vertices > vertex_hard || live_indices + indices > index_hard {
            return TreeFit::NoRoom;
        }
        self.tree_fit_against_cap(vertices, indices, meshes)
    }

    /// The TREE-GEN-024 half of [`Self::tree_upload_fit`].
    fn tree_fit_against_cap(&self, vertices: usize, indices: usize, meshes: usize) -> TreeFit {
        let mut after = self.tier_use;
        after.tree_vertices += vertices;
        after.tree_indices += indices;
        after.tree_meshes += meshes;
        if after.tree_vertices > TREE_RESIDENT_VERTEX_CAP
            || after.tree_resident_bytes(self.blas_charge) > TREE_RESIDENT_BYTE_CAP
        {
            TreeFit::OverCap
        } else {
            TreeFit::Fits
        }
    }

    /// Tree uploads the pool turned away for want of room (TREE-GEN-032).
    /// Monotonic.
    pub fn tree_geometry_refusals(&self) -> u64 {
        self.tree_geometry_refusals
    }

    /// Tree placements left without geometry by the resident-tree cap
    /// (TREE-GEN-024). Monotonic.
    pub fn tree_cap_refusals(&self) -> u64 {
        self.tree_cap_refusals
    }

    /// Note a tree placement drawn as its placeholder because
    /// [`Self::tree_upload_fit`] answered `fit`; counted by its reason.
    pub fn note_tree_left_without_geometry(&mut self, fit: TreeFit) {
        match fit {
            TreeFit::Fits => {}
            TreeFit::NoRoom => self.tree_geometry_refusals += 1,
            TreeFit::OverCap => self.tree_cap_refusals += 1,
        }
    }

    /// Resident generated-tree bytes as the TREE-GEN-024 cap counts them,
    /// their BLAS by the charge.
    pub fn tree_resident_bytes(&self) -> u64 {
        self.tier_use.tree_resident_bytes(self.blas_charge)
    }

    /// Resident generated-tree pool vertices (TREE-GEN-024).
    pub fn tree_resident_vertices(&self) -> usize {
        self.tier_use.tree_vertices
    }

    /// Set what a tree BLAS is charged before it is built (the context does
    /// this from the device, see [`BlasCharge`]).
    pub fn set_blas_charge(&mut self, charge: BlasCharge) {
        self.blas_charge = charge;
    }

    /// Handles of the live generated-tree meshes. A full slot scan, for the
    /// census only.
    pub fn tree_mesh_handles(&self) -> Vec<u32> {
        self.meshes
            .iter()
            .enumerate()
            .filter_map(|(handle, slot)| {
                slot.as_ref()
                    .filter(|mesh| mesh.admission_class == GeometryAdmissionClass::Tree)
                    .map(|_| handle as u32)
            })
            .collect()
    }

    /// Record the tree BLAS bytes actually resident, for the census to print
    /// beside the charge.
    pub fn note_tree_blas_bytes(&mut self, bytes: u64) {
        self.tree_blas_bytes = bytes;
    }

    /// Whether [`GeometryAdmissionClass::Actor`] uploads may still be decoded
    /// and uploaded: closed by the global latch or by the actor tier's own.
    pub fn actor_geometry_admission_open(&self) -> bool {
        !self.scene_geometry_admission_closed && !self.actor_admission_closed
    }

    /// Size the pool reserve the lower tiers must leave for the higher ones.
    /// The host calls this when an exterior session starts, with the demand of
    /// the radius it is about to stream: the ground's own need grows with the
    /// radius (a fixed percentage starved terrain at FO4's default radius 12).
    /// Clamped so props and actors keep at least half of each pool.
    pub fn set_pool_reserve(&mut self, reserve: PoolReserve) {
        let limits = &mut self.pool_limits;
        let half_v = limits.vertex_hard / 2;
        let half_i = limits.index_hard / 2;
        let clamp = |ground: usize, actor: usize, half: usize| {
            let ground = ground.min(half);
            (ground, actor.min(half - ground))
        };
        let (gv, av) = clamp(reserve.ground_vertices, reserve.actor_vertices, half_v);
        let (gi, ai) = clamp(reserve.ground_indices, reserve.actor_indices, half_i);
        // The props' bound can take whatever the higher tiers leave.
        let pv = reserve.prop_vertices.min(limits.vertex_hard - gv - av);
        let pi = reserve.prop_indices.min(limits.index_hard - gi - ai);
        limits.reserve = PoolReserve {
            ground_vertices: gv,
            ground_indices: gi,
            actor_vertices: av,
            actor_indices: ai,
            prop_vertices: pv,
            prop_indices: pi,
        };
    }

    /// The reserve currently enforced.
    pub fn pool_reserve(&self) -> PoolReserve {
        self.pool_limits.reserve
    }

    /// Run `f` with uploads admitted as `class`, restoring the previous class
    /// afterwards. Callers that stream props (placed statics, object / tree /
    /// placement LOD) wrap their uploads in `Prop`; everything else keeps the
    /// `Essential` default.
    pub fn with_admission_class<R>(
        &mut self,
        class: GeometryAdmissionClass,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let previous = std::mem::replace(&mut self.admission_class, class);
        let result = f(self);
        self.admission_class = previous;
        result
    }

    /// Running count of scene uploads refused at the geometry pool limit
    /// (#6054). Monotonic; diff it around a bulk streaming step.
    pub fn scene_geometry_admission_rejections(&self) -> u64 {
        self.scene_geometry_admission_rejections
    }

    pub fn upload_scene_mesh(
        &mut self,
        ctx: GpuUploadCtx,
        vertices: &[Vertex],
        indices: &[u32],
        rt_enabled: bool,
        staging_pool: Option<&mut StagingPool>,
    ) -> Result<u32> {
        // #3402 — validate before `accumulate_global_geometry`, not just
        // inside `upload`. #3406 stopped a degenerate mesh reaching
        // `vkCreateBuffer`, but on this path the global-geometry pool is
        // fed first, so a zero-index mesh still pushed its vertices into
        // the RT geometry SSBO and grew `ssbo_vertex_count` before the
        // per-mesh upload rejected it — space no draw would ever
        // reference. Rejecting here keeps the two halves consistent.
        validate_upload_geometry(vertices.len(), indices.len())?;
        // Clamp any vertex-block overshoot ONCE (#1532), then feed the same
        // sanitized indices to both the global pool and the per-mesh / BLAS
        // upload so neither consumes an out-of-range index.
        let indices = Self::sanitize_scene_indices(vertices.len(), indices);
        let mark = self.global_geometry_mark();
        let (v_offset, i_offset) = self.accumulate_global_geometry(vertices, &indices)?;

        // Upload to per-mesh buffers (also the BLAS build input when
        // `rt_enabled`). #4891 — on failure, take the geometry just fed to
        // the global pool back out, exactly as the batched path does.
        let id = match self.upload(ctx, vertices, &indices, rt_enabled, staging_pool) {
            Ok(id) => id,
            Err(error) => {
                self.rollback_global_geometry(mark);
                return Err(error);
            }
        };

        // Store offsets.
        let mesh = self.meshes[id as usize]
            .as_mut()
            .expect("upload just pushed this slot");
        mesh.global_vertex_offset = v_offset;
        mesh.global_index_offset = i_offset;
        mesh.is_scene_mesh = true;
        mesh.world_per_uv = uv_texel_density(vertices, &indices);
        mesh.local_bound = bounding_sphere(vertices);

        Ok(id)
    }

    /// Upload a scene mesh that draws only from the global geometry SSBO —
    /// no per-mesh vertex/index allocations (#1370). Used by distant terrain
    /// and object LOD blocks: they rasterize from the global buffer with
    /// `rt_enabled = false`, so the per-mesh buffers
    /// [`Self::upload_scene_mesh`] would create are pure boot-time waste
    /// (~2 synchronous fence-waits + 2 tiny device-local sub-allocations per
    /// block × hundreds of blocks = a multi-hundred-ms boot stall).
    ///
    /// The returned mesh carries `None` buffers, so it MUST be drawn via the
    /// global indirect path (`global_bound == true`); the per-mesh draw
    /// fallback skips it (it renders once `rebuild_geometry_ssbo` runs — a
    /// ≤1-frame distant pop-in). A bounded nearby subset may be BLAS-built
    /// directly from its offsets in the RT-capable shared buffers.
    pub fn upload_scene_mesh_global_only(
        &mut self,
        vertices: &[Vertex],
        indices: &[u32],
    ) -> Result<u32> {
        let indices = Self::sanitize_scene_indices(vertices.len(), indices);
        // #4891 — check the slot cap before feeding the global pool, so an
        // overflow cannot leave slotless geometry behind in it.
        if self.meshes.len() >= MAX_MESH_SLOTS as usize {
            bail!(
                "MeshRegistry slot overflow: {} slots used (cap {}). \
                 Likely a cell-unload leak — meshes are uploaded without matching drop_mesh calls.",
                self.meshes.len(),
                MAX_MESH_SLOTS,
            );
        }
        let (v_offset, i_offset) = self.accumulate_global_geometry(vertices, &indices)?;
        let id = self.meshes.len() as u32;
        self.meshes.push(Some(Box::new(GpuMesh {
            vertex_buffer: None,
            index_buffer: None,
            index_count: indices.len() as u32,
            global_vertex_offset: v_offset,
            global_index_offset: i_offset,
            vertex_count: vertices.len() as u32,
            is_scene_mesh: true,
            admission_class: self.admission_class,
            // No dedicated buffers: the ordinary per-mesh BLAS path must skip
            // this handle. The bounded LOD path uses the shared pool instead.
            rt_capable: false,
            world_per_uv: uv_texel_density(vertices, &indices),
            local_bound: bounding_sphere(vertices),
        })));
        // Parallel-indexed refcount; lockstep with `meshes` push (mirrors
        // `upload`).
        self.mesh_ref_counts.push(1);

        Ok(id)
    }

    /// Acquire a previously-cached scene mesh by `(model_path,
    /// sub_mesh_index)`. Bumps the entry's refcount on hit, returning
    /// the handle so the caller can attach it to a new placement
    /// without re-uploading. Returns `None` when the key has never
    /// been registered or the entry has already been freed (last
    /// holder released it). Mirror of
    /// [`crate::texture_registry::TextureRegistry::acquire_by_path`]
    /// (#524). See #879 / CELL-PERF-01.
    /// Whether [`Self::acquire_cached`] would hit, without taking a reference.
    pub fn is_cached(&self, model_path: &str, sub_mesh_index: u32) -> bool {
        let key = mesh_cache_key(model_path, sub_mesh_index);
        self.mesh_cache
            .get(&key)
            .and_then(|&handle| self.mesh_ref_counts.get(handle as usize))
            .is_some_and(|&rc| rc > 0)
    }

    pub fn acquire_cached(&mut self, model_path: &str, sub_mesh_index: u32) -> Option<u32> {
        let key = mesh_cache_key(model_path, sub_mesh_index);
        let &handle = self.mesh_cache.get(&key)?;
        let rc = self.mesh_ref_counts.get_mut(handle as usize)?;
        if *rc == 0 {
            // Stale cache entry pointing at a freed slot; treat as
            // miss so the caller falls through to a fresh upload.
            return None;
        }
        *rc = rc.saturating_add(1);
        Some(handle)
    }

    /// Upload a scene mesh AND register it in the refcounted dedup
    /// cache under `(model_path, sub_mesh_index)`. The first placement
    /// of a NIF takes this path; subsequent placements of the same
    /// NIF should hit [`Self::acquire_cached`] instead and skip the
    /// upload entirely. Initial refcount is `1` so the caller's
    /// matching `drop_mesh` (paired with the first placement's
    /// despawn) leaves the entry at zero unless other placements have
    /// since acquired it. See #879 / CELL-PERF-01.
    pub fn register_scene_mesh_keyed(
        &mut self,
        ctx: GpuUploadCtx,
        vertices: &[Vertex],
        indices: &[u32],
        rt_enabled: bool,
        staging_pool: Option<&mut StagingPool>,
        cache_key: (&str, u32),
    ) -> Result<u32> {
        let (model_path, sub_mesh_index) = cache_key;
        let handle = self.upload_scene_mesh(ctx, vertices, indices, rt_enabled, staging_pool)?;
        self.mesh_cache
            .insert(mesh_cache_key(model_path, sub_mesh_index), handle);
        Ok(handle)
    }

    /// Upload a set of fresh scene meshes with one transfer submission.
    ///
    /// This is the bulk counterpart of [`Self::upload_scene_mesh`] and
    /// [`Self::register_scene_mesh_keyed`]. Global-pool offsets, stable handle
    /// slots, refcounts, cache keys, and per-mesh vertex/index buffers keep the
    /// exact same representation; only the staging copies are packed together.
    pub fn upload_scene_meshes_batched(
        &mut self,
        ctx: GpuUploadCtx,
        uploads: &[SceneMeshUpload<'_>],
        transfer_fence: &std::sync::Mutex<vk::Fence>,
    ) -> Result<Vec<u32>> {
        if uploads.is_empty() {
            return Ok(Vec::new());
        }
        let projected_slots = self
            .meshes
            .len()
            .checked_add(uploads.len())
            .context("MeshRegistry slot count overflow")?;
        if projected_slots > MAX_MESH_SLOTS as usize {
            bail!(
                "MeshRegistry slot overflow: {} existing + {} uploads (cap {}). \
                 Likely a cell-unload leak — meshes are uploaded without matching drop_mesh calls.",
                self.meshes.len(),
                uploads.len(),
                MAX_MESH_SLOTS,
            );
        }

        let sanitized = uploads
            .iter()
            .map(|upload| Self::sanitize_scene_indices(upload.vertices.len(), upload.indices))
            .collect::<Vec<_>>();
        let mark = self.global_geometry_mark();
        let mut global_offsets = Vec::with_capacity(uploads.len());
        for (upload, indices) in uploads.iter().zip(&sanitized) {
            match self.accumulate_global_geometry(upload.vertices, indices) {
                Ok(offsets) => global_offsets.push(offsets),
                Err(error) => {
                    self.rollback_global_geometry(mark);
                    return Err(error).context("accumulate batched scene geometry");
                }
            }
        }

        let mut buffer_uploads = Vec::with_capacity(uploads.len() * 2);
        for (upload, indices) in uploads.iter().zip(&sanitized) {
            let rt_usage = if upload.rt_enabled {
                vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR
                    | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
            } else {
                vk::BufferUsageFlags::empty()
            };
            buffer_uploads.push(DeviceLocalBufferUpload {
                bytes: vertex_slice_bytes(upload.vertices),
                usage: vk::BufferUsageFlags::VERTEX_BUFFER | rt_usage,
            });
            buffer_uploads.push(DeviceLocalBufferUpload {
                bytes: index_slice_bytes(indices),
                usage: vk::BufferUsageFlags::INDEX_BUFFER | rt_usage,
            });
        }

        if self.geometry_staging_pool.is_none() {
            self.geometry_staging_pool =
                Some(StagingPool::new(ctx.device.clone(), ctx.allocator.clone()));
        }
        let buffers = match GpuBuffer::create_device_local_buffers_batched(
            ctx,
            &buffer_uploads,
            self.geometry_staging_pool.as_mut(),
            transfer_fence,
        ) {
            Ok(buffers) => buffers,
            Err(error) => {
                self.rollback_global_geometry(mark);
                return Err(error).context("upload batched scene geometry");
            }
        };

        debug_assert_eq!(buffers.len(), uploads.len() * 2);
        let mut buffers = buffers.into_iter();
        let mut handles = Vec::with_capacity(uploads.len());
        for ((upload, indices), (global_vertex_offset, global_index_offset)) in
            uploads.iter().zip(&sanitized).zip(global_offsets)
        {
            let id = self.meshes.len() as u32;
            self.meshes.push(Some(Box::new(GpuMesh {
                vertex_buffer: Some(buffers.next().expect("batched vertex buffer missing")),
                index_buffer: Some(buffers.next().expect("batched index buffer missing")),
                index_count: indices.len() as u32,
                global_vertex_offset,
                global_index_offset,
                vertex_count: upload.vertices.len() as u32,
                is_scene_mesh: true,
                admission_class: self.admission_class,
                rt_capable: upload.rt_enabled,
                world_per_uv: uv_texel_density(upload.vertices, indices),
                local_bound: bounding_sphere(upload.vertices),
            })));
            self.mesh_ref_counts.push(1);
            if let Some((model_path, sub_mesh_index)) = upload.cache_key {
                self.mesh_cache
                    .insert(mesh_cache_key(model_path, sub_mesh_index), id);
            }
            handles.push(id);
        }
        Ok(handles)
    }

    /// Attach census-only provenance to a live mesh handle. Silently
    /// ignored for unknown/dead handles — annotation never extends a
    /// mesh's lifetime or alters its identity.
    pub fn note_mesh_provenance(
        &mut self,
        handle: u32,
        source: MeshUploadSource,
        morphs: bool,
        label: Option<&str>,
    ) {
        if self
            .meshes
            .get(handle as usize)
            .is_some_and(|slot| slot.is_some())
        {
            self.mesh_provenance.insert(
                handle,
                MeshProvenance {
                    source,
                    morphs,
                    label: label.map(str::to_owned),
                },
            );
        }
    }

    /// Live refcount for `handle`, or `None` if the slot is empty
    /// (never allocated or already freed — refcount == 0). Read-only
    /// — used by the cell-unload pre-pass (#879) to decide whether
    /// dropping all holders in this cell will actually free the GPU
    /// buffer (so it can run BLAS detach exactly once for those
    /// handles, preserving the BLAS-before-mesh ordering invariant
    /// from #372).
    pub fn refcount(&self, handle: u32) -> Option<u32> {
        self.mesh_ref_counts
            .get(handle as usize)
            .copied()
            .filter(|&rc| rc > 0)
    }

    /// M39 — the mesh's object-space bounding sphere ([`bounding_sphere`]).
    pub fn local_bound(&self, handle: u32) -> Option<[f32; 4]> {
        self.meshes.get(handle as usize)?.as_ref()?.local_bound
    }

    /// M39 — the mesh's UV texel density ([`uv_texel_density`]), `None` for
    /// an unknown or dropped handle or a mesh with degenerate UVs.
    pub fn world_per_uv(&self, handle: u32) -> Option<f32> {
        self.meshes.get(handle as usize)?.as_ref()?.world_per_uv
    }

    /// Decrement a holder's reference. Returns `true` iff this call
    /// took the refcount from 1 → 0 and queued the GPU buffers for
    /// deferred destruction. Returns `false` when other holders still
    /// reference the mesh (refcount stayed positive) or the handle is
    /// already dropped / never allocated.
    ///
    /// Per-mesh vertex/index buffers are queued for deferred
    /// destruction (2 frames, matching `MAX_FRAMES_IN_FLIGHT`) on the
    /// last release so no in-flight command buffer that still
    /// references them can use-after-free. Scene meshes additionally
    /// mark the global SSBO dirty — the next `rebuild_geometry_ssbo`
    /// call will compact the dead mesh's range out of
    /// `tail_vertices`/`tail_indices` and rewrite live meshes'
    /// offsets. See #372 (handle stability) and #879 (refcount).
    ///
    /// Handles stay stable: the dropped slot holds `None` forever.
    /// Re-using a handle would re-enter the same `GpuInstance.mesh_id`
    /// for a different mesh and produce silent data corruption.
    pub fn drop_mesh(&mut self, handle: u32) -> bool {
        if !self.release_mesh_ref(handle) {
            return false;
        }
        self.mesh_cache.retain(|_, &mut h| h != handle);
        self.prune_shared_geometry(|h| h == handle);
        true
    }

    /// Drop a holder-counted mesh batch and purge freed cache entries once.
    ///
    /// `handles` deliberately retains duplicates: every placement contributes
    /// one refcount decrement. Exterior unloads release thousands of unique
    /// meshes; scanning the entire cache after every last release made that
    /// path O(freed × cached). This keeps the same per-handle lifetime rules
    /// and performs one O(cached) purge after all decrements.
    pub fn drop_meshes(&mut self, handles: &[u32]) -> usize {
        let mut freed = HashSet::new();
        for &handle in handles {
            if self.release_mesh_ref(handle) {
                freed.insert(handle);
            }
        }
        if !freed.is_empty() {
            self.mesh_cache.retain(|_, h| !freed.contains(h));
            self.prune_shared_geometry(|h| freed.contains(&h));
        }
        freed.len()
    }

    fn release_mesh_ref(&mut self, handle: u32) -> bool {
        let idx = handle as usize;
        let rc = match self.mesh_ref_counts.get_mut(idx) {
            Some(rc) => rc,
            None => return false,
        };
        if *rc == 0 {
            log::warn!(
                "drop_mesh({}) on already-released handle (ref_count was 0)",
                handle,
            );
            return false;
        }
        *rc -= 1;
        if *rc > 0 {
            return false;
        }

        // #4802 — census-only provenance dies with the mesh. Handles are
        // never reused (slots are append-only) and the census reads live
        // handles only, so a surviving entry is host RAM that nothing can
        // ever look up again. Same last-holder arm as `mesh_cache` /
        // `geometry_cache` pruning in `drop_mesh` / `drop_meshes`.
        self.mesh_provenance.remove(&handle);
        self.geometry_records.remove(&handle);

        // Last holder released — perform the GPU-side drop. Take the
        // owned buffers (if present) and queue for 2-frame deferred
        // destruction. The `meshes` slot may be empty in test-only
        // synthetic scenarios that populate `mesh_ref_counts` /
        // `mesh_cache` directly without uploading real GPU buffers;
        // the production `upload` paths always push a paired entry.
        let mut was_scene_mesh = false;
        if let Some(slot) = self.meshes.get_mut(idx)
            && let Some(mesh) = slot.take() {
                was_scene_mesh = mesh.is_scene_mesh;
                if was_scene_mesh {
                    // #6106 — the span stays in the pools until compaction, but
                    // it no longer counts against admission.
                    self.dead_vertices += mesh.vertex_count as usize;
                    self.dead_indices += mesh.index_count as usize;
                    self.tier_use.release(
                        mesh.admission_class,
                        mesh.vertex_count as usize,
                        mesh.index_count as usize,
                    );
                }
                self.deferred_destroy
                    .push((mesh.vertex_buffer, mesh.index_buffer), DEFAULT_COUNTDOWN);
            }
        if was_scene_mesh {
            self.geometry_dirty = true;
            // #2678 — this drop stranded the mesh's span inside the global
            // pools. Record it explicitly; the `meshes` slot it just vacated
            // stays `None` permanently, so the slot table cannot answer
            // "is there a hole *right now*".
            self.geometry_has_holes = true;
        }

        true
    }

    pub fn get(&self, id: u32) -> Option<&GpuMesh> {
        self.meshes.get(id as usize).and_then(Option::as_deref)
    }

    pub fn len(&self) -> usize {
        self.meshes.len()
    }

    /// Number of *occupied* mesh slots.
    ///
    /// [`Self::len`] is the slot-vector length, which never shrinks: dropped
    /// meshes leave a placeholder behind so a dangling `GpuInstance.mesh_id`
    /// can never resolve to a different mesh (#372). That makes `len()` a
    /// monotonic watermark rather than a residency figure. This counts the
    /// slots that actually hold a mesh, which is what the EX-08 ownership soak
    /// (#2374) holds to an exact return across a load/unload cycle — and the
    /// mesh-side counterpart of `TextureRegistry::live_slot_count`.
    pub fn live_slot_count(&self) -> usize {
        self.meshes.iter().filter(|slot| slot.is_some()).count()
    }

    /// Vertices in the global pool: what the device buffer holds plus the host
    /// tail waiting to join it. Admission, offsets and the pool caps count this,
    /// not the tail's length (MRS-GEO-001).
    fn pool_vertices(&self) -> usize {
        self.tail_origin_vertices + self.tail_vertices.len()
    }

    /// Indices in the global pool; see [`Self::pool_vertices`].
    fn pool_indices(&self) -> usize {
        self.tail_origin_indices + self.tail_indices.len()
    }

    /// Host bytes held for global geometry (`tail_vertices`, `tail_indices`),
    /// by capacity: the Memory Residency PRD's §3.1 row 8, for the `mem:` line
    /// (MRS-TEL-001, MRS-GEO-006). Only geometry the device does not hold yet
    /// is here, so a loaded session reads zero (MRS-G-002); a rebuild that
    /// cannot hold two device generations reads its survivors back into this
    /// tail for the length of that rebuild (MRS-GEO-003).
    pub fn host_geometry_pool_bytes(&self) -> u64 {
        (self.tail_vertices.capacity() * std::mem::size_of::<Vertex>()
            + self.tail_indices.capacity() * std::mem::size_of::<u32>()) as u64
    }

    /// Host bytes of the mesh slot table: its spine by capacity plus a box
    /// for each live mesh (`GpuMesh` holds no heap vector of its own). One of
    /// the two handle-indexed tables of MRS-GRW-004.
    pub fn slot_table_bytes(&self) -> u64 {
        (self.meshes.capacity() * std::mem::size_of::<MeshSlot>()
            + self.live_slot_count() * std::mem::size_of::<GpuMesh>()) as u64
    }

    pub fn is_empty(&self) -> bool {
        self.meshes.is_empty()
    }

    pub fn destroy_all(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        for slot in &mut self.meshes {
            if let Some(mesh) = slot.as_mut() {
                mesh.destroy(device, allocator);
            }
        }
        self.meshes.clear();
        // Refcount table is parallel-indexed; clear in lockstep with
        // `meshes`. Leaving the counts populated would let a stale
        // cache lookup post-shutdown bump a refcount on a freed slot.
        self.mesh_ref_counts.clear();
        if let Some(ref mut vb) = self.global_vertex_buffer {
            vb.destroy(device, allocator);
        }
        if let Some(ref mut ib) = self.global_index_buffer {
            ib.destroy(device, allocator);
        }
        self.global_vertex_buffer = None;
        self.global_index_buffer = None;
        self.ssbo_vertex_count = 0;
        self.ssbo_index_count = 0;
        // #3298 — an in-flight chunked rebuild's target buffers are real,
        // live allocations that never made it into `global_vertex_buffer`/
        // `global_index_buffer` above. `GpuBuffer::Drop` would eventually
        // self-free them, but that's a leak-prevention safety net, not the
        // canonical path (#927 — relying on it during shutdown let the
        // allocator's `Arc` outlive `Arc::try_unwrap`'s window). Destroy
        // explicitly here, same as every other buffer in this function.
        if let Some(mut job) = self.geometry_rebuild.take() {
            job.new_vertex_buffer.destroy(device, allocator);
            job.new_index_buffer.destroy(device, allocator);
        }
        // The shared mesh-cache map only holds handle indices; the
        // backing GPU buffers were already torn down by the per-slot
        // `mesh.destroy` loop above. Clear the map so a post-shutdown
        // `acquire_cached` can't hand out a dangling handle. See #879.
        self.mesh_cache.clear();
        self.geometry_cache.clear();
        self.geometry_records.clear();
        self.mesh_provenance.clear();
        // Drain deferred-destroy list. #732 factored the body into
        // `drain_deferred_destroy` so the App-level shutdown sweep can
        // call the same drain explicitly before `Drop`.
        self.drain_deferred_destroy(device, allocator);
        // #1055 — release the geometry-build StagingPool's retained
        // buffer + the pool's `Arc<Mutex<Allocator>>` clone. Same
        // shape as `TextureRegistry::destroy`'s pool teardown — the
        // `take()` form (not `as_mut()`) drops the clone so
        // `Arc::try_unwrap` on the parent `VulkanContext::Drop` can
        // finally release the allocator.
        if let Some(mut pool) = self.geometry_staging_pool.take() {
            pool.destroy();
        }
    }
}

fn vertex_slice_bytes(values: &[Vertex]) -> &[u8] {
    crate::vulkan::buffer::byte_view(values)
}

fn index_slice_bytes(values: &[u32]) -> &[u8] {
    crate::vulkan::buffer::byte_view(values)
}

#[cfg(test)]
mod pool_growth_cap_tests;

#[cfg(test)]
mod uv_texel_density_tests {
    //! M39 — the per-mesh texel density the wanted-mip estimate scales by
    //! (docs/engine/texture-streaming.md §5.1).
    use super::*;

    fn quad(size: f32, uv_span: f32) -> (Vec<Vertex>, Vec<u32>) {
        let v = |x: f32, y: f32, u: f32, w: f32| {
            Vertex::new([x, y, 0.0], [1.0; 3], [0.0, 0.0, 1.0], [u, w])
        };
        (
            vec![
                v(0.0, 0.0, 0.0, 0.0),
                v(size, 0.0, uv_span, 0.0),
                v(size, size, uv_span, uv_span),
                v(0.0, size, 0.0, uv_span),
            ],
            vec![0, 1, 2, 0, 2, 3],
        )
    }

    /// #7145 — the cache keys by the cell loader's mesh identity: case, separators and the
    /// `meshes\` prefix folded, and Starfield's `geometries\` paths (#1292) left unprefixed.
    #[test]
    fn mesh_cache_keys_follow_the_canonical_mesh_path_rule() {
        assert_eq!(super::mesh_cache_key(r"Architecture\Wall.NIF", 2), (r"meshes\architecture\wall.nif".to_owned(), 2));
        assert_eq!(super::mesh_cache_key("Meshes/architecture/wall.nif", 0), super::mesh_cache_key(r"architecture\wall.nif", 0));
        assert_eq!(super::mesh_cache_key(r"geometries\ab\cd.mesh", 0).0, r"geometries\ab\cd.mesh");
    }

    #[test]
    fn density_is_world_length_per_uv_unit() {
        let (v, i) = quad(2.0, 1.0);
        assert!((uv_texel_density(&v, &i).unwrap() - 2.0).abs() < 1e-5);
        // Tiling the same surface 4 times: each UV unit covers half the length.
        let (v, i) = quad(2.0, 4.0);
        assert!((uv_texel_density(&v, &i).unwrap() - 0.5).abs() < 1e-5);
    }

    #[test]
    fn degenerate_uvs_or_indices_give_none() {
        let (mut v, i) = quad(2.0, 1.0);
        v.iter_mut().for_each(|vertex| vertex.uv = [0.25, 0.25]);
        assert_eq!(uv_texel_density(&v, &i), None, "no UV area");
        let (v, _) = quad(2.0, 1.0);
        assert_eq!(
            uv_texel_density(&v, &[0, 1, 9]),
            None,
            "out-of-range triangle skipped"
        );
        assert_eq!(uv_texel_density(&[], &[]), None);
    }

    #[test]
    fn bounding_sphere_encloses_every_vertex() {
        let (v, _) = quad(2.0, 1.0);
        let [cx, cy, cz, r] = bounding_sphere(&v).unwrap();
        assert_eq!([cx, cy, cz], [1.0, 1.0, 0.0]);
        assert!((r - 2.0f32.sqrt()).abs() < 1e-5);
        assert_eq!(bounding_sphere(&[]), None);
    }
}

#[cfg(test)]
mod sanitize_index_tests {
    //! Regression for #1532 / #markarth-fragments: the vertex-block
    //! overshoot guard was log-only and uploaded the inconsistent geometry
    //! anyway (raster reads into other meshes' vertices, OOB GPU fetch with
    //! robustness off, invalid BLAS build input). `sanitize_scene_indices`
    //! now hard-gates by clamping; these pin the clamp without a GPU device.
    use super::*;

    /// Consistent geometry passes through borrowed — no allocation, bytes
    /// unchanged.
    #[test]
    fn in_range_indices_pass_through_borrowed() {
        let idx = [0u32, 1, 2, 2, 1, 0];
        let out = MeshRegistry::sanitize_scene_indices(3, &idx);
        assert!(matches!(out, Cow::Borrowed(_)), "no clamp ⇒ no allocation");
        assert_eq!(&*out, &idx);
    }

    /// `max_idx == vertex_count - 1` is the last valid index and must NOT
    /// trip the clamp (the bug was a `>=` vs `>` off-by-one risk).
    #[test]
    fn last_valid_index_is_not_clamped() {
        let idx = [2u32, 2, 2];
        let out = MeshRegistry::sanitize_scene_indices(3, &idx);
        assert!(matches!(out, Cow::Borrowed(_)));
    }

    /// An overshoot index is clamped to the last valid vertex; in-range
    /// indices are untouched and the count is preserved (so the caller's
    /// `index_count` stays consistent with the appended slice).
    #[test]
    fn overshoot_index_is_clamped_to_last_valid_vertex() {
        // vertex_count 3 ⇒ valid indices 0..=2; index 5 overshoots.
        let idx = [0u32, 1, 5];
        let out = MeshRegistry::sanitize_scene_indices(3, &idx);
        assert!(matches!(out, Cow::Owned(_)), "overshoot ⇒ owned clamp");
        assert_eq!(&*out, &[0, 1, 2], "5 clamped to 2; rest unchanged");
        assert_eq!(out.len(), idx.len(), "index count preserved");
        // Every emitted index is now a valid vertex reference.
        assert!(out.iter().all(|&i| (i as usize) < 3));
    }

    /// Empty index list is a borrowed no-op (no `max`, no clamp).
    #[test]
    fn empty_indices_pass_through() {
        let out = MeshRegistry::sanitize_scene_indices(0, &[]);
        assert!(matches!(out, Cow::Borrowed(_)));
        assert!(out.is_empty());
    }

    /// `vertex_count == 0` can't clamp to a valid vertex; indices map to 0
    /// (in-range of the global pool origin) rather than panicking on the
    /// `len - 1` underflow.
    #[test]
    fn zero_vertex_count_clamps_to_zero_without_underflow() {
        let idx = [0u32, 3, 7];
        let out = MeshRegistry::sanitize_scene_indices(0, &idx);
        assert_eq!(&*out, &[0, 0, 0]);
    }
}

#[cfg(test)]
mod drain_tests {
    use super::*;

    /// Regression for #732 / LIFE-H2: `deferred_destroy_count` must
    /// reflect every queued row (regardless of per-row countdown) so
    /// the shutdown sweep can assert "zero pending after drain"
    /// without paying the integration-test setup of a live Vulkan
    /// device. Real `drain_deferred_destroy` invocation is exercised
    /// by the integration path in
    /// `byroredux::main::WindowEvent::CloseRequested`; this is the
    /// pure-Rust pin against the counter accessor's accuracy.
    ///
    /// Generic queue mechanics (tick / drain semantics across mixed
    /// countdowns) are exercised by `deferred_destroy::tests` since
    /// the consolidation into `DeferredDestroyQueue<T>`. This test
    /// pins that `MeshRegistry`'s `deferred_destroy_count()` accessor
    /// stays in lockstep with the underlying queue's `len()` —
    /// shutdown telemetry consumes it.
    #[test]
    fn deferred_destroy_count_pins_to_queue_length() {
        let mut reg = MeshRegistry::new();
        assert_eq!(reg.deferred_destroy_count(), 0);
        // Push three placeholder rows with mixed countdowns.
        // `(None, None)` is the legitimate row shape for a mesh
        // whose vertex/index buffers were already taken — the queue
        // still tracks the row until the next tick or drain.
        reg.deferred_destroy.push((None, None), 2);
        reg.deferred_destroy.push((None, None), 1);
        reg.deferred_destroy.push((None, None), 0);
        assert_eq!(reg.deferred_destroy_count(), 3);

        // Drain via the primitive's `drain` (no destroyer side
        // effects needed here — the rows hold no GPU resources).
        reg.deferred_destroy.drain(|_| ());
        assert_eq!(reg.deferred_destroy_count(), 0);
    }
}

#[cfg(test)]
mod refcount_tests {
    //! Regression tests for #879 / CELL-PERF-01: the refcounted
    //! GPU-mesh dedup layer (`acquire_cached` /
    //! `register_scene_mesh_keyed` / `drop_mesh` returning bool).
    //!
    //! Real `register_scene_mesh_keyed` requires a live
    //! `VkDevice` + `SharedAllocator`; these tests bypass the GPU
    //! storage entirely by populating only the parallel
    //! `mesh_ref_counts` vec + `mesh_cache` map. Because `ref_count`
    //! lives in its own vec (rather than as a field on `GpuMesh`),
    //! the bookkeeping is exercisable without synthesising a
    //! `GpuMesh` (whose `ash::Device` Arc fields can't be safely
    //! zero-initialised). The end-to-end integration is covered by
    //! the live cell-load path (`spawn_placed_instances`) every
    //! time the engine loads a real cell.
    use super::*;

    /// Install a synthetic refcount slot for `(model_path,
    /// sub_mesh_index)`. Returns the assigned handle. The
    /// corresponding `meshes` slot is left absent (None) — production
    /// `drop_mesh` handles the missing-buffer case gracefully so the
    /// pure-Rust refcount path still exercises end-to-end.
    fn install_synthetic_slot(
        reg: &mut MeshRegistry,
        model_path: &str,
        sub_mesh_index: u32,
        initial_ref_count: u32,
    ) -> u32 {
        let handle = reg.mesh_ref_counts.len() as u32;
        reg.mesh_ref_counts.push(initial_ref_count);
        reg.mesh_cache
            .insert(mesh_cache_key(model_path, sub_mesh_index), handle);
        handle
    }

    /// The cache must own path identity: a raw authored spelling and the
    /// canonical cell-loader spelling refer to one GPU mesh, not two uploads.
    #[test]
    fn cache_key_normalizes_case_separators_and_meshes_prefix() {
        let mut reg = MeshRegistry::new();
        let handle = install_synthetic_slot(&mut reg, "Meshes\\Clutter\\Chair.NIF", 0, 1);

        assert_eq!(
            reg.acquire_cached("clutter/chair.nif", 0),
            Some(handle),
            "equivalent path spellings must share the cached GPU handle",
        );
        assert_eq!(reg.refcount(handle), Some(2));
        assert_eq!(reg.mesh_cache.len(), 1);
    }

    /// Empty registry: every probe returns the no-op.
    #[test]
    fn empty_registry_returns_none_for_all_probes() {
        let mut reg = MeshRegistry::new();
        assert_eq!(reg.acquire_cached("chair.nif", 0), None);
        assert_eq!(reg.refcount(0), None);
        assert!(!reg.drop_mesh(0), "drop on unknown handle is a no-op");
    }

    /// Global-SSBO-only meshes carry no per-mesh buffers at all, so no BLAS
    /// can legally be built over them. `rt_capable` must report that, since
    /// it is the flag every BLAS path now gates on — the skinned path used
    /// to assume "skinned ⇒ RT-capable" and would take the device address of
    /// an index buffer created without `SHADER_DEVICE_ADDRESS`, tripping
    /// VUID-VkBufferDeviceAddressInfo-buffer-02601 (and then
    /// -geometry-03673 on the build itself).
    ///
    /// This path is device-free, so it is the one upload route the pure-Rust
    /// tests can drive end to end; the `rt_enabled`-mirroring behaviour of
    /// the buffer-backed `upload` is exercised by every live cell load.
    #[test]
    fn global_only_meshes_are_never_rt_capable() {
        let mut reg = MeshRegistry::new();
        let vertices = [
            Vertex::new(
                [0.0, 0.0, 0.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0],
            ),
            Vertex::new(
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 0.0],
                [1.0, 0.0],
            ),
            Vertex::new(
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 0.0],
                [0.0, 1.0],
            ),
        ];
        let handle = reg
            .upload_scene_mesh_global_only(&vertices, &[0, 1, 2])
            .expect("global-only upload needs no device");

        let mesh = reg.get(handle).expect("handle just returned by upload");
        assert!(
            !mesh.rt_capable,
            "a mesh with no per-mesh buffers must never be reported RT-capable",
        );
        assert!(
            mesh.index_buffer.is_none() && mesh.vertex_buffer.is_none(),
            "global-only meshes intentionally carry no per-mesh buffers",
        );
    }

    /// A registry with small pool ceilings, so the admission tiers can be
    /// driven to their limits without allocating millions of vertices.
    fn small_pool_registry(vertex_hard: usize, index_hard: usize) -> MeshRegistry {
        let mut reg = MeshRegistry::new();
        reg.pool_limits = PoolLimits::with_default_reserve(vertex_hard, index_hard);
        reg
    }

    /// `n` degenerate-but-valid vertices and the `3 * (n / 3)` indices that
    /// walk them as triangles.
    fn pool_mesh(n: usize) -> (Vec<Vertex>, Vec<u32>) {
        let vertices =
            vec![Vertex::new([0.0; 3], [1.0; 3], [0.0, 1.0, 0.0], [0.0, 0.0]); n];
        let indices = (0..(n / 3 * 3) as u32).collect();
        (vertices, indices)
    }

    fn upload_as(reg: &mut MeshRegistry, class: GeometryAdmissionClass, n: usize) -> Result<u32> {
        let (vertices, indices) = pool_mesh(n);
        reg.with_admission_class(class, |r| r.upload_scene_mesh_global_only(&vertices, &indices))
    }

    /// The reserve: props stop at the cap less the ground and actor reserves
    /// (`DEFAULT_GROUND_RESERVE_PERCENT` + `DEFAULT_ACTOR_RESERVE_PERCENT`, 95%
    /// with the defaults), and the refusal latches only the prop tier —
    /// terrain / water / actors still fit in the room that was kept back, up to
    /// the full cap.
    #[test]
    fn a_refused_prop_leaves_the_essential_tier_open_and_using_the_reserve() {
        use GeometryAdmissionClass::{Essential, Prop};
        let mut reg = small_pool_registry(1000, 4000);
        assert_eq!(PoolLimits::with_default_reserve(1000, 4000).for_class(Prop, TierUse::default()), (950, 3800));

        upload_as(&mut reg, Prop, 930).expect("a prop under its ceiling is admitted");
        assert!(reg.prop_geometry_admission_open());

        // 930 + 30 = 960 > 950: refused, and only the prop latch closes.
        assert!(upload_as(&mut reg, Prop, 30).is_err(), "a prop past its ceiling is refused");
        assert!(!reg.prop_geometry_admission_open(), "the prop tier is latched");
        assert!(reg.scene_geometry_admission_open(), "the essential tier is not");

        // The reserve is exactly what essential uploads can still use.
        upload_as(&mut reg, Essential, 60).expect("essential geometry fits in the reserve");
        assert_eq!(reg.tail_vertices.len(), 990);
        assert!(upload_as(&mut reg, Essential, 30).is_err(), "the full cap still binds");
        assert!(!reg.scene_geometry_admission_open(), "now the global latch closes");
        assert!(!reg.prop_geometry_admission_open(), "and takes the prop tier with it");
    }

    /// #6106 — a crossing unloads cells and loads new ones before the
    /// between-batch compaction runs. The unloaded spans stay in the pools, but
    /// admission counts only live geometry, so the crossing's loads get the room
    /// at once; the dead-span credit still bounds the raw pools, and the
    /// compaction clears the dead count.
    #[test]
    fn a_crossings_unload_frees_room_for_its_loads_before_compaction() {
        use GeometryAdmissionClass::Prop;
        let mut reg = small_pool_registry(1000, 4000);
        assert_eq!(PoolLimits::with_default_reserve(1000, 4000).pool_ceiling(), (1250, 5000));

        let rows: Vec<u32> =
            (0..9).map(|_| upload_as(&mut reg, Prop, 100).expect("fits")).collect();
        upload_as(&mut reg, Prop, 30).expect("930 live, under the prop ceiling of 950");

        // The crossing unloads two rows; their 200 vertices are still in the pools.
        assert_eq!(reg.drop_meshes(&rows[..2]), 2);
        assert_eq!(reg.tail_vertices.len(), 930, "no compaction yet");
        assert_eq!(reg.dead_vertices, 200);

        // Its loads fit in the freed room: 730 + 100 + 100 = 930 live.
        upload_as(&mut reg, Prop, 100).expect("the freed room is admitted before compaction");
        upload_as(&mut reg, Prop, 100).expect("second row fits too");
        assert!(reg.prop_geometry_admission_open());
        assert_eq!(reg.tail_vertices.len(), 1130, "raw pools past the cap, under the ceiling");

        // Live 930 + 30 > 950: the live cap still binds.
        assert!(upload_as(&mut reg, Prop, 30).is_err());

        // Compaction squeezes the dead spans out and clears the count.
        reg.compact_pending_geometry();
        assert_eq!((reg.tail_vertices.len(), reg.dead_vertices, reg.dead_indices), (930, 0, 0));
        assert!(reg.prop_geometry_admission_open(), "the compaction reopened the latch");
    }

    /// #6106 — dead spans may push the raw pools past the caps only up to the
    /// dead-span credit; past it an upload is refused until a compaction.
    #[test]
    fn dead_spans_past_the_credit_refuse_until_compaction() {
        use GeometryAdmissionClass::Essential;
        let mut reg = small_pool_registry(1000, 4000);
        let first = upload_as(&mut reg, Essential, 900).expect("fits");
        reg.drop_meshes(&[first]);
        upload_as(&mut reg, Essential, 300).expect("1200 raw, under the 1250 ceiling");
        assert!(upload_as(&mut reg, Essential, 60).is_err(), "1260 raw passes the ceiling");
        assert!(!reg.scene_geometry_admission_open(), "refused at the ceiling latches the tier");
        reg.compact_pending_geometry();
        upload_as(&mut reg, Essential, 60).expect("compaction reclaimed the dead spans");
    }

    /// A latched prop tier turns later props away without touching the pool
    /// (the point of the latch: no decode / retry loop per remaining
    /// placement), and still counts them for the LOD rings' held-back verdict
    /// (#6054).
    #[test]
    fn a_latched_prop_tier_rejects_and_counts_without_growing_the_pool() {
        use GeometryAdmissionClass::{Essential, Prop};
        let mut reg = small_pool_registry(1000, 4000);
        assert!(reg.admit_uncached_prop_upload());
        assert_eq!(reg.scene_geometry_admission_rejections(), 0);
        upload_as(&mut reg, Prop, 940).unwrap();
        assert!(upload_as(&mut reg, Prop, 30).is_err());
        let rejections = reg.scene_geometry_admission_rejections();
        let before = reg.tail_vertices.len();
        assert!(upload_as(&mut reg, Prop, 3).is_err(), "even a tiny prop is turned away");
        assert_eq!(reg.tail_vertices.len(), before);
        assert_eq!(reg.scene_geometry_admission_rejections(), rejections + 1);
        // #7539 — the cell loader skips fresh meshes before the upload call.
        // Two subsequent skips must be visible to the cell retry counter.
        assert!(!reg.admit_uncached_prop_upload());
        assert!(!reg.admit_uncached_prop_upload());
        assert_eq!(reg.scene_geometry_admission_rejections(), rejections + 3);
        assert_eq!(reg.tail_vertices.len(), before);
        // Essential uploads are not affected by the prop latch.
        upload_as(&mut reg, Essential, 3).expect("essential still admitted");
    }

    /// The default class is `Essential`, and `with_admission_class` puts the
    /// previous class back — a prop wrapper cannot leak `Prop` onto whatever
    /// uploads next (terrain would then lose its reserve).
    #[test]
    fn the_admission_class_is_scoped() {
        use GeometryAdmissionClass::{Essential, Prop};
        let mut reg = MeshRegistry::new();
        assert_eq!(reg.admission_class, Essential);
        reg.with_admission_class(Prop, |r| {
            assert_eq!(r.admission_class, Prop);
            r.with_admission_class(Essential, |inner| assert_eq!(inner.admission_class, Essential));
            assert_eq!(r.admission_class, Prop, "nesting restores the outer class");
        });
        assert_eq!(reg.admission_class, Essential);
    }

    /// Three tiers: props stop first, actors next, the ground last, and each
    /// refusal latches only its own tier.
    #[test]
    fn the_tiers_stop_in_priority_order_and_latch_separately() {
        use GeometryAdmissionClass::{Actor, Essential, Prop};
        let mut reg = small_pool_registry(1000, 4000);
        // Default reserve: ground 3% (30), actors 2% (20) -> 1000 / 970 / 950.
        let limits = reg.pool_limits;
        assert_eq!(limits.for_class(Essential, TierUse::default()), (1000, 4000));
        assert_eq!(limits.for_class(Actor, TierUse::default()), (970, 3880));
        assert_eq!(limits.for_class(Prop, TierUse::default()), (950, 3800));

        upload_as(&mut reg, Prop, 945).unwrap();
        assert!(upload_as(&mut reg, Prop, 9).is_err(), "props stop at 950");
        assert!(!reg.prop_geometry_admission_open());
        assert!(reg.actor_geometry_admission_open(), "actors still have room");

        upload_as(&mut reg, Actor, 24).unwrap();
        assert_eq!(reg.tail_vertices.len(), 969);
        assert!(upload_as(&mut reg, Actor, 6).is_err(), "actors stop at 970");
        assert!(!reg.actor_geometry_admission_open());
        assert!(reg.scene_geometry_admission_open(), "the ground is untouched");

        upload_as(&mut reg, Essential, 30).expect("the ground uses what is left");
        assert!(upload_as(&mut reg, Essential, 3).is_err(), "only the full cap binds it");
        assert!(!reg.scene_geometry_admission_open());
    }

    /// The reserve is sized by the host for the real radius: it replaces the
    /// default, and is clamped so props and actors keep at least half of each pool.
    #[test]
    fn a_sized_reserve_replaces_the_default_and_is_clamped() {
        use GeometryAdmissionClass::{Actor, Prop};
        let mut reg = small_pool_registry(1000, 4000);
        reg.set_pool_reserve(PoolReserve {
            ground_vertices: 200,
            ground_indices: 800,
            actor_vertices: 100,
            actor_indices: 400,
            ..Default::default()
        });
        let limits = reg.pool_limits;
        assert_eq!(limits.for_class(Actor, TierUse::default()), (800, 3200));
        assert_eq!(limits.for_class(Prop, TierUse::default()), (700, 2800));

        // An absurd demand cannot take more than half of the pool.
        reg.set_pool_reserve(PoolReserve {
            ground_vertices: 5000,
            ground_indices: 20_000,
            actor_vertices: 5000,
            actor_indices: 20_000,
            ..Default::default()
        });
        let r = reg.pool_reserve();
        assert_eq!((r.ground_vertices, r.actor_vertices), (500, 0));
        assert_eq!(reg.pool_limits.for_class(Prop, TierUse::default()), (500, 2000));
    }

    /// A 1000-vertex pool reserving 200 for the ground and 100 for actors.
    fn reserved_registry() -> MeshRegistry {
        let mut reg = small_pool_registry(1000, 4000);
        reg.set_pool_reserve(PoolReserve {
            ground_vertices: 200,
            ground_indices: 800,
            actor_vertices: 100,
            actor_indices: 400,
            ..Default::default()
        });
        reg
    }

    /// The most a `class` upload could still add, in whole triangles, found
    /// from the ceiling the next upload would meet.
    fn room_for(reg: &MeshRegistry, class: GeometryAdmissionClass) -> usize {
        let (ceiling, _) = reg.pool_limits.for_class(class, reg.tier_use);
        ceiling - (reg.tail_vertices.len() - reg.dead_vertices)
    }

    /// #7433 — a reserved tier's own geometry fills its reserve. It is already
    /// part of the live pool, so holding the whole reserve back on top of it
    /// charged it twice.
    #[test]
    fn a_tier_that_uses_its_reserve_is_not_charged_for_it_twice() {
        use GeometryAdmissionClass::{Actor, Essential, Prop};
        let mut reg = reserved_registry();
        assert_eq!(room_for(&reg, Prop), 700);

        // Ground and actors arriving inside their reserves cost props nothing.
        upload_as(&mut reg, Essential, 150).unwrap();
        upload_as(&mut reg, Actor, 60).unwrap();
        assert_eq!(room_for(&reg, Prop), 700);

        upload_as(&mut reg, Prop, 699).unwrap();
        // Both guarantees hold with the props at their ceiling.
        upload_as(&mut reg, Actor, 39).expect("the actors' unused reserve is theirs");
        upload_as(&mut reg, Essential, 51).expect("the ground's unused reserve is its own");
    }

    /// TREE-GEN-032 — generated trees stop short of the props' unused bound, so
    /// props within it are never refused for a tree's sake; a refused tree
    /// latches only its own tier, is not a scene refusal, and compaction
    /// reopens it.
    #[test]
    fn trees_never_take_the_room_the_props_bound_holds() {
        use GeometryAdmissionClass::{Essential, Prop, Tree};
        let mut reg = small_pool_registry(1000, 4000);
        reg.set_pool_reserve(PoolReserve {
            ground_vertices: 200,
            ground_indices: 800,
            actor_vertices: 100,
            actor_indices: 400,
            prop_vertices: 300,
            prop_indices: 1200,
        });
        assert_eq!(room_for(&reg, Tree), 400);
        assert_eq!(reg.tree_upload_fit(399, 0, 1), TreeFit::Fits);
        assert_eq!(reg.tree_upload_fit(402, 0, 1), TreeFit::NoRoom);

        // Props inside their bound cost trees nothing.
        upload_as(&mut reg, Prop, 120).unwrap();
        assert_eq!(room_for(&reg, Tree), 400);

        let tree = upload_as(&mut reg, Tree, 399).unwrap();
        let scene_refusals = reg.scene_geometry_admission_rejections();
        assert!(upload_as(&mut reg, Tree, 30).is_err(), "past the tree ceiling");
        assert_eq!(reg.tree_geometry_refusals(), 1);
        assert_eq!(reg.scene_geometry_admission_rejections(), scene_refusals);
        assert!(!reg.geometry_admission_open(Tree));
        assert!(reg.geometry_admission_open(Prop), "a tree refusal latches trees only");

        // The props' whole bound is still theirs, and the ground's reserve too.
        upload_as(&mut reg, Prop, 177).expect("the props' unused bound is theirs");
        upload_as(&mut reg, Essential, 198).expect("the ground's unused reserve is its own");
        assert_eq!(reg.scene_geometry_admission_rejections(), scene_refusals);

        reg.drop_meshes(&[tree]);
        reg.compact_pending_geometry();
        assert!(reg.geometry_admission_open(Tree), "compaction reopens the tree tier");
    }

    /// TREE-GEN-024 — the resident trees stay within 1 500 000 vertices and
    /// 256 MiB, their pool spans and own buffers counted twice over and each
    /// BLAS by its charge; the byte half can bind first.
    #[test]
    fn the_resident_tree_cap_counts_vertices_buffers_and_blas() {
        let mut reg = MeshRegistry::new();
        assert_eq!(reg.tree_upload_fit(1_000_000, 0, 1), TreeFit::Fits);
        assert_eq!(reg.tree_upload_fit(TREE_RESIDENT_VERTEX_CAP + 1, 0, 1), TreeFit::OverCap);
        // 2 × (1.2 M × 104 + 2.0 M × 4) = 265.6 MB is within 256 MiB; with
        // 2.5 M indices, 269.6 MB is not, below the vertex cap.
        assert_eq!(reg.tree_upload_fit(1_200_000, 2_000_000, 1), TreeFit::Fits);
        assert_eq!(reg.tree_upload_fit(1_200_000, 2_500_000, 1), TreeFit::OverCap);
        reg.set_blas_charge(BlasCharge { fixed: 10 << 20, per_triangle: 0.0 });
        assert_eq!(reg.tree_upload_fit(1_200_000, 2_000_000, 1), TreeFit::OverCap);
    }

    /// An upload past the cap is refused, counted apart from the pool's
    /// refusals, and latches nothing: a drop makes room again.
    #[test]
    fn a_tree_upload_past_the_cap_is_refused_without_closing_the_tier() {
        use GeometryAdmissionClass::Tree;
        let mut reg = small_pool_registry(1000, 4000);
        reg.set_blas_charge(BlasCharge { fixed: TREE_RESIDENT_BYTE_CAP / 2 + 1, per_triangle: 0.0 });
        let first = upload_as(&mut reg, Tree, 10).expect("one BLAS charge fits");
        assert!(reg.tree_resident_bytes() > TREE_RESIDENT_BYTE_CAP / 2);
        assert_eq!(reg.tree_upload_fit(10, 30, 1), TreeFit::OverCap);
        assert!(upload_as(&mut reg, Tree, 10).is_err(), "two do not");
        assert_eq!((reg.tree_cap_refusals(), reg.tree_geometry_refusals()), (1, 0));
        assert!(reg.geometry_admission_open(Tree), "the cap latches nothing");
        reg.drop_meshes(&[first]);
        assert_eq!(reg.tree_resident_bytes(), 0, "a drop releases the tree's bytes");
        upload_as(&mut reg, Tree, 10).expect("room again after the drop");
    }

    /// The props' bound takes at most what the ground and actors leave.
    #[test]
    fn the_props_bound_is_clamped_to_the_room_the_higher_tiers_leave() {
        let mut reg = small_pool_registry(1000, 4000);
        reg.set_pool_reserve(PoolReserve {
            ground_vertices: 200,
            ground_indices: 800,
            actor_vertices: 100,
            actor_indices: 400,
            prop_vertices: 5000,
            prop_indices: 20_000,
        });
        let r = reg.pool_reserve();
        assert_eq!((r.prop_vertices, r.prop_indices), (700, 2800));
        assert_eq!(room_for(&reg, GeometryAdmissionClass::Tree), 0);
    }

    /// #7433 — a tier past its reserve takes the rest from the shared room,
    /// never from the other tier's unused reserve.
    #[test]
    fn use_past_a_reserve_comes_out_of_the_shared_room_only() {
        use GeometryAdmissionClass::{Actor, Essential, Prop};
        let mut reg = reserved_registry();
        upload_as(&mut reg, Essential, 300).unwrap();
        assert_eq!(room_for(&reg, Prop), 600);
        assert_eq!(room_for(&reg, Actor), 700);
    }

    /// #7433 — a dropped mesh releases its tier's use at the drop, as its span
    /// leaves the admission count (#6106), and compaction does not release it
    /// a second time.
    #[test]
    fn a_dropped_mesh_hands_its_reserve_back() {
        use GeometryAdmissionClass::{Essential, Prop};
        let mut reg = reserved_registry();
        let ground = upload_as(&mut reg, Essential, 150).unwrap();
        upload_as(&mut reg, Essential, 30).unwrap();
        reg.drop_meshes(&[ground]);
        assert_eq!(reg.tier_use.ground_vertices, 30);
        assert_eq!(room_for(&reg, Prop), 1000 - 100 - 200);
        reg.compact_pending_geometry();
        assert_eq!(reg.tier_use.ground_vertices, 30);
        assert_eq!(room_for(&reg, Prop), 1000 - 100 - 200);
    }

    /// #7433 — geometry taken back out of the pools leaves its tier's use too:
    /// an abandoned group (#6332), including when an older mesh was dropped
    /// inside the group's window, and a rolled-back append (#4891).
    #[test]
    fn unwound_geometry_leaves_its_tiers_use() {
        use GeometryAdmissionClass::{Actor, Essential};
        let mut reg = reserved_registry();
        let older = upload_as(&mut reg, Essential, 60).unwrap();
        let group = reg.begin_scene_geometry_group();
        upload_as(&mut reg, Essential, 90).unwrap();
        upload_as(&mut reg, Actor, 30).unwrap();
        reg.drop_meshes(&[older]);
        assert!(reg.abandon_scene_geometry_group(group));
        assert_eq!(reg.tier_use, TierUse::default());

        let mark = reg.global_geometry_mark();
        let tri = [Vertex::new([0.0; 3], [1.0; 3], [0.0, 1.0, 0.0], [0.0; 2]); 3];
        reg.accumulate_global_geometry(&tri, &[0, 1, 2]).unwrap();
        reg.rollback_global_geometry(mark);
        assert_eq!(reg.tier_use, TierUse::default());
    }

    /// #4891 — a failed scene-mesh upload must take back the geometry it fed
    /// the global pool. `rollback_global_geometry` restores both pool lengths
    /// and the dirty flag to the mark taken before the append; the batched
    /// path and `upload_scene_mesh` both route their failure arms through it.
    #[test]
    fn rollback_global_geometry_restores_the_pre_append_pool() {
        let mut reg = MeshRegistry::new();
        let tri = [
            Vertex::new([0.0; 3], [1.0; 3], [0.0, 1.0, 0.0], [0.0, 0.0]),
            Vertex::new([1.0, 0.0, 0.0], [1.0; 3], [0.0, 1.0, 0.0], [1.0, 0.0]),
            Vertex::new([0.0, 1.0, 0.0], [1.0; 3], [0.0, 1.0, 0.0], [0.0, 1.0]),
        ];
        reg.upload_scene_mesh_global_only(&tri, &[0, 1, 2])
            .expect("global-only upload needs no device");
        let mark = reg.global_geometry_mark();
        reg.geometry_dirty = false;

        reg.accumulate_global_geometry(&tri, &[0, 1, 2])
            .expect("second append fits the pool");
        reg.geometry_dirty = true;
        assert_eq!(reg.tail_vertices.len(), 6);

        reg.rollback_global_geometry(mark);
        assert_eq!(reg.tail_vertices.len(), 3);
        assert_eq!(reg.tail_indices.len(), 3);
        assert_eq!(reg.geometry_dirty, mark.dirty);
    }

    /// #4891 — `upload_scene_mesh` (and `register_scene_mesh_keyed`, which
    /// delegates to it) feeds the global pool before the per-mesh `upload`,
    /// so the upload's failure arm must roll the pool back, and
    /// `upload_scene_mesh_global_only` must check its slot cap before
    /// feeding the pool at all. The per-mesh upload needs a `GpuUploadCtx`,
    /// so these orderings are pinned at source level.
    #[test]
    fn single_mesh_paths_never_leave_slotless_geometry_in_the_global_pool() {
        let source = crate::source_scan::production_text(include_str!("mesh.rs"));
        let body_of = |header: &str| {
            let at = source
                .find(header)
                .unwrap_or_else(|| panic!("`{header}` must still exist"));
            let body = &source[at..];
            &body[..body
                .find("\n    }\n")
                .unwrap_or_else(|| panic!("`{header}` must close at impl indentation"))]
        };
        let accumulate = format!("self.{}(", "accumulate_global_geometry");

        let scene = body_of("pub fn upload_scene_mesh(");
        let mark = scene
            .find(&format!("self.{}()", "global_geometry_mark"))
            .expect("upload_scene_mesh must mark the pool before feeding it");
        let fed = scene.find(&accumulate).expect("upload_scene_mesh feeds the pool");
        let upload = scene.find("self.upload(").expect("upload_scene_mesh uploads");
        let rollback = scene
            .find(&format!("self.{}(mark)", "rollback_global_geometry"))
            .expect("upload_scene_mesh must roll the pool back when upload fails");
        assert!(mark < fed && fed < upload && upload < rollback);

        let global_only = body_of("pub fn upload_scene_mesh_global_only(");
        let cap = global_only
            .find("MAX_MESH_SLOTS as usize")
            .expect("global-only upload checks the slot cap");
        let fed = global_only
            .find(&accumulate)
            .expect("global-only upload feeds the pool");
        assert!(
            cap < fed,
            "the slot-cap bail must precede the global-pool append (#4891)"
        );
    }

    /// 40 chairs sharing one `chair.nif` cache entry: the first
    /// `register_scene_mesh_keyed` (simulated via direct slot
    /// install at refcount 1) is followed by 39 `acquire_cached`
    /// hits that bump the count to 40 without re-uploading. Each
    /// placement's `drop_mesh` decrements once; the 40th finally
    /// frees and returns `true` so the unload path runs `drop_blas`
    /// for that handle exactly once.
    #[test]
    fn shared_cache_hits_bump_refcount_and_only_last_drop_frees() {
        let mut reg = MeshRegistry::new();
        // First placement: ref_count = 1.
        let handle = install_synthetic_slot(&mut reg, "chair.nif", 0, 1);
        assert_eq!(reg.refcount(handle), Some(1));

        // 39 subsequent placements share the cached handle.
        for expected in 2..=40u32 {
            let h = reg
                .acquire_cached("chair.nif", 0)
                .expect("cache hit must return the same handle");
            assert_eq!(h, handle, "shared placements must dedup to one handle");
            assert_eq!(reg.refcount(handle), Some(expected));
        }

        // First 39 drops decrement but DO NOT free. `drop_mesh`
        // returns false so the unload path skips `drop_blas` for
        // these calls — preserving the BLAS for the 40th holder.
        for expected in (1..40u32).rev() {
            assert!(
                !reg.drop_mesh(handle),
                "intermediate drop must not free (refcount > 0)",
            );
            assert_eq!(reg.refcount(handle), Some(expected));
        }

        // 40th drop hits zero. Returns true → unload signals
        // `drop_blas` exactly once. The cache entry is purged so a
        // future `acquire_cached` for the same path can never
        // return this freed handle.
        assert!(reg.drop_mesh(handle), "last drop must free");
        assert_eq!(reg.refcount(handle), None);
        assert_eq!(reg.acquire_cached("chair.nif", 0), None);
    }

    #[test]
    fn batch_drop_preserves_holder_counts_and_purges_cache_once() {
        let mut reg = MeshRegistry::new();
        let chair = install_synthetic_slot(&mut reg, "chair.nif", 0, 1);
        let table = install_synthetic_slot(&mut reg, "table.nif", 0, 2);
        let survivor = install_synthetic_slot(&mut reg, "lamp.nif", 0, 1);

        assert_eq!(reg.drop_meshes(&[table, chair, table]), 2);
        assert_eq!(reg.refcount(chair), None);
        assert_eq!(reg.refcount(table), None);
        assert_eq!(reg.refcount(survivor), Some(1));
        assert_eq!(reg.acquire_cached("chair.nif", 0), None);
        assert_eq!(reg.acquire_cached("table.nif", 0), None);
        assert_eq!(reg.acquire_cached("lamp.nif", 0), Some(survivor));
    }

    /// Multi-mesh NIF (`(path, sub_mesh_index)` pairs): two distinct
    /// sub-meshes get distinct handles even when they share a path.
    /// Pins that the cache key disambiguates sub-meshes correctly.
    #[test]
    fn distinct_sub_mesh_indices_get_distinct_handles() {
        let mut reg = MeshRegistry::new();
        let body = install_synthetic_slot(&mut reg, "corpse.nif", 0, 1);
        let helmet = install_synthetic_slot(&mut reg, "corpse.nif", 1, 1);
        assert_ne!(body, helmet, "different sub_mesh_index → different handle");

        // Acquiring sub_mesh 0 must not affect sub_mesh 1.
        let body2 = reg
            .acquire_cached("corpse.nif", 0)
            .expect("sub_mesh 0 cache hit");
        assert_eq!(body2, body);
        assert_eq!(reg.refcount(body), Some(2));
        assert_eq!(reg.refcount(helmet), Some(1));

        // Drop body twice (initial install + acquire) → freed.
        assert!(!reg.drop_mesh(body));
        assert!(reg.drop_mesh(body));
        assert_eq!(reg.refcount(body), None);
        // Helmet untouched.
        assert_eq!(reg.refcount(helmet), Some(1));
    }

    /// `drop_mesh` past zero is a logged no-op (returns false), not
    /// a panic. Pre-fix `drop_mesh` had no refcount and panicked on
    /// `slot.take()` when called twice on the same handle; the new
    /// path returns false on a 0-refcount probe.
    #[test]
    fn drop_past_zero_is_a_warning_not_a_panic() {
        let mut reg = MeshRegistry::new();
        let handle = install_synthetic_slot(&mut reg, "stub.nif", 0, 1);
        assert!(reg.drop_mesh(handle));
        // Second call: refcount already 0, slot already empty.
        assert!(!reg.drop_mesh(handle));
    }

    /// After the last release, an attempt to `acquire_cached` on
    /// the same key must NOT bump the count back from zero — that
    /// would resurrect a freed handle. The path is treated as a
    /// miss so the caller falls through to a fresh upload. The
    /// purge in `drop_mesh` removes the cache entry, but this also
    /// pins the secondary defence: a stale lookup that races with
    /// the purge still observes refcount == 0 and bails.
    #[test]
    fn stale_cache_lookup_does_not_resurrect_freed_handle() {
        let mut reg = MeshRegistry::new();
        let handle = install_synthetic_slot(&mut reg, "stale.nif", 0, 1);
        assert!(reg.drop_mesh(handle), "last release frees the slot");

        // Re-insert a stale cache entry (simulating a hypothetical
        // race where the cache map outlived the purge). The 0-rc
        // gate must reject it.
        reg.mesh_cache.insert(("stale.nif".to_string(), 0), handle);
        assert_eq!(reg.acquire_cached("stale.nif", 0), None);
        assert_eq!(reg.refcount(handle), None);
    }
}

#[cfg(test)]
mod upload_geometry_guard_tests {
    use super::validate_upload_geometry;

    /// #3406 — a degenerate slice must be rejected by name, before any
    /// Vulkan call. Pre-fix both cases reached `vkCreateBuffer` with
    /// `size == 0` and surfaced as a staging-memory allocation failure.
    #[test]
    fn empty_vertices_or_indices_are_rejected() {
        for (v, i) in [(0usize, 0usize), (0, 36), (24, 0)] {
            let err = validate_upload_geometry(v, i)
                .expect_err("degenerate geometry must not reach vkCreateBuffer");
            let msg = format!("{err}");
            assert!(
                msg.contains("degenerate mesh"),
                "the error must name the real cause, got: {msg}"
            );
            assert!(
                msg.contains("VUID-VkBufferCreateInfo-size-00912"),
                "the error must cite the spec rule it upholds, got: {msg}"
            );
        }
    }

    /// The ordinary case stays a pass-through — the guard must not reject
    /// a one-triangle mesh.
    #[test]
    fn non_empty_geometry_passes() {
        assert!(validate_upload_geometry(3, 3).is_ok());
        assert!(validate_upload_geometry(1, 1).is_ok());
    }

    /// #3402 — `upload_scene_mesh` must run the guard *before*
    /// `accumulate_global_geometry`, not only inside `upload`.
    ///
    /// #3406 stopped a degenerate mesh reaching `vkCreateBuffer`, but on
    /// this path the RT global-geometry pool is fed first, so a zero-index
    /// mesh still pushed its vertices into the SSBO and grew
    /// `ssbo_vertex_count` before the per-mesh upload rejected it —
    /// reserving geometry space no draw would ever reference. A source
    /// check because the real call needs a `GpuUploadCtx` (device, queue,
    /// allocator), which no unit test can build.
    #[test]
    fn upload_scene_mesh_validates_before_touching_the_global_pool() {
        let source = crate::source_scan::production_text(include_str!("mesh.rs"));
        let at = source
            .find("pub fn upload_scene_mesh(")
            .expect("upload_scene_mesh must still exist");
        let body = &source[at..];
        let body = &body[..body
            .find("\n    }\n")
            .expect("upload_scene_mesh must close at impl indentation")];
        let guard = body
            .find("validate_upload_geometry(")
            .expect("upload_scene_mesh must validate its geometry");
        let accumulate = body
            .find("self.accumulate_global_geometry(")
            .expect("upload_scene_mesh must still feed the global pool");
        assert!(
            guard < accumulate,
            "the degenerate-geometry guard must precede the global-pool accumulate, or a zero-index mesh reserves SSBO space it will never draw from (#3402)",
        );
    }
}

/// #3463 — the "Global geometry SSBO rebuild" row in
/// `docs/engine/memory-budget.md` is derived from the two constants below,
/// and the page is cited as authoritative by `/audit-performance`,
/// `/audit-renderer` and `/audit-safety` rather than re-derived. Pin the
/// pair so a constant change cannot silently invalidate a published budget
/// figure — the same drift class as #3117 and the SVGF row (#2679). #4961
/// adds the pool hard caps, which the page's rough-budget rows derive from.
#[cfg(test)]
mod memory_budget_doc_pin_tests {
    use super::{
        Vertex, GEOMETRY_REBUILD_CHUNK_BYTES, GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES,
        INDEX_POOL_HARD_CAP, VERTEX_POOL_HARD_CAP,
    };

    const BUDGET_MD: &str = include_str!("../../../docs/engine/memory-budget.md");

    #[test]
    fn geometry_rebuild_row_matches_the_constants() {
        assert_eq!(
            GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES,
            256 * 1024 * 1024,
            "the documented resumable/atomic gate is 256 MiB",
        );
        assert_eq!(
            GEOMETRY_REBUILD_CHUNK_BYTES,
            64 * 1024 * 1024,
            "the documented retained staging buffer is 64 MiB",
        );

        let section = BUDGET_MD
            .split_once("### Global geometry SSBO rebuild")
            .expect(
                "memory-budget.md must carry a geometry-rebuild row — the resumable path holds TWO full generations and the page's pool rows are single-generation figures (#3463)",
            )
            .1;
        let section = section
            .split_once("\n---")
            .map(|(head, _)| head)
            .unwrap_or(section);

        assert_eq!(
            crate::vulkan::allocator::approaching_oom_line(100),
            80,
            "the documented duplication gate is 80% of the live budget",
        );
        for needle in [
            "GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES",
            "256 MiB",
            "GEOMETRY_REBUILD_CHUNK_BYTES",
            "64 MiB",
            "80%",
            "VK_EXT_memory_budget",
        ] {
            assert!(
                section.contains(needle),
                "the geometry-rebuild budget row must name `{needle}` — it is what bounds \
                 the doubling and the retained staging (#3463)",
            );
        }

        // #4962 — with a `VK_EXT_memory_budget` reading the gate is the 80%
        // headroom line, not a size: on a card with room the doubling reaches
        // twice the pool hard caps, and only a device without a reading is
        // held under 256 MiB. This used to assert the literal `#3443` under a
        // message claiming the gate kept the doubling below 256 MiB — the
        // reverse of the section it pinned. Pin the claim itself.
        for needle in [
            "headroom-bounded, not size-bounded",
            "2× the `VERTEX_POOL_HARD_CAP` + `INDEX_POOL_HARD_CAP`",
        ] {
            assert!(
                section.contains(needle),
                "the section must say \"{needle}\": with a budget reading the doubling is \
                 bounded by the 80% line and can reach twice the pool hard caps, and only \
                 without a reading by 256 MiB — budget arithmetic that assumes 256 MiB \
                 undercounts it (#4962)",
            );
        }
    }

    /// Thousands grouped with a space, the page's convention (`127 536`).
    fn spaced(n: usize) -> String {
        let digits = n.to_string();
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(' ');
            }
            out.push(c);
        }
        out
    }

    /// #7375 — the dead-span credit lets the raw host pools run past the hard caps until the
    /// next compaction; the VRAM rows stay at the caps, so the page names the host-RAM peak
    /// derived here from the same constants `pool_ceiling` uses.
    #[test]
    fn memory_budget_ledgers_the_dead_span_credit_host_peak() {
        use crate::mesh::pool_limits::DEAD_SPAN_CREDIT_PERCENT;
        let extra_vertices = VERTEX_POOL_HARD_CAP / 100 * DEAD_SPAN_CREDIT_PERCENT;
        let extra_indices = INDEX_POOL_HARD_CAP / 100 * DEAD_SPAN_CREDIT_PERCENT;
        let vertex_mb = extra_vertices * std::mem::size_of::<Vertex>() / 1_000_000;
        let index_mb = extra_indices * std::mem::size_of::<u32>() / 1_000_000;
        let row = BUDGET_MD
            .lines()
            .find(|line| line.starts_with("| `DEAD_SPAN_CREDIT_PERCENT`"))
            .expect("memory-budget.md lost its DEAD_SPAN_CREDIT_PERCENT row (#7375)");
        for needle in [
            format!("{DEAD_SPAN_CREDIT_PERCENT} %"),
            format!("~{} MB", vertex_mb + index_mb),
            format!("+{vertex_mb} MB vertices"),
            format!("+{index_mb} MB indices"),
        ] {
            assert!(row.contains(&needle), "the credit row must carry `{needle}`: {row}");
        }
        let (ceiling_vertices, ceiling_indices) = crate::mesh::pool_limits::PoolLimits::DEFAULT.pool_ceiling();
        assert_eq!(ceiling_vertices, VERTEX_POOL_HARD_CAP + extra_vertices, "pool_ceiling is the cap plus the credit");
        assert_eq!(ceiling_indices, INDEX_POOL_HARD_CAP + extra_indices);
    }

    /// #7374 — the TSD-4 reserved patch meshes are permanent residents of the global pools
    /// (Essential, never dropped) and the pass owns a per-frame readback; the page carries both,
    /// derived from the constants `reserve_meshes` and `create_resources` read.
    #[test]
    fn memory_budget_ledgers_the_terrain_patch_pool_and_readback() {
        use crate::shader_constants::{
            TERRAIN_PATCH_COARSE_STEP, TERRAIN_PATCH_COARSE_VERTEX_COUNT, TERRAIN_PATCH_QUADS, TERRAIN_PATCH_READBACK_WORDS,
            TERRAIN_PATCH_SLOTS, TERRAIN_PATCH_VERTEX_COUNT,
        };
        let slots = TERRAIN_PATCH_SLOTS as usize;
        let fine_indices = 6 * (TERRAIN_PATCH_QUADS as usize).pow(2);
        let coarse_quads = (TERRAIN_PATCH_QUADS / TERRAIN_PATCH_COARSE_STEP) as usize;
        let coarse_indices = 6 * coarse_quads.pow(2);
        let vertices = slots * (TERRAIN_PATCH_VERTEX_COUNT + TERRAIN_PATCH_COARSE_VERTEX_COUNT) as usize;
        let indices = slots * (fine_indices + coarse_indices);
        // The exterior pool reserve counts the pool through these (#7433).
        assert_eq!(crate::vulkan::terrain_patch::TERRAIN_PATCH_POOL_VERTICES, vertices);
        assert_eq!(crate::vulkan::terrain_patch::TERRAIN_PATCH_POOL_INDICES, indices);
        let vertex_bytes = vertices * std::mem::size_of::<Vertex>();
        let index_bytes = indices * std::mem::size_of::<u32>();
        let pool = BUDGET_MD
            .lines()
            .find(|line| line.starts_with("| Terrain-patch pool"))
            .expect("memory-budget.md lost its terrain-patch pool row (#7374)");
        for needle in [
            format!("{} fine ({} vertices, {} indices)", slots, spaced(TERRAIN_PATCH_VERTEX_COUNT as usize), spaced(fine_indices)),
            format!("{} coarse ({} vertices, {} indices)", slots, spaced(TERRAIN_PATCH_COARSE_VERTEX_COUNT as usize), spaced(coarse_indices)),
            format!("{} vertices, {} indices", spaced(vertices), spaced(indices)),
            format!("~{:.1} MB", (vertex_bytes + index_bytes) as f64 / 1.0e6),
        ] {
            assert!(pool.contains(&needle), "the patch pool row must carry `{needle}`: {pool}");
        }
        let readback = BUDGET_MD
            .lines()
            .find(|line| line.starts_with("| Terrain-patch readback"))
            .expect("memory-budget.md lost its terrain-patch readback row (#7374)");
        let per_frame = slots * TERRAIN_PATCH_READBACK_WORDS as usize * 4;
        for needle in [
            format!("`TERRAIN_PATCH_READBACK_WORDS` = {}", TERRAIN_PATCH_READBACK_WORDS),
            format!("{} B", spaced(per_frame)),
            format!("**{} B**", spaced(per_frame * 2)),
        ] {
            assert!(readback.contains(&needle), "the readback row must carry `{needle}`: {readback}");
        }
        // The patch BLAS half is unmeasured and says so, under the page's "not yet ledgered" list.
        let not_yet = BUDGET_MD.split_once("### Not yet ledgered").expect("the not-yet-ledgered section").1;
        assert!(
            not_yet.contains("Terrain-patch BLAS set") && not_yet.contains("Neither is measured"),
            "the patch BLAS set and its scratch are listed as known and unmeasured (#7374)"
        );
    }

    /// #4961 — the VRAM Rough Budget rows for the pools and the rebuild had
    /// drifted from the sections they summarise: the pools' peak still read
    /// "~1.66 GB cap" against the hard caps (then ~480 MB), and the rebuild row still
    /// read "+2× projected, ≤ ~512 MB" after the gate became the 80% headroom
    /// line. The pool figure is derived here from the constants.
    #[test]
    fn rough_budget_geometry_rows_match_the_pool_caps() {
        let row = |name: &str| {
            BUDGET_MD
                .lines()
                .find(|line| line.starts_with(&format!("| {name}")))
                .unwrap_or_else(|| panic!("memory-budget.md lost its `{name}` rough-budget row"))
        };
        // Decimal MB, the page's convention: 728 MB + 112 MB.
        let pool_cap_mb = (VERTEX_POOL_HARD_CAP * std::mem::size_of::<Vertex>()
            + INDEX_POOL_HARD_CAP * std::mem::size_of::<u32>())
            / 1_000_000;

        let pools = row("Vertex / index pools");
        assert!(
            pools.contains(&format!("~{pool_cap_mb} MB cap")),
            "the pools row's peak must be one generation at the hard caps, \
             ~{pool_cap_mb} MB (#4961): {pools}",
        );

        let rebuild = row("Global geometry SSBO rebuild");
        for needle in [
            "+1× projected".to_string(),
            format!("~{pool_cap_mb} MB at the pool caps"),
            "80%".to_string(),
            "256 MiB".to_string(),
        ] {
            assert!(
                rebuild.contains(&needle),
                "the rebuild row must carry `{needle}`: one extra generation, bounded by \
                 the 80% headroom line with a budget reading and 256 MiB without (#4961): \
                 {rebuild}",
            );
        }
        assert!(
            !rebuild.contains("2× projected"),
            "the extra resident generation is one projected copy, not two (#4961): {rebuild}",
        );
    }
}
