//! Diagnostic resources the engine and renderer publish for the console,
//! the debug overlay and the smoke gates.

use crate::ecs::resource::Resource;

const FRAME_HISTORY_SIZE: usize = 128;

/// Per-frame engine diagnostics, updated by the main loop.
///
/// Contains a rolling window of frame times for FPS calculation,
/// plus counts of entities, meshes, textures, and draw calls.
pub struct DebugStats {
    /// Current instantaneous FPS (1.0 / last dt).
    pub fps: f32,
    /// Current frame time in milliseconds.
    pub frame_time_ms: f32,
    /// Rolling buffer of frame times in seconds.
    frame_times: [f32; FRAME_HISTORY_SIZE],
    /// Write cursor into frame_times.
    frame_index: usize,
    /// Number of frames recorded (saturates at FRAME_HISTORY_SIZE).
    frame_count: usize,
    /// Total entities in the world.
    pub entity_count: u32,
    /// GPU meshes in the MeshRegistry. **Registry-wide** — never
    /// drops on cell unload, so a leak that holds the last reference
    /// to a mesh keeps this counter inflated. Pair with
    /// [`Self::meshes_in_use`] to spot the leak: `mesh_count >
    /// meshes_in_use` is the count of meshes the registry is retaining
    /// for no active consumer.
    pub mesh_count: u32,
    /// GPU textures in the TextureRegistry. **Registry-wide** — same
    /// caveats as [`Self::mesh_count`]. Pair with
    /// [`Self::textures_in_use`]. See #637 / FNV-D5-02.
    pub texture_count: u32,
    /// Distinct non-zero `MeshHandle` values reachable from live ECS
    /// entities at the last `stats_system` tick. Scene-scoped: drops
    /// the moment a cell unload removes the last entity holding the
    /// handle, so a regression that keeps a mesh in the registry
    /// after unload shows up as `mesh_count > meshes_in_use`. See
    /// #637 / FNV-D5-02.
    pub meshes_in_use: u32,
    /// Distinct non-zero `TextureHandle` values reachable from live
    /// ECS entities at the last `stats_system` tick. Same scene-scoped
    /// semantics as [`Self::meshes_in_use`]. See #637 / FNV-D5-02.
    pub textures_in_use: u32,
    /// `DrawCommand` count input to the batch merger last frame
    /// (== `app.draw_commands.len()`). The pre-batch input — NOT the
    /// GPU call count. Renamed from `draw_call_count` in #1258 /
    /// PERF-D3-NEW-03 to fix a longstanding mislabel: the field was
    /// surfaced as "Draws" by the `stats` command and the bench
    /// summary, but stored the input-to-batcher count, which led
    /// every perf audit's "~N µs/draw" arithmetic to use the wrong
    /// denominator. Paired with `batch_count` + `indirect_call_count`
    /// below for full pipeline visibility.
    pub draw_command_count: u32,
    /// Number of commands in the sorted raster-visible prefix last frame.
    /// This is the population used by the parallel sort gate; the full
    /// `draw_command_count` also includes RT-only occluders.
    pub raster_draw_command_count: u32,
    /// Post-merge `DrawBatch` count from the main raster pass last
    /// frame (== `VulkanContext::last_draw_call_stats.batch_count`).
    /// Upper bound on the actual GPU draw call count;
    /// `cmd_draw_indexed_indirect` further compresses runs of
    /// compatible batches into a single call (see
    /// `indirect_call_count`). Dedup ratio = `draw_command_count /
    /// batch_count` is what tells you whether the batcher is
    /// collapsing repeated meshes. #1258 / PERF-D3-NEW-03.
    pub batch_count: u32,
    /// Actual number of `cmd_draw_indexed` + `cmd_draw_indexed_indirect`
    /// invocations recorded into last frame's main raster pass
    /// (== `VulkanContext::last_draw_call_stats.indirect_call_count`).
    /// Includes the two-sided alpha-blend split (which emits 2 direct
    /// draws per batch) and excludes the water / sky / UI / composite
    /// passes (O(1) per frame each). Indirect grouping ratio =
    /// `batch_count / indirect_call_count`. This is the "Draws" number
    /// the user actually wants when asking "how expensive is the
    /// frame?" — the real GPU call count. #1258 / PERF-D3-NEW-03.
    pub indirect_call_count: u32,
    /// `SkinSlotPool` live-slot count last frame (== entities currently
    /// allocated a bone-palette slot, excluding the reserved slot 0).
    /// Mirrored from `App::skin_slot_pool` each frame because the pool
    /// itself lives on the App struct rather than the ECS world.
    /// #1284.
    pub skin_pool_live: u32,
    /// `SkinSlotPool` capacity ceiling
    /// (`(MAX_TOTAL_BONES / MAX_BONES_PER_MESH) - 1`). Pinned via
    /// `SKIN_MAX_SLOTS` to the bone-palette architectural ceiling so
    /// the descriptor pool never silently becomes the dominant cap.
    /// #1284.
    pub skin_pool_max: u32,
    /// `SkinSlotPool` cumulative spill count — how many `allocate()`
    /// calls returned `None` since engine start. `0` is the healthy
    /// state; any non-zero value means at least one entity is rendering
    /// in bind pose for lack of a slot. Drives the cap-sizing feedback
    /// loop on #1284: capture this from the `audit-runtime` baseline to
    /// know how far the next bump needs to go.
    pub skin_pool_overflow_attempts: u32,
    /// `skin_pool_overflow_attempts` from a spent bone budget (BPP-TEL-002).
    pub skin_pool_overflow_budget: u32,
    /// `skin_pool_overflow_attempts` from a budget with room but no free
    /// span long enough (BPP-TEL-002). Zero until the size-class allocator.
    pub skin_pool_overflow_no_span: u32,
    /// Σ bones the live skinned entities bind (BPP-TEL-001).
    pub skin_bound_bones_live: u32,
    /// Σ bones the live skinned entities reserve. `1 − bound / reserved` is
    /// the padding fraction.
    pub skin_reserved_bones_live: u32,
    /// Σ bound bones over the spans the last frame's `bone_world` staging
    /// copy moved (the dirty spans, BPP-TEL-001).
    pub skin_bound_bones_dirty: u32,
    /// Σ reserved bones over those same spans.
    pub skin_reserved_bones_dirty: u32,
    /// Bytes the last frame's `bone_world` staging copy moved: the sum of its
    /// copy regions, `0` on a frame that skipped the copy (BPP-TEL-003).
    pub skin_bone_world_copy_bytes: u64,
    /// `AnimationClipRegistry::len()` last frame — total clip slots,
    /// including ones `release` has stranded as empty stubs (see
    /// `anim_clip_stub_count`). Same "registry-wide, never drops"
    /// caveat as `mesh_count` / `texture_count`.
    pub anim_clip_count: u32,
    /// `AnimationClipRegistry::stub_slot_count()` last frame — clip
    /// slots permanently stranded empty by `release` (the cell-loader's
    /// LRU eviction path). #2689 (SAFE-D8-01): the registry never
    /// reuses a released slot (reuse would risk aliasing a still-live
    /// stale handle to unrelated new content), so this grows by one per
    /// evict/reload cycle on a churned clip and never shrinks.
    /// `anim_clip_stub_count == anim_clip_count` means every resident
    /// slot is dead weight — the actionable signal for finally
    /// implementing a generational-handle scheme.
    pub anim_clip_stub_count: u32,
    /// Ground-cover authored-model tier (#4920): the most recent frame's
    /// placement counts, read back one pipelined frame late. `demanded >
    /// emitted` means placement was truncated — every record keeps the same
    /// share of whole plants. #5220: the tier zeroes these on any frame that
    /// places nothing (interior, cover off, upload failure), so a reader
    /// sees this frame's truth rather than a latched exterior count; 0/0
    /// with no tier resident. Surfaced by the `stats` console command.
    pub groundcover_model_demanded: u32,
    pub groundcover_model_emitted: u32,
}

impl Resource for DebugStats {}

impl Default for DebugStats {
    fn default() -> Self {
        Self {
            fps: 0.0,
            frame_time_ms: 0.0,
            frame_times: [0.0; FRAME_HISTORY_SIZE],
            frame_index: 0,
            frame_count: 0,
            entity_count: 0,
            mesh_count: 0,
            texture_count: 0,
            meshes_in_use: 0,
            textures_in_use: 0,
            draw_command_count: 0,
            raster_draw_command_count: 0,
            batch_count: 0,
            indirect_call_count: 0,
            skin_pool_live: 0,
            skin_pool_max: 0,
            skin_pool_overflow_attempts: 0,
            skin_pool_overflow_budget: 0,
            skin_pool_overflow_no_span: 0,
            skin_bound_bones_live: 0,
            skin_reserved_bones_live: 0,
            skin_bound_bones_dirty: 0,
            skin_reserved_bones_dirty: 0,
            skin_bone_world_copy_bytes: 0,
            anim_clip_count: 0,
            anim_clip_stub_count: 0,
            groundcover_model_demanded: 0,
            groundcover_model_emitted: 0,
        }
    }
}

impl DebugStats {
    /// Record a frame's delta time and update FPS.
    pub fn push_frame_time(&mut self, dt: f32) {
        self.frame_times[self.frame_index] = dt;
        self.frame_index = (self.frame_index + 1) % FRAME_HISTORY_SIZE;
        if self.frame_count < FRAME_HISTORY_SIZE {
            self.frame_count += 1;
        }
        self.frame_time_ms = dt * 1000.0;
        self.fps = if dt > 0.0 { 1.0 / dt } else { 0.0 };
    }

