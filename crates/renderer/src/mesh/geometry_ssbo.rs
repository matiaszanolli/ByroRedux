//! Global geometry-SSBO lifecycle for [`MeshRegistry`] (#3451).
//!
//! Split out of `mesh.rs` when that file crossed 2,000 production LOC. It is
//! not a long-function problem — the largest function here is well under the
//! 200-LOC extraction trigger — but a file-cohesion one: `mesh.rs` had grown
//! three independent responsibilities, and this is the self-contained one.
//!
//! What lives here is the state machine that owns the two global vertex/index
//! SSBOs: the generation counter, the hole-compaction planner, the resumable
//! chunked rebuild with its step queue, and the atomic fallback the chunked
//! path degrades to under low headroom. `mesh.rs` keeps `MeshRegistry` proper
//! (handle allocation, per-mesh metadata, refcount/LRU eviction) and the
//! primitive-geometry helpers.
//!
//! The seam is the one the registry already used internally: this module
//! reaches `MeshRegistry`'s private fields directly, which a child module may
//! do, so the extraction moved code without widening any visibility.
//!
//! # The host holds a tail, not a pool (MRS-GEO-001…003)
//!
//! `tail_vertices` / `tail_indices` hold only what was appended since the last
//! flush; everything below `tail_origin_*` lives in the global buffers alone.
//! A rebuild writes a new buffer pair and never reads the old pool from the
//! host: the device-resident ranges are copied buffer to buffer
//! (`vkCmdCopyBuffer`), the tail is uploaded behind them, and the tail is
//! released at the swap. Where the card cannot hold both generations the
//! surviving ranges are read back into the host tail for that rebuild only, the
//! old generation is freed, and the new one is built from the host copy, which
//! is dropped when the build succeeds.

use super::{
    geometry_rebuild_needs_idle, scene_geometry_resident, MeshRegistry,
    GEOMETRY_REBUILD_CHUNK_BYTES, GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES,
};
use crate::deferred_destroy::DEFAULT_COUNTDOWN;
use crate::vertex::Vertex;
use crate::vulkan::allocator::SharedAllocator;
use crate::vulkan::buffer::{extend_from_bytes, AnyBitPattern, GpuBuffer, StagingPool};
use crate::vulkan::GpuUploadCtx;
use anyhow::{bail, Context, Result};
use ash::vk;
use std::collections::VecDeque;
use std::ops::Range;

/// `BYROREDUX_GEOMETRY_REBUILD_READBACK=1` sends every rebuild that has an old
/// generation down the read-back path (MRS-GEO-003), as if the card could not
/// hold both, so the path can be exercised on a device with room (A13).
fn forced_readback() -> bool {
    static FORCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FORCED.get_or_init(|| {
        std::env::var("BYROREDUX_GEOMETRY_REBUILD_READBACK").as_deref() == Ok("1")
    })
}

/// `len` elements moving from position `src` to position `dst`. Which buffer
/// `src` indexes depends on the list the run is in: the bound global buffer
/// (device runs), or the host tail (tail moves).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Run {
    pub(super) src: usize,
    pub(super) dst: usize,
    pub(super) len: usize,
}

/// Append `[src, src + len)` to `runs`, joining it to the last run when both
/// source and destination continue it, so adjacent survivors cost one copy.
fn push_run(runs: &mut Vec<Run>, src: usize, dst: usize, len: usize) {
    if len == 0 {
        return;
    }
    if let Some(last) = runs.last_mut()
        && last.src + last.len == src
        && last.dst + last.len == dst
    {
        last.len += len;
        return;
    }
    runs.push(Run { src, dst, len });
}

/// A computed-but-unpublished geometry compaction (#3372).
///
/// Produced by `compute_compaction_plan`, applied by `commit_compaction_layout`
/// (the host tail) and `apply_compaction_plan` (the meshes' offsets). The
/// chunked rebuild carries one of these for the whole multi-frame copy so the
/// compacted offsets become visible in the same step that binds the compacted
/// buffer.
///
/// The compacted layout is dense and in slot order: the surviving
/// device-resident ranges first, then the survivors that are still in the host
/// tail. That order is checked, not assumed (see `compute_compaction_plan`).
#[derive(Debug, Clone)]
pub(super) struct CompactionPlan {
    /// `(mesh slot index, new global_vertex_offset, new global_index_offset)`
    /// for every scene mesh live at plan time.
    offsets: Vec<(usize, u32, u32)>,
    /// `meshes.len()` at plan time. Slots at or past this index were appended
    /// *after* the plan, so they already carry compacted-layout offsets and
    /// must stay out of raster/TLAS until swap-in — see `is_geometry_resident`.
    mesh_count: usize,
    /// Surviving ranges of the bound global buffers, old position → new, in
    /// destination order. They tile `[0, device_vertices)` /
    /// `[0, device_indices)`.
    vertex_runs: Vec<Run>,
    index_runs: Vec<Run>,
    /// Surviving ranges of the host tail, as positions in the tail (not
    /// global). The destination is the tail's own compacted position.
    vertex_tail_moves: Vec<Run>,
    index_tail_moves: Vec<Run>,
    /// Vertices / indices the compacted layout takes from the device, which is
    /// where the compacted host tail starts.
    device_vertices: usize,
    device_indices: usize,
    /// Vertices / indices the compacted host tail holds.
    tail_vertices: usize,
    tail_indices: usize,
}

impl CompactionPlan {
    /// The pools' size once the plan is applied.
    fn total_vertices(&self) -> usize {
        self.device_vertices + self.tail_vertices
    }

    fn total_indices(&self) -> usize {
        self.device_indices + self.tail_indices
    }
}

/// One bounded unit of a chunked rebuild, executed per `advance` call. The
/// vertex phase runs to completion first, then index — never interleaved
/// (see [`plan_rebuild_steps`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum RebuildStep {
    /// Copy these vertex runs from the bound buffer into the new one: one
    /// `vkCmdCopyBuffer` of several regions, at most one chunk in all.
    DeviceVertices(Vec<Run>),
    /// Upload `tail_vertices[start..end]` to the new buffer.
    HostVertices { start: usize, end: usize },
    DeviceIndices(Vec<Run>),
    HostIndices { start: usize, end: usize },
}

/// The `vkCmdCopyBuffer` regions of `runs`, whose elements are `element` bytes.
fn byte_regions(runs: &[Run], element: usize) -> Vec<vk::BufferCopy> {
    runs.iter()
        .map(|run| vk::BufferCopy {
            src_offset: (run.src * element) as vk::DeviceSize,
            dst_offset: (run.dst * element) as vk::DeviceSize,
            size: (run.len * element) as vk::DeviceSize,
        })
        .collect()
}

/// Cut `len` elements into `[start, end)` pieces of at most `chunk` (and at
/// least one: a chunk smaller than an element must not loop forever).
fn chunk_ranges(len: usize, chunk: usize) -> impl Iterator<Item = Range<usize>> {
    let chunk = chunk.max(1);
    (0..len)
        .step_by(chunk)
        .map(move |start| start..(start + chunk).min(len))
}

/// Make two resources or neither: if `second` fails, `first`'s result is
/// released. The global vertex and index buffers are only meaningful as a pair
/// (#8103), since the RT shutdown on a failed build tests the vertex buffer
/// alone. `shared` is what both makers borrow, one after the other.
fn create_pair<S, T>(
    shared: &mut S,
    first: impl FnOnce(&mut S) -> Result<T>,
    second: impl FnOnce(&mut S) -> Result<T>,
    release: impl FnOnce(T),
) -> Result<(T, T)> {
    let made = first(shared)?;
    match second(shared) {
        Ok(other) => Ok((made, other)),
        Err(error) => {
            release(made);
            Err(error)
        }
    }
}

/// The ordered work of one rebuild. Pure — no Vulkan/`self` access — so the
/// resumable rebuild's sequencing is unit-testable without a live device
/// (#3298), mirroring the `acceleration/predicates.rs` pattern.
///
/// Vertices first, then indices; within each, the device-resident runs, then
/// the host tail. Every step is at most one chunk, so each `advance` call is
/// one bounded `vkCmdCopyBuffer` + fence wait.
fn plan_rebuild_steps(
    vertex_runs: &[Run],
    index_runs: &[Run],
    tail_vertices: usize,
    tail_indices: usize,
    vertex_chunk_elems: usize,
    index_chunk_elems: usize,
) -> VecDeque<RebuildStep> {
    let mut steps = VecDeque::new();
    steps.extend(pack_runs(vertex_runs, vertex_chunk_elems).into_iter().map(RebuildStep::DeviceVertices));
    for piece in chunk_ranges(tail_vertices, vertex_chunk_elems) {
        steps.push_back(RebuildStep::HostVertices { start: piece.start, end: piece.end });
    }
    steps.extend(pack_runs(index_runs, index_chunk_elems).into_iter().map(RebuildStep::DeviceIndices));
    for piece in chunk_ranges(tail_indices, index_chunk_elems) {
        steps.push_back(RebuildStep::HostIndices { start: piece.start, end: piece.end });
    }
    steps
}

/// Pack `runs` into steps of at most `chunk` elements in all, cutting a run
/// where a step fills. The count of steps is the bytes moved over the chunk
/// size, not the number of runs: a compaction that leaves many small
/// survivor runs must not cost a frame, and a fence wait, per run.
fn pack_runs(runs: &[Run], chunk: usize) -> Vec<Vec<Run>> {
    let chunk = chunk.max(1);
    let mut steps = Vec::new();
    let mut step = Vec::new();
    let mut room = chunk;
    for run in runs {
        let mut done = 0;
        while done < run.len {
            let take = (run.len - done).min(room);
            step.push(Run { src: run.src + done, dst: run.dst + done, len: take });
            done += take;
            room -= take;
            if room == 0 {
                steps.push(std::mem::take(&mut step));
                room = chunk;
            }
        }
    }
    if !step.is_empty() {
        steps.push(step);
    }
    steps
}

/// State for an in-flight, multi-frame global geometry SSBO rebuild
/// (#3298). Both destination buffers are allocated empty, at their full
/// target size, when the rebuild starts; `steps` is the queue of bounded
/// copies that fill them.
///
/// The OLD `global_vertex_buffer`/`global_index_buffer` keep serving every
/// draw, completely unmodified, for the whole copy — and are the source of the
/// device-to-device steps. Only `MeshRegistry::advance_geometry_rebuild` swaps
/// them out, and only once the queue is empty. That means two full geometry
/// SSBO generations are resident in device-local memory at once for the
/// rebuild's duration. This is an accepted trade-off (#3298) only while the
/// duplicate fits — [`super::geometry_rebuild_needs_idle`]: under 80% of the
/// live device-local budget after adding it, or under
/// [`super::GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES`] when the driver reports
/// no budget. It smooths a multi-hundred-ms atomic stall into several
/// bounded per-frame chunks, at the cost of a temporarily higher VRAM
/// high-water mark.
///
/// #3443 — when the duplicate does not fit, the caller
/// (`MeshRegistry::rebuild_geometry_ssbo`) never starts one of these at
/// all; the rebuild goes to the atomic idle-reclaim path up front. #3298
/// shipped this state with no condition, which routed around the very
/// case #2374 filed the threshold for: on a 6 GB card an FO4 boundary
/// crossing duplicates ~800-900 MiB, the largest non-texture allocation
/// class, on top of a ~1.7 GB steady state. A duplicate allocation that
/// *succeeds* there and dies later cannot be caught by the `Err` arm.
/// The allocation-failure fallback still exists, and reclaims first.
///
/// (#4090 — this doc comment sits ahead of
/// an unrelated function, with nothing between it and its actual subject
/// after this struct moved into this submodule. Relocated to the struct it
/// documents.)
pub(super) struct GeometryRebuildInProgress {
    pub(super) new_vertex_buffer: GpuBuffer,
    pub(super) new_index_buffer: GpuBuffer,
    /// `pool_vertices()` / `pool_indices()` snapshotted when this rebuild
    /// started — the new buffers hold exactly this much. Streaming can append
    /// more to the tail while this rebuild is still copying (a later boundary
    /// crossing starting before this one finishes); that part is deliberately
    /// left out rather than grown into mid-flight. `advance_geometry_rebuild`
    /// notices the mismatch at completion and leaves `geometry_dirty` set so
    /// the next eligible frame starts a follow-up rebuild for it.
    target_vertex_count: usize,
    target_index_count: usize,
    /// Tail elements this rebuild uploads, and releases at the swap.
    tail_vertex_count: usize,
    tail_index_count: usize,
    steps: VecDeque<RebuildStep>,
    /// Bytes copied buffer to buffer, and uploaded from the host tail, so far.
    device_bytes: u64,
    host_bytes: u64,
}

