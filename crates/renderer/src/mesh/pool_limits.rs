//! The geometry pool's ceilings and admission policy: the vertex / index caps, the
//! four admission tiers (`GeometryAdmissionClass`) and the reserves between them
//! (`PoolReserve`, `PoolLimits`), the pure growth check (`check_pool_growth`) and the
//! rebuild-vs-idle decision (`geometry_rebuild_needs_idle`). Split out of `mesh.rs`
//! (#6520); `MeshRegistry` applies this policy, it does not define it.

use anyhow::{bail, Result};

/// Defence-in-depth cap on the global vertex pool size. The pool grows
/// monotonically until `drop_mesh` (refcount → 0) lets `compact_pending_geometry`
/// rewrite it. A correct streaming session sees `pending_vertices` track the
/// resident scene's geometry; a broken cell-unload path leaks placements and
/// grows the pool unbounded.
///
/// The 7 M-vertex / 28 M-index residency ceiling (~840 MB total source
/// geometry) returns `Err` from `upload_scene_mesh` so the caller can skip a
/// placement and continue. It is deliberately the same as the historical soft
/// threshold: each scene mesh also has upload and ray-tracing allocations, so
/// allowing the previous 1.9 GB global-pool ceiling could multiply into
/// enough process memory for Linux to invoke the OOM killer.
///
/// See REN-D2-005 / #1016. Mirrors the `MAX_INDIRECT_DRAWS` defence-in-depth
/// cap (`MAX_INDIRECT_DRAWS`, `vulkan/scene_buffer/constants.rs`) — these are not perf knobs, they are
/// safety guards against unbounded-growth bugs.
pub const VERTEX_POOL_SOFT_CAP: usize = 7_000_000;
pub const VERTEX_POOL_HARD_CAP: usize = VERTEX_POOL_SOFT_CAP;
/// Index pool caps — typical mesh ratio is ~3 indices per vertex, so the
/// caps here track the vertex caps proportionally.
pub const INDEX_POOL_SOFT_CAP: usize = 28_000_000;
pub const INDEX_POOL_HARD_CAP: usize = INDEX_POOL_SOFT_CAP;

/// Default share of each pool kept back from lower tiers, in percent, used
/// until the host sizes the reserve for the real exterior radius
/// ([`MeshRegistry::set_pool_reserve`]). 3% for the ground, 2% for actors:
/// props get 95%, as the first version of the reserve did.
pub const DEFAULT_GROUND_RESERVE_PERCENT: usize = 3;
pub const DEFAULT_ACTOR_RESERVE_PERCENT: usize = 2;

/// How far past the hard caps dropped-but-uncompacted spans may push the raw
/// pools, in percent (#6106). Compaction runs only between streaming batches,
/// so a crossing's unloaded cells stay in the pools while its loads append;
/// admission counts live geometry, and this credit is what lets those loads
/// use the freed room. One or two rows of a radius-12 grid are 4-8% of the
/// resident set; 25% covers several crossings before a compaction.
pub const DEAD_SPAN_CREDIT_PERCENT: usize = 25;

/// Who is asking for pool space. The class decides which ceiling and which
/// refusal latch an upload meets. Priority is ground > actors > props: when
/// the pool is full the horizon's props go first, then people, and the ground
/// and water last.
///
/// Placed props are the pool's bulk (FO4 radius 4: 3.1 M of 6.4 M vertices,
/// plus 2.7 M of distant object LOD), so without tiers the first prop to hit
/// the cap latched admission closed for everyone: at FO4's default radius 12
/// that refused 178 terrain cells, the water planes and the whole LOD terrain
/// ring — a void with no ground or water.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryAdmissionClass {
    /// Terrain, water, terrain LOD: the full cap, the global latch.
    Essential,
    /// Actors (the player and NPC bodies): the cap less the ground's reserve.
    Actor,
    /// Placed statics, object / tree / placement LOD: the cap less the
    /// ground's and the actors' reserves.
    Prop,
    /// Generated `.spt` tree geometry (TREE-GEN-032): the cap less every
    /// higher tier's unused reserve, the props' included, so a tree never
    /// takes room a prop within its bound would need. A refused tree latches
    /// only this tier and is not a scene refusal: its placement draws the
    /// placeholder instead.
    Tree,
}