    /// Average FPS over the rolling window.
    pub fn avg_fps(&self) -> f32 {
        if self.frame_count == 0 {
            return 0.0;
        }
        let sum: f32 = self.frame_times[..self.frame_count].iter().sum();
        let avg_dt = sum / self.frame_count as f32;
        if avg_dt > 0.0 {
            1.0 / avg_dt
        } else {
            0.0
        }
    }

    /// Min and max frame times (seconds) over the rolling window.
    pub fn min_max_frame_time(&self) -> (f32, f32) {
        if self.frame_count == 0 {
            return (0.0, 0.0);
        }
        let slice = &self.frame_times[..self.frame_count];
        let min = slice.iter().cloned().fold(f32::INFINITY, f32::min);
        let max = slice.iter().cloned().fold(0.0f32, f32::max);
        (min, max)
    }

    /// Current write index (useful for throttling title bar updates).
    pub fn frame_index(&self) -> usize {
        self.frame_index
    }

    /// Frames recorded so far, saturating at the rolling window's size.
    /// Unlike [`Self::frame_index`] (the window's wrapping write cursor) it
    /// never returns to 0, so it can tell startup frames from later ones.
    pub fn frames_recorded(&self) -> usize {
        self.frame_count
    }
}

/// One row of renderer-side scratch-buffer telemetry: name, current
/// `len`, current `capacity`, and the size in bytes of one element so
/// consumers can compute the heap footprint without knowing the
/// renderer's element types.
///
/// Used by R6 (ROADMAP) to catch unbounded `Vec` growth in the
/// renderer's per-frame scratch buffers, particularly across M40 cell
/// streaming where the high-water mark would otherwise grow silently.
#[derive(Debug, Clone, Copy)]
pub struct ScratchRow {
    pub name: &'static str,
    pub len: usize,
    pub capacity: usize,
    pub elem_size_bytes: usize,
}

impl ScratchRow {
    /// Heap footprint of the buffer at its current `capacity` (not `len`).
    pub fn bytes_used(&self) -> usize {
        self.capacity.saturating_mul(self.elem_size_bytes)
    }

    /// Bytes of headroom — `capacity - len` × element size. Sustained
    /// non-zero values across many frames mean the high-water mark
    /// drifted up at some point and never came back down.
    pub fn wasted_bytes(&self) -> usize {
        self.capacity
            .saturating_sub(self.len)
            .saturating_mul(self.elem_size_bytes)
    }
}

/// Snapshot of every renderer-side persistent `Vec` scratch's capacity.
///
/// Refreshed each frame by the engine binary (after `Scheduler::run`,
/// alongside `mesh_count` / `texture_count` on `DebugStats`). Read by
/// the `ctx.scratch` console command.
///
/// `rows` is a reused `Vec` — stabilises at one row per registered
/// scratch after the first frame (see `VulkanContext::
/// fill_scratch_telemetry` for the current, authoritative row count and
/// list — it has grown since this was last counted, don't recount it
/// here), and is the *only* per-frame heap allocation in the telemetry
/// path. Bounded by the number of declared scratches at that call site,
/// so it cannot itself exhibit the unbounded-growth pattern this
/// resource is designed to catch.
#[derive(Debug, Default)]
pub struct ScratchTelemetry {
    pub rows: Vec<ScratchRow>,
    /// R1 / #780 — unique materials at end of last `build_render_data`.
    ///
    /// `== MaterialTable::unique_user_count()`, i.e. `len()` minus the
    /// seeded neutral default at slot 0 (#1032). The producer in
    /// `byroredux::main` assigns exactly that, deliberately: counting the
    /// seed would put a floor of 1 under the denominator and skew the
    /// dedup ratio on frames with no user materials
    /// said `len()`, contradicting `unique_user_count`'s own doc in
    /// `crates/renderer/src/vulkan/material.rs` (#2711).
    ///
    /// Pairs with `materials_interned` to compute the dedup ratio.
    pub materials_unique: usize,
    /// R1 / #780 — total `intern()` calls during last
    /// `build_render_data` (== `MaterialTable::interned_count()`,
    /// one tick per emitted `DrawCommand`). Dedup ratio =
    /// `materials_interned / materials_unique` — how many intern calls
    /// each unique material absorbs (higher = better dedup). Displayed by
    /// the `ctx.scratch` console command — there is no `mat.stats`
    /// (#2711); `ctx.scratch`'s handler is what prints the
    /// `materials: N unique / M interned (R× dedup)` line and the
    /// overflow tail. A drop here flags a regression
    /// (alignment hole, non-deterministic float in the producer) that
    /// breaks byte-equality dedup before VRAM pressure shows it.
    /// (#1066 / REN-D14-NEW-06 — corrected from the prior inverted formula)
    pub materials_interned: usize,
    /// Number of `intern()` calls routed to id 0 (the neutral-default
    /// fallback) because the table hit `MAX_MATERIALS`. Mirrors
    /// `MaterialTable::overflow_count()`. Zero in the common case;
    /// non-zero is the signal that the cap should be raised — see
    /// `MAX_MATERIALS` in `crates/renderer/src/vulkan/scene_buffer/
    /// constants.rs`. Surfaced by the `mem` console command.
    pub materials_overflow: usize,
    /// #3694 — split point in `rows`: `rows[..renderer_row_count]` came
    /// from `VulkanContext::fill_scratch_telemetry` (renderer-owned
    /// scratches); `rows[renderer_row_count..]` are the engine binary's
    /// own `build_render_data` scratches, appended right after by the
    /// producer in `byroredux::app_events`. Lets `ctx.scratch` label the
    /// two groups without threading a per-row tag through all 24+
    /// `ScratchRow` construction sites — the producer already knows the
    /// boundary at push time, for free.
    pub renderer_row_count: usize,
}

impl Resource for ScratchTelemetry {}

/// One-line description of the active render-to-output reconstruction path,
/// refreshed by the renderer each frame and printed by `ctx.upscaler`.
///
/// Carries the FSR provider version and the SDK's own GPU memory reservation,
/// neither of which appears in `gpu-allocator`'s accounting because the
/// official backend allocates them itself. Empty until the renderer's first
/// frame.
#[derive(Debug, Default)]
pub struct UpscalerTelemetry {
    pub summary: String,
    /// Milliseconds the upscale bracket measured on the last snapshot frame.
    /// Mirrors `SkinCoverageStats::gpu_upscale_ms`, repeated here so the
    /// upscaler command is a single stop.
    pub gpu_ms: f32,
    /// Whether the upscale bracket actually ran on that snapshot frame
    /// (#2821). Mirrors `SkinCoverageStats::gpu_upscale_active`; without it
    /// `ctx.upscaler` could not tell a genuinely free upscale from a bracket
    /// that never fired (no upscaler, or GPU timestamps unavailable), which is
    /// the ambiguity the `_active` plumbing exists to close.
    pub gpu_ms_active: bool,
}

impl Resource for UpscalerTelemetry {}

/// M39 — what `tex.residency` prints (docs/prd/texture-streaming.md
/// TXS-TEL-001), refreshed on the renderer's throttled telemetry sample.
/// Counts and bytes are per residency state; empty until the first sample.
#[derive(Debug, Default)]
pub struct TextureResidencyTelemetry {
    /// The `render.texture_streaming` mode as the renderer last saw it.
    pub streaming: crate::settings::builtin::TextureStreamingMode,
    /// Handles reserved with their upload still queued.
    pub reserved: u64,
    /// (count, bytes) of **whole** textures: cubemaps, single-level images,
    /// and multi-level chains not streamed (within the floor, or streaming off).
    pub whole_cube: (u64, u64),
    pub whole_single_level: (u64, u64),
    pub whole_chain: (u64, u64),
    /// (count, bytes) of streamable textures by state.
    pub floor: (u64, u64),
    pub partial: (u64, u64),
    pub full: (u64, u64),
    /// Bytes the floors of every streamable texture hold.
    pub floor_bytes: u64,
    /// Bytes of replaced images waiting out `MAX_FRAMES_IN_FLIGHT`.
    pub retiring_bytes: u64,
    /// Every live image's bytes, and their peak over the session.
    pub resident_bytes: u64,
    pub peak_resident_bytes: u64,
    /// Resident bytes less the floors and the **whole** textures — what the
    /// budget can evict — and its session peak (PRD §8 budget adherence,
    /// A8/A10).
    pub above_floor_bytes: u64,
    pub peak_above_floor_bytes: u64,
    /// Promotions and demotions queued.
    pub queued_changes: u64,
    /// Streamed textures resident coarser than they are wanted (TXS-WANT).
    pub deficits: u64,
    /// Promotion requests waiting for the host's re-read, in priority order.
    pub promotion_requests: u64,
    /// Session counts of landed promotions and demotions, and churn: a
    /// promotion and a demotion of one texture landing within
    /// `hysteresis_frames` of each other (TXS-TEL-002).
    pub promotions: u64,
    pub demotions: u64,
    pub churn: u64,
    /// No demotion lands within this many frames of a texture's last
    /// promotion, nor before it has been wanted coarser this long
    /// (TXS-WANT-005).
    pub hysteresis_frames: u64,
    /// Cell loads the floor-ready clock has timed, and the last one's
    /// floor-ready time: record parse done → the load's last texture flush
    /// (with streaming off, the full-chain control; PRD §8).
    pub cell_loads_timed: u64,
    pub floor_ready_ms: f64,
    /// Per bindless handle: `[first_resident, floor_first, mip_count,
    /// wanted, case]` of a streamable texture, `None` otherwise. `wanted` is
    /// `u32::MAX` before the first wanted pass; `case` is 0 drawn, 1 TLAS
    /// only, 2 neither, `u32::MAX` unknown (TXS-WANT-002).
    pub per_handle: Vec<Option<[u32; 5]>>,
    /// The archive key of each streamable handle, parallel to `per_handle`
    /// (`None` where `per_handle` is `None`): lets `tex.residency <path>`
    /// find a texture by name (TXS-TEL-001).
    pub paths: Vec<Option<std::sync::Arc<str>>>,
    /// The registry's frame id at this sample, and per handle the last frame
    /// an instance wanted it finer than nothing (drawn or TLAS-only), parallel
    /// to `per_handle` (`0` where `per_handle` is `None`).
    pub frame: u64,
    pub last_wanted_frames: Vec<u64>,
    /// Streamed floors installed from a tail-only read, and from a whole
    /// BSA or loose file.
    pub floors_from_tail: u64,
    pub floors_from_whole_file: u64,
    /// TXS-SRC-004 — first uploads that the texture resolve path queued from a
    /// BA2 DX10 record while streaming, of every class, and those whose floor
    /// needed a whole-file read. The sun sprite and loading-screen art are not
    /// counted.
    pub dx10_records_resolved: u64,
    pub floors_dx10_whole_file: u64,
    /// TXS-BUD-001 — the texture pool budget in bytes (`0` until the
    /// renderer derived one), where it came from, and the terms of the
    /// derivation: the capacity the fraction applies to and the reserve left
    /// to everything that is not a texture.
    pub budget_bytes: u64,
    pub budget_source: &'static str,
    pub budget_capacity_bytes: u64,
    pub budget_reserve_bytes: u64,
    /// Session counts of demotions the budget ordered (TXS-BUD-003) and of
    /// promotions it declined or whose allocation failed (TXS-BUD-004/007).
    pub evictions: u64,
    pub declines: u64,
    /// TXS-BUD-006 — promotion upload bytes allowed per frame.
    pub promotion_cap_bytes: u64,
}