impl MeshRegistry {
    /// Work out what a compaction would do, without doing any of it.
    ///
    /// Returns `None` when there is nothing to compact — or when the layout is
    /// not one the planner can reproduce on the device (see below).
    ///
    /// #3372 — computing and publishing are now separate. #3298 made
    /// the upload resumable across frames while the old buffer keeps serving
    /// draws, so publishing compacted offsets at plan time left mesh offsets
    /// describing the new layout while the *uncompacted* buffer was still
    /// bound: every draw and every BLAS built in that window read the wrong
    /// byte ranges. Splitting plan from publish lets the chunked path defer
    /// the publish to swap-in, where the offsets and the buffer change
    /// together. Since MRS-GEO-003 the plan also mutates nothing: the read-back
    /// path reads the old buffer *before* the host tail is rearranged, so a
    /// read-back that fails leaves everything as it was.
    fn compute_compaction_plan(&self) -> Option<CompactionPlan> {
        // Fast path: no holes → nothing to compact.
        //
        // #2678 — gated on the explicit `geometry_has_holes` flag, NOT on
        // `meshes.iter().any(|s| s.is_none())`. Dropped slots hold `None`
        // forever (handle stability, #372), so that scan latched true on the
        // first drop of any mesh and left this pass running on every rebuild
        // — re-copying both pools to a byte-identical layout once per cell
        // load, at the ~208 MB typical pool size.
        if !self.geometry_has_holes {
            return None;
        }

        // Every surviving scene mesh's (slot, vertex range, index range), in
        // slot order — the order the compacted layout follows.
        let survivors: Vec<(usize, Range<usize>, Range<usize>)> = self
            .meshes
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                let mesh = slot.as_ref().filter(|mesh| mesh.is_scene_mesh)?;
                let v_start = mesh.global_vertex_offset as usize;
                let i_start = mesh.global_index_offset as usize;
                Some((
                    idx,
                    v_start..v_start + mesh.vertex_count as usize,
                    i_start..i_start + mesh.index_count as usize,
                ))
            })
            .collect();

        // The compacted layout must be reproducible as device-to-device ranges
        // followed by the compacted host tail. That holds when survivors are
        // ascending and disjoint in slot order — uploads append in slot order,
        // compaction preserves it, and sharing hands out an existing handle
        // instead of aliasing a range — and no survivor straddles the tail
        // origin (a mesh is appended whole, and flushes cut between meshes).
        // Checked, not assumed (#4960): no upload path produces anything else
        // today, and a layout that did would otherwise be copied wrong, so it
        // is left uncompacted instead (the holes stay, admission stays
        // honest through the dead-span credit) and said once.
        let (origin_v, origin_i) = (self.tail_origin_vertices, self.tail_origin_indices);
        let ordered = survivors
            .iter()
            .zip(survivors.iter().skip(1))
            .all(|((_, v0, i0), (_, v1, i1))| v0.end <= v1.start && i0.end <= i1.start);
        let whole = |range: &Range<usize>, origin: usize| range.end <= origin || range.start >= origin;
        if !ordered || !survivors.iter().all(|(_, v, i)| whole(v, origin_v) && whole(i, origin_i)) {
            static UNCOMPACTABLE_WARNED: std::sync::Once = std::sync::Once::new();
            UNCOMPACTABLE_WARNED.call_once(|| {
                log::warn!(
                    "Geometry compaction skipped: surviving scene meshes are not ascending and \
                     disjoint in slot order, or one straddles the host tail's origin, so the \
                     compacted layout cannot be copied between device buffers. Their spans stay \
                     as dead weight until a layout that can (#4960, MRS-GEO-002).",
                );
            });
            return None;
        }

        let mut plan = CompactionPlan {
            offsets: Vec::with_capacity(survivors.len()),
            mesh_count: self.meshes.len(),
            vertex_runs: Vec::new(),
            index_runs: Vec::new(),
            vertex_tail_moves: Vec::new(),
            index_tail_moves: Vec::new(),
            device_vertices: 0,
            device_indices: 0,
            tail_vertices: 0,
            tail_indices: 0,
        };
        for (idx, v_range, i_range) in survivors {
            let (v_len, i_len) = (v_range.len(), i_range.len());
            let new_v = plan.device_vertices + plan.tail_vertices;
            let new_i = plan.device_indices + plan.tail_indices;
            plan.offsets.push((idx, new_v as u32, new_i as u32));
            if v_range.end <= origin_v {
                push_run(&mut plan.vertex_runs, v_range.start, new_v, v_len);
                plan.device_vertices += v_len;
            } else {
                push_run(
                    &mut plan.vertex_tail_moves,
                    v_range.start - origin_v,
                    plan.tail_vertices,
                    v_len,
                );
                plan.tail_vertices += v_len;
            }
            if i_range.end <= origin_i {
                push_run(&mut plan.index_runs, i_range.start, new_i, i_len);
                plan.device_indices += i_len;
            } else {
                push_run(
                    &mut plan.index_tail_moves,
                    i_range.start - origin_i,
                    plan.tail_indices,
                    i_len,
                );
                plan.tail_indices += i_len;
            }
        }
        // `new_v` above counts device + tail survivors, which is the compacted
        // offset only while every device survivor precedes every tail survivor
        // — what the ascending check just proved.
        Some(plan)
    }

    /// Rearrange the host tail into the plan's compacted layout, in place: the
    /// tail's survivors move down over its dead ranges (ascending and
    /// disjoint, so each moves to a lower position or stays), the tail is cut
    /// to them, and its origin becomes the device-resident count of the
    /// compacted layout. The meshes' offsets are *not* published here.
    fn commit_compaction_layout(&mut self, plan: &CompactionPlan) {
        for run in &plan.vertex_tail_moves {
            if run.src != run.dst {
                self.tail_vertices.copy_within(run.src..run.src + run.len, run.dst);
            }
        }
        for run in &plan.index_tail_moves {
            if run.src != run.dst {
                self.tail_indices.copy_within(run.src..run.src + run.len, run.dst);
            }
        }
        self.tail_vertices.truncate(plan.tail_vertices);
        self.tail_indices.truncate(plan.tail_indices);
        self.tail_origin_vertices = plan.device_vertices;
        self.tail_origin_indices = plan.device_indices;
        // A cell unload may have taken the pools back below the strict
        // admission limit. Let the next streaming transaction fill reclaimed
        // space instead of carrying a previous scene's saturation forever.
        self.scene_geometry_admission_closed = false;
        self.prop_admission_closed = false;
        self.actor_admission_closed = false;
        self.tree_admission_closed = false;
        // Pools are hole-free again until the next scene-mesh drop.
        self.geometry_has_holes = false;
        self.dead_vertices = 0;
        self.dead_indices = 0;
    }

    /// Plan **and** publish in one step — the pre-#3372 behaviour, retained
    /// for the #2678 compaction tests that assert on the pass in isolation.
    /// Production callers choose their own publish point: synchronous paths
    /// publish immediately, the chunked rebuild defers to swap-in.
    #[cfg(test)]
    pub(super) fn compact_pending_geometry(&mut self) {
        if let Some(plan) = self.compute_compaction_plan() {
            self.commit_compaction_layout(&plan);
            self.apply_compaction_plan(&plan);
        }
    }

    /// Publish a plan's compacted offsets onto the surviving meshes.
    ///
    /// Slots vacated between plan and publish are skipped: `drop_mesh` leaves
    /// `None` behind permanently (#372), and a mesh that died mid-rebuild
    /// simply keeps its span as dead weight in the new buffer until the next
    /// compaction reclaims it.
    fn apply_compaction_plan(&mut self, plan: &CompactionPlan) {
        for &(idx, v_offset, i_offset) in &plan.offsets {
            let Some(slot) = self.meshes.get_mut(idx) else {
                continue;
            };
            let Some(mesh) = slot.as_mut() else { continue };
            mesh.global_vertex_offset = v_offset;
            mesh.global_index_offset = i_offset;
        }
    }

    /// The ranges of the bound global buffers a rebuild carries over: the
    /// plan's surviving runs, or — with no compaction — everything the buffers
    /// hold, in place.
    fn device_runs(&self, plan: Option<&CompactionPlan>) -> (Vec<Run>, Vec<Run>) {
        match plan {
            Some(plan) => (plan.vertex_runs.clone(), plan.index_runs.clone()),
            None => {
                let whole = |len: usize| {
                    if len == 0 {
                        Vec::new()
                    } else {
                        vec![Run { src: 0, dst: 0, len }]
                    }
                };
                (
                    whole(self.tail_origin_vertices),
                    whole(self.tail_origin_indices),
                )
            }
        }
    }

    /// Hand the first `vertices` / `indices` of the host tail to the device
    /// (they have just been copied into the buffers now bound) and release
    /// them: the host keeps only what was appended since.
    fn release_flushed_tail(&mut self, vertices: usize, indices: usize) {
        // Before the bytes go: the census records what it will need.
        self.record_geometry_before_flush(vertices, indices);
        fn release<T>(tail: &mut Vec<T>, flushed: usize) {
            if flushed >= tail.len() {
                // Whole tail: free the allocation, not just the elements.
                *tail = Vec::new();
            } else {
                tail.drain(..flushed);
                tail.shrink_to_fit();
            }
        }
        release(&mut self.tail_vertices, vertices);
        release(&mut self.tail_indices, indices);
        self.tail_origin_vertices += vertices;
        self.tail_origin_indices += indices;
    }

    /// Build the global geometry SSBO from accumulated vertex/index data.
    /// Call once after all scene meshes are loaded.
    ///
    /// The host tail must hold the whole pool (`tail_origin_* == 0`): this
    /// is the first build, or the read-back path's rebuild after it has
    /// brought the survivors back. On success the tail is released.
    ///
    /// Staging-buffer reuse lives on `self.geometry_staging_pool` — lazy-
    /// initialised here on the first call because `MeshRegistry::new()`
    /// runs before the device handle is available. The retained pool
    /// avoids a fresh fire-and-forget staging allocation on every cell
    /// load and frame-loop rebuild. See #242 (StagingPool ship) and
    /// #1055 (consumer-side wiring).
    pub fn build_geometry_ssbo(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        rt_enabled: bool,
    ) -> Result<()> {
        if self.tail_vertices.is_empty() && self.tail_origin_vertices == 0 {
            return Ok(());
        }
        if self.tail_origin_vertices != 0 || self.tail_origin_indices != 0 {
            bail!(
                "global geometry build with {} vertices already on the device: the host no \
                 longer holds them, so only a rebuild can carry them over (MRS-GEO-001)",
                self.tail_origin_vertices,
            );
        }

        self.log_geometry_residency_if_requested();

        let vertex_size =
            (std::mem::size_of::<Vertex>() * self.tail_vertices.len()) as vk::DeviceSize;
        let index_size =
            (std::mem::size_of::<u32>() * self.tail_indices.len()) as vk::DeviceSize;

        if self.geometry_staging_pool.is_none() {
            self.geometry_staging_pool = Some(StagingPool::new(device.clone(), allocator.clone()));
        }

        // Create with STORAGE_BUFFER (RT reflection UV lookups) plus
        // VERTEX_BUFFER / INDEX_BUFFER so the draw loop can bind this
        // single global buffer instead of per-mesh rebinding. See #294.
        // TRANSFER_SRC: the next rebuild copies this buffer's surviving
        // ranges into its replacement (MRS-GEO-002), or reads them back
        // (MRS-GEO-003).
        let ctx = GpuUploadCtx {
            device,
            allocator,
            queue,
            command_pool,
        };
        let rt_usage = if rt_enabled {
            vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
        } else {
            vk::BufferUsageFlags::empty()
        };
        let (vertex_buffer, index_buffer) = create_pair(
            &mut self.geometry_staging_pool,
            |pool| {
                GpuBuffer::create_device_local_buffer(
                    ctx,
                    vertex_size,
                    vk::BufferUsageFlags::STORAGE_BUFFER
                        | vk::BufferUsageFlags::VERTEX_BUFFER
                        | vk::BufferUsageFlags::TRANSFER_SRC
                        | rt_usage,
                    &self.tail_vertices,
                    pool.as_mut(),
                )
            },
            |pool| {
                GpuBuffer::create_device_local_buffer(
                    ctx,
                    index_size,
                    vk::BufferUsageFlags::STORAGE_BUFFER
                        | vk::BufferUsageFlags::INDEX_BUFFER
                        | vk::BufferUsageFlags::TRANSFER_SRC
                        | rt_usage,
                    &self.tail_indices,
                    pool.as_mut(),
                )
            },
            |mut vertex_buffer| vertex_buffer.destroy(device, allocator),
        )?;
        self.global_vertex_buffer = Some(vertex_buffer);
        self.global_index_buffer = Some(index_buffer);
        // #2743 — a fresh vk::Buffer handle pair now backs the global
        // vertex/index SSBO (either this is the first build, or
        // `rebuild_geometry_ssbo` destroyed the old pair above). Bump so
        // any cache keyed on the raw handle (e.g.
        // `SkinComputePipeline::dispatch`'s per-FIF descriptor cache) can
        // tell a same-handle-recycled generation apart from an unchanged
        // buffer.
        self.geometry_generation = self.geometry_generation.wrapping_add(1);

        let (vertices, indices) = (self.tail_vertices.len(), self.tail_indices.len());
        log::info!(
            "Global geometry SSBO: {} vertices ({:.1} KB), {} indices ({:.1} KB)",
            vertices,
            vertex_size as f64 / 1024.0,
            indices,
            index_size as f64 / 1024.0,
        );

        // Track the built size so we can detect when new data arrives, then
        // let the host copy go: the device holds it now (MRS-GEO-001).
        self.ssbo_vertex_count = vertices;
        self.ssbo_index_count = indices;
        self.release_flushed_tail(vertices, indices);
        self.geometry_dirty = false;

        Ok(())
    }

    /// Rebuild the global geometry SSBO after new meshes have been loaded.
    /// Only call when `is_geometry_dirty()` returns true, or every frame
    /// while [`geometry_rebuild_in_progress`](Self::geometry_rebuild_in_progress)
    /// is true (see that method's doc for why the two calls are not the
    /// same gate).
    ///
    /// #3298 — large rebuilds no longer copy the whole buffer atomically.
    /// The common path allocates the replacement vertex/index buffers empty
    /// at their full target size (the OLD pair keeps serving every draw,
    /// untouched) and fills them in bounded chunks via
    /// [`advance_geometry_rebuild`](Self::advance_geometry_rebuild), one
    /// chunk per call, across as many frames as it takes — smoothing what
    /// is a single multi-hundred-ms stall (the FO4 boundary-
    /// crossing 1.50 s worst frame, #2376/EX-06/07) into several bounded
    /// slices. Since MRS-GEO-002 each chunk is a copy from the old buffer
    /// into the new one, or an upload of the host tail; the host no longer
    /// holds the pool the chunks were cut from.
    ///
    /// Two conditions send a rebuild to the original atomic
    /// idle-reclaim-then-build path
    /// ([`Self::rebuild_geometry_ssbo_atomic_fallback`]) instead, which first
    /// reads the surviving ranges back to the host (MRS-GEO-003, Q3):
    ///
    /// 1. An old generation exists and duplicating it does not fit —
    ///    [`geometry_rebuild_needs_idle`] (#2374 / #3443): with a
    ///    `live_budget` reading, the duplicate would take device-local usage
    ///    past 80% of the live budget; without one, the projected size is at
    ///    or above [`GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES`]. This is checked
    ///    **before** allocating, because the hazard is the duplicate
    ///    allocation *succeeding* on a constrained device and escalating to
    ///    `VK_ERROR_DEVICE_LOST` later. `BYROREDUX_GEOMETRY_REBUILD_READBACK=1`
    ///    forces this branch so it can be tested on a card with room.
    /// 2. The up-front allocation for the second (temporarily duplicate)
    ///    generation fails outright. The atomic path then idle-reclaims
    ///    first: the headroom reading was wrong, so it must not hold two
    ///    generations again.
    ///
    /// `live_budget` is the DEVICE_LOCAL `(usage, budget)` from
    /// `VK_EXT_memory_budget`, read fresh by the caller; it only matters when
    /// this call starts a rebuild, not while one is advancing.
    ///
    /// So #2374's device-loss protection is a size-gated route, not merely
    /// a post-hoc `Err` recovery.
    pub fn rebuild_geometry_ssbo(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        rt_enabled: bool,
        live_budget: Option<(u64, u64)>,
    ) -> Result<()> {
        // #3467 — bracket the whole call, resumable chunk included. The chunk
        // is bounded in BYTES, not time, and each one is a synchronous staged
        // copy ending in a fence wait, so "one bounded slice" can still be a
        // dropped frame. Nothing could measure it: there is no GPU timer for
        // it (the copy is submitted on its own one-time command buffer,
        // outside `draw_frame`'s recording, so `gpu_timers` cannot bracket
        // it), and on the CPU side it sat inside `render_one_frame`'s
        // `rof_pre_draw` bracket along with `build_render_data`, material
        // interning and the UI tick. Until `GEOMETRY_REBUILD_CHUNK_BYTES` can
        // be re-picked against a real number, its own doc's "chosen
        // conservatively pending live tuning" has no path to a tuned value.
        let rebuild_t0 = std::time::Instant::now();
        let result = self.rebuild_geometry_ssbo_inner(
            device,
            allocator,
            queue,
            command_pool,
            rt_enabled,
            live_budget,
        );
        self.geometry_rebuild_ns = self
            .geometry_rebuild_ns
            .saturating_add(rebuild_t0.elapsed().as_nanos() as u64);
        result
    }

    /// Nanoseconds spent in [`Self::rebuild_geometry_ssbo`] since the last
    /// call to this, then reset to zero.
    ///
    /// #3467 — accumulates rather than overwrites because the frame driver
    /// may call the rebuild more than once per frame (the dirty-append path
    /// runs after the in-progress advance), and a per-frame reading has to
    /// include both.
    pub fn take_geometry_rebuild_ns(&mut self) -> u64 {
        std::mem::take(&mut self.geometry_rebuild_ns)
    }

    fn rebuild_geometry_ssbo_inner(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        rt_enabled: bool,
        live_budget: Option<(u64, u64)>,
    ) -> Result<()> {
        if self.geometry_rebuild.is_some() {
            return self.advance_geometry_rebuild(device, allocator, queue, command_pool);
        }

        // If any scene meshes were dropped since the last build, work out the
        // compacted layout. Pure appends (no drops) skip this. Only safe to
        // run here, when no rebuild is in flight — a plan made mid-copy would
        // describe ranges the in-flight copy is still reading.
        //
        // #3372 — the survivors' new offsets are *not* published yet. The
        // chunked path below carries the plan on the job and publishes it at
        // swap-in, so mesh offsets never describe a buffer that is not bound.
        // Every path that builds synchronously publishes immediately instead.
        let compaction = self.compute_compaction_plan();
        let (target_vertex_count, target_index_count) = match &compaction {
            Some(plan) => (plan.total_vertices(), plan.total_indices()),
            None => (self.pool_vertices(), self.pool_indices()),
        };

        if target_vertex_count == 0 {
            // Nothing survives: the pools are empty and the bound buffers hold
            // only dead spans. Forget them, so a mesh appended at offset 0 is
            // not taken for resident in the stale buffer, and let the next
            // rebuild start from nothing. `geometry_dirty` stays as it was.
            if let Some(plan) = compaction {
                self.commit_compaction_layout(&plan);
                self.apply_compaction_plan(&plan);
            }
            self.ssbo_vertex_count = 0;
            self.ssbo_index_count = 0;
            self.tail_origin_vertices = 0;
            self.tail_origin_indices = 0;
            return Ok(());
        }

        let vertex_size = (target_vertex_count * std::mem::size_of::<Vertex>()) as vk::DeviceSize;
        let index_size = (target_index_count * std::mem::size_of::<u32>()) as vk::DeviceSize;
        let projected_bytes = vertex_size + index_size;
        let has_existing_buffers =
            self.global_vertex_buffer.is_some() || self.global_index_buffer.is_some();

        // Only meaningful once there's an old generation to duplicate
        // alongside — a first build has nothing to keep serving draws, so
        // it skips the chunked path below entirely and builds synchronously
        // in `rebuild_geometry_ssbo_atomic_fallback`.
        //
        // #3443 — and only while duplicating that generation is *safe*.
        // On a constrained device the second full-size allocation may
        // **succeed** (driver-managed residency / system-memory spill) and
        // then escalate to an unrecoverable `VK_ERROR_DEVICE_LOST` under
        // later pressure — which the `Err` arm below cannot catch, because
        // there is no `Err`. #3298 landed the chunked path with no condition
        // at all. The gate measures the live headroom when the driver
        // reports it and falls back to the fixed 256 MiB ceiling when it
        // cannot; see `geometry_rebuild_needs_idle` for the rule.
        let forced = has_existing_buffers && forced_readback();
        let duplicate_is_safe =
            !forced && !geometry_rebuild_needs_idle(projected_bytes, has_existing_buffers, live_budget);
        let mut reclaim_before_rebuild = has_existing_buffers && !duplicate_is_safe;
        if reclaim_before_rebuild {
            let mib = |bytes: u64| bytes as f64 / (1024.0 * 1024.0);
            if forced {
                log::info!(
                    "Geometry SSBO rebuild ({:.1} MiB): BYROREDUX_GEOMETRY_REBUILD_READBACK=1 — \
                     taking the read-back path instead of holding two generations (MRS-GEO-003)",
                    mib(projected_bytes),
                );
            } else {
                match live_budget {
                    Some((usage, budget)) => log::info!(
                        "Geometry SSBO rebuild ({:.1} MiB) would take device-local usage from \
                         {:.1} to {:.1} MiB, past 80% of the {:.1} MiB live budget — taking the \
                         read-back path instead of holding two generations (#2374 / #3443)",
                        mib(projected_bytes),
                        mib(usage),
                        mib(usage.saturating_add(projected_bytes)),
                        mib(budget),
                    ),
                    None => log::info!(
                        "Geometry SSBO rebuild ({:.1} MiB) is at or above the {} MiB duplication \
                         ceiling (no VK_EXT_memory_budget reading) — taking the read-back path \
                         instead of holding two generations (#2374 / #3443)",
                        mib(projected_bytes),
                        GEOMETRY_REBUILD_IDLE_THRESHOLD_BYTES / (1024 * 1024),
                    ),
                }
            }
        }
        if has_existing_buffers && duplicate_is_safe {
            let rt_usage = if rt_enabled {
                vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR
                    | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
            } else {
                vk::BufferUsageFlags::empty()
            };
            match Self::try_allocate_empty_geometry_buffers(
                device,
                allocator,
                vertex_size,
                index_size,
                rt_usage,
            ) {
                Ok((new_vertex_buffer, new_index_buffer)) => {
                    let (vertex_runs, index_runs) = self.device_runs(compaction.as_ref());
                    // The tail moves into its compacted layout now; the
                    // meshes' offsets follow at swap-in.
                    if let Some(plan) = &compaction {
                        self.commit_compaction_layout(plan);
                    }
                    let steps = plan_rebuild_steps(
                        &vertex_runs,
                        &index_runs,
                        self.tail_vertices.len(),
                        self.tail_indices.len(),
                        GEOMETRY_REBUILD_CHUNK_BYTES / std::mem::size_of::<Vertex>(),
                        GEOMETRY_REBUILD_CHUNK_BYTES / std::mem::size_of::<u32>(),
                    );
                    self.geometry_rebuild = Some(GeometryRebuildInProgress {
                        new_vertex_buffer,
                        new_index_buffer,
                        target_vertex_count,
                        target_index_count,
                        tail_vertex_count: self.tail_vertices.len(),
                        tail_index_count: self.tail_indices.len(),
                        steps,
                        device_bytes: 0,
                        host_bytes: 0,
                    });
                    self.deferred_compaction = compaction;
                    return self.advance_geometry_rebuild(device, allocator, queue, command_pool);
                }
                Err(e) => {
                    log::warn!(
                        "Geometry SSBO rebuild: could not allocate a second full-size \
                         generation ({:.1} MiB) alongside the current one ({e:#}) — \
                         falling back to the read-back path (#2374)",
                        projected_bytes as f64 / (1024.0 * 1024.0),
                    );
                    // The headroom reading said two generations fit and the
                    // driver disagreed: reclaim before allocating again.
                    reclaim_before_rebuild = true;
                }
            }
        }

        self.rebuild_geometry_ssbo_atomic_fallback(
            device,
            allocator,
            queue,
            command_pool,
            rt_enabled,
            reclaim_before_rebuild,
            compaction,
        )
    }

    /// Whether a chunked global geometry SSBO rebuild is currently copying
    /// (#3298). The frame driver must call `rebuild_geometry_ssbo` every
    /// frame while this is true, **regardless** of
    /// `WorldStreamingState::geometry_batch_in_progress` — that gate only
    /// decides whether to *start* a new rebuild once the current streaming
    /// transaction settles; it says nothing about whether one already
    /// running should keep advancing. Gating the advance call on it too
    /// would stall an in-flight copy indefinitely the moment a second
    /// streaming transaction (e.g. another boundary crossing) begins before
    /// the first rebuild's chunks finish.
    pub fn geometry_rebuild_in_progress(&self) -> bool {
        self.geometry_rebuild.is_some()
    }

    /// Allocate the two empty, full-target-size device-local buffers a
    /// chunked rebuild copies into. On partial failure (vertex succeeds,
    /// index doesn't), destroys the vertex buffer before returning — no
    /// half-started state survives into the caller's fallback path.
    fn try_allocate_empty_geometry_buffers(
        device: &ash::Device,
        allocator: &SharedAllocator,
        vertex_size: vk::DeviceSize,
        index_size: vk::DeviceSize,
        rt_usage: vk::BufferUsageFlags,
    ) -> Result<(GpuBuffer, GpuBuffer)> {
        create_pair(
            &mut (),
            |()| {
                GpuBuffer::create_empty_device_local_buffer(
                    device,
                    allocator,
                    vertex_size,
                    vk::BufferUsageFlags::STORAGE_BUFFER
                        | vk::BufferUsageFlags::VERTEX_BUFFER
                        | vk::BufferUsageFlags::TRANSFER_SRC
                        | rt_usage,
                )
            },
            |()| {
                GpuBuffer::create_empty_device_local_buffer(
                    device,
                    allocator,
                    index_size,
                    vk::BufferUsageFlags::STORAGE_BUFFER
                        | vk::BufferUsageFlags::INDEX_BUFFER
                        | vk::BufferUsageFlags::TRANSFER_SRC
                        | rt_usage,
                )
            },
            |mut vertex_buffer| vertex_buffer.destroy(device, allocator),
        )
    }

    /// Run the next bounded step of the in-flight rebuild — one buffer-to-buffer
    /// copy of at most [`GEOMETRY_REBUILD_CHUNK_BYTES`], or one upload of that
    /// much of the host tail — and finish (swap the buffers in, publish the
    /// compaction, release the uploaded tail, bump the generation, clear dirty)
    /// once the queue is empty. No-op if no rebuild is in flight.
    ///
    /// One phase advances per call — vertex fully, then index — never both
    /// in the same call ([`plan_rebuild_steps`] orders the queue). That keeps
    /// each call's chunk bounded to one `vkCmdCopyBuffer` + fence wait against
    /// a single, uniformly-sized element type, rather than juggling a byte
    /// budget shared across two different element sizes. A step that fails is
    /// left at the front of the queue and runs again on the next call.
    fn advance_geometry_rebuild(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
    ) -> Result<()> {
        if self.geometry_staging_pool.is_none() {
            self.geometry_staging_pool = Some(StagingPool::new(device.clone(), allocator.clone()));
        }
        let ctx = GpuUploadCtx {
            device,
            allocator,
            queue,
            command_pool,
        };
        const VERTEX_BYTES: usize = std::mem::size_of::<Vertex>();
        const INDEX_BYTES: usize = std::mem::size_of::<u32>();

        if let Some(job) = self.geometry_rebuild.as_ref()
            && let Some(step) = job.steps.front().cloned()
        {
            // (device bytes, host bytes) this step moves, once it has run.
            let (device_moved, host_moved) = match step {
                RebuildStep::DeviceVertices(runs) => {
                    let old = self
                        .global_vertex_buffer
                        .as_ref()
                        .context("a device copy needs the bound vertex buffer")?;
                    job.new_vertex_buffer.copy_ranges_from(ctx, old, &byte_regions(&runs, VERTEX_BYTES))?;
                    (runs.iter().map(|r| (r.len * VERTEX_BYTES) as u64).sum(), 0)
                }
                RebuildStep::DeviceIndices(runs) => {
                    let old = self
                        .global_index_buffer
                        .as_ref()
                        .context("a device copy needs the bound index buffer")?;
                    job.new_index_buffer.copy_ranges_from(ctx, old, &byte_regions(&runs, INDEX_BYTES))?;
                    (runs.iter().map(|r| (r.len * INDEX_BYTES) as u64).sum(), 0)
                }
                RebuildStep::HostVertices { start, end } => {
                    // The tail's compacted layout starts at the device-resident
                    // count, which is where the new buffer's host part begins.
                    let dst_offset = ((self.tail_origin_vertices + start) * VERTEX_BYTES) as vk::DeviceSize;
                    let bytes = crate::vulkan::buffer::byte_view(&self.tail_vertices[start..end]);
                    job.new_vertex_buffer.copy_bytes_range(
                        ctx,
                        dst_offset,
                        bytes,
                        self.geometry_staging_pool
                            .as_mut()
                            .expect("just initialised above"),
                    )?;
                    (0, bytes.len() as u64)
                }
                RebuildStep::HostIndices { start, end } => {
                    let dst_offset = ((self.tail_origin_indices + start) * INDEX_BYTES) as vk::DeviceSize;
                    let bytes = crate::vulkan::buffer::byte_view(&self.tail_indices[start..end]);
                    job.new_index_buffer.copy_bytes_range(
                        ctx,
                        dst_offset,
                        bytes,
                        self.geometry_staging_pool
                            .as_mut()
                            .expect("just initialised above"),
                    )?;
                    (0, bytes.len() as u64)
                }
            };
            let job = self.geometry_rebuild.as_mut().expect("checked Some above");
            job.steps.pop_front();
            job.device_bytes += device_moved;
            job.host_bytes += host_moved;
        }

        let finished = self
            .geometry_rebuild
            .as_ref()
            .is_some_and(|job| job.steps.is_empty());
        if finished {
            let job = self
                .geometry_rebuild
                .take()
                .expect("finished implies geometry_rebuild is Some");

            let old_vb = self.global_vertex_buffer.take();
            let old_ib = self.global_index_buffer.take();
            if old_vb.is_some() || old_ib.is_some() {
                self.deferred_destroy
                    .push((old_vb, old_ib), DEFAULT_COUNTDOWN);
            }
            // #3372 — publish the compacted offsets in the same step that
            // binds the compacted buffer. Until this line every mesh still
            // described the OLD layout, which is what the old buffer held.
            if let Some(plan) = self.deferred_compaction.take() {
                self.apply_compaction_plan(&plan);
            }

            self.global_vertex_buffer = Some(job.new_vertex_buffer);
            self.global_index_buffer = Some(job.new_index_buffer);
            self.geometry_generation = self.geometry_generation.wrapping_add(1);
            self.ssbo_vertex_count = job.target_vertex_count;
            self.ssbo_index_count = job.target_index_count;
            // The uploaded tail is on the device now; what was appended while
            // the copy ran stays, and waits for the follow-up rebuild.
            self.release_flushed_tail(job.tail_vertex_count, job.tail_index_count);
            self.log_tree_census_if_requested();

            log::info!(
                "Global geometry SSBO rebuild complete: {} vertices ({:.1} KB), {} indices \
                 ({:.1} KB)",
                job.target_vertex_count,
                (job.target_vertex_count * VERTEX_BYTES) as f64 / 1024.0,
                job.target_index_count,
                (job.target_index_count * INDEX_BYTES) as f64 / 1024.0,
            );
            log::info!(
                "geometry rebuild: path=device_copy device_copy_bytes={} host_upload_bytes={} \
                 readback_bytes=0 host_bytes_held=0",
                job.device_bytes,
                job.host_bytes,
            );

            // Only clear dirty if nothing outgrew this rebuild's snapshot
            // while it was copying — see `GeometryRebuildInProgress`'s doc.
            if self.pool_vertices() == job.target_vertex_count
                && self.pool_indices() == job.target_index_count
            {
                self.geometry_dirty = false;
            } else {
                log::info!(
                    "Geometry SSBO: the pools grew during the chunked rebuild \
                     ({} -> {} vertices, {} -> {} indices); leaving dirty for a follow-up \
                     rebuild (#3298)",
                    job.target_vertex_count,
                    self.pool_vertices(),
                    job.target_index_count,
                    self.pool_indices(),
                );
            }
        }

        Ok(())
    }

    /// Read the bound buffers' surviving ranges back into the host tail, so the
    /// pools are whole on the host again and the old generation can be freed
    /// before the replacement is allocated (MRS-GEO-003, Q3).
    ///
    /// `plan` says which ranges survive and where they go; with none, the
    /// buffers' whole contents come back in place. The tail is untouched until
    /// every range has been read, so a failed read leaves the pools exactly as
    /// they were; then the plan's tail layout is committed and the read-back
    /// bytes are placed ahead of it, at origin 0. Returns the bytes read back.
    fn read_back_device_geometry(
        &mut self,
        ctx: GpuUploadCtx,
        plan: Option<&CompactionPlan>,
    ) -> Result<u64> {
        let (vertex_runs, index_runs) = self.device_runs(plan);
        let (device_vertices, device_indices) = match plan {
            Some(plan) => (plan.device_vertices, plan.device_indices),
            None => (self.tail_origin_vertices, self.tail_origin_indices),
        };
        let (tail_vertices, tail_indices) = match plan {
            Some(plan) => (plan.tail_vertices, plan.tail_indices),
            None => (self.tail_vertices.len(), self.tail_indices.len()),
        };
        let mut readback_bytes = 0u64;
        let mut vertices: Vec<Vertex> = Vec::with_capacity(device_vertices + tail_vertices);
        if device_vertices > 0 {
            let source = self
                .global_vertex_buffer
                .as_ref()
                .context("read-back needs the bound vertex buffer")?;
            readback_bytes += read_runs_back(ctx, source, &vertex_runs, &mut vertices)?;
        }
        let mut indices: Vec<u32> = Vec::with_capacity(device_indices + tail_indices);
        if device_indices > 0 {
            let source = self
                .global_index_buffer
                .as_ref()
                .context("read-back needs the bound index buffer")?;
            readback_bytes += read_runs_back(ctx, source, &index_runs, &mut indices)?;
        }
        debug_assert_eq!((vertices.len(), indices.len()), (device_vertices, device_indices));

        if let Some(plan) = plan {
            self.commit_compaction_layout(plan);
        }
        vertices.append(&mut self.tail_vertices);
        indices.append(&mut self.tail_indices);
        self.tail_vertices = vertices;
        self.tail_indices = indices;
        self.tail_origin_vertices = 0;
        self.tail_origin_indices = 0;
        Ok(readback_bytes)
    }

    /// Original atomic rebuild path (pre-#3298): idle-reclaim (or
    /// defer-destroy) the old SSBO, then build the replacement in one
    /// synchronous call. Kept as the fallback when there isn't enough
    /// device-local headroom to hold two full generations at once —
    /// [`Self::rebuild_geometry_ssbo`] tries the chunked path first and only
    /// reaches this when duplicating does not fit, when that allocation
    /// fails, or on any build with no prior generation to keep serving
    /// draws. The caller decides `reclaim_before_rebuild`: `true` in the first
    /// two cases, so the old generation is gone before the new one is
    /// allocated.
    ///
    /// With an old generation, its surviving ranges are read back to the host
    /// first (MRS-GEO-003): the host no longer keeps a copy to build from. The
    /// read-back lives only until the build below succeeds.
    #[allow(clippy::too_many_arguments)] // the rebuild's whole context; see the caller
    fn rebuild_geometry_ssbo_atomic_fallback(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        rt_enabled: bool,
        reclaim_before_rebuild: bool,
        compaction: Option<CompactionPlan>,
    ) -> Result<()> {
        let ctx = GpuUploadCtx {
            device,
            allocator,
            queue,
            command_pool,
        };
        let has_old_generation =
            self.global_vertex_buffer.is_some() || self.global_index_buffer.is_some();
        let readback_bytes = if has_old_generation {
            self.read_back_device_geometry(ctx, compaction.as_ref())?
        } else {
            // No device copy to bring back: the tail is the whole pool, and a
            // plan can only move it.
            if let Some(plan) = &compaction {
                self.commit_compaction_layout(plan);
            }
            0
        };
        // Synchronous path: buffer and offsets change together inside this
        // call, so publish now (#3372).
        if let Some(plan) = &compaction {
            self.apply_compaction_plan(plan);
        }
        let projected_bytes = (self.tail_vertices.len() * std::mem::size_of::<Vertex>()
            + self.tail_indices.len() * std::mem::size_of::<u32>())
            as u64;
        let host_bytes_held = self.host_geometry_pool_bytes();

        // Defer destruction of old SSBOs instead of stalling with
        // device_wait_idle. The old buffers survive for MAX_FRAMES_IN_FLIGHT
        // frames, guaranteeing no in-flight command buffer references them
        // when they're finally destroyed.
        //
        // CRITICAL: this only covers *command-buffer* lifetime. The RT
        // descriptor bindings 8/9 (`GlobalVertices`/`GlobalIndices`) keep
        // naming the OLD `VkBuffer` until something re-points them — they are
        // NOT updated here. `draw_frame` re-points them for the current
        // frame-in-flight every frame (see the `write_geometry_buffers` call
        // right after `tick_deferred_destroy`), so by the time the deferred
        // free below executes (N+MAX_FRAMES_IN_FLIGHT) no descriptor names
        // the old buffer. Re-pointing here instead would be a
        // descriptor-update-while-in-use hazard (the previous frame's set is
        // still bound to an in-flight command buffer; bindings 8/9 are not
        // UPDATE_AFTER_BIND). A prior version of this comment claimed the
        // bindings were "updated in the same frame this is called" — they
        // were not, which caused a device-loss on cell-stream growth (the
        // WATAL §0 hunt).
        if reclaim_before_rebuild {
            log::warn!(
                "Large geometry SSBO rebuild ({:.1} MiB): idling once to reclaim prior \
                 generations before allocating the replacement (#2374)",
                projected_bytes as f64 / (1024.0 * 1024.0),
            );
            // SAFETY: this is the explicit synchronization boundary for the
            // low-headroom fallback. Once it returns, no submitted command
            // buffer or descriptor use can reference the old global or
            // deferred per-mesh buffers, so immediate destruction is legal.
            if let Err(error) = unsafe { device.device_wait_idle() } {
                bail!("device_wait_idle before large geometry rebuild: {error:?}");
            }
            self.drain_deferred_destroy(device, allocator);
            if let Some(mut buffer) = self.global_vertex_buffer.take() {
                buffer.destroy(device, allocator);
            }
            if let Some(mut buffer) = self.global_index_buffer.take() {
                buffer.destroy(device, allocator);
            }
        } else {
            let old_vb = self.global_vertex_buffer.take();
            let old_ib = self.global_index_buffer.take();
            if old_vb.is_some() || old_ib.is_some() {
                self.deferred_destroy
                    .push((old_vb, old_ib), DEFAULT_COUNTDOWN);
            }
        }
        // The host holds the whole pool from here until the build below
        // succeeds, and the bound buffers are gone.
        self.ssbo_vertex_count = 0;
        self.ssbo_index_count = 0;

        log::info!(
            "Rebuilding geometry SSBO: {} vertices",
            self.tail_vertices.len(),
        );

        // Rebuild from all accumulated data. The internal
        // `geometry_staging_pool` (lazy-initialised in `build_geometry_ssbo`
        // on first call, then reused) keeps the staging-buffer churn bounded.
        let (vertices, indices) = (self.tail_vertices.len(), self.tail_indices.len());
        self.build_geometry_ssbo(device, allocator, queue, command_pool, rt_enabled)?;
        log::info!(
            "geometry rebuild: path={} device_copy_bytes=0 host_upload_bytes={} \
             readback_bytes={readback_bytes} host_bytes_held={host_bytes_held}",
            if has_old_generation { "readback" } else { "build" },
            vertices * std::mem::size_of::<Vertex>() + indices * std::mem::size_of::<u32>(),
        );
        Ok(())
    }

    /// Returns true when new meshes have been loaded since the last SSBO
    /// build. The frame loop should call `rebuild_geometry_ssbo` to update.
    pub fn is_geometry_dirty(&self) -> bool {
        self.geometry_dirty
    }

    /// #2743 — monotonic counter bumped every time `global_vertex_buffer` /
    /// `global_index_buffer` get a fresh `vk::Buffer` pair. Fold into any
    /// cache keyed on the raw handle so a same-handle-recycled generation
    /// (destroy-then-immediately-reallocate, e.g. `rebuild_geometry_ssbo`'s
    /// `reclaim_before_rebuild` path) can't false-hit.
    pub fn geometry_generation(&self) -> u64 {
        self.geometry_generation
    }

    /// Whether `handle`'s scene-geometry range exists in the currently bound
    /// global SSBO generation. Streaming appends land in the host tail and
    /// update the mesh offsets immediately, but the renderer may deliberately
    /// batch the GPU rebuild until the cell/LOD transaction settles. Commands
    /// for appended ranges must remain out of raster/TLAS — and the skin
    /// compute chain, which reads `global_vertex_offset` against the bound
    /// buffer and BLAS-builds the result — until then or they index past the
    /// old buffer tail (#5187).
    pub fn is_geometry_resident(&self, handle: u32) -> bool {
        let Some(mesh) = self.get(handle) else {
            return false;
        };
        if !mesh.is_scene_mesh {
            return true;
        }
        if self.global_vertex_buffer.is_none() || self.global_index_buffer.is_none() {
            return false;
        }
        // #3372 — a compaction-bearing rebuild shrinks the pools, so a mesh
        // appended *after* the plan gets a compacted-layout offset that can
        // land inside the still-bound old buffer's extent. The length check
        // below would wave it through to read another mesh's bytes. Slots are
        // never reused (#372), so "index past the plan's snapshot" is an exact
        // test for those latecomers.
        let vertex_end = mesh.global_vertex_offset as usize + mesh.vertex_count as usize;
        let index_end = mesh.global_index_offset as usize + mesh.index_count as usize;
        scene_geometry_resident(
            handle as usize,
            vertex_end,
            index_end,
            self.ssbo_vertex_count,
            self.ssbo_index_count,
            self.deferred_compaction.as_ref().map(|p| p.mesh_count),
        )
    }
}

