//! Acceleration structure management for RT ray queries.
//!
//! Builds BLAS (bottom-level) per unique mesh and a single TLAS (top-level)
//! rebuilt each frame from all draw instances. The TLAS is bound as a
//! descriptor in the fragment shader for shadow ray queries.
//!
//! ## Module layout
//!
//! Split into submodules during the Session 35 refactor — the
//! 4 383-line monolith now lives in:
//!
//! - [`constants`] — sizing / threshold tunables
//! - [`types`] — `BlasEntry`, `TlasState` data structs
//! - [`predicates`] — pure decision functions (unit-testable, no `&self`)
//! - [`blas_static`] — mesh-keyed BLAS lifecycle + builds + eviction
//! - [`blas_skinned`] — per-entity BLAS lifecycle + builds + refit
//! - [`tlas`] — TLAS build / refit + `tlas_handle` accessor
//! - [`memory`] — `shrink_*_to_fit` + telemetry getters
//!
//! `AccelerationManager` owns the cross-cutting state (struct fields)
//! and the small constructor / destructor methods that don't belong to
//! a single axis. Every submodule extends `impl AccelerationManager`
//! with its own methods — descendants of this module see all private
//! fields by Rust's standard visibility rules.

mod blas_skinned;
mod blas_static;
mod blas_terrain_patch;
mod constants;
mod memory;
mod predicates;
mod static_working_set;
mod tlas;
mod types;

pub use constants::{
    MAX_STATIC_BLAS_RESTORES_PER_FRAME, SKINNED_BLAS_REFIT_JITTER, SKINNED_BLAS_REFIT_THRESHOLD,
};
pub use predicates::{build_instance_map, plan_static_blas_restore};
pub use types::{BlasBuildSource, BlasEntry, SkinnedBlasGeometry, TlasState};
pub use blas_terrain_patch::{
    TerrainPatchBlasContent, TerrainPatchBlasRequest, TerrainPatchBlasStats,
    MAX_TERRAIN_PATCH_BLAS_BUILDS_PER_FRAME, TERRAIN_PATCH_BLAS_REBUILD_AFTER_REFITS,
};

// Surfaces a CPU-side scratch-shrink helper to sibling modules (notably
// `vulkan::context::draw`, which calls it on the per-frame `Vec` it
// owns alongside the AccelerationManager's own scratch). `pub(super)`
// restricts visibility to the `vulkan` module — no external crate
// callers, by design.
pub(super) use predicates::{
    draw_command_eligible_for_tlas, shrink_map_scratch_if_oversized, shrink_scratch_if_oversized,
};

use super::allocator::SharedAllocator;
use super::buffer::GpuBuffer;
use super::sync::MAX_FRAMES_IN_FLIGHT;
use crate::deferred_destroy::DeferredDestroyQueue;
use anyhow::Result;
use ash::vk;
use byroredux_core::ecs::storage::EntityId;
use predicates::{blas_budget_for_heap, probe_blas_heap_bytes};

/// CPU-side accounting for the most recent TLAS instance gather.
///
/// Unlike the historical rate-limited warning, this snapshot persists zeroes
/// and is therefore suitable for a positive correctness assertion: emitted
/// must equal eligible and every missing-cause counter must remain zero.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TlasIntegritySnapshot {
    pub frame: u64,
    pub eligible: u32,
    pub emitted: u32,
    pub missing_skinned_blas: u32,
    pub missing_rigid_blas: u32,
    pub missing_ssbo_instance: u32,
    /// #5200 — eligible draws dropped by `tlas_instance_transform` returning
    /// `None` for a non-finite model matrix (#4633). Without this field the
    /// snapshot reports `emitted < eligible` while every cause counter is
    /// zero — the "FAIL, no cause" shape #1228/#3999 removed for the other
    /// three drops.
    pub non_finite_transform: u32,
}

/// Shadow-mask census over the instances the most recent TLAS build
/// emitted (#3305). The renderer-side mirror of
/// `byroredux_core::ecs::ShadowMaskCensus`, which carries the field
/// documentation and the reporting.
///
/// Gathered in the same pass that assigns each instance its mask, so it is
/// free apart from the counter increments.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ShadowMaskSnapshot {
    pub frame: u64,
    pub architecture: u32,
    pub static_prop: u32,
    pub dynamic_actor: u32,
    pub foliage: u32,
    pub effect: u32,
    pub glass: u32,
    pub actor_layer_total: u32,
    pub actor_diverted_glass: u32,
    pub actor_diverted_effect_shader: u32,
    pub actor_diverted_fire_refraction: u32,
}