impl Resource for TextureResidencyTelemetry {}

impl ScratchTelemetry {
    pub fn total_bytes(&self) -> usize {
        self.rows.iter().map(ScratchRow::bytes_used).sum()
    }

    pub fn total_wasted(&self) -> usize {
        self.rows.iter().map(ScratchRow::wasted_bytes).sum()
    }
}

/// Volumetric dispatch inputs retained alongside the same frame's GPU timers.
#[derive(Debug, Default, Clone, Copy)]
pub struct VolumetricsFrameState {
    pub rt_tier: u32,
    pub light_cap: u32,
    pub froxel_extent: [u32; 3],
    pub transport_armed: bool,
    pub fog_volume_count: u32,
    pub max_density_count: u32,
    pub max_portal_count: u32,
    /// World-space combustion local grid (#6533 stage 1b): boxes simulated,
    /// cells carrying combustion, and an order-independent hash of their
    /// state, from the dispatch that last used this frame slot.
    pub local_grid_boxes: u32,
    pub local_grid_cells: u32,
    pub local_grid_hash: u32,
}

/// Per-frame skinned-mesh BLAS coverage telemetry.
///
/// Refreshed each frame by the engine binary via
/// `VulkanContext::fill_skin_coverage_stats`, alongside
/// [`ScratchTelemetry`]. Surfaced by the `skin.coverage` console
/// command.
///
/// Closes the M29.3 / "skinned BLAS coverage" observability gap: the
/// per-skinned-entity pre-skin + BLAS refit path is wired, but several
/// silent skips can drop a visible skinned entity from this frame's
/// refit — slot-pool exhaustion (`failed_skin_slots`), first-sight
/// prime/BUILD failure, missing `MeshHandle`. This resource is the
/// falsifiable signal that "every visible skinned entity refit this
/// frame": `refits_succeeded + dispatches_skipped == dispatches_total` is the
/// green-bar (an entity skipped as unchanged needs no refit, #7711).
#[derive(Debug, Default)]
pub struct SkinCoverageStats {
    /// State from the same submitted frame as the GPU timing snapshot.
    pub volumetrics_state: VolumetricsFrameState,
    /// Unique skinned entities in this frame's draw_commands (those with
    /// `bone_offset > 0`). Denominator for everything below.
    pub dispatches_total: u32,
    /// Entities whose compute dispatch was elided this frame because the
    /// bone palette hadn't changed since the previous dispatch. Counter
    /// landed in #1194 / PERF-DIM7-INSTR; incremented by the dispatch-
    /// dirty gate (#1195 / PERF-DIM7-01). `dispatches_total -
    /// dispatches_skipped` gives the GPU dispatch count actually issued.
    pub dispatches_skipped: u32,
    /// Entities currently holding a `SkinSlot` (gauge — not per-frame).
    pub slots_active: u32,
    /// Slot-pool capacity (`SKIN_MAX_SLOTS`). Constant after init.
    /// `slots_active` approaching this is the pressure signal.
    pub slot_pool_capacity: u32,
    /// Entities whose `create_slot` call returned an error and are
    /// suppressed until LRU eviction frees a slot. Gauge — cleared on
    /// any eviction.
    pub slots_failed: u32,
    /// #4049 — cumulative count of failed `upload_pending_bind_inverses`
    /// calls (the host-visible map/flush for first-sight `bind_inverses`).
    /// Unlike `slots_failed`, this is a running total with no reset point —
    /// the #3569 requeue retries the same upload every frame until it
    /// succeeds, so the log for it is one-shot (`bind_inverse_upload_warned`)
    /// and this counter is the only place the magnitude survives.
    pub bind_inverse_upload_failures: u32,
    /// Active per-entity morph slots. Their immutable delta buffers may be
    /// shared by mesh; the count here is still one entry per entity weight
    /// buffer.
    pub morph_slots: u32,
    /// Resident bytes for unique mesh morph deltas plus per-entity weight
    /// buffers. This is a logical buffer-size total, excluding allocator
    /// page/granularity overhead.
    pub morph_bytes: u64,
    /// First-sight entities entering the sync prime + BUILD path this
    /// frame (slot newly created OR BLAS missing/rebuild-requested).
    pub first_sight_attempted: u32,
    /// First-sight entities for which both prime and BUILD succeeded.
    pub first_sight_succeeded: u32,
    /// Per-frame compute dispatch + refit attempts (entities with a
    /// `SkinSlot` AND with an existing BLAS — i.e. past first-sight).
    pub refits_attempted: u32,
    /// Refits that returned `Ok` this frame.
    pub refits_succeeded: u32,
    /// Vertices the skin compute pass dispatched this frame (skips
    /// excluded): `gpu_skin_dispatch_ms` per vertex (#7150).
    pub dispatch_vertices: u64,
    /// Triangles the successful BLAS refits covered this frame:
    /// `gpu_skin_blas_refit_ms` per triangle (#7150).
    pub refit_triangles: u64,
    /// Sample of entity IDs currently in `failed_skin_slots`. Bounded
    /// snapshot (first ~16 entries) so the resource stays cheap to copy
    /// out of the renderer each frame; the full count is in
    /// `slots_failed`.
    pub failed_entity_ids: Vec<crate::ecs::storage::EntityId>,
    /// **CPU** wall-clock milliseconds the renderer spent driving the
    /// skinned chain this frame — dispatch loop, first-sight BLAS
    /// builds, refit loop, and the slot eviction drain/sweep.
    ///
    /// Unlike every `gpu_*_ms` field below this is same-frame, not one
    /// `MAX_FRAMES_IN_FLIGHT` cycle behind: it is a host `Instant`
    /// measurement taken inside the frame being reported. It is also
    /// the only host-side cost of the chain that is measured at all —
    /// the GPU brackets time the work this recording *submits*, and the
    /// two diverge whenever per-entity map lookups and command
    /// recording, rather than the device, are the bottleneck. Measured
    /// since M29, given a consumer by #2803.
    pub cpu_skin_chain_ms: f32,
    /// Per-pass GPU elapsed time in milliseconds (#1194 /
    /// PERF-DIM7-INSTR). One `MAX_FRAMES_IN_FLIGHT` cycle behind the
    /// frame the stats were filled on — that's the pipeline lag
    /// between writing TIMESTAMPs and reading them after the
    /// frame's fence signals. Zero when the driver lacks
    /// `timestampComputeAndGraphics` OR before the first complete
    /// pipelined cycle OR when the corresponding bracket didn't run
    /// (skin section skipped, TAA disabled, etc.).
    pub gpu_skin_dispatch_ms: f32,
    /// GPU bone-buffer transfers plus `skin_palette.comp`. The staging
    /// memcpys are host work and are not included in this timestamp bracket.
    pub gpu_skin_palette_ms: f32,
    pub gpu_skin_blas_refit_ms: f32,
    pub gpu_taa_ms: f32,
    /// Main render pass (G-buffer + per-fragment RT loop) wall-clock
    /// in milliseconds. Added in debug-UI Phase 6 to surface the
    /// 540 ms / 1 FPS Sleeping-Giant-Inn pathology that hid behind
    /// the unprofiled main pass. Names stay on `SkinCoverageStats`
    /// for historical compatibility; the resource is the canonical
    /// landing pad for every per-pass GPU timer.
    pub gpu_main_render_ms: f32,
    pub gpu_tlas_build_ms: f32,
    pub gpu_cluster_cull_ms: f32,
    pub gpu_svgf_ms: f32,
    /// SVGF's spatial filter alone, nested inside `gpu_svgf_ms`.
    pub gpu_spatial_stage_ms: f32,
    pub gpu_fire_candidates_ms: f32,
    /// Phase-7 brackets — added to close the "438 ms unaccounted"
    /// gap that Phase 6's instrumentation exposed (main_render
    /// itself reads only ~35 ms on a Skyrim interior, so the
    /// bottleneck has to live in one of these five). Naming
    /// retained on `SkinCoverageStats` for historical
    /// compatibility; the resource is the canonical landing pad
    /// for every per-pass GPU timer now, not just skin-related.
    pub gpu_composite_ms: f32,
    pub gpu_ssao_ms: f32,
    pub gpu_bloom_ms: f32,
    pub gpu_caustic_splat_ms: f32,
    pub gpu_volumetrics_ms: f32,
    /// Render-to-output reconstruction (FSR 3.1 dispatch, or the native
    /// blit that stands in for it). The upscaler's own cost, which the
    /// bench report subtracts from the render-resolution savings.
    pub gpu_upscale_ms: f32,
    /// Output-resolution presentation (exposure + ACES → swapchain). The part
    /// of the frame an FSR preset does *not* shrink.
    pub gpu_presentation_ms: f32,
    /// Full-render-resolution opaque-depth copy into the soft-particle
    /// history image. This is inactive when no loaded material source carries
    /// `MAT_FLAG_EFFECT_SOFT`.
    pub gpu_depth_history_copy_ms: f32,
    /// SKYAL sky-cubemap bake (analytic sky + volumetric cloud march for
    /// every texel of all six faces). Inactive when the bake failed to
    /// initialise and the ray-traced sky fell back to the flat blend.
    pub gpu_sky_cube_ms: f32,
    /// EXAL ground-cover interaction + scatter compute (#4315) — the §12.4
    /// field update, the counter clears and the TLAS-ray-query scatter that
    /// feeds the blade draw. Inactive on interiors and on any frame with no
    /// resident ground-cover chunks. The blade draw itself is inside
    /// `gpu_main_render_ms`, not here.
    pub gpu_groundcover_scatter_ms: f32,
    /// Exposure meter (#4618) — the luminance reduction of the post-bloom
    /// scene and the write of the exposure texel FSR and presentation both
    /// read, both barriers included. Inactive on a raw-debug-view frame and
    /// after the meter latches a failure.
    pub gpu_exposure_meter_ms: f32,
    pub gpu_groundcover_models_ms: f32,
    pub gpu_volumetrics_inject_ms: f32,
    pub gpu_volumetrics_integrate_ms: f32,
    /// #6533 stage 1b — the world-space combustion local-grid sim; sibling of
    /// inject / integrate inside `gpu_volumetrics_ms` (never sum them).
    pub gpu_volumetrics_local_sim_ms: f32,
    /// #5959 — the direct-shadow filter, nested inside `gpu_svgf_ms` when
    /// SVGF runs (never sum the two).
    pub gpu_shadow_filter_ms: f32,
    pub gpu_far_sun_ms: f32,
    /// RCG-PERF-001 — the radiance cache's update paths and its resolve pass: sibling brackets, never
    /// nested. Inactive until the cache's passes record them.
    pub gpu_cache_update_ms: f32,
    pub gpu_cache_resolve_ms: f32,
    /// #7152 — TSD-4.1's terrain patch displacement pass.
    pub gpu_terrain_patch_ms: f32,
    /// #7221 — TSD-4.2's patch BLAS builds + refits (one batched AS build).
    pub gpu_terrain_patch_blas_ms: f32,
    /// #6316 — the cloud-shadow bake, nested inside `gpu_sky_cube_ms`
    /// (never sum the two).
    pub gpu_cloud_shadow_ms: f32,