/// Read `runs` of `source` back, in order, appending to `out` (which they
/// tile from position 0). Each run comes through one reused host-readback
/// buffer of at most [`GEOMETRY_REBUILD_CHUNK_BYTES`], so the transient cost
/// beyond `out` itself is one chunk. Returns the bytes read.
fn read_runs_back<T: AnyBitPattern>(
    ctx: GpuUploadCtx,
    source: &GpuBuffer,
    runs: &[Run],
    out: &mut Vec<T>,
) -> Result<u64> {
    let element = std::mem::size_of::<T>();
    let chunk_elems = (GEOMETRY_REBUILD_CHUNK_BYTES / element).max(1);
    let longest = runs.iter().map(|run| run.len).max().unwrap_or(0).min(chunk_elems);
    if longest == 0 {
        return Ok(0);
    }
    let mut readback = GpuBuffer::create_host_readback(
        ctx.device,
        ctx.allocator,
        (longest * element) as vk::DeviceSize,
        vk::BufferUsageFlags::TRANSFER_DST,
    )?;
    let mut scratch = vec![0u8; longest * element];
    let mut total = 0u64;
    let result = (|| -> Result<()> {
        for run in runs {
            debug_assert_eq!(run.dst, out.len(), "device runs tile the compacted prefix");
            for piece in chunk_ranges(run.len, chunk_elems) {
                let bytes = &mut scratch[..piece.len() * element];
                source.read_range_to_host(
                    ctx,
                    ((run.src + piece.start) * element) as vk::DeviceSize,
                    bytes,
                    &mut readback,
                )?;
                extend_from_bytes(out, bytes);
                total += bytes.len() as u64;
            }
        }
        Ok(())
    })();

    // #8097 — if the submit/wait may still be in flight, don't destroy the
    // readback: freeing it while the GPU writes is a use-after-free. Leak
    // it instead, consistent with `copy_ranges_from` and
    // `create_device_local_buffers_batched`.
    match result {
        Ok(()) => {
            readback.destroy(ctx.device, ctx.allocator);
            Ok(total)
        }
        Err(error) => {
            crate::vulkan::texture::release_after_failed_submit(readback, &error, |mut readback| {
                readback.destroy(ctx.device, ctx.allocator);
            });
            Err::<u64, _>(error)
        }
    }
}