/// Pool space guaranteed to the higher tiers, in vertices and indices.
/// `ground_*` is what terrain, water and terrain LOD can count on whatever
/// actors and props hold; `actor_*` is the same guarantee for actors against
/// props; `prop_*` is the props' guarantee against generated trees, the bound
/// the host states for the props of the radius it streams (TREE-GEN-032).
/// A tier's own live geometry fills its reserve ([`TierUse`]): lower tiers
/// are held off only the part still unused (#7433).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolReserve {
    pub ground_vertices: usize,
    pub ground_indices: usize,
    pub actor_vertices: usize,
    pub actor_indices: usize,
    pub prop_vertices: usize,
    pub prop_indices: usize,
}

/// Live geometry of the tiers. Dropped spans leave it at the drop, as they
/// leave the admission count (#6106). The three reserved tiers' use sets how
/// much of each reserve lower tiers are held off; the trees' use is what the
/// TREE-GEN-024 cap is tested against (trees hold no reserve).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TierUse {
    pub(crate) ground_vertices: usize,
    pub(crate) ground_indices: usize,
    pub(crate) actor_vertices: usize,
    pub(crate) actor_indices: usize,
    pub(crate) prop_vertices: usize,
    pub(crate) prop_indices: usize,
    pub(crate) tree_vertices: usize,
    pub(crate) tree_indices: usize,
    /// Tree meshes, one per upload: each carries its own BLAS, whose fixed
    /// part [`BlasCharge`] charges per mesh.
    pub(crate) tree_meshes: usize,
}

impl TierUse {
    fn slot(&mut self, class: GeometryAdmissionClass) -> Option<(&mut usize, &mut usize)> {
        match class {
            GeometryAdmissionClass::Essential => {
                Some((&mut self.ground_vertices, &mut self.ground_indices))
            }
            GeometryAdmissionClass::Actor => {
                Some((&mut self.actor_vertices, &mut self.actor_indices))
            }
            GeometryAdmissionClass::Prop => Some((&mut self.prop_vertices, &mut self.prop_indices)),
            GeometryAdmissionClass::Tree => Some((&mut self.tree_vertices, &mut self.tree_indices)),
        }
    }

    pub(crate) fn add(&mut self, class: GeometryAdmissionClass, vertices: usize, indices: usize) {
        if let Some((v, i)) = self.slot(class) {
            *v += vertices;
            *i += indices;
        }
        if class == GeometryAdmissionClass::Tree {
            self.tree_meshes += 1;
        }
    }

    pub(crate) fn release(
        &mut self,
        class: GeometryAdmissionClass,
        vertices: usize,
        indices: usize,
    ) {
        if let Some((v, i)) = self.slot(class) {
            *v = v.saturating_sub(vertices);
            *i = i.saturating_sub(indices);
        }
        if class == GeometryAdmissionClass::Tree {
            self.tree_meshes = self.tree_meshes.saturating_sub(1);
        }
    }

    /// Resident bytes of the generated trees as TREE-GEN-024 counts them:
    /// each tree mesh's span in the shared pools, its own vertex and index
    /// buffers (every tree upload has them: they are its BLAS build input,
    /// so the pool bytes are held twice), and its BLAS as `blas` charges it.
    pub(crate) fn tree_resident_bytes(&self, blas: BlasCharge) -> u64 {
        let geometry =
            self.tree_vertices as u64 * VERTEX_BYTES + self.tree_indices as u64 * INDEX_BYTES;
        2 * geometry + blas.charge(self.tree_meshes, self.tree_indices / 3)
    }
}

const VERTEX_BYTES: u64 = std::mem::size_of::<crate::vertex::Vertex>() as u64;
const INDEX_BYTES: u64 = std::mem::size_of::<u32>() as u64;

/// TREE-GEN-024's cap on resident generated-tree geometry, from the PRD's
/// §8.1 budgets (`docs/prd/speedtree-geometry.md`): at most 1 500 000 pool
/// vertices, and at most 256 MiB of vertex, index and acceleration-structure
/// bytes. A ceiling, not room set aside (TREE-GEN-032): the tree tier's
/// pool ceiling applies as well.
pub const TREE_RESIDENT_VERTEX_CAP: usize = 1_500_000;
pub const TREE_RESIDENT_BYTE_CAP: u64 = 256 * 1024 * 1024;

/// What a tree mesh's BLAS is charged against the TREE-GEN-024 cap before it
/// is built: the device's own `accelerationStructureSize` for a static BLAS,
/// fitted as `fixed + per_triangle × triangles` through two device queries
/// (one triangle, and the PRD's full-variant budget). The queried size is
/// the uncompacted one, which compaction only shrinks. Zero on a device
/// without ray queries: no tree BLAS is ever built there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BlasCharge {
    pub fixed: u64,
    pub per_triangle: f64,
}