    // ── Per-bracket "ran this frame" flags (#2513 / REN-D20-NEW-03) ───
    //
    // One bool per `gpu_*_ms` field above, in the same order — mirrors
    // `GpuTimerSnapshot`'s own `*_active` fields (#2278 / PERF-D9-01),
    // which `fill_skin_coverage_stats` copies straight through. `false`
    // means the bracket's `_ms` field reads `0.0` because the pass didn't
    // run this snapshot cycle (or GPU timestamps are unavailable at all),
    // not because it measured zero — the ambiguity #2278 fixed at the
    // producer but that had no consumer until now.
    pub gpu_skin_dispatch_active: bool,
    pub gpu_skin_palette_active: bool,
    pub gpu_skin_blas_refit_active: bool,
    pub gpu_taa_active: bool,
    pub gpu_main_render_active: bool,
    pub gpu_tlas_build_active: bool,
    pub gpu_cluster_cull_active: bool,
    pub gpu_svgf_active: bool,
    pub gpu_spatial_stage_active: bool,
    pub gpu_fire_candidates_active: bool,
    pub gpu_composite_active: bool,
    pub gpu_ssao_active: bool,
    pub gpu_bloom_active: bool,
    pub gpu_caustic_splat_active: bool,
    pub gpu_volumetrics_active: bool,
    pub gpu_upscale_active: bool,
    pub gpu_presentation_active: bool,
    pub gpu_depth_history_copy_active: bool,
    pub gpu_sky_cube_active: bool,
    pub gpu_groundcover_scatter_active: bool,
    pub gpu_exposure_meter_active: bool,
    pub gpu_groundcover_models_active: bool,
    pub gpu_volumetrics_inject_active: bool,
    pub gpu_volumetrics_integrate_active: bool,
    pub gpu_volumetrics_local_sim_active: bool,
    pub gpu_shadow_filter_active: bool,
    pub gpu_far_sun_active: bool,
    pub gpu_cache_update_active: bool,
    pub gpu_cache_resolve_active: bool,
    pub gpu_terrain_patch_active: bool,
    pub gpu_terrain_patch_blas_active: bool,
    pub gpu_cloud_shadow_active: bool,
}

/// CPU-side per-frame wall-clock breakdown — populated by the
/// binary's main loop using the `byroredux_renderer::FrameTimings`
/// struct `draw_frame` fills.
///
/// **Why this resource exists**: the GPU TIMESTAMP brackets in
/// `SkinCoverageStats` measure only work bracketed inside the main
/// command buffer. Operations that happen OUTSIDE that bracket —
/// the fence wait at the top of `draw_frame`, the
/// `vkQueueSubmit` + `vkQueuePresentKHR` block at the end, the egui set_textures
/// transfer-queue submit-and-wait — are invisible to those
/// brackets. A pathology surfaced by Phase 7 instrumentation
/// (sum of 12 GPU brackets = 78 ms vs 389 ms wall frame time = 311 ms
/// "missing") drove the addition of this resource: if `fence_wait_ms`
/// or `submit_present_ms` is large, the bottleneck is a GPU stall
/// or a present-mode block that GPU timestamps can't see.
#[derive(Debug, Default, Clone, Copy)]
pub struct CpuFrameTimings {
    /// `vkWaitForFences` at the top of `draw_frame` — CPU stall
    /// waiting for the previous frame's GPU work to complete. If
    /// this is large, the GPU is genuinely the bottleneck even
    /// when the per-pass GPU TIMESTAMPs sum to less.
    pub fence_wait_ms: f32,
    /// CPU work for the TLAS build path (instance map gather +
    /// command record). The GPU AS build runs async; this is
    /// the host-side overhead.
    pub tlas_build_ms: f32,
    /// Instance SSBO fill + upload (memcpy + indirect draws).
    /// Dominant CPU-side work per frame on dense cells.
    pub ssbo_build_ms: f32,
    /// Blend variant discovery, compilation and pipeline-cache persistence.
    pub pipeline_compile_ms: f32,
    /// Post-instance parameter construction/uploads and pre-render barriers.
    pub parameter_upload_ms: f32,
    /// Fog cluster construction and mapped uploads. This is excluded from
    /// `cmd_record_ms`, although it runs during the recording interval.
    pub fog_cluster_ms: f32,
    /// Scratch and acceleration-buffer maintenance after presentation.
    pub post_present_ms: f32,
    /// The resumable global-geometry SSBO rebuild (#3298), including
    /// its per-frame chunk. Its own constant is documented as
    /// "chosen conservatively pending live tuning"; this is the
    /// number that tuning needs, and nothing else isolates it —
    /// it otherwise hides inside `rof_pre_draw` alongside
    /// `build_render_data`, material interning and the UI tick
    /// (#3467). Zero on frames with no rebuild in flight.
    pub geometry_rebuild_ms: f32,
    /// Main geometry recording through `end_command_buffer`, including
    /// geometry and post passes, excluding separately measured fog preparation.
    pub cmd_record_ms: f32,
    /// `vkQueueSubmit` + `vkQueuePresentKHR` — driver overhead
    /// plus any vsync / present-mode-FIFO stall. The other place
    /// "missing" GPU work hides.
    pub submit_present_ms: f32,
    /// `vkAcquireNextImageKHR` CPU stall. Falls in the gap
    /// between `fence_wait` and `cmd_record`. With FIFO present
    /// mode + a low swapchain image count this is where the
    /// compositor / vsync block lands. Phase 9 of the debug-UI
    /// plan added the bracket after a reading showed
    /// fence_wait + submit_present both trivial yet a 390 ms
    /// per-frame gap.
    pub acquire_ms: f32,
    /// Wall time between the END of one frame and the START of
    /// the next. Captures the period winit hands the thread back
    /// to the OS — Wayland frame-callback wait, compositor
    /// throttling, the ECS scheduler tick in `about_to_wait`,
    /// any event-loop sleep. If `acquire_ms` is small but this
    /// is large, the bottleneck is *outside* the engine's render
    /// path (compositor, OS, ECS systems running between
    /// frames). Phase 9.
    pub between_frames_ms: f32,
    /// Wall time in the `about_to_wait`'s pre-scheduler phase:
    /// dt update, entity-walk handle dedup (`meshes_in_use` /
    /// `textures_in_use`), DebugStats refresh, scratch +
    /// skin-coverage fill from the renderer. The entity walk
    /// alone is O(entity_count); on dense cells this can grow.
    /// Phase 10.
    pub atw_pre_ms: f32,
    /// Wall time of `Scheduler::run` — runs every registered ECS
    /// system in stage order. The biggest single block of work
    /// in `about_to_wait`; any pathology that holds the host
    /// (kira mutex, physics island fence, audio queue flush)
    /// lands here. Phase 10.
    pub atw_scheduler_ms: f32,
    /// Wall time from the start of `about_to_wait`'s post-scheduler phase
    /// through its tail. This includes post-scheduler steps such as
    /// `step_streaming`, debug loads, cell transitions, and window-title
    /// updates, plus the nested `render_one_frame` call. In steady state it
    /// therefore contains `rof_pre_draw_ms + rof_draw_call_ms +
    /// rof_post_draw_ms`. It is sequential with `atw_pre_ms` and
    /// `atw_scheduler_ms`; those three `about_to_wait` phases are siblings.
    /// Phase 10.
    pub atw_post_ms: f32,
    /// `render_one_frame`'s pre-draw_frame phase: egui run,
    /// build_render_data (ECS walk producing draw_commands),
    /// material table refresh, ScratchTelemetry update, UI
    /// manager (Ruffle SWF) tick + texture upload, geometry SSBO
    /// rebuild check. Phase 15.
    pub rof_pre_draw_ms: f32,
    /// Wall time of the `draw_frame` CPU call itself. Its sub-buckets are
    /// acquire, fence wait, SSBO build, pipeline compile, parameter upload,
    /// TLAS build, fog cluster, command recording, submit/present and
    /// post-present maintenance. The residual also includes other host work
    /// (for example egui texture setup); it is not proof of a driver wait.
    pub rof_draw_call_ms: f32,
    /// `render_one_frame`'s post-draw_frame phase: FrameTimings
    /// fold into `CpuFrameTimings`, bench accumulator update,
    /// swapchain recreate, `last_redraw_end` stamp. Phase 15.
    pub rof_post_draw_ms: f32,
}