#[cfg(test)]
mod compaction_gate_tests {
    //! Regression tests for #2678 / PERF-D3-02 — `compact_pending_geometry`
    //! must actually skip when nothing has been dropped since the last pass.
    //!
    //! The bug was invisible in output: the old gate
    //! (`meshes.iter().any(|s| s.is_none())`) latched true on the first drop
    //! and never cleared, so every later rebuild re-ran a full compaction
    //! that produced a *byte-identical* layout. Correct pixels, redundant
    //! multi-hundred-MB copy per cell load.
    //!
    //! Comparing pool CONTENTS therefore cannot detect the regression — a
    //! redundant pass and a skipped pass agree on every element. These tests
    //! observes the allocation instead, back when every pass installed
    //! freshly built `Vec`s. Since `7e9da5dcc` compacts in place, a pass over
    //! a hole-free layout moves nothing and leaves `as_ptr()` where it was
    //! (#4960), so the pointer no longer shows whether the pass ran. The core
    //! pin observes the plan instead: `compute_compaction_plan` returns
    //! `None` iff it skipped.
    use super::super::*;

    /// Upload two scene meshes through the device-free global-only path.
    fn two_scene_meshes(reg: &mut MeshRegistry) -> (u32, u32) {
        let (tv, ti) = triangle_vertices([1.0, 0.0, 0.0]);
        let (qv, qi) = quad_vertices();
        let a = reg.upload_scene_mesh_global_only(&tv, &ti).unwrap();
        let b = reg.upload_scene_mesh_global_only(&qv, &qi).unwrap();
        (a, b)
    }