impl BlasCharge {
    /// The charge for `meshes` BLAS over `triangles` in all.
    pub(crate) fn charge(self, meshes: usize, triangles: usize) -> u64 {
        self.fixed * meshes as u64 + (self.per_triangle * triangles as f64).ceil() as u64
    }
}

/// Whether a generated tree's geometry is admitted (TREE-GEN-024, 032).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeFit {
    Fits,
    /// The pool has no room: the tree tier's ceiling, or its latch.
    NoRoom,
    /// The resident trees would pass the TREE-GEN-024 cap.
    OverCap,
}

/// The pool ceilings a registry enforces. A field (defaulting to the
/// constants above) so tests can use small numbers instead of allocating
/// millions of vertices.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PoolLimits {
    pub(crate) vertex_hard: usize,
    pub(crate) index_hard: usize,
    pub(crate) reserve: PoolReserve,
}

impl PoolLimits {
    /// The default reserve for ceilings `vertex_hard` / `index_hard`.
    pub(crate) const fn default_reserve(vertex_hard: usize, index_hard: usize) -> PoolReserve {
        PoolReserve {
            ground_vertices: vertex_hard / 100 * DEFAULT_GROUND_RESERVE_PERCENT,
            ground_indices: index_hard / 100 * DEFAULT_GROUND_RESERVE_PERCENT,
            actor_vertices: vertex_hard / 100 * DEFAULT_ACTOR_RESERVE_PERCENT,
            actor_indices: index_hard / 100 * DEFAULT_ACTOR_RESERVE_PERCENT,
            // No stated bound outside an exterior session: trees there (an
            // interior, the loose route) are admitted like props.
            prop_vertices: 0,
            prop_indices: 0,
        }
    }

    /// A limit with the default reserve.
    pub(crate) const fn with_default_reserve(vertex_hard: usize, index_hard: usize) -> Self {
        Self {
            vertex_hard,
            index_hard,
            reserve: Self::default_reserve(vertex_hard, index_hard),
        }
    }

    /// Ceiling on the raw pool lengths, dead spans included: the hard caps plus
    /// [`DEAD_SPAN_CREDIT_PERCENT`]. Admission tests live geometry against
    /// [`Self::for_class`]; this bounds how far dropped-but-uncompacted spans
    /// may push the pools (and a first SSBO build that copies them) past it.
    pub(crate) fn pool_ceiling(self) -> (usize, usize) {
        (
            self.vertex_hard + self.vertex_hard / 100 * DEAD_SPAN_CREDIT_PERCENT,
            self.index_hard + self.index_hard / 100 * DEAD_SPAN_CREDIT_PERCENT,
        )
    }

    pub(crate) const DEFAULT: Self =
        Self::with_default_reserve(VERTEX_POOL_HARD_CAP, INDEX_POOL_HARD_CAP);

    /// Ceilings the whole live pool must stay under for a `class` upload: each
    /// tier below the ground stops short by what the tiers above it have not
    /// yet used of their reserves. `used` is already inside the live pool, so
    /// holding a full reserve back as well charged it twice: at FO3's default
    /// radius the ground was resident and 1.34 M vertices were still held for
    /// it, while 60 distant-LOD quads were refused (#7433).
    pub(crate) fn for_class(self, class: GeometryAdmissionClass, used: TierUse) -> (usize, usize) {
        let unused = |reserve: usize, used: usize| reserve.saturating_sub(used);
        let ground = unused(self.reserve.ground_vertices, used.ground_vertices);
        let ground_i = unused(self.reserve.ground_indices, used.ground_indices);
        let actor = unused(self.reserve.actor_vertices, used.actor_vertices);
        let actor_i = unused(self.reserve.actor_indices, used.actor_indices);
        let prop = unused(self.reserve.prop_vertices, used.prop_vertices);
        let prop_i = unused(self.reserve.prop_indices, used.prop_indices);
        match class {
            GeometryAdmissionClass::Essential => (self.vertex_hard, self.index_hard),
            GeometryAdmissionClass::Actor => (
                self.vertex_hard.saturating_sub(ground),
                self.index_hard.saturating_sub(ground_i),
            ),
            GeometryAdmissionClass::Prop => (
                self.vertex_hard.saturating_sub(ground + actor),
                self.index_hard.saturating_sub(ground_i + actor_i),
            ),
            GeometryAdmissionClass::Tree => (
                self.vertex_hard.saturating_sub(ground + actor + prop),
                self.index_hard.saturating_sub(ground_i + actor_i + prop_i),
            ),
        }
    }
}