impl Resource for CpuFrameTimings {}

impl Resource for SkinCoverageStats {}

/// Pre-tonemap image-health counters (EX-05 / #2736).
///
/// Refreshed from the renderer each frame. `last` is the most recently
/// completed frame; `total` accumulates since process start, because a NaN is
/// usually transient — it appears only while a bad material or degenerate
/// light is on screen. A gate sampling just the current frame would miss it.
#[derive(Debug, Default, Clone, Copy)]
pub struct ImageHealth {
    pub last_non_finite_rgb: u32,
    pub last_non_finite_alpha: u32,
    pub total_non_finite_rgb: u64,
    pub total_non_finite_alpha: u64,
}

impl ImageHealth {
    /// True when nothing non-finite has ever reached the tone mapper.
    pub fn is_clean(&self) -> bool {
        self.total_non_finite_rgb == 0 && self.total_non_finite_alpha == 0
    }
}

impl Resource for ImageHealth {}

/// Last completed renderer integrity snapshot for RT lighting.
///
/// This joins the five conditions that must all hold before a shadow-ray
/// result is meaningful: the camera UBO published RT, the current TLAS build
/// succeeded, every eligible draw became an instance, submitted lights were
/// retained, and clustered-light assignment stayed within its capacity.
/// The renderer fills the resource once per frame; `rt.integrity` and finite
/// benchmark summaries expose the same stable line.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RtIntegrityStats {
    /// Monotonic renderer frame associated with the CPU/TLAS sample.
    pub frame: u64,
    /// At least one renderer frame has populated this resource.
    pub sampled: bool,
    /// The selected Vulkan device exposes the required ray-query path.
    pub rt_supported: bool,
    /// `GpuCamera.flags[0]` was successfully uploaded/patched to `1.0` for
    /// the most recently recorded frame.
    pub rt_flag: bool,
    /// The most recent TLAS build completed and produced a live handle.
    pub tlas_build_succeeded: bool,
    /// Draws which passed the renderer's TLAS eligibility predicate.
    pub tlas_eligible: u32,
    /// Acceleration-structure instances emitted for those draws.
    pub tlas_emitted: u32,
    /// Eligible skinned draws missing their per-entity BLAS.
    pub missing_skinned_blas: u32,
    /// Eligible rigid draws missing their mesh BLAS (the LRU-eviction signal).
    pub missing_rigid_blas: u32,
    /// Eligible draws missing the matching compacted instance-SSBO entry.
    pub missing_ssbo_instance: u32,
    /// Eligible draws whose model matrix carried a non-finite cell, so the
    /// TLAS gather dropped them instead of feeding a garbage
    /// `VkTransformMatrixKHR` to the AS build (#4633). #5200 — without this
    /// field a frame whose only drops are non-finite reports `emitted <
    /// eligible` with every cause counter at zero, the "FAIL, no cause"
    /// shape the #1228/#3999 integrity chain exists to prevent.
    pub non_finite_transform: u32,
    /// Lights submitted by render-data collection before the global SSBO cap.
    pub lights_submitted: u32,
    /// Lights retained in the GPU SSBO after applying the global cap.
    pub lights_uploaded: u32,
    /// Submitted lights discarded before cluster assignment.
    pub lights_dropped: u32,
    /// A completed cluster-cull readback has populated the fields below.
    pub cluster_sampled: bool,
    /// Number of clusters whose candidate count exceeded the hard cap.
    pub cluster_overflowed: u32,
    /// Total candidate references discarded across overflowing clusters.
    pub cluster_dropped: u32,
    /// Largest unclamped candidate count observed in any cluster.
    pub cluster_max_lights: u32,
    /// Total BLAS device memory in bytes — static (mesh-keyed) plus skinned
    /// (per-entity).
    ///
    /// #3999 — the acceleration manager computed all five of the figures
    /// below and exposed each behind a `pub` accessor, three of whose
    /// docstrings named a consumer that did not exist (a `tex.stats` command
    /// that was never registered, and two unit tests that were never
    /// written). BLAS device residency and the deferred-destroy backlog were
    /// therefore not readable from a running engine at all — which is
    /// precisely the accounting the #3840 work computed and
    /// `REN-2026-09-06-D1-01` describes going wrong. `rt.integrity` already
    /// crosses renderer → resource → console every frame, so these ride it
    /// rather than growing a second telemetry channel.
    ///
    /// Deliberately absent from [`Self::verdict`]: residency is a magnitude,
    /// not a correctness predicate, and there is no threshold here that
    /// should turn a PASS into a FAIL.
    pub blas_total_bytes: u64,
    /// Static (mesh-keyed) BLAS bytes — the LRU-evictable subset of
    /// [`Self::blas_total_bytes`], and the figure residency-budget decisions
    /// are made against.
    pub blas_static_bytes: u64,
    /// Static-BLAS bytes already deducted from [`Self::blas_static_bytes`]
    /// but not yet freed, because their entries are waiting out the
    /// deferred-destroy countdown. The gap between the paper figure and true
    /// residency; the number a batch can overshoot its budget by.
    pub blas_pending_destroy_bytes: u64,
    /// Entries waiting in the deferred-destroy BLAS queue.
    pub blas_pending_destroy_count: u32,
    /// Retired scratch buffers waiting in the deferred-destroy scratch queue.
    pub scratch_pending_destroy_count: u32,
    /// Textures waiting in `TextureRegistry`'s deferred-destroy queues.
    ///
    /// #4117 — the texture-side twin of the two BLAS/scratch backlogs above:
    /// the registry computed it behind a `pub` accessor whose doc named a
    /// telemetry consumer that did not exist, so a stalled
    /// `tick_deferred_destroy` would only have surfaced later as VRAM
    /// pressure. Telemetry like its siblings; not part of the verdict.
    pub texture_pending_destroy_count: u32,
    /// Moved stable surface IDs the last instance build submitted to the
    /// shadow-history mover list (#6250, scene set binding 25).
    ///
    /// #6493 — the list is capped at `RESTIR_MAX_MOVED_SURFACES`, and every
    /// animated skinned part counts separately, so a crowd overflows it. The
    /// overflow surfaces as a warn on every frame; it is logged
    /// once per episode now and read here instead. Telemetry, not verdict: an
    /// over-cap mover still taints through the hit arm, so the image cost is
    /// bounded and a populated scene must not turn the verdict red.
    pub moved_surfaces_submitted: u32,
    /// Of [`Self::moved_surfaces_submitted`], the IDs that fit the list (the
    /// first `RESTIR_MAX_MOVED_SURFACES` in draw-sort order).
    pub moved_surfaces_kept: u32,
}