    /// The core pin: a second compaction with no intervening drop must not
    /// touch the pools. This re-copied both of them.
    #[test]
    fn repeat_compaction_without_a_new_drop_does_not_recopy() {
        let mut reg = MeshRegistry::new();
        let (a, _b) = two_scene_meshes(&mut reg);

        assert!(reg.drop_mesh(a), "refcount 1 → drop frees the mesh");
        assert!(
            reg.geometry_has_holes,
            "dropping a scene mesh strands its span in the pending pools"
        );

        // First pass: real work, so the pools are rebuilt.
        reg.compact_pending_geometry();
        assert!(
            !reg.geometry_has_holes,
            "compaction must clear the flag it consumed"
        );
        assert!(
            !reg.tail_vertices.is_empty(),
            "survivor geometry remains"
        );

        // Second pass with nothing dropped in between: must not run. A pointer
        // check cannot see this any more — the in-place pass it would run
        // moves nothing on a hole-free layout (see the module doc).
        assert!(
            reg.compute_compaction_plan().is_none(),
            "a compaction with nothing to compact ran anyway — the #2678 \
             redundant full-pool pass is back"
        );
    }

    /// The flag must not be derivable from the slot table: after a drop AND a
    /// compaction the `meshes` vec still contains a permanent `None`, which is
    /// precisely what made the old scan latch.
    #[test]
    fn dead_slots_persist_after_compaction_so_the_slot_scan_cannot_gate_it() {
        let mut reg = MeshRegistry::new();
        let (a, _b) = two_scene_meshes(&mut reg);
        assert!(reg.drop_mesh(a));
        reg.compact_pending_geometry();

        assert!(
            reg.meshes.iter().any(|slot| slot.is_none()),
            "dropped slots are None forever (handle stability, #372)"
        );
        assert!(
            !reg.geometry_has_holes,
            "…so the slot scan and the real hole state disagree — gating on \
             the scan is what made compaction unconditional"
        );
    }

    /// A fresh scene-mesh drop re-arms the gate.
    #[test]
    fn a_later_drop_rearms_compaction() {
        let mut reg = MeshRegistry::new();
        let (a, b) = two_scene_meshes(&mut reg);
        assert!(reg.drop_mesh(a));
        reg.compact_pending_geometry();
        assert!(!reg.geometry_has_holes);

        assert!(reg.drop_mesh(b), "second scene mesh dropped");
        assert!(
            reg.geometry_has_holes,
            "a new drop must re-arm the pass, or its span leaks in the pools"
        );
    }

    /// Appends alone must never arm compaction — `geometry_dirty` covers the
    /// rebuild trigger, and conflating the two is what the separate flag
    /// avoids.
    #[test]
    fn pure_appends_do_not_arm_compaction() {
        let mut reg = MeshRegistry::new();
        two_scene_meshes(&mut reg);
        assert!(
            !reg.geometry_has_holes,
            "uploads create no holes; only drops do"
        );
    }
}

#[cfg(test)]
mod read_back_release_tests {
    //! #8097 — `read_runs_back` must not destroy the host readback buffer
    //! when the one-time copy submit/wait may still be in flight: freeing it
    //! while the GPU writes is a use-after-free. It must leak (forget) the
    //! buffer instead, like `copy_ranges_from` and
    //! `create_device_local_buffers_batched`. This cannot be exercised at run
    //! time (it needs an OS-level submit/wait failure), so the production
    //! source is scanned instead.
    use crate::source_scan::production_text;