/// Fixed duplication ceiling for a global-geometry rebuild on a device
/// without `VK_EXT_memory_budget`: large rebuilds cannot safely keep two SSBO
/// generations alive while allocating the replacement on mid-range GPUs.
/// Above 256 MiB, prefer a one-time device-idle reclamation over a recoverable
/// allocation failure escalating into `VK_ERROR_DEVICE_LOST` (FO4 boundary
/// traversal, #2374). With the extension, [`geometry_rebuild_needs_idle`]
/// measures the headroom instead. EX-07 tracks replacing this safety path
/// with a capacity-managed append/update buffer that remains fully
/// asynchronous.
pub const GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES: u64 = 256 * 1024 * 1024;

/// Per-`advance_geometry_rebuild`-call byte budget for a resumable global
/// geometry SSBO copy (#3298). Chosen conservatively pending live
/// `grid-cross` tuning against real FO4/Skyrim/FNV data — the 1.50 s
/// worst-frame figure this replaces came from one atomic ~600 MiB copy, so
/// this value trades total elapsed time (unchanged) for a bounded
/// per-frame slice of it. Not a `FrameTimeBudget`-style wall-clock deadline:
/// a submitted `vkCmdCopyBuffer` cannot be paused mid-flight, so the unit of
/// pacing here is bytes-per-call, converted to a whole-element count per
/// phase (`Vertex` for the vertex phase, `u32` for the index phase) so
/// every chunk's offset and size stay 4-byte aligned as `vkCmdCopyBuffer`
/// requires.
pub const GEOMETRY_REBUILD_CHUNK_BYTES: usize = 64 * 1024 * 1024;

/// Pure-function check — given the current pool length and the new
/// length after the proposed `extend_from_slice`, decide whether to
/// allow the growth (`Ok(soft_warn_needed)`), or reject it (`Err`).
///
/// Returns `true` in the `Ok` case when the soft cap was crossed by
/// this growth (caller should fire a one-shot warn). Returns `Err`
/// when the hard cap would be exceeded.
///
/// Pulled out of `upload_scene_mesh` so it can be unit-tested with
/// arbitrary cap values without allocating gigabytes of vertex data.
pub(crate) fn check_pool_growth(
    current_len: usize,
    new_len: usize,
    soft_cap: usize,
    hard_cap: usize,
    label: &'static str,
) -> Result<bool> {
    if new_len > hard_cap {
        bail!(
            "{label} pool hard cap exceeded: would grow from {current_len} to {new_len} \
             (cap {hard_cap}). The resident scene is larger than this ceiling, or \
             placements were uploaded without a matching `drop_mesh`. See REN-D2-005 / #1016.",
        );
    }
    let crossed_soft = current_len <= soft_cap && new_len > soft_cap;
    Ok(crossed_soft)
}

/// Whether a rebuild must idle-reclaim the old generation before building the
/// replacement, instead of holding both through a resumable copy.
/// `live_budget` is `(usage, budget)` summed over the DEVICE_LOCAL heaps by
/// `VK_EXT_memory_budget` ([`crate::vulkan::allocator::query_live_memory_budget`]).
///
/// With a live reading, duplication is allowed only while the new
/// generation keeps usage at or under the engine's approaching-OOM line, 80%
/// of the live budget ([`crate::vulkan::allocator::approaching_oom_line`]).
/// The budget is the extension's estimate of what the process can allocate
/// before allocations "may fail or cause performance degradation", which is
/// the spill #2374 / #3443 guard against. `heapUsage` already counts every
/// generation still allocated, the bound one and any awaiting deferred
/// destroy, so the stacked generations of repeated rebuilds (#2374) are
/// refused as usage climbs. The remaining 20% absorbs what streaming
/// allocates during the multi-frame copy. On a 12 GB card an FO4 crossing's
/// ~400 MiB rebuild now streams in chunks instead of idling the device; a
/// small rebuild on a nearly full card now idles where it used to duplicate.
///
/// Without a reading, the fixed [`GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES`]
/// rule applies unchanged. A first build has no old generation to reclaim.
pub(crate) fn geometry_rebuild_needs_idle(
    projected_bytes: u64,
    has_existing_buffers: bool,
    live_budget: Option<(u64, u64)>,
) -> bool {
    if !has_existing_buffers {
        return false;
    }
    match live_budget {
        Some((usage, budget)) => {
            usage.saturating_add(projected_bytes)
                > crate::vulkan::allocator::approaching_oom_line(budget)
        }
        None => projected_bytes >= GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES,
    }
}