impl RtIntegrityStats {
    /// Stable four-state verdict for automation and operator diagnostics.
    pub fn verdict(&self) -> &'static str {
        if !self.sampled || !self.cluster_sampled {
            "PENDING"
        } else if !self.rt_supported {
            "UNSUPPORTED"
        } else if self.rt_flag
            && self.tlas_build_succeeded
            && self.tlas_emitted == self.tlas_eligible
            && self.missing_skinned_blas == 0
            && self.missing_rigid_blas == 0
            && self.missing_ssbo_instance == 0
            && self.non_finite_transform == 0
            && self.lights_dropped == 0
            && self.cluster_overflowed == 0
            && self.cluster_dropped == 0
        {
            "PASS"
        } else {
            "FAIL"
        }
    }

    /// Machine-readable line shared by the console and benchmark harness.
    pub fn machine_line(&self) -> String {
        format!(
            "rt-integrity: frame={} sampled={} rt_supported={} rt_flag={} \
             tlas_build={} tlas_eligible={} tlas_emitted={} \
             missing_skinned={} missing_rigid={} missing_ssbo={} \
             non_finite_transform={} \
             lights_submitted={} lights_uploaded={} lights_dropped={} \
             cluster_sampled={} cluster_overflowed={} cluster_dropped={} \
             cluster_max={} \
             blas_total_bytes={} blas_static_bytes={} \
             blas_pending_destroy_bytes={} blas_pending_destroy_count={} \
             scratch_pending_destroy_count={} texture_pending_destroy_count={} \
             moved_surfaces={} moved_surfaces_kept={} \
             verdict={}",
            self.frame,
            u8::from(self.sampled),
            u8::from(self.rt_supported),
            u8::from(self.rt_flag),
            u8::from(self.tlas_build_succeeded),
            self.tlas_eligible,
            self.tlas_emitted,
            self.missing_skinned_blas,
            self.missing_rigid_blas,
            self.missing_ssbo_instance,
            self.non_finite_transform,
            self.lights_submitted,
            self.lights_uploaded,
            self.lights_dropped,
            u8::from(self.cluster_sampled),
            self.cluster_overflowed,
            self.cluster_dropped,
            self.cluster_max_lights,
            self.blas_total_bytes,
            self.blas_static_bytes,
            self.blas_pending_destroy_bytes,
            self.blas_pending_destroy_count,
            self.scratch_pending_destroy_count,
            self.texture_pending_destroy_count,
            self.moved_surfaces_submitted,
            self.moved_surfaces_kept,
            self.verdict(),
        )
    }
}

impl Resource for RtIntegrityStats {}

/// One `--rt-test-lod-telemetry` read-back of the main pass's GI counters (RCG-DBG-002).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GiCacheTelemetry {
    /// Fragments that reached the RT-LOD stage.
    pub fragments: u32,
    /// Fragments that took the traced share this frame.
    pub gi_traced: u32,
    /// Fragments the footprint gate cut from the traced share.
    pub gi_lod_culled: u32,
    /// Traced-share pixels the radiance cache resolved. 0 until a shader looks the cache up.
    pub cache_resolved: u32,
    /// Cache lookups that missed. 0 until a shader looks the cache up.
    pub cache_misses: u32,
}

/// What `gi.cache` prints (RCG-DBG-003): the radiance cache's state and the GI coverage counters.
///
/// The renderer fills it once per frame. The hash-grid radiance cache is
/// allocated; per-visibility-class coverage has no source yet
/// ([`GiCacheStats::lines`] says so instead of printing zeros).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GiCacheStats {
    /// A renderer frame has populated this resource.
    pub sampled: bool,
    /// The ray quality tier in force this frame.
    pub ray_quality_tier: u32,
    /// One update path per `stride x stride` pixel block; 0 traces none (RCG-UPD-001).
    pub update_stride: u32,
    /// The last telemetry sample, present only when the engine runs with `--rt-test-lod-telemetry`.
    pub telemetry: Option<GiCacheTelemetry>,
    /// Whether the radiance cache buffer + pipelines are allocated (RCG-CACHE-001).
    pub cache_allocated: bool,
    /// Number of hash-grid entries in the fixed-size cache table (0 if unallocated).
    pub cache_entry_count: u32,
    /// Number of logarithmic levels in the cache level scheme (0 if unallocated).
    pub cache_level_count: u32,
    /// Resident cache memory in MiB (0 if unallocated).
    pub cache_size_mib: u32,
    /// Voxel edge per level (world units); `[0; 8]` if unallocated. Levels
    /// past `cache_level_count` are unused.
    pub cache_voxel_edges: [u32; 8],
    /// Occupied entries this frame (RCG-MEM-002); `None` if no readback.
    pub cache_occupancy: Option<u32>,
    /// Entries evicted this frame; `None` if no readback.
    pub cache_evictions: Option<u32>,
}

impl GiCacheStats {
    /// The `gi.cache` output, one line per fact.
    pub fn lines(&self) -> Vec<String> {
        if !self.sampled {
            return vec!["gi.cache: no frame has been rendered yet".to_string()];
        }
        let mut lines = vec![if self.cache_allocated {
            format!(
                "gi.cache: radiance cache allocated; size_mib={} entries={} levels={}",
                self.cache_size_mib, self.cache_entry_count, self.cache_level_count
            )
        } else {
            "gi.cache: the radiance cache is not allocated (RCG-CACHE-001); occupancy, evictions, voxel edge per level and coverage per visibility class have no source yet".to_string()
        }];

        if self.cache_allocated {
            // Per-level voxel edge (RCG-DBG-003): world units per voxel at
            // each logarithmic level; voxel size = scene_scale * base^level.
            let max_levels = (self.cache_level_count as usize).min(8);
            let mut edge_line = String::from("  voxel_edge_per_level:");
            for (level, edge) in self.cache_voxel_edges.iter().enumerate().take(max_levels) {
                edge_line.push_str(&format!(" L{level}={edge}"));
            }
            lines.push(edge_line);
        }

        lines.push(format!(
            "  ray_quality_tier={} update_stride={} ({})",
            self.ray_quality_tier,
            self.update_stride,
            if self.update_stride == 0 {
                "no update paths".to_string()
            } else {
                format!("one update path per {0}x{0} pixel block", self.update_stride)
            }
        ));

        // Update fraction: one update path per stride×stride pixel block.
        let update_fraction = if self.update_stride == 0 {
            0.0
        } else {
            let stride_sq =
                u64::from(self.update_stride) * u64::from(self.update_stride);
            1.0 / (stride_sq as f64)
        };
        lines.push(format!("  update_fraction={update_fraction:.4}"));

        // Occupancy / evictions (RCG-MEM-002, RCG-DBG-003): read back from
        // the cache header when the renderer provides it.
        lines.push(match self.cache_occupancy {
            Some(occupied) => format!("  occupancy={occupied}"),
            None => "  occupancy: no source yet".to_string(),
        });
        lines.push(match self.cache_evictions {
            Some(evicted) => format!("  evictions={evicted}"),
            None => "  evictions: no source yet".to_string(),
        });
        // Coverage per visibility class (RCG-DBG-003): not yet instrumented.
        lines.push("  coverage_per_visibility_class: no source yet".to_string());

        match self.telemetry {
            None => lines.push(
                "  telemetry: off (start the engine with --rt-test-lod-telemetry for the GI counters)".to_string(),
            ),
            Some(t) => {
                lines.push(format!(
                    "  fragments={} gi_traced={} gi_lod_culled={} cache_resolved={} cache_misses={}",
                    t.fragments, t.gi_traced, t.gi_lod_culled, t.cache_resolved, t.cache_misses
                ));
                let lookups = u64::from(t.cache_resolved) + u64::from(t.cache_misses);
                lines.push(if lookups == 0 {
                    "  miss_fraction: n/a (no cache lookups; a zero here is not evidence of coverage)".to_string()
                } else {
                    format!("  miss_fraction={:.4}", f64::from(t.cache_misses) / lookups as f64)
                });
            }
        }
        lines
    }
}

impl Resource for GiCacheStats {}

/// HAIR-SHD-008 — the numerator of the hair shadow walk exhaustion metric
/// (PRD § 8), from the latest retired frame.
#[derive(Debug, Default, Clone, Copy)]
pub struct HairWalkStats {
    /// A renderer frame has populated this resource.
    pub sampled: bool,
    /// Surface shadow walks that used every alpha-skip layer inside hair.
    pub exhausted: u32,
}

impl Resource for HairWalkStats {}