    #[test]
    fn read_runs_back_releases_readback_after_in_flight_failure() {
        let production = production_text(include_str!("geometry_ssbo.rs"));
        let at = production
            .find("fn read_runs_back<T: AnyBitPattern>(")
            .expect("read_runs_back");
        let body = &production[at..];
        // #8097 — the submit/failure path must route through
        // release_after_failed_submit, which forgets the readback when the
        // copy may be in flight and destroys it otherwise.
        assert!(
            body.contains("release_after_failed_submit(readback, &error"),
            "read_runs_back must route failures through release_after_failed_submit"
        );
        // The old bug: a bare `readback.destroy(...)` reached regardless of the
        // error, i.e. `})` immediately followed by `readback.destroy(`.
        assert!(
            !body.contains("})\n    readback.destroy("),
            "readback.destroy must not follow the closure unconditionally"
        );
    }
}

#[cfg(test)]
mod deferred_compaction_tests {
    //! Regression tests for #3372 — a compaction whose upload is resumable
    //! must not publish its offsets while the *uncompacted* buffer is still
    //! bound.
    //!
    //! `rebuild_geometry_ssbo` compacted (rewriting every survivor's
    //! `global_vertex_offset`/`global_index_offset`) and then handed the
    //! upload to a multi-frame state machine that leaves the old buffer
    //! serving every draw. For the 2..~15 frames in between, mesh offsets
    //! described the compacted layout while the bound buffer held the
    //! uncompacted bytes — so raster and every BLAS built in the window read
    //! another mesh's triangles. `is_geometry_resident` could not catch it: it
    //! compares the new (smaller) offsets against the old (larger) counts and
    //! answers `true` for everything.
    //!
    //! These tests exercise the CPU-side bookkeeping only; no Vulkan device is
    //! involved, which is exactly why the bug was invisible to the suite
    //! before.
    use super::super::*;

    fn three_scene_meshes(reg: &mut MeshRegistry) -> (u32, u32, u32) {
        let (tv, ti) = triangle_vertices([1.0, 0.0, 0.0]);
        let (qv, qi) = quad_vertices();
        let (tv2, ti2) = triangle_vertices([0.0, 1.0, 0.0]);
        let a = reg.upload_scene_mesh_global_only(&tv, &ti).unwrap();
        let b = reg.upload_scene_mesh_global_only(&qv, &qi).unwrap();
        let c = reg.upload_scene_mesh_global_only(&tv2, &ti2).unwrap();
        (a, b, c)
    }

    /// The core pin: planning changes nothing — the pools stay as they are and
    /// every survivor's offset keeps describing the OLD layout, so offsets stay
    /// in step with the still-bound old buffer.
    #[test]
    fn planning_compaction_does_not_publish_offsets() {
        let mut reg = MeshRegistry::new();
        let (a, _b, c) = three_scene_meshes(&mut reg);

        let c_v_before = reg.get(c).unwrap().global_vertex_offset;
        let c_i_before = reg.get(c).unwrap().global_index_offset;
        assert!(reg.drop_mesh(a), "refcount 1 → drop frees the mesh");

        let pools_before = (reg.tail_vertices.len(), reg.tail_indices.len());
        let plan = reg
            .compute_compaction_plan()
            .expect("a dropped scene mesh leaves a hole to compact");
        assert_eq!(
            (reg.tail_vertices.len(), reg.tail_indices.len()),
            pools_before,
            "planning rearranged the host tail: a read-back that fails after it would leave \
             the tail compacted under offsets that still describe the old layout (MRS-GEO-003)"
        );

        assert_eq!(
            reg.get(c).unwrap().global_vertex_offset,
            c_v_before,
            "planning published a compacted vertex offset while the \
             uncompacted buffer is still bound (#3372)"
        );
        assert_eq!(
            reg.get(c).unwrap().global_index_offset,
            c_i_before,
            "planning published a compacted index offset while the \
             uncompacted buffer is still bound (#3372)"
        );

        // ...and the plan really did carry a *different* (smaller) offset,
        // otherwise this test would pass vacuously.
        let (_idx, planned_v, _planned_i) = plan
            .offsets
            .iter()
            .copied()
            .find(|&(idx, _, _)| idx == c as usize)
            .expect("survivor must appear in the plan");
        assert!(
            planned_v < c_v_before,
            "compaction should move the survivor down; got {planned_v} vs {c_v_before}"
        );
    }

    /// Each survivor's (vertex bytes, indices), read at its current offsets.
    fn survivor_payload(reg: &MeshRegistry, handle: u32) -> (Vec<u8>, Vec<u32>) {
        let mesh = reg.get(handle).unwrap();
        let v = mesh.global_vertex_offset as usize;
        let i = mesh.global_index_offset as usize;
        (
            vertex_slice_bytes(&reg.tail_vertices[v..v + mesh.vertex_count as usize]).to_vec(),
            reg.tail_indices[i..i + mesh.index_count as usize].to_vec(),
        )
    }

    /// The in-place compaction (ascending, disjoint survivors — the layout
    /// uploads produce) moves every survivor's bytes to exactly the offsets
    /// the plan publishes, and the pools end at the survivors' total.
    #[test]
    fn in_place_compaction_moves_each_survivor_with_its_bytes() {
        let mut reg = MeshRegistry::new();
        let (a, b, c) = three_scene_meshes(&mut reg);
        let (qv, qi) = quad_vertices();
        let d = reg.upload_scene_mesh_global_only(&qv, &qi).unwrap();
        let expected: Vec<_> = [b, d]
            .iter()
            .map(|&h| (h, survivor_payload(&reg, h)))
            .collect();
        assert!(
            reg.drop_mesh(a) && reg.drop_mesh(c),
            "holes at the front and the middle"
        );
        // #4960 — the allocating fallback yields the same pools and offsets,
        // so every payload check below passes on either branch. Only the
        // allocation tells them apart: the in-place move never reallocates.
        let (v_ptr, i_ptr) = (reg.tail_vertices.as_ptr(), reg.tail_indices.as_ptr());

        let plan = reg.compute_compaction_plan().expect("drops leave holes");
        reg.commit_compaction_layout(&plan);
        reg.apply_compaction_plan(&plan);

        assert_eq!(
            reg.tail_vertices.as_ptr(),
            v_ptr,
            "an upload-order layout reallocated the vertex pool — compaction took the \
             allocating fallback, bringing back its 150-210 ms first-touch stall (#4960)"
        );
        assert_eq!(
            reg.tail_indices.as_ptr(),
            i_ptr,
            "an upload-order layout reallocated the index pool (#4960)"
        );
        for (handle, payload) in &expected {
            assert_eq!(
                &survivor_payload(&reg, *handle),
                payload,
                "mesh {handle} lost its bytes"
            );
        }
        let (v_total, i_total) = expected.iter().fold((0, 0), |(v, i), (h, _)| {
            let mesh = reg.get(*h).unwrap();
            (
                v + mesh.vertex_count as usize,
                i + mesh.index_count as usize,
            )
        });
        assert_eq!(reg.tail_vertices.len(), v_total);
        assert_eq!(reg.tail_indices.len(), i_total);
        assert_eq!(
            reg.get(b).unwrap().global_vertex_offset,
            0,
            "first survivor moves to 0"
        );
    }

    /// A layout whose slot order is not offset order cannot be copied between
    /// device buffers (a later slot's range would land before an earlier
    /// one's), so it is left uncompacted — pools, offsets and the hole flag
    /// all untouched — rather than copied wrong.
    #[test]
    fn an_out_of_order_layout_is_left_uncompacted() {
        let mut reg = MeshRegistry::new();
        let (a, b, c) = three_scene_meshes(&mut reg);
        let before_a = survivor_payload(&reg, a);
        let before_b = survivor_payload(&reg, b);
        // Rebuild the pools as [b, a, c] and point the slots at them, so
        // slot a (lower) now owns the range after slot b's.
        let (av, bv) = (
            reg.get(a).unwrap().vertex_count,
            reg.get(b).unwrap().vertex_count,
        );
        let (ai, bi) = (
            reg.get(a).unwrap().index_count,
            reg.get(b).unwrap().index_count,
        );
        let (cv0, ci0) = (
            reg.get(c).unwrap().global_vertex_offset as usize,
            reg.get(c).unwrap().global_index_offset as usize,
        );
        let mut vertices = reg.tail_vertices[av as usize..(av + bv) as usize].to_vec();
        vertices.extend_from_slice(&reg.tail_vertices[..av as usize]);
        vertices.extend_from_slice(&reg.tail_vertices[cv0..]);
        let mut indices = reg.tail_indices[ai as usize..(ai + bi) as usize].to_vec();
        indices.extend_from_slice(&reg.tail_indices[..ai as usize]);
        indices.extend_from_slice(&reg.tail_indices[ci0..]);
        reg.tail_vertices = vertices;
        reg.tail_indices = indices;
        for (handle, v, i) in [(b, 0, 0), (a, bv, bi)] {
            let mesh = reg.meshes[handle as usize].as_mut().unwrap();
            mesh.global_vertex_offset = v;
            mesh.global_index_offset = i;
        }
        assert_eq!(survivor_payload(&reg, a), before_a);
        assert_eq!(survivor_payload(&reg, b), before_b);
        assert!(reg.drop_mesh(c));

        assert!(
            reg.compute_compaction_plan().is_none(),
            "a layout the device copy cannot reproduce must not be planned"
        );
        assert!(reg.geometry_has_holes, "the hole is still there to reclaim");
        assert_eq!(survivor_payload(&reg, a), before_a);
        assert_eq!(survivor_payload(&reg, b), before_b);
    }

    /// Publishing is what moves the offsets — and it moves them to exactly
    /// what the plan computed.
    #[test]
    fn applying_the_plan_publishes_the_compacted_offsets() {
        let mut reg = MeshRegistry::new();
        let (a, _b, c) = three_scene_meshes(&mut reg);
        assert!(reg.drop_mesh(a));

        let plan = reg.compute_compaction_plan().unwrap();
        let (_idx, planned_v, planned_i) = plan
            .offsets
            .iter()
            .copied()
            .find(|&(idx, _, _)| idx == c as usize)
            .unwrap();

        reg.apply_compaction_plan(&plan);

        assert_eq!(reg.get(c).unwrap().global_vertex_offset, planned_v);
        assert_eq!(reg.get(c).unwrap().global_index_offset, planned_i);
    }

    /// A slot vacated between plan and publish must be skipped, not panic and
    /// not resurrect: `drop_mesh` leaves `None` behind permanently (#372).
    #[test]
    fn publishing_skips_meshes_dropped_between_plan_and_swap_in() {
        let mut reg = MeshRegistry::new();
        let (a, b, _c) = three_scene_meshes(&mut reg);
        assert!(reg.drop_mesh(a));

        let plan = reg.compute_compaction_plan().unwrap();
        assert!(reg.drop_mesh(b), "b dies mid-rebuild");

        reg.apply_compaction_plan(&plan);

        assert!(reg.get(b).is_none(), "a dropped slot stays empty");
    }

    /// The plan-and-publish wrapper still behaves exactly as the pre-#3372
    /// single-step compaction did — the synchronous paths depend on it.
    #[test]
    fn the_wrapper_still_compacts_and_publishes_in_one_step() {
        let mut reg = MeshRegistry::new();
        let (a, _b, c) = three_scene_meshes(&mut reg);
        let c_v_before = reg.get(c).unwrap().global_vertex_offset;
        assert!(reg.drop_mesh(a));

        reg.compact_pending_geometry();

        assert!(
            reg.get(c).unwrap().global_vertex_offset < c_v_before,
            "the synchronous wrapper must publish immediately"
        );
        assert!(!reg.geometry_has_holes);
    }

    /// Nothing dropped → no plan, and no offset churn.
    #[test]
    fn no_holes_yields_no_plan() {
        let mut reg = MeshRegistry::new();
        three_scene_meshes(&mut reg);
        assert!(
            reg.compute_compaction_plan().is_none(),
            "uploads create no holes; only drops do (#2678)"
        );
    }