/// One entry of the static BLAS table, which is indexed by mesh handle.
/// Boxed: handles are never reused, so a dropped mesh's entry stays for the
/// session, and unboxed that was 1,672 bytes for each (#7718).
pub(super) type BlasSlot = Option<Box<BlasEntry>>;
const _: () = assert!(std::mem::size_of::<BlasSlot>() == std::mem::size_of::<usize>());

/// Manages BLAS and TLAS for RT ray queries.
///
/// TLAS state is double-buffered per frame-in-flight to avoid
/// synchronization hazards: each frame slot has its own accel structure,
/// instance buffer, and scratch buffer. The per-frame fence wait
/// guarantees the previous use of each slot is complete before reuse,
/// so no additional barriers or `device_wait_idle` calls are needed.
pub struct AccelerationManager {
    pub(super) accel_loader: ash::khr::acceleration_structure::Device,
    /// One BLAS per mesh in MeshRegistry (indexed by mesh handle).
    pub(super) blas_entries: Vec<BlasSlot>,
    /// Explicit upcoming rigid TLAS membership, unaffected by build-clock
    /// advances during streaming/recovery. Replaced before each draw's recovery.
    static_working_set: static_working_set::StaticBlasWorkingSet,
    /// Per-frame-in-flight TLAS state. Each slot is independently
    /// created/resized when that frame slot first needs it.
    pub tlas: [Option<TlasState>; MAX_FRAMES_IN_FLIGHT],
    /// Per-slot "this TLAS is oversized, rebuild it smaller next time"
    /// request, set by [`Self::shrink_tlas_to_fit`] and consumed by
    /// `ensure_tlas_state` (#2929 / CON-D1-01).
    ///
    /// The shrink used to free the slot outright and rely on the next
    /// `build_tlas` to recreate it. That published a dangling handle:
    /// scene descriptor set-1 binding 2 keeps naming the destroyed
    /// `VkAccelerationStructureKHR` until a *successful* build calls
    /// `write_tlas`, and `draw_frame`'s failure arm can only re-point the
    /// binding at an AS the manager still owns — after a shrink it owns
    /// nothing, so the `if let Some(stale_handle)` guard cannot fire.
    /// Binding 2 is not `PARTIALLY_BOUND` and `triangle.frag` statically
    /// uses `topLevelAS`, so the whole geometry pass would run against an
    /// invalid statically-used descriptor. The two events correlate rather
    /// than being independent: the shrink fires under VRAM pressure, which
    /// is exactly when the follow-up allocation is likeliest to fail.
    ///
    /// Deferring the request instead lets `ensure_tlas_state` perform the
    /// shrink through its existing ALLOCATE-THEN-SWAP path (#2673) — the
    /// old slot is retired only once every fallible step of the
    /// replacement has succeeded, so no dangling handle is ever published.
    /// A failed shrink simply keeps the oversized TLAS, which is a missed
    /// optimisation rather than a hazard.
    pub(super) tlas_shrink_pending: [bool; MAX_FRAMES_IN_FLIGHT],
    /// Per-frame-in-flight TLAS scratch buffer. Grows to the high-water
    /// mark across full rebuilds (`need_new_tlas`); refit/update passes
    /// reuse the existing buffer. See #60 / #424 SIBLING — never a
    /// per-build allocation.
    pub(super) scratch_buffers: [Option<GpuBuffer>; MAX_FRAMES_IN_FLIGHT],
    /// Per-slot record of the most recent fresh-build's
    /// `max(build_scratch_size, update_scratch_size)` (#5250 — the
    /// shrink target must cover the refit path too, and the spec does
    /// not bound UPDATE by BUILD, VUID-…-pInfos-12259). Drives
    /// [`Self::shrink_tlas_scratch_to_fit`]'s
    /// hysteresis check (#682 / MEM-2-7) — the BLAS path can derive its
    /// peak from `blas_entries`, but TLAS scratch sizing is determined
    /// at slot-create time by the AS spec's
    /// `vkGetAccelerationStructureBuildSizesKHR` query and we don't
    /// re-run it on refit/update, so we cache the last value here.
    /// `0` until the slot has had its first fresh build.
    pub(super) tlas_scratch_peak_bytes: [vk::DeviceSize; MAX_FRAMES_IN_FLIGHT],
    /// Shared BLAS scratch buffer (reused across builds, grows to the
    /// high-water mark across single and batched builds). BLAS builds
    /// use one-time command buffers with a fence wait, so a single
    /// shared buffer is safe (no overlapping BLAS builds). Fix #60,
    /// extended to the batched path in M31.
    pub(super) blas_scratch_buffer: Option<GpuBuffer>,
    /// Reusable scratch buffer for TLAS instance data. Amortized across
    /// frames to avoid ~320KB/frame heap allocation for large scenes.
    ///
    /// Pulled out / restored via `std::mem::take` at the `build_tlas`
    /// call site. If a panic interleaves between `take` and the field
    /// re-assignment, the field reverts to `Vec::new()` — empty capacity,
    /// same as a fresh start. No deferred-destroy / device-handle drama
    /// on the host-only scratch type makes this a clean unwind path.
    /// See REN-D8-NEW-03 (audit 2026-05-09).
    ///
    /// One-frame capacity-amortisation lag (REN-D8-NEW-09, audit
    /// 2026-05-09): when a cell unload drops the working-set size
    /// dramatically (exterior → small interior), this Vec's capacity
    /// stays at the high watermark until the next `build_tlas` call
    /// runs `shrink_scratch_if_oversized`. The post-unload frame
    /// continues to hold the larger backing buffer until then. ~320 KB
    /// at the 8 k-instance ceiling — bounded and self-correcting,
    /// flagged for visibility rather than fixed (a synchronous
    /// shrink on unload would also free the buffer the next BUILD
    /// would re-allocate, which is the worse trade-off).
    pub(super) tlas_instances_scratch: Vec<vk::AccelerationStructureInstanceKHR>,
    /// Reusable scratch for the per-frame BLAS address sequence used by
    /// the BUILD-vs-UPDATE decision (#660). Same amortization story as
    /// `tlas_instances_scratch`: ping-ponged with `tlas[i].last_blas_addresses`
    /// via `std::mem::swap` so neither Vec churns the heap. 8 bytes per
    /// instance — ~64 KB at the 8k-instance ceiling. Same `mem::take`
    /// panic-safe restore + capacity-amortisation lag behaviours as
    /// `tlas_instances_scratch` (REN-D8-NEW-03 / NEW-09).
    pub(super) tlas_addresses_scratch: Vec<u64>,
    /// Full entity identity indexed by this frame's compacted SSBO index.
    /// Used to stabilize equal-BLAS TLAS leaves without changing the shader
    /// payload. Reused across frames and shrunk with the draw working set.
    pub(super) tlas_entity_ids_scratch: Vec<EntityId>,
    /// Reusable scratch for the bounded sample of missing-BLAS log
    /// strings emitted by `build_tlas`. Pre-#1142 this allocated a
    /// fresh `Vec<String>` every frame regardless of whether anything
    /// was actually missing — bounded by `MISSING_BLAS_SAMPLE_LIMIT
    /// = 5` but heap-touching. Same `mem::take` ping-pong as the
    /// sibling scratches; the inner `String` allocations on the miss
    /// path are unavoidable (each is a unique `format!` describing a
    /// specific entity / mesh handle).
    pub(super) tlas_missing_samples_scratch: Vec<String>,
    /// Persisted counters from the latest TLAS instance gather. Updated even
    /// for a clean frame so consumers can distinguish "zero missing" from
    /// "the warning did not happen to fire".
    pub(super) tlas_integrity: TlasIntegritySnapshot,
    /// #3305 — shadow-mask census from the same gather.
    pub(super) shadow_mask_census: ShadowMaskSnapshot,
    /// Monotonic frame counter for BLAS LRU tracking. **Shared across
    /// every TLAS slot** — there's no per-slot counter. Each TLAS slot's
    /// `last_used_frame` field on its `BlasEntry` references stamp this
    /// counter, so a BLAS used by frame N + 1 (slot 0) keeps a
    /// strictly-greater stamp than one last used by frame N (slot 1).
    /// Correct because LRU is a global property; per-slot counters
    /// would make a BLAS used only in even-slot frames look stale
    /// from the odd-slot perspective. See REN-D8-NEW-12 (audit
    /// 2026-05-09) — cosmetic note, no behaviour change implied.
    pub(super) frame_counter: u64,
    /// Total BLAS memory currently allocated (static + skinned), reported by
    /// [`Self::total_blas_bytes`] and printed by the `rt.integrity` console
    /// command as `blas_total_bytes` (#3999 — the sibling of the accessor's
    /// own stale pointer; the command this used to name was never
    /// registered).
    pub(super) total_blas_bytes: vk::DeviceSize,
    /// Subset of `total_blas_bytes` that lives in `blas_entries` (static,
    /// mesh-keyed BLAS). Skinned per-entity BLAS in `skinned_blas` are NOT
    /// counted here. Only this counter is compared against
    /// `blas_budget_bytes` for eviction decisions because only static BLAS
    /// are eviction candidates — skinned BLAS lifecycle is tied to entity
    /// visibility and managed via `drop_skinned_blas`. Without this split,
    /// post-M41 NPC-heavy scenes (50+ skinned actors) could push
    /// `total_blas_bytes` permanently over budget and LRU-thrash static
    /// BLAS every frame. See #920 / REN-D12-NEW-03.
    pub(super) static_blas_bytes: vk::DeviceSize,
    /// Maximum BLAS memory budget in bytes. Eviction triggers when exceeded.
    /// `(probed DEVICE_LOCAL heap − screen-scaled pass reservation) / 3`,
    /// clamped from `MIN_BLAS_BUDGET_BYTES` (256 MB) through
    /// `MAX_BLAS_BUDGET_BYTES` (1 GiB). The ceiling is required because some
    /// Vulkan implementations report system RAM as DEVICE_LOCAL.
    ///
    /// **Not** fixed at construction. The reservation scales with the render
    /// extent, so [`Self::recompute_blas_budget`] re-derives this from the
    /// retained `blas_heap_bytes` at the end of initial setup and again on
    /// every swapchain recreate; the value `new` installs is the unreserved
    /// `heap / 3` and is never what a frame runs on (#3839). That also means
    /// a worked example only holds for a stated resolution: on a 6 GB card at
    /// 1080p the reservation is ~1.1 GB, so the budget is ~1.6 GB rather than
    /// the 2 GB the pre-#3839 math handed out.
    ///
    /// "Heap size" is the DEVICE_LOCAL heap selected by the memory
    /// requirements of a BLAS result buffer, matching the real `GpuOnly`
    /// allocation rather than a min/max heuristic — see
    /// [`blas_budget_for_heap`](predicates::blas_budget_for_heap)
    /// (#2928 / #3043 / #3866).
    pub(super) blas_budget_bytes: vk::DeviceSize,
    /// The probed DEVICE_LOCAL heap `blas_budget_bytes` is derived from.
    /// Retained so [`Self::recompute_blas_budget`] can re-derive against a new
    /// screen-scaled reservation on resize without re-probing the device
    /// (#3839).
    pub(super) blas_heap_bytes: vk::DeviceSize,
    /// The `--rt-test-blas-budget` override, if the validated CLI path
    /// supplied one. Held so a re-derivation cannot silently discard it
    /// mid-session (#3839).
    pub(super) blas_budget_override: Option<vk::DeviceSize>,
    /// Entries removed by [`blas_static::drop_blas`] still referenced by
    /// an in-flight TLAS build. Each entry carries a countdown measured
    /// in `MAX_FRAMES_IN_FLIGHT` frames; when it hits zero the underlying
    /// `VkAccelerationStructureKHR` + buffer are finally destroyed. See #372.
    pub(super) pending_destroy_blas: DeferredDestroyQueue<BlasEntry>,
    /// Bytes already deducted from `static_blas_bytes` whose GPU memory is
    /// still resident because the owning entry is waiting out its
    /// `pending_destroy_blas` countdown (#3840).
    ///
    /// Eviction credits `static_blas_bytes` the instant it queues an entry,
    /// but the allocator free happens `DEFAULT_COUNTDOWN` frames later in
    /// `tick_deferred_destroy` — whose only caller is `sync_and_acquire_frame`,
    /// inside `draw_frame`. `build_blas_batched` runs from the streaming path
    /// in `about_to_wait`, *before* the next `draw_frame`, so within one batch
    /// no tick occurs at all and every eviction's bytes stay resident for the
    /// rest of that batch. Admission checks add this back so a batch cannot
    /// spend headroom it has not actually reclaimed yet — see
    /// [`Self::resident_static_blas_bytes`].
    ///
    /// The deferral itself is correct and load-bearing (#1449); this counter
    /// fixes the *accounting*, not the lifetime.
    pub(super) pending_destroy_static_bytes: vk::DeviceSize,
    /// Retired `blas_scratch_buffer` allocations awaiting a
    /// `MAX_FRAMES_IN_FLIGHT` countdown before destruction. The shared
    /// scratch buffer is grow-only-replaced (a new, larger allocation
    /// swaps in) from two sites — [`blas_static::build_blas_batched`]
    /// and [`memory::shrink_blas_scratch_to_fit`] (#2914 removed a third,
    /// the never-called single-shot `blas_static::build_blas`) — both of
    /// which run from `step_streaming` (`about_to_wait`), a window where the
    /// previously-submitted frame may still be executing on the GPU
    /// and recording a skinned-BLAS refit/first-sight build whose
    /// scratch device address was captured from the *old* buffer at
    /// record time. Immediately `vkDestroyBuffer`-ing the old buffer
    /// there was a GPU use-after-free (CONC-D1-01 / #1782, sibling gap
    /// left by the #1449 fix, which only covered `BlasEntry`
    /// destruction). Ticked/drained alongside `pending_destroy_blas`
    /// in [`blas_static::tick_deferred_destroy`] /
    /// [`blas_static::drain_pending_destroys`].
    pub(super) pending_destroy_scratch: DeferredDestroyQueue<GpuBuffer>,
    /// Monotonic counter bumped whenever the `blas_entries` map mutates
    /// (add via `build_blas_batched`, remove via
    /// `drop_blas` / `evict_unused_blas`). Each [`TlasState`] caches
    /// the value seen at its last BUILD; when the counters disagree the
    /// next `build_tlas` knows the per-instance BLAS device addresses
    /// could have shifted and short-circuits to BUILD without paying
    /// the O(N) zip-compare against the cached address list. Steady-
    /// state frames where no BLAS lifecycle events fired keep paying
    /// the zip (it still has to run to detect frustum / draw-list
    /// composition changes), but cell load / unload / eviction frames
    /// — where the comparison is guaranteed to mismatch — skip it. See #300.
    pub(super) blas_map_generation: u64,
    /// M29 Phase 2 — per-skinned-entity BLAS. One per animated
    /// instance, refit each frame against the SkinComputePipeline
    /// output buffer for that entity. 32 NPCs sharing a malebody mesh
    /// need 32 independent BLAS so each instance's pose feeds its own
    /// shadow / reflection / GI rays. Build flag `ALLOW_UPDATE` is
    /// always set so `cmd_build_acceleration_structures` with
    /// `mode = UPDATE` is legal each frame. Insert / remove bumps
    /// `blas_map_generation` so the TLAS-side cache invalidation
    /// tracks skinned BLAS alongside the static `blas_entries`.
    ///
    /// #4000 — `FxHashMap`, not `std::collections::HashMap`. This is on the
    /// per-frame skinned path: `build_tlas_instances` does one `get_mut` per
    /// skinned draw command, and the refit path adds `has_skinned_blas` +
    /// `skinned_blas_entry` + `should_rebuild_skinned_blas` per dirty entity,
    /// over a `u32` keyspace. `PERF-D6-01` tabulated seven such fields and
    /// #3061 converted six — all six living in `context/mod.rs`, whose guard
    /// tests read that file's own source text and so could not see this one.
    /// The cost is small in absolute terms (SipHash-1-3 over a u32, times the
    /// live skinned-entity count, ~120 on the FO4 baseline); what it cost in
    /// practice is that the path *reads* as Fx-hashed end-to-end, and the
    /// guards say so, while one collection on it was not.
    pub(super) skinned_blas: rustc_hash::FxHashMap<EntityId, BlasEntry>,
    /// #3991 — entities whose skinned BLAS was *inserted* by this frame's
    /// recording, held until `queue_submit` succeeds.
    ///
    /// The insert cannot be deferred the way the other three commits in this
    /// chain can: `build_tlas` runs later in the same frame and publishes the
    /// entry's device address for ray queries, which is the whole "zero-lag RT"
    /// property of the design. So the entry goes in immediately and this list
    /// is what makes it *provisional* — on a discarded command buffer
    /// [`Self::rollback_provisional_skinned_blas`] releases it through the same
    /// `drop_skinned_blas` path a normal eviction takes, rather than leaving
    /// `has_skinned_blas` reporting `true` for an acceleration structure whose
    /// backing memory was never written and which every later frame would
    /// UPDATE-refit and trace against.
    pub(super) provisional_skinned_blas: Vec<EntityId>,
    /// `minAccelerationStructureScratchOffsetAlignment` queried at
    /// device init (#659 / #260 R-05). Every `scratch_data.device_address`
    /// passed to `cmd_build_acceleration_structures` must be a multiple
    /// of this value. Drives `predicates::align_scratch_address` at every
    /// scratch-build site, which rounds the raw device address up into
    /// the `scratch_alignment_padding` headroom each scratch allocation
    /// reserves — enforcing `VUID-…-pInfos-03715` unconditionally,
    /// including release builds (#1386). `gpu-allocator` returns
    /// sufficiently-aligned GpuOnly allocations on every desktop driver
    /// today, so the round-up is a no-op there; the headroom + round-up
    /// only do work on a future misaligning driver / mobile GPU.
    pub(super) scratch_align: u32,
    /// TSD-4.2 (#7221) — one refit-every-frame BLAS per reserved terrain
    /// patch mesh, with its own scratch (`blas_terrain_patch.rs`).
    pub(super) terrain_patch_blas: blas_terrain_patch::TerrainPatchBlasSet,
}