/// Live-residency LOD coverage audit (EX-10/11 / #2371).
///
/// Distinct from [`RtIntegrityStats`] (renderer-side, TLAS/light budget) —
/// this covers the exterior LOD streaming ring's own state-consistency
/// invariants: no two resident quads (or a quad and a resident full-detail
/// cell) claim the same ground, every quad the current band ladder wants is
/// either resident or a confirmed permanent miss, and no quad key is
/// flapping in and out of residency across a traversal. The pure geometry
/// and churn-tracking logic lives in `byroredux::cell_loader::lod_coverage`
/// (binary-crate-only, no `crates/core` dependency); this resource is just
/// the stable snapshot `lod.coverage` and smoke-test gates read.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LodCoverageStats {
    /// At least one reconcile has populated this resource.
    pub sampled: bool,
    /// The most recent reconcile reported every desired quad coordinate
    /// resident or a confirmed miss — no outstanding streaming work.
    pub settled: bool,
    /// Resident quad pairs (terrain-vs-terrain, object-vs-object) whose
    /// cell footprints intersect. Always 0 unless state has drifted away
    /// from the quadtree-descent invariant `lod_bands` proves by
    /// construction.
    pub overlaps: u32,
    /// Resident LOD quads (terrain or object) whose footprint intersects a
    /// still-resident full-detail cell — the cross-scheme boundary #1866 /
    /// #1871 keep conservative specifically to hold this at 0.
    pub full_detail_overlaps: u32,
    /// Resident object-LOD `.bto` quads whose footprint intersects the cell
    /// of a resident `VisibleWhenDistant`-flagged full REFR — the runtime
    /// half of the VWD culling rule (EXAL §5.2): a full model and its own
    /// `.bto` proxy must never both be resident over the same ground.
    /// Always 0 today because full REFRs and object-LOD quads are gated on
    /// disjoint rings (#1866); this is the live audit that would catch a
    /// regression the day anything decouples that radius, in place of an
    /// active per-record cull (still deliberately unbuilt — see
    /// `byroredux::components::VisibleWhenDistant`'s own doc for why).
    pub vwd_full_model_overlaps: u32,
    /// Terrain LOD quad keys that left residency and later returned —
    /// real thrash, not merely an in-flight load superseded by the next
    /// boundary crossing (see `streaming::StreamingTelemetry::superseded_lod`
    /// for that narrower signal).
    pub terrain_churn: u32,
    /// Same as `terrain_churn`, for the baked object-LOD `.bto` scheme.
    pub object_churn: u32,
    /// Resident terrain LOD quad count at the last sample.
    pub terrain_resident: u32,
    /// Resident object LOD quads that spawned at least one entity, at the last sample. Empty sentinels are
    /// not counted, here or in the object overlap counts (#7434).
    pub object_resident: u32,
    /// DLOD-GATE-001 — resident tree-LOD units across every tree family: one per `.btt` or `.dtl` file, and
    /// one per Oblivion `.lod` cell with at least one TREE group drawn. Empty sentinels (a quad whose file
    /// held nothing drawable) are not counted.
    pub tree_resident: u32,
    /// DLOD-GATE-002 — resident Oblivion placement-LOD cells (the per-cell `_far.nif` scheme).
    pub placement_resident: u32,
    /// DLOD-GATE-004 — tree-LOD units that left residency and later returned, with `terrain_churn`'s
    /// settled-snapshot semantics.
    pub tree_churn: u32,
    /// DLOD-GATE-005 — object-LOD moat cells: non-resident cells within one finest-quad edge of the
    /// resident full-detail set, inside the object ring, covered by no resolved object quad (drawn, or an
    /// empty sentinel) and not known to be unauthored. Reported, not yet part of [`Self::verdict`]: it reads nonzero until the per-cell
    /// segment suppression of Phase 3 lands.
    pub object_moat_cells: u32,
    /// DLOD-GATE-005 — the same measure for the tree ring.
    pub tree_moat_cells: u32,
    /// #6093 — distant-LOD quads the last reconcile held back because the
    /// geometry pool was closed to uploads (#6092). The ring has nothing left
    /// it can try, so it reads as complete, but the horizon lost these quads:
    /// a non-zero count is a failing verdict, not a settled ring.
    pub held_back: u32,
}

impl LodCoverageStats {
    /// Stable three-state verdict for the console command and smoke-test
    /// gates. Unlike [`RtIntegrityStats::verdict`], this has no separate
    /// `UNSUPPORTED` state.
    pub fn verdict(&self) -> &'static str {
        if !self.sampled {
            "PENDING"
        } else if self.overlaps == 0
            && self.full_detail_overlaps == 0
            && self.vwd_full_model_overlaps == 0
            && self.settled
            && self.held_back == 0
            && self.terrain_churn == 0
            && self.object_churn == 0
            && self.tree_churn == 0
        {
            "PASS"
        } else {
            "FAIL"
        }
    }

    /// Machine-readable line shared by the console command and (future)
    /// benchmark harness — same convention as
    /// [`RtIntegrityStats::machine_line`].
    pub fn machine_line(&self) -> String {
        format!(
            "lod-coverage: sampled={} settled={} overlaps={} full_detail_overlaps={} \
             vwd_full_model_overlaps={} terrain_churn={} object_churn={} tree_churn={} \
             terrain_resident={} object_resident={} tree_resident={} placement_resident={} \
             object_moat_cells={} tree_moat_cells={} held_back={} verdict={}",
            u8::from(self.sampled),
            u8::from(self.settled),
            self.overlaps,
            self.full_detail_overlaps,
            self.vwd_full_model_overlaps,
            self.terrain_churn,
            self.object_churn,
            self.tree_churn,
            self.terrain_resident,
            self.object_resident,
            self.tree_resident,
            self.placement_resident,
            self.object_moat_cells,
            self.tree_moat_cells,
            self.held_back,
            self.verdict(),
        )
    }
}

impl Resource for LodCoverageStats {}

/// Shadow-ray visibility-mask census over the instances the most recent
/// TLAS build emitted (#3305).
///
/// `acceleration::predicates::shadow_mask_for_instance` assigns each
/// instance one visibility bucket, and the exterior sun's shadow rays cull
/// on `VISIBILITY_MASK_ALL_OPAQUE` (bits 0–3). `VISIBILITY_LAYER_EFFECT` is
/// bit 5, so an instance routed there casts no shadow — deliberately, since
/// #2224/#2227 established that blended proxies must not become structural
/// occluders.
///
/// The routing is by *precedence*, not by render layer: refractive glass
/// wins first, then `alpha_blend` or an effect/fire-refraction material
/// kind, and only then does `RenderLayer` decide. So an actor draw carrying
/// any of those never reaches `VISIBILITY_LAYER_DYNAMIC_ACTOR` at all.
///
/// That is the hypothesis #3305 needs to test against a live scene, and it
/// is readable from a RenderDoc capture of one instance's
/// mask byte. The `actor_diverted_*` counters make it readable from
/// `byro-dbg` instead: with a creature on screen and no ground-contact
/// shadow, a non-zero divert count names the cause, and an all-zero one
/// clears the mask system and sends the search back to the BLAS/refit
/// candidates.
///
/// Counted at the point the mask is assigned, so these describe instances
/// that actually reached the TLAS. A draw that lost its BLAS never appears
/// here — [`RtIntegrityStats`]'s `missing_*` counters own that case, and the
/// two commands are meant to be read together.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ShadowMaskCensus {
    /// Monotonic renderer frame this census was gathered on.
    pub frame: u64,
    /// At least one TLAS build has populated this resource.
    pub sampled: bool,

    // ── emitted instances by assigned visibility bucket ──
    /// `VISIBILITY_LAYER_ARCHITECTURE` (bit 0).
    pub architecture: u32,
    /// `VISIBILITY_LAYER_STATIC_PROP` (bit 1).
    pub static_prop: u32,
    /// `VISIBILITY_LAYER_DYNAMIC_ACTOR` (bit 2).
    pub dynamic_actor: u32,
    /// `VISIBILITY_LAYER_FOLIAGE` (bit 3).
    pub foliage: u32,
    /// `VISIBILITY_LAYER_EFFECT` (bit 5) — outside `ALL_OPAQUE`, so these
    /// cast no shadow.
    pub effect: u32,
    /// `VISIBILITY_LAYER_GLASS` (bit 4) — also outside `ALL_OPAQUE`.
    pub glass: u32,

    // ── the #3305 question ──
    /// Emitted instances whose draw declared `RenderLayer::Actor`.
    pub actor_layer_total: u32,
    /// ...of those, diverted to `GLASS` by the refractive-glass test.
    pub actor_diverted_glass: u32,
    /// ...diverted to `EFFECT` by `MATERIAL_KIND_EFFECT_SHADER`.
    pub actor_diverted_effect_shader: u32,
    /// ...diverted to `EFFECT` by `MATERIAL_KIND_FIRE_REFRACTION`.
    pub actor_diverted_fire_refraction: u32,
}

impl ShadowMaskCensus {
    /// Actor-layer instances that did not reach
    /// `VISIBILITY_LAYER_DYNAMIC_ACTOR`, and therefore cast no shadow.
    ///
    /// The three causes partition this total: they are attributed in the
    /// same precedence order `shadow_mask_for_instance` tests them, so an
    /// instance that is both refractive glass and `alpha_blend` is counted
    /// once, under glass. There is deliberately no `alpha_blend` cause:
    /// since 84bbc44ed blended Actor draws keep the opaque bucket, so the
    /// alpha test in the divert chain can never fire for an actor (#4518).
    pub fn actor_diverted(&self) -> u32 {
        self.actor_diverted_glass
            + self.actor_diverted_effect_shader
            + self.actor_diverted_fire_refraction
    }

    /// Total emitted instances the census accounted for.
    pub fn total(&self) -> u32 {
        self.architecture
            + self.static_prop
            + self.dynamic_actor
            + self.foliage
            + self.effect
            + self.glass
    }

    /// Instances in a bucket the sun's `ALL_OPAQUE` shadow rays cannot see.
    pub fn shadow_invisible(&self) -> u32 {
        self.effect + self.glass
    }

    /// `PENDING` before the first build; `CLEAR` when no actor-layer
    /// instance was diverted (the mask system is not the cause of a missing
    /// actor shadow); `DIVERTED` when at least one was.
    ///
    /// `DIVERTED` is not by itself a defect — a blended fur or effect
    /// sub-mesh on an otherwise opaque actor is normal and still leaves the
    /// body casting a shadow. It is a defect only when it accounts for
    /// *every* draw of an actor that visibly has no shadow, which is why
    /// `actor_layer_total` is reported next to it.
    pub fn verdict(&self) -> &'static str {
        if !self.sampled {
            "PENDING"
        } else if self.actor_diverted() == 0 {
            "CLEAR"
        } else {
            "DIVERTED"
        }
    }

    /// Machine-readable line shared by the console command and any harness
    /// — same convention as [`RtIntegrityStats::machine_line`].
    pub fn machine_line(&self) -> String {
        format!(
            "shadow-masks: frame={} sampled={} total={} architecture={} static_prop={} \
             dynamic_actor={} foliage={} effect={} glass={} shadow_invisible={} \
             actor_layer_total={} actor_diverted={} actor_diverted_glass={} \
             actor_diverted_effect_shader={} \
             actor_diverted_fire_refraction={} verdict={}",
            self.frame,
            u8::from(self.sampled),
            self.total(),
            self.architecture,
            self.static_prop,
            self.dynamic_actor,
            self.foliage,
            self.effect,
            self.glass,
            self.shadow_invisible(),
            self.actor_layer_total,
            self.actor_diverted(),
            self.actor_diverted_glass,
            self.actor_diverted_effect_shader,
            self.actor_diverted_fire_refraction,
            self.verdict(),
        )
    }
}