    /// A mesh appended *after* the plan carries a compacted-layout offset
    /// while the old buffer is still bound, so it must be held out of
    /// raster/TLAS until swap-in — the length check alone would wave it
    /// through into another mesh's bytes.
    #[test]
    fn a_mesh_appended_after_the_plan_is_not_resident_mid_rebuild() {
        let mut reg = MeshRegistry::new();
        let (a, _b, c) = three_scene_meshes(&mut reg);
        assert!(reg.drop_mesh(a));

        let plan = reg.compute_compaction_plan().unwrap();
        let mesh_count_at_plan = plan.mesh_count;
        // The chunked path moves the tail into the compacted layout when it
        // starts, so a latecomer is appended behind the compacted pools.
        reg.commit_compaction_layout(&plan);

        // Stand in for the in-flight chunked rebuild: old buffer still bound,
        // old counts still published, plan not yet applied.
        reg.ssbo_vertex_count = 10_000;
        reg.ssbo_index_count = 10_000;
        reg.deferred_compaction = Some(plan);

        let (lv, li) = triangle_vertices([0.0, 0.0, 1.0]);
        let late = reg.upload_scene_mesh_global_only(&lv, &li).unwrap();
        assert!(
            late as usize >= mesh_count_at_plan,
            "the latecomer must land past the plan's snapshot"
        );

        // Asserted through the pure predicate, not `is_geometry_resident`: a
        // device-free registry has no bound buffer, so the wrapper rejects on
        // that first and would pass this vacuously with the gate deleted.
        let lm = reg.get(late).unwrap();
        let late_v_end = lm.global_vertex_offset as usize + lm.vertex_count as usize;
        let late_i_end = lm.global_index_offset as usize + lm.index_count as usize;
        assert!(
            late_v_end <= 10_000 && late_i_end <= 10_000,
            "precondition: the latecomer's compacted offsets land INSIDE the \
             old buffer's extent, which is what makes the extent check unsafe"
        );
        assert!(
            !scene_geometry_resident(
                late as usize,
                late_v_end,
                late_i_end,
                10_000,
                10_000,
                Some(mesh_count_at_plan),
            ),
            "a mesh appended after the plan reads compacted coordinates out of \
             the uncompacted bound buffer — it must not be resident (#3372)"
        );
        // The survivor half is asserted through the pure predicate: a
        // device-free registry has no bound buffer, and `is_geometry_resident`
        // rejects on that first. What matters is that the #3372 gate does not
        // over-reach and blank the whole scene for the window.
        let cm = reg.get(c).unwrap();
        assert!(
            scene_geometry_resident(
                c as usize,
                cm.global_vertex_offset as usize + cm.vertex_count as usize,
                cm.global_index_offset as usize + cm.index_count as usize,
                10_000,
                10_000,
                Some(mesh_count_at_plan),
            ),
            "a survivor still on OLD offsets matches the bound old buffer and \
             must keep rendering — the gate must not blank the scene"
        );
    }

    /// The gate is scoped to the deferred window: with nothing deferred, a
    /// latecomer is judged purely on extent, exactly as before #3372.
    #[test]
    fn the_gate_is_inert_when_no_compaction_is_deferred() {
        assert!(
            scene_geometry_resident(99, 10, 10, 10_000, 10_000, None),
            "no deferred plan → plain extent check"
        );
        assert!(
            !scene_geometry_resident(99, 20_000, 10, 10_000, 10_000, None),
            "extent check still rejects a range past the bound tail"
        );
    }
}

#[cfg(test)]
mod geometry_rebuild_step_tests {
    //! Pure-logic regression tests for #3298's resumable geometry SSBO
    //! rebuild sequencing (`plan_rebuild_steps`). No Vulkan device is
    //! exercised — the actual copy/allocation path is validated live via
    //! `docs/smoke-tests/m-exteriors.sh boundary` (`grid-cross`), per this
    //! project's convention for GPU-touching code. These tests pin the step
    //! queue against hand-picked run/tail/chunk-size combinations instead.
    use super::*;

    fn run(src: usize, dst: usize, len: usize) -> Run {
        Run { src, dst, len }
    }

    /// Vertices before indices, and within each the device-resident runs
    /// before the host tail — the documented "vertex phase runs to completion
    /// first" ordering.
    #[test]
    fn vertices_then_indices_and_device_before_host() {
        let steps = plan_rebuild_steps(&[run(0, 0, 30)], &[run(0, 0, 60)], 20, 10, 100, 100);
        assert_eq!(
            Vec::from(steps),
            [
                RebuildStep::DeviceVertices(vec![run(0, 0, 30)]),
                RebuildStep::HostVertices { start: 0, end: 20 },
                RebuildStep::DeviceIndices(vec![run(0, 0, 60)]),
                RebuildStep::HostIndices { start: 0, end: 10 },
            ]
        );
    }

    /// A run longer than a chunk is cut into chunk-sized steps whose last one
    /// clamps to the run's end, with source and destination advancing together.
    #[test]
    fn a_long_run_is_cut_into_bounded_steps() {
        let steps = plan_rebuild_steps(&[run(100, 40, 90)], &[], 0, 0, 40, 40);
        assert_eq!(
            Vec::from(steps),
            [
                RebuildStep::DeviceVertices(vec![run(100, 40, 40)]),
                RebuildStep::DeviceVertices(vec![run(140, 80, 40)]),
                RebuildStep::DeviceVertices(vec![run(180, 120, 10)]),
            ],
            "80 + 40 overruns the 90-vertex run; the last piece must clamp to exactly 90"
        );
    }

    /// A compaction's survivors are several runs; each keeps its own
    /// destination and they share steps while a step has room, and the host
    /// tail is cut into chunks behind them.
    #[test]
    fn compacted_runs_keep_their_destinations_and_the_tail_is_chunked() {
        let steps = plan_rebuild_steps(&[run(10, 0, 5), run(40, 5, 5)], &[], 7, 0, 4, 4);
        assert_eq!(
            Vec::from(steps),
            [
                RebuildStep::DeviceVertices(vec![run(10, 0, 4)]),
                RebuildStep::DeviceVertices(vec![run(14, 4, 1), run(40, 5, 3)]),
                RebuildStep::DeviceVertices(vec![run(43, 8, 2)]),
                RebuildStep::HostVertices { start: 0, end: 4 },
                RebuildStep::HostVertices { start: 4, end: 7 },
            ]
        );
    }

    /// Every element of the target is covered exactly once: the device steps
    /// plus the tail steps account for the whole pool, with no gap and no
    /// overlap, whatever the chunk size.
    #[test]
    fn the_steps_cover_the_target_exactly_once() {
        let runs = [run(0, 0, 13), run(20, 13, 9)];
        for chunk in [1, 2, 5, 13, 100] {
            let mut covered = vec![0u8; 22 + 6];
            for step in plan_rebuild_steps(&runs, &[], 6, 0, chunk, chunk) {
                match step {
                    RebuildStep::DeviceVertices(runs) => {
                        for Run { dst, len, .. } in runs {
                            covered[dst..dst + len].iter_mut().for_each(|c| *c += 1)
                        }
                    }
                    RebuildStep::HostVertices { start, end } => {
                        covered[22 + start..22 + end].iter_mut().for_each(|c| *c += 1)
                    }
                    other => panic!("no index work was asked for: {other:?}"),
                }
            }
            assert!(covered.iter().all(|&c| c == 1), "chunk {chunk}: {covered:?}");
        }
    }

    /// A compaction that leaves many small survivor runs costs steps by the
    /// bytes moved, not by the runs: 200 one-element runs under a 64-element
    /// chunk are four steps, each within the chunk. One step per run would
    /// cost a frame and a fence wait for every survivor, and stretch a
    /// rebuild by the run count.
    #[test]
    fn many_small_runs_share_steps() {
        let runs: Vec<Run> = (0..200).map(|i| run(i * 3, i, 1)).collect();
        let steps = plan_rebuild_steps(&runs, &[], 0, 0, 64, 64);
        let sizes: Vec<usize> = steps
            .iter()
            .map(|step| match step {
                RebuildStep::DeviceVertices(runs) => runs.iter().map(|r| r.len).sum(),
                other => panic!("only vertex runs were asked for: {other:?}"),
            })
            .collect();
        assert_eq!(sizes, [64, 64, 64, 8]);
    }

    /// A zero-sized chunk budget (degenerate `GEOMETRY_REBUILD_CHUNK_BYTES`
    /// misconfiguration, or an element wider than the whole configured
    /// budget) must still make forward progress — one element per step,
    /// never zero — so the rebuild cannot stall indefinitely. Mirrors
    /// `FrameTimeBudget`'s "first unit always admitted" guarantee
    /// (`work_budget.rs`).
    #[test]
    fn zero_chunk_size_still_advances_by_at_least_one_element() {
        let steps = plan_rebuild_steps(&[], &[], 3, 0, 0, 0);
        assert_eq!(
            Vec::from(steps),
            [
                RebuildStep::HostVertices { start: 0, end: 1 },
                RebuildStep::HostVertices { start: 1, end: 2 },
                RebuildStep::HostVertices { start: 2, end: 3 },
            ],
            "a zero chunk size must still copy 1 element per step, or progress never happens"
        );
    }

    /// Nothing to copy in either pool is an empty queue — the rebuild finishes
    /// on its first `advance` rather than looping.
    #[test]
    fn nothing_to_copy_is_an_empty_queue() {
        assert!(plan_rebuild_steps(&[], &[], 0, 0, 40, 40).is_empty());
    }

    /// Adjacent survivors join into one run, and a survivor that does not
    /// continue its predecessor — at either end — starts a new one.
    #[test]
    fn adjacent_survivors_share_a_run() {
        let mut runs = Vec::new();
        push_run(&mut runs, 0, 0, 3);
        push_run(&mut runs, 3, 3, 4);
        push_run(&mut runs, 10, 7, 2);
        push_run(&mut runs, 12, 9, 0);
        push_run(&mut runs, 20, 9, 1);
        push_run(&mut runs, 21, 10, 1);
        assert_eq!(runs, [run(0, 0, 7), run(10, 7, 2), run(20, 9, 2)]);
    }
}

#[cfg(test)]
impl MeshRegistry {
    /// What `build_geometry_ssbo` / a rebuild's swap does to the registry once
    /// the device holds the whole pool, without a device: the tail is released
    /// and the bound counts advance over it.
    pub(super) fn simulate_flush(&mut self) {
        let (v, i) = (self.tail_vertices.len(), self.tail_indices.len());
        self.ssbo_vertex_count += v;
        self.ssbo_index_count += i;
        self.release_flushed_tail(v, i);
    }
}

/// MRS-GEO-001 — the host keeps only what the device does not hold yet. A flush
/// is simulated with `release_flushed_tail` (it needs no device); the buffers
/// themselves are exercised live (`docs/smoke-tests/m-exteriors.sh boundary`).
#[cfg(test)]
mod host_tail_tests {
    use super::super::*;
    use super::*;

    fn tri(reg: &mut MeshRegistry, color: f32) -> u32 {
        let (v, i) = triangle_vertices([color, 0.0, 0.0]);
        reg.upload_scene_mesh_global_only(&v, &i).unwrap()
    }

    fn quad(reg: &mut MeshRegistry) -> u32 {
        let (v, i) = quad_vertices();
        reg.upload_scene_mesh_global_only(&v, &i).unwrap()
    }

    fn flush(reg: &mut MeshRegistry) {
        reg.simulate_flush();
    }

    fn offsets(reg: &MeshRegistry, handle: u32) -> (u32, u32) {
        let mesh = reg.get(handle).unwrap();
        (mesh.global_vertex_offset, mesh.global_index_offset)
    }

    #[test]
    fn a_flush_releases_the_host_copy_and_offsets_stay_global() {
        let mut reg = MeshRegistry::new();
        tri(&mut reg, 0.1);
        quad(&mut reg);
        assert!(reg.host_geometry_pool_bytes() > 0);

        flush(&mut reg);
        assert_eq!(
            reg.host_geometry_pool_bytes(),
            0,
            "a loaded session holds no host copy of geometry the device has (MRS-G-002)"
        );
        assert_eq!((reg.pool_vertices(), reg.pool_indices()), (7, 9));

        let late = tri(&mut reg, 0.2);
        assert_eq!(offsets(&reg, late), (7, 9), "a mesh appends behind the flushed pool");
        assert_eq!((reg.tail_vertices.len(), reg.tail_indices.len()), (3, 3));
        assert_eq!((reg.pool_vertices(), reg.pool_indices()), (10, 12));
    }

    /// Geometry appended while a rebuild copies stays in the tail behind what
    /// the swap released.
    #[test]
    fn a_partial_flush_keeps_what_was_appended_since() {
        let mut reg = MeshRegistry::new();
        tri(&mut reg, 0.1);
        let late = tri(&mut reg, 0.2);
        let late_bytes = reg.tail_vertices[3..].to_vec();

        reg.release_flushed_tail(3, 3);

        assert_eq!((reg.tail_origin_vertices, reg.tail_origin_indices), (3, 3));
        assert_eq!(reg.tail_vertices.len(), 3);
        assert_eq!(
            vertex_slice_bytes(&reg.tail_vertices),
            vertex_slice_bytes(&late_bytes),
            "the later mesh's bytes survive the flush of the earlier one"
        );
        assert_eq!(reg.tail_vertex_span(reg.get(late).unwrap()).map(<[_]>::len), Some(3));
        assert_eq!(reg.pool_vertices(), 6);
    }