impl AccelerationManager {
    pub fn new(
        instance: &ash::Instance,
        device: &ash::Device,
        physical_device: vk::PhysicalDevice,
        scratch_align: u32,
        rt_test_blas_budget_bytes: Option<vk::DeviceSize>,
    ) -> Result<Self> {
        let accel_loader = ash::khr::acceleration_structure::Device::new(instance, device);
        let blas_heap_bytes = probe_blas_heap_bytes(instance, device, physical_device)?;
        // No render extent is available this early — the swapchain outlives
        // this call, not the reverse — so start from the whole heap and let
        // `recompute_blas_budget` tighten it once an extent exists. That call
        // is made at the end of both initial setup and every swapchain
        // recreate, so this unreserved value is never what a frame runs on
        // (#3839).
        let derived_budget_bytes = blas_budget_for_heap(blas_heap_bytes, 0);
        let blas_budget_bytes = match rt_test_blas_budget_bytes {
            Some(bytes) if bytes > 0 => {
                log::warn!(
                    "RT TEST BLAS memory budget override active: {bytes} bytes ({:.3} MB); derived shipping budget was {} MB",
                    bytes as f64 / (1024.0 * 1024.0),
                    derived_budget_bytes / (1024 * 1024),
                );
                bytes
            }
            Some(_) => {
                log::error!(
                    "ignored zero-byte RT test BLAS budget supplied outside the validated CLI path"
                );
                derived_budget_bytes
            }
            None => derived_budget_bytes,
        };
        log::info!(
            "BLAS memory budget: {} bytes; scratch alignment: {} B",
            blas_budget_bytes,
            scratch_align,
        );
        // Caller (`device::pick_physical_device`) clamps to 1 when RT is
        // unsupported or the driver reports zero, so this is always at
        // least 1 here.
        debug_assert!(
            scratch_align > 0,
            "scratch_align must be >=1; caller clamps zero / non-RT to 1"
        );
        Ok(Self {
            accel_loader,
            blas_entries: Vec::new(),
            static_working_set: static_working_set::StaticBlasWorkingSet::default(),
            tlas: [None, None],
            scratch_buffers: [None, None],
            tlas_shrink_pending: [false; MAX_FRAMES_IN_FLIGHT],
            tlas_scratch_peak_bytes: [0, 0],
            blas_scratch_buffer: None,
            tlas_instances_scratch: Vec::new(),
            tlas_addresses_scratch: Vec::new(),
            tlas_entity_ids_scratch: Vec::new(),
            tlas_missing_samples_scratch: Vec::new(),
            tlas_integrity: TlasIntegritySnapshot::default(),
            shadow_mask_census: ShadowMaskSnapshot::default(),
            frame_counter: 0,
            total_blas_bytes: 0,
            static_blas_bytes: 0,
            blas_budget_bytes,
            blas_heap_bytes,
            blas_budget_override: rt_test_blas_budget_bytes.filter(|&b| b > 0),
            pending_destroy_blas: DeferredDestroyQueue::new(),
            pending_destroy_static_bytes: 0,
            pending_destroy_scratch: DeferredDestroyQueue::new(),
            blas_map_generation: 0,
            skinned_blas: rustc_hash::FxHashMap::default(),
            provisional_skinned_blas: Vec::new(),
            scratch_align,
            terrain_patch_blas: Default::default(),
        })
    }