impl Resource for ShadowMaskCensus {}

/// Adjacent-loaded-cell terrain-seam agreement audit (EX-10/11 item 7,
/// #2371) — the live consumer of
/// `byroredux::cell_loader::terrain_seam::check_seam`. Sampled from
/// `state.loaded`'s currently-resident grid tiles on every streaming
/// reconcile, same cadence as [`LodCoverageStats`]; the accounting logic
/// itself lives in the binary crate (`streaming_helpers::
/// update_terrain_seam_stats`) for the same reason `LodCoverageStats`'s
/// does — this resource is just the stable snapshot the console command
/// and smoke-test gate read.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TerrainSeamStats {
    /// At least one reconcile has populated this resource.
    pub sampled: bool,
    /// Adjacent resident-cell pairs actually compared (both sides had a
    /// parsed LAND heightmap — pairs where one or both lack LAND, or one
    /// side isn't loaded at all, aren't counted).
    pub pairs_checked: u32,
    /// Of `pairs_checked`, how many disagreed on at least one shared-edge
    /// **height** vertex — the real geometric-crack signal, and what
    /// [`Self::verdict`] fails on. Deliberately height-only, not
    /// `!SeamReport::is_clean()` (which also counts `normal_mismatch_pairs`
    /// below): a live FO4 Commonwealth run (2026-08-26) measured
    /// near-perfect height agreement (3 mismatched vertices across 17
    /// pairs) alongside pervasive VNML raw-byte disagreement (15/17 pairs)
    /// — a pattern consistent with each cell computing its own boundary
    /// normal one-sidedly at authoring time (a plausible per-game
    /// convention, matching the already-documented FO4 `_msn`-vs-Skyrim-`_n`
    /// LOD-normal precedent), not a shared-edge geometric crack. Folding
    /// normal disagreement into this field would make every FO4 boundary
    /// smoke run hard-fail on an unconfirmed signal.
    pub pairs_dirty: u32,
    /// Sum of disagreeing edge-vertex counts across every height-dirty pair
    /// — severity, not just incident count (one pair off by one vertex vs.
    /// a whole edge disagreeing are both "1 dirty pair" but very
    /// different problems).
    pub height_mismatch_vertices: u32,
    /// Pairs whose `VNML` raw bytes disagree at the shared edge.
    /// Informational only — does **not** affect [`Self::pairs_dirty`] or
    /// [`Self::verdict`] (see `pairs_dirty`'s doc for why). A future
    /// session with visual-inspection or RenderDoc time to confirm whether
    /// this produces an actual visible lighting seam can fold it back into
    /// the hard-fail criterion if warranted.
    pub normal_mismatch_pairs: u32,
    /// Every height-dirty pair as `(a, b)` grid cells (`a` west/south of
    /// `b`), kept sorted by [`Self::note_dirty_pair`] so it does not depend on
    /// the resident set's iteration order. It lets a gate tell *which* seams
    /// are cracked: counts alone cannot distinguish known stock cracks from
    /// new ones of the same size (#6458), and the first pair alone cannot
    /// speak for the rest (#7569).
    pub dirty_pairs: Vec<((i32, i32), (i32, i32))>,
}

/// One seam pair as the machine line spells it: `gx,gy/gx,gy`.
fn seam_pair_label(&((ax, ay), (bx, by)): &((i32, i32), (i32, i32))) -> String {
    format!("{ax},{ay}/{bx},{by}")
}

impl TerrainSeamStats {
    /// Add a height-dirty pair to [`Self::dirty_pairs`], keeping it sorted.
    pub fn note_dirty_pair(&mut self, a: (i32, i32), b: (i32, i32)) {
        if let Err(at) = self.dirty_pairs.binary_search(&(a, b)) {
            self.dirty_pairs.insert(at, (a, b));
        }
    }

    /// The lexicographically smallest dirty pair as the machine line spells
    /// it: `gx,gy/gx,gy` (e.g. `3,0/4,0`), or `none`.
    pub fn first_dirty_pair_label(&self) -> String {
        self.dirty_pairs
            .first()
            .map_or_else(|| "none".to_string(), seam_pair_label)
    }

    /// Every dirty pair in order, `;`-separated (`0,-8/0,-7;1,-8/1,-7`), or
    /// `none`. One token: the line's fields are space-separated.
    pub fn dirty_pair_list_label(&self) -> String {
        if self.dirty_pairs.is_empty() {
            return "none".to_string();
        }
        self.dirty_pairs
            .iter()
            .map(seam_pair_label)
            .collect::<Vec<_>>()
            .join(";")
    }

    /// Stable three-state verdict, same shape as
    /// [`LodCoverageStats::verdict`] (no `UNSUPPORTED` state, unlike the
    /// four-state [`RtIntegrityStats::verdict`]). Height-only
    /// — see [`Self::pairs_dirty`]'s doc for why `normal_mismatch_pairs`
    /// doesn't factor in.
    pub fn verdict(&self) -> &'static str {
        if !self.sampled {
            "PENDING"
        } else if self.pairs_dirty == 0 {
            "PASS"
        } else {
            "FAIL"
        }
    }

    /// Machine-readable line, same convention as
    /// [`LodCoverageStats::machine_line`].
    pub fn machine_line(&self) -> String {
        format!(
            "terrain-seams: sampled={} pairs_checked={} pairs_dirty={} \
             height_mismatch_vertices={} normal_mismatch_pairs={} \
             first_dirty_pair={} dirty_pair_list={} verdict={}",
            u8::from(self.sampled),
            self.pairs_checked,
            self.pairs_dirty,
            self.height_mismatch_vertices,
            self.normal_mismatch_pairs,
            self.first_dirty_pair_label(),
            self.dirty_pair_list_label(),
            self.verdict(),
        )
    }
}

impl Resource for TerrainSeamStats {}

impl SkinCoverageStats {
    /// Visible skinned entities that were neither refit nor deliberately
    /// skipped this frame.
    ///
    /// An entity the unchanged-pose gate skipped (#1195) is covered: its
    /// output buffer and BLAS are already current, which is the condition
    /// the gate tests. It never reaches the refit, so it is counted in
    /// `dispatches_skipped`, not `refits_succeeded` (#7711).
    pub fn missed(&self) -> u32 {
        self.dispatches_total.saturating_sub(
            self.refits_succeeded
                .saturating_add(self.dispatches_skipped),
        )
    }

    /// True when every visible skinned entity was refit or skipped as
    /// unchanged this frame, and no slot creation failed.
    /// Reads correct only after `fill_skin_coverage_stats` populates
    /// the snapshot; before that all counters are 0 and this returns
    /// `true` trivially.
    pub fn fully_covered(&self) -> bool {
        self.missed() == 0 && self.slots_failed == 0
    }
}

/// Format one GPU bracket's elapsed time for a text surface, honouring the
/// bracket's `_active` flag (#2821).
///
/// The `gpu_*_active` mirrors exist so `0.000 ms` can be told apart from "this
/// bracket did not run this snapshot cycle" — the whole point of the #2278
/// plumbing. Every text consumer of a `gpu_*_ms` field must route through this
/// so the console log line, `skin.coverage` and `ctx.upscaler` agree with the
/// egui panel's `n/a` rather than each re-inventing (or losing) the
/// distinction. `precision` is the caller's `{:.N}` — the once-a-second log
/// line uses 1, the diagnostic commands 3.
pub fn format_gpu_bracket_ms(ms: f32, active: bool, precision: usize) -> String {
    if active {
        format!("{ms:.precision$}")
    } else {
        "n/a".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circular_buffer_wraps() {
        let mut stats = DebugStats::default();
        // Fill more than 128 frames
        for i in 0..200 {
            stats.push_frame_time(0.016);
            assert!(stats.frame_count <= FRAME_HISTORY_SIZE);
            if i >= FRAME_HISTORY_SIZE {
                assert_eq!(stats.frame_count, FRAME_HISTORY_SIZE);
            }
        }
        assert_eq!(stats.frame_index, 200 % FRAME_HISTORY_SIZE);
        assert!((stats.avg_fps() - 62.5).abs() < 1.0);
    }

    /// `frames_recorded` must not follow `frame_index` back to 0 when the
    /// window wraps: the SLOW FRAME warning reads it to skip only the
    /// startup frames, and the wrapping cursor muted 4 of every 128.
    #[test]
    fn frames_recorded_does_not_wrap_with_the_cursor() {
        let mut stats = DebugStats::default();
        for _ in 0..FRAME_HISTORY_SIZE {
            stats.push_frame_time(0.016);
        }
        assert_eq!(stats.frame_index(), 0, "cursor wrapped");
        assert_eq!(stats.frames_recorded(), FRAME_HISTORY_SIZE);
    }
}