    #[test]
    fn rollback_and_group_abandon_work_behind_a_flush() {
        let mut reg = MeshRegistry::new();
        tri(&mut reg, 0.1);
        quad(&mut reg);
        flush(&mut reg);
        let (vertices, indices) = (reg.pool_vertices(), reg.pool_indices());

        let group = reg.begin_scene_geometry_group();
        let first = tri(&mut reg, 0.2);
        let second = quad(&mut reg);
        assert!(reg.abandon_scene_geometry_group(group));

        assert_eq!((reg.pool_vertices(), reg.pool_indices()), (vertices, indices));
        assert!(reg.tail_vertices.is_empty() && reg.tail_indices.is_empty());
        assert!(!reg.geometry_has_holes, "an abandoned group strands nothing");
        for handle in [first, second] {
            assert!(reg.get(handle).is_none());
        }
    }

    /// Survivors in the device region become copy runs, survivors in the tail
    /// move within it, and the compacted layout is dense in slot order.
    #[test]
    fn compaction_plans_device_runs_and_tail_moves() {
        let mut reg = MeshRegistry::new();
        let a = tri(&mut reg, 0.1); // v 0..3   i 0..3
        let b = quad(&mut reg); //     v 3..7   i 3..9
        let c = tri(&mut reg, 0.3); // v 7..10  i 9..12
        flush(&mut reg);
        let d = quad(&mut reg); //     v 10..14 i 12..18
        let e = tri(&mut reg, 0.5); // v 14..17 i 18..21
        let e_bytes = vertex_slice_bytes(reg.tail_vertex_span(reg.get(e).unwrap()).unwrap()).to_vec();
        assert!(reg.drop_mesh(b) && reg.drop_mesh(d));

        let plan = reg.compute_compaction_plan().expect("two holes");
        assert_eq!(
            plan.vertex_runs,
            [Run { src: 0, dst: 0, len: 3 }, Run { src: 7, dst: 3, len: 3 }],
            "a and c survive on the device; b's range between them is skipped"
        );
        assert_eq!(
            plan.index_runs,
            [Run { src: 0, dst: 0, len: 3 }, Run { src: 9, dst: 3, len: 3 }]
        );
        assert_eq!((plan.device_vertices, plan.device_indices), (6, 6));
        assert_eq!(plan.vertex_tail_moves, [Run { src: 4, dst: 0, len: 3 }], "e moves over d's hole");
        assert_eq!((plan.tail_vertices, plan.tail_indices), (3, 3));
        assert_eq!((plan.total_vertices(), plan.total_indices()), (9, 9));
        let planned = |h: u32| plan.offsets.iter().find(|o| o.0 == h as usize).map(|o| (o.1, o.2));
        assert_eq!(planned(a), Some((0, 0)));
        assert_eq!(planned(c), Some((3, 3)));
        assert_eq!(planned(e), Some((6, 6)));
        assert_eq!(planned(b), None, "a dropped mesh has no place in the new layout");

        // The host tail only rearranges once the plan is committed.
        assert_eq!(reg.tail_vertices.len(), 7);
        reg.commit_compaction_layout(&plan);
        reg.apply_compaction_plan(&plan);
        assert_eq!(reg.tail_vertices.len(), 3);
        assert_eq!((reg.tail_origin_vertices, reg.tail_origin_indices), (6, 6));
        assert_eq!(offsets(&reg, e), (6, 6));
        assert_eq!(
            vertex_slice_bytes(reg.tail_vertex_span(reg.get(e).unwrap()).unwrap()),
            &e_bytes[..],
            "e kept its bytes through the move"
        );
        assert_eq!((reg.pool_vertices(), reg.pool_indices()), (9, 9));
        assert!(!reg.geometry_has_holes);
    }

    /// A plan with nothing in the tail but device survivors, and the reverse:
    /// a compaction of only tail meshes leaves the device runs empty.
    #[test]
    fn compaction_of_only_device_or_only_tail_meshes() {
        let mut reg = MeshRegistry::new();
        let a = tri(&mut reg, 0.1);
        let b = tri(&mut reg, 0.2);
        flush(&mut reg);
        assert!(reg.drop_mesh(a));
        let plan = reg.compute_compaction_plan().unwrap();
        assert_eq!(plan.vertex_runs, [Run { src: 3, dst: 0, len: 3 }]);
        assert!(plan.vertex_tail_moves.is_empty());
        assert_eq!(planned_offset(&plan, b), (0, 0));

        let mut reg = MeshRegistry::new();
        tri(&mut reg, 0.1);
        flush(&mut reg);
        let x = tri(&mut reg, 0.2);
        let y = tri(&mut reg, 0.3);
        assert!(reg.drop_mesh(x));
        let plan = reg.compute_compaction_plan().unwrap();
        assert_eq!(plan.vertex_runs, [Run { src: 0, dst: 0, len: 3 }], "the flushed mesh is a straight copy");
        assert_eq!(plan.vertex_tail_moves, [Run { src: 3, dst: 0, len: 3 }]);
        assert_eq!(planned_offset(&plan, y), (3, 3));
    }

    fn planned_offset(plan: &CompactionPlan, handle: u32) -> (u32, u32) {
        plan.offsets
            .iter()
            .find(|o| o.0 == handle as usize)
            .map(|o| (o.1, o.2))
            .unwrap()
    }

    /// A mesh cut by the tail origin cannot be copied as device-or-host, so the
    /// layout is refused instead of copied wrong.
    #[test]
    fn a_mesh_straddling_the_tail_origin_is_not_planned() {
        let mut reg = MeshRegistry::new();
        let a = tri(&mut reg, 0.1);
        quad(&mut reg);
        assert!(reg.drop_mesh(a));
        reg.tail_origin_vertices = 5; // inside the quad's 3..7
        assert!(reg.compute_compaction_plan().is_none());
        assert!(reg.geometry_has_holes, "nothing was reclaimed");
    }
}

/// #6332 — a refused group of global-only uploads (a distant-LOD quad's sub-meshes) is taken
/// back without a hole, so the compaction that reopens admission has nothing to run on.
#[cfg(test)]
mod abandoned_group_tests {
    use super::super::*;

    fn tri(reg: &mut MeshRegistry) -> u32 {
        let (v, i) = triangle_vertices([1.0, 0.0, 0.0]);
        reg.upload_scene_mesh_global_only(&v, &i).unwrap()
    }

    fn quad(reg: &mut MeshRegistry) -> u32 {
        let (v, i) = quad_vertices();
        reg.upload_scene_mesh_global_only(&v, &i).unwrap()
    }

    /// A refused group that is abandoned leaves the registry as it found it: no hole for a
    /// compaction to find, so nothing reopens admission behind the caller's back.
    #[test]
    fn an_abandoned_group_leaves_no_hole_and_admission_stays_closed() {
        let mut reg = MeshRegistry::new();
        tri(&mut reg);
        let (vertices, indices) = (reg.tail_vertices.len(), reg.tail_indices.len());

        let group = reg.begin_scene_geometry_group();
        let first = tri(&mut reg);
        let second = quad(&mut reg);
        // The next sub-mesh trips the hard cap: admission latches closed.
        reg.scene_geometry_admission_closed = true;

        assert!(reg.abandon_scene_geometry_group(group));
        assert_eq!((reg.tail_vertices.len(), reg.tail_indices.len()), (vertices, indices));
        assert!(!reg.geometry_has_holes, "an abandoned group strands nothing");
        assert!(reg.compute_compaction_plan().is_none(), "no hole, so no compaction to reopen the gate");
        assert!(!reg.scene_geometry_admission_open(), "admission stays closed until space is really freed");
        for handle in [first, second] {
            assert!(reg.get(handle).is_none(), "the slot is vacated and the handle never reused");
            assert_eq!(reg.refcount(handle), None);
        }
        assert_eq!(reg.len(), 3, "handles stay stable: the slots remain, empty");
    }

    /// Both admission latches reopen with the compaction a cell unload
    /// triggers (the retry cycle of #6332), not only the global one: a prop
    /// tier that stayed latched after the unload would keep distant LOD and
    /// placed statics out until a restart.
    #[test]
    fn compaction_after_an_unload_reopens_the_prop_tier_too() {
        use crate::mesh::{GeometryAdmissionClass::Prop, PoolLimits};
        let mut reg = MeshRegistry::new();
        reg.pool_limits = PoolLimits::with_default_reserve(1000, 4000);
        let mesh = |n: usize| {
            (
                vec![Vertex::new([0.0; 3], [1.0; 3], [0.0, 1.0, 0.0], [0.0, 0.0]); n],
                (0..(n / 3 * 3) as u32).collect::<Vec<u32>>(),
            )
        };
        let upload = |reg: &mut MeshRegistry, n: usize| {
            let (v, i) = mesh(n);
            reg.with_admission_class(Prop, |r| r.upload_scene_mesh_global_only(&v, &i))
        };
        let first = upload(&mut reg, 600).unwrap();
        upload(&mut reg, 340).unwrap();
        assert!(upload(&mut reg, 30).is_err(), "past the prop ceiling");
        assert!(!reg.prop_geometry_admission_open());

        reg.drop_meshes(&[first]);
        assert!(reg.compute_compaction_plan().is_some(), "the unload left a hole to reclaim");
        reg.compact_pending_geometry();
        assert!(reg.prop_geometry_admission_open(), "the compaction reopened the prop tier");
        upload(&mut reg, 30).expect("reclaimed space is usable by props again");
    }

    /// The unwind it replaces: the same refusal dropped with `drop_meshes` leaves a hole, and the
    /// compaction that follows reopens admission - the retry cycle of #6332.
    #[test]
    fn dropping_a_refused_groups_meshes_is_what_reopened_admission() {
        let mut reg = MeshRegistry::new();
        let handle = tri(&mut reg);
        reg.scene_geometry_admission_closed = true;
        reg.drop_meshes(&[handle]);
        assert!(reg.geometry_has_holes);
        assert!(reg.compute_compaction_plan().is_some());
        reg.compact_pending_geometry();
        assert!(reg.scene_geometry_admission_open(), "the compaction reopened the gate");
    }

    /// A group that cannot be taken back exactly is refused untouched, for the caller to unwind.
    #[test]
    fn a_group_with_a_shared_or_dropped_slot_is_not_abandoned() {
        let mut reg = MeshRegistry::new();
        let group = reg.begin_scene_geometry_group();
        let a = tri(&mut reg);
        let b = quad(&mut reg);
        reg.mesh_ref_counts[b as usize] = 2;
        let (vertices, slots) = (reg.tail_vertices.len(), reg.len());
        assert!(!reg.abandon_scene_geometry_group(group), "a shared mesh cannot be rolled back");
        assert_eq!((reg.tail_vertices.len(), reg.len()), (vertices, slots));

        reg.mesh_ref_counts[b as usize] = 1;
        reg.drop_meshes(&[a]);
        assert!(!reg.abandon_scene_geometry_group(group), "a slot dropped mid-group already left a hole");
    }
}

#[cfg(test)]
mod buffer_pair_tests {
    use super::*;

    /// #8103 — a failed second allocation releases the first and returns
    /// nothing to publish; a failed first one never tries the second.
    #[test]
    fn a_pair_is_made_whole_or_released() {
        let mut released = Vec::new();
        let mut made = 0;
        let pair = create_pair(
            &mut made,
            |made| {
                *made += 1;
                Ok("vertex")
            },
            |_| anyhow::bail!("out of device memory"),
            |first| released.push(first),
        );
        assert!(pair.is_err());
        assert_eq!((made, released), (1, vec!["vertex"]));

        let pair = create_pair(
            &mut (),
            |()| anyhow::bail!("out of device memory"),
            |()| -> Result<&str> { unreachable!("the first allocation failed") },
            |_| unreachable!("nothing was made"),
        );
        assert!(pair.is_err());
    }

    /// The build publishes only what the pair returned: assigning either field
    /// before both buffers exist is the #8103 defect.
    #[test]
    fn the_build_publishes_after_both_buffers_exist() {
        let source = crate::source_scan::production_text(include_str!("geometry_ssbo.rs"));
        let body = &source[source.find("pub fn build_geometry_ssbo(").expect("build fn")..];
        let body = &body[..body.find("\n    }\n").expect("build fn end")];
        let pair = body.find("create_pair(").expect("the build makes the two as a pair");
        for field in ["self.global_vertex_buffer = ", "self.global_index_buffer = "] {
            assert_eq!(body.matches(field).count(), 1, "one publication of `{field}`");
            assert!(body.find(field).unwrap() > pair, "`{field}` precedes the pair");
        }
    }
}