    /// Destroy all acceleration structures and buffers.
    ///
    /// # Safety
    ///
    /// Caller must ensure `device` and `allocator` are valid and live, the
    /// device is not lost, and that no acceleration structure or buffer owned
    /// by this manager is still in use by an in-flight command buffer.
    pub unsafe fn destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
        // covered by the caller contract documented on the function.
        unsafe {
            // #639 / LIFE-H1: drain `pending_destroy_blas` first.
            // `drop_blas` queues entries with a 2-frame countdown that only
            // ticks down inside `tick_deferred_destroy` (called from
            // `draw_frame`); on shutdown the renderer skips the next draw,
            // so any entry whose countdown was still > 0 would leak its
            // VkAccelerationStructureKHR + GpuBuffer. The parent Drop's
            // `device_wait_idle` (`context/mod.rs::Drop::drop`; #1789 /
            // CONC-D6-01 — cited by name, not line number, since this is
            // `destroy()`'s only call site) already covers any in-flight
            // command-buffer reference, so it is safe to
            // destroy these immediately regardless of the residual
            // countdown. Same drain shape as `tick_deferred_destroy`
            // above, minus the countdown branch. Sibling fixes already
            // landed in `mesh.rs::MeshRegistry::destroy` (#deferred_destroy
            // drain) and `texture_registry.rs::TextureRegistry::destroy`
            // (per-entry pending_destroy drain). #732 factored the body
            // into `drain_pending_destroys` so the App-level shutdown
            // sweep can call the same drain explicitly before `Drop`.
            self.drain_pending_destroys(device, allocator);
            for mut e in self.blas_entries.drain(..).flatten() {
                self.accel_loader
                    .destroy_acceleration_structure(e.accel, None);
                e.buffer.destroy(device, allocator);
            }
            for slot in &mut self.tlas {
                if let Some(mut tlas) = slot.take() {
                    self.accel_loader
                        .destroy_acceleration_structure(tlas.accel, None);
                    tlas.buffer.destroy(device, allocator);
                    tlas.instance_buffer.destroy(device, allocator);
                    tlas.instance_buffer_device.destroy(device, allocator);
                }
            }
            // #1138 / CONC-D3-NEW-01 — drain `skinned_blas` here so
            // `destroy()` is self-contained regardless of whether the
            // caller pre-drained via `skinned_blas_entities` →
            // `drop_skinned_blas`. Pre-fix the only correct shutdown path
            // routed each entry through `pending_destroy_blas` first
            // (`context/mod.rs::Drop`), and any caller that skipped that
            // dance — a future test constructing `AccelerationManager`
            // directly, or an error-path refactor in `App::shutdown` that
            // bypasses the pre-drain — silently leaked every still-
            // resident per-entity `VkAccelerationStructureKHR` + buffer
            // because the `HashMap` drops as plain memory without the
            // explicit `destroy_acceleration_structure` call. The App-
            // level pre-drain remains in place as an optimization (it
            // routes through `pending_destroy_blas` so the
            // `MAX_FRAMES_IN_FLIGHT` countdown lets a still-flight refit
            // finish), but is no longer a correctness requirement: the
            // parent `device_wait_idle` (`context/mod.rs::Drop::drop`;
            // #1789 / CONC-D6-01 — `destroy()`'s only call site, cited by
            // name rather than line number) already settles every
            // in-flight command-buffer reference, so destruction here is
            // safe.
            // SAFETY: caller of `destroy()` (unsafe fn) guarantees no
            // command buffer is still referencing these resources — every
            // production caller pairs the call with `device_wait_idle`.
            for (_eid, mut entry) in self.skinned_blas.drain() {
                self.accel_loader
                    .destroy_acceleration_structure(entry.accel, None);
                entry.buffer.destroy(device, allocator);
            }
            for scratch in &mut self.scratch_buffers {
                if let Some(mut s) = scratch.take() {
                    s.destroy(device, allocator);
                }
            }
            if let Some(mut scratch) = self.blas_scratch_buffer.take() {
                scratch.destroy(device, allocator);
            }
            self.destroy_terrain_patch_blas(device, allocator);
        }
    }
}

#[cfg(test)]
mod tests;
