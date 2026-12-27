---
description: "Audit Vulkan queue/AS sync, ECS lock ordering, scheduler access declarations, RwLock patterns, deadlock potential"
argument-hint: "--focus <dimensions> --depth shallow|deep"
---

# Concurrency and Synchronization Audit

Audit ByroRedux for data races, deadlocks, incorrect lock ordering, missing Vulkan synchronization and
thread-safety violations.

**Architecture**: Orchestrator. Each dimension runs as a Task agent (max 3 concurrent).

See `.claude/commands/_audit-common.md` for layout, methodology, dedup, finding format and the
path-reference convention; `.claude/commands/_audit-severity.md` for the scale. Rows that matter here:

| Condition | Minimum Severity |
|-----------|-----------------|
| Data race on Vulkan queue / use-after-free / AS built at wrong address | CRITICAL |
| Vulkan spec violation (missing barrier, fence misuse); missing AS barrier (build → shader read) | HIGH |
| Resource / descriptor / command-buffer leak per frame; missing cleanup on swapchain recreate | HIGH |
| ECS deadlock potential (RwLock ordering violation) | HIGH |
| FFI lifetime violation across the cxx bridge | CRITICAL |

Dimensions run by blast radius. Each has `Paths:` and `First step:`; skip a dimension whose Paths have
no commits since the last `AUDIT_CONCURRENCY_*` report.

## Parameters (from $ARGUMENTS)

- `--focus <dimensions>`: comma-separated dimension numbers (e.g. `1,3`). Default: all 7.
- `--depth shallow|deep`: `shallow` = barrier/lock presence; `deep` = trace concurrent paths and timing windows. Default `deep`.

## Extra Per-Finding Fields

- **Dimension**: Vulkan Queue & AS Sync | Compute → AS → Fragment Chains | ECS Lock Ordering | Scheduler Access Declarations | RwLock Patterns (Resource↔Storage, Physics) | Resource Lifecycle | Worker Threads
- **Trigger Conditions**: exact timing/concurrency window to reproduce.
- **Verification Path** (Vulkan-sync): `cargo test`, validation layer, or only RenderDoc.

## Speculative-fix guardrail (read before reporting any Vulkan-sync finding)

Barrier / stage-mask / layout / semaphore bugs are largely **invisible to `cargo test`**. Do not
propose a change on reasoning alone; frame it as **"needs validation-layer or RenderDoc confirmation"**
and name the confirming signal (a `VUID-*` message, a RenderDoc resource-state mismatch, a visible
artifact). "This barrier looks wrong" is a HYPOTHESIS row, not a fix.

- **Cheapest evidence**: `BYRO_VALIDATION=<v>` (`crates/renderer/src/vulkan/instance.rs`,
  `validation_enabled`) enables the Khronos layer + Synchronization Validation in a **release** build;
  `BYRO_VALIDATION=gpuav` adds GPU-assisted validation. Messages route into the Rust log. A
  sync-validation RAW/WAR/WAW hazard count is the confirmed-bug signal; capture before escalating past
  HYPOTHESIS.
- **A host fence wait is not a device edge.** `sync_and_acquire_frame.rs` waits on EVERY
  frame-in-flight fence, so frames never overlap on the queue — yet sync validation models the queue and
  only sees barriers (#4177/#4179/#4181/#4293). Do not dismiss a validation-reported hazard because "the
  fence covers it", and do not justify a barrier by "frames can overlap".
- HOST_WRITE→shader barriers are defense-in-depth, not a spec requirement (host writes before
  `queue_submit` are already visible, #4182) — an "unneeded" one is not a finding.

## Phase 1: Setup

1. Parse `$ARGUMENTS`. 2. `mkdir -p /tmp/audit/concurrency`. Toolchain: every `cargo test -p byroredux` / `--workspace`
   step below needs rustc >= 1.97 (wasmtime 51 / cranelift 0.138 MSRV since 2c67d2e88; it was 1.94 under #4466; the repo pins 1.100.0, 3c9949ec9) —
   rustup cargo per `docs/contributing.md` § Toolchain note — or the bin crate gives no feedback.
3. `gh issue list --repo matiaszanolli/ByroRedux --limit 200 --json number,title,state,labels > /tmp/audit/concurrency/issues.json`

## Phase 2: Launch Dimension Agents

### Dimension 1: Vulkan Queue & Acceleration-Structure Sync (CRITICAL surface)
Paths: `crates/renderer/src/vulkan/{sync.rs,texture.rs}`, `crates/renderer/src/vulkan/context/{init,init_stages,draw,sync_and_acquire_frame,resize,skinned_blas_refit}.rs`, `crates/renderer/src/vulkan/acceleration/`
First step: `git log --since=<last-report-date> --format='%h %s' -- crates/renderer/src/vulkan/{sync.rs,acceleration,context}`
**Checklist**:
- **Queue submission is single-Mutex.** `graphics_queue` / `present_queue` are `Arc<Mutex<vk::Queue>>`
  (created in `context/init.rs`; the per-pass construction arms moved to `context/init_stages.rs` by #6143, 3e6f6b66a; `present_queue` is an `Arc::clone` of the graphics queue when the
  families match, so one Mutex serialises submits + presents). Vulkan requires external synchronization
  (`VUID-vkQueueSubmit-queue-00893`): bind the `MutexGuard` and keep it across `queue_submit` /
  `queue_present` even though `vk::Queue` is `Copy` (a temporary `.lock().unwrap()` drops at end of
  statement — `draw.rs` documents this at the submit). Release before any `wait_for_fences`. Also check the
  one-time-command submit in `texture.rs` (`one_time_lock_scope_tests` pins lock → submit → unlock → wait, #1713;
  the queue acquire inside the fence window is `lock_recovering`, the fence lock still `expect`s by design and
  `VulkanContext::drop` recovers it — #5209). The helper's wait-failure arm frees its command buffer / fence only on
  `ERROR_DEVICE_LOST`; any other error leaves a possibly-pending submission alone and poisons the reusable-fence mutex
  via a caught panic (#5270, d194f7d60; pinned by `wait_failure_arm_disposes_only_on_device_loss`).
- **Frame-in-flight discipline (the both-slots wait).** `sync_and_acquire_frame.rs` waits on all
  `in_flight` fences before re-recording; that is the safety argument for the immediate scratch free in
  `build_skinned_blas_batched_on_cmd`, the TLAS resize, and every non-per-FIF resource. It is
  device-idle-equivalent only at `MAX_FRAMES_IN_FLIGHT == 2`. The wait is a known throughput cost (dominates GPU-bound
  frames), not a sync bug: narrowing it is tracked as #5365 (open; preconditions: per-FIF or deferred-destroy riders, the
  SVGF previous-slot G-buffer read's in-command-buffer barrier — #282 is closed on the wait, the barrier is still owed — and a
  `BYRO_VALIDATION=1` run on both upscaler modes; the rider list also names `linear_capture_staging` since M-LIGHT RLT-REF-007) — do not re-file it. Guard: the const-assert in `sync.rs`
  (#870), `the_all_slots_wait_argument_is_pinned` (the rider list; re-derive it in the same change that narrows the wait) and
  `frames_in_flight_contract_names_every_dependent_resource` (#3643) — confirm none
  is `#[ignore]`d and a FIF bump would fail them. `image_available[frame]` must not be reused while an
  acquire is pending (comment block at the acquire → submit window); `render_finished` is per swapchain
  image (`render_finished_is_sized_and_indexed_per_swapchain_image`).
- **AS build → read barriers.** BLAS/TLAS builds/refits read later by ray queries need
  `ACCELERATION_STRUCTURE_WRITE_KHR → ..._READ_KHR` before the fragment consumer: static
  (`blas_static.rs`), skinned refit (`blas_skinned.rs`; `record_scratch_serialize_barrier` dst is WRITE|READ,
  #1790; scratch-serialize before the static batch's first build, #4177; the refit publish lives in
  `context/skinned_blas_refit.rs`), TLAS (`tlas.rs`; BLAS writes published to the TLAS build at frame
  scope, #4179). Missing/wrong-stage = HIGH; CRITICAL if the AS was built at a wrong/stale address.
- **AS build INPUT access flag (commit 507945d8).** Inputs to a build (instance copy → TLAS in `tlas.rs`;
  skinned-vertex compute write → BLAS build in `skinned_blas_refit.rs`) use `SHADER_READ` at the
  `ACCELERATION_STRUCTURE_BUILD` stage, not `ACCELERATION_STRUCTURE_READ_KHR`. Confirm via a `BYRO_VALIDATION` run.
- **Deferred destruction vs in-flight reads.** BLAS entries route through `pending_destroy_blas`
  (commit a476b256), BLAS scratch through `pending_destroy_scratch` (#1782); the tick runs AFTER the fence
  wait (`sync_and_acquire_frame.rs`, alongside the mesh and texture ticks) and shutdown drains. Any new
  immediate `destroy_acceleration_structure` at an eviction site = CRITICAL UAF. The skinned-batch scratch
  grow is deliberately immediate (both-slots wait) — not a missed deferral (#3643).
- **Swapchain recreate.** `recreate_swapchain` (`context/resize.rs`) idles the device
  (`device_wait_idle`) before destroying swapchain-dependent resources. The TLAS-resize `device_wait_idle`
  (`tlas.rs`, #1390) is belt-and-suspenders behind the both-slots wait.
- **Blocking one-time submits.** BLAS initial builds and staging copies fence-wait; flag one inside the
  per-frame path. The overlay uploads (HUD via `write_rgba_inplace`, Ruffle UI via `update_rgba`) are no
  longer one: both queue into `texture_registry/dynamic_rgba.rs`, which `record_pending_rgba_uploads`
  (called from `context/begin_frame_recording.rs`) records into the frame's own command buffer through a
  per-FIF staging arena, with barriers ordering prior sampling before the copy; an update is consumed only
  when that frame's submit succeeds (`note_frame_submitted` → `submitted(slot)`). Guards:
  `rgba_updates_use_the_frame_command_buffer_and_keep_descriptors`,
  `only_the_submitted_recording_consumes_its_pixels`. The HUD's `texture_handles: [u32; 3]` rotation is now a
  driver choice, not hazard protection. Check the extent-change path (new image, old one deferred) and that
  the staging slot is not rewritten while its frame is in flight. M39 texture promotions ARE a per-frame blocking
  one-time submit by design, and since #6629 (7e84795be) streaming defaults to `Auto` (BA2 textures stream; `Off` removes the submit): `VulkanContext::flush_texture_streaming` (`context/telemetry.rs`, called after
  `TextureStreamer::step` and before `draw_frame`; its twin `prepare_texture_streaming` sets the budget before the wanted
  pass hands out reads, 612bb68a8, `the_budget_is_set_before_the_wanted_pass_and_changes_flush_after_the_reads` in
  `byroredux/src/app_frame.rs`) runs `flush_pending_promotions` through the same sub-batch fence-wait path as first uploads
  (`texture_registry/upload.rs`), bounded by `MAX_PROMOTION_UPLOAD_BYTES_PER_FRAME` and `MAX_RESIDENCY_CHANGES_PER_FRAME`
  (`texture_registry/budget.rs`). Check it takes the graphics-queue Mutex only around the submit, uses the persistent
  `transfer_fence`, and that the new images' descriptor writes reach the frame's slot at its `begin_frame`
  (`texture_registry/descriptors.rs` since #7916; 23f4aeee3 replays the deferred write against the live view, not the one queued; since #6629, f754eee28, the same call also writes the slot's `first_level` into the per-FIF `textureFirstLevel` table at set 0 binding 2, immediate and replay alike, so a frame never pairs a view with another image's level — binding 2 is not `UPDATE_AFTER_BIND`, hence written before a set is first bound); a second submit site per frame is the finding. The chunked global-pool rebuild (`MeshRegistry::rebuild_geometry_ssbo`, `mesh/geometry_ssbo.rs`, one bounded step per call) is the other by-design one: each step is a synchronous one-time submit (`copy_ranges_from` device to device, `copy_bytes_range` from the host tail, `read_range_to_host` on the read-back route; #7721, 44973ee6b), the swap retires the old buffer pair through the mesh `DeferredDestroyQueue`, and `geometry_rebuild_ns` times it because `gpu_timers` cannot bracket it.
**Output**: `/tmp/audit/concurrency/dim_1.md`

### Dimension 2: Compute → AS → Fragment Chains
Paths: `crates/renderer/src/vulkan/{skin_compute,svgf,taa,caustic,water_caustic,volumetrics,bloom,groundcover,sky_cube,material,shadow_filter,restir,radiance_cache}.rs`, `crates/renderer/src/vulkan/{groundcover,volumetrics,sky_cube}/`, `crates/renderer/src/vulkan/context/{post_passes,dispatch_skin_and_cluster,skinned_blas_refit}.rs`
First step: `git log --since=<last-report-date> --format='%h %s' -- crates/renderer/src/vulkan/context/post_passes.rs crates/renderer/src/vulkan/*.rs`
**Checklist**:
- **Skin chain (M29).** Palette build (`skin_compute.rs`) → `COMPUTE_WRITE→SHADER_READ` → per-mesh skin output →
  BLAS refit reads it → fragment ray query. The raster path skins inline in `triangle.vert`, so a
  `VERTEX_INPUT` barrier is not needed until a raster-from-skinned-SSBO path appears. **Second
  consumer (#3582)**: `caustic_splat.comp` dereferences `skinnedVertexAddress` inline (an include-graph
  trace cannot see it), so the refit publish dst mask must carry `COMPUTE_SHADER`. Guard:
  `skin_publish_barrier_consumer_tests` in `context/skinned_blas_refit.rs` (source-scans `.comp` files for
  the deref and requires the bit) — confirm it still scans every `.comp`.
- **Frame-tail order.** composite → bloom → TAA → upscale, pinned by `taa_resolves_the_post_bloom_scene_tap`
  (`context/post_passes.rs`); the TAA output slot arrives in `GENERAL` and must be restored to it after the blit.
- **Cross-frame ping-pong.** SVGF / TAA history, caustic and water-caustic accumulators, volumetrics
  (`lighting_volumes` → `integrated_volumes`) read the previous frame's slot; verify per-FIF indexing.
- **Volumetrics (#1105).** inject → integrate (COMPUTE→COMPUTE) → `composite.frag` (COMPUTE_WRITE→FRAGMENT_READ);
  `tlas_written: [bool; MAX_FRAMES_IN_FLIGHT]` latch must be set before and reset after each gated
  `dispatch` (symmetric); callers gate on `VOLUMETRIC_OUTPUT_CONSUMED`.
- **Bloom (#931).** per-mip `SHADER_WRITE → SHADER_READ` image barriers on both pyramids (post-barrier
  on the just-written mip only); `up_mips[0]` completes before composite samples it. Caustic: CLEAR → COMPUTE → FRAGMENT.
- **Ground-cover / sky-bake compute** (pipeline semantics belong to `/audit-exterior`): sync correctness
  stays here. `groundcover/frame.rs::record_scatter` orders counter zero-fill → extrema seeds (TRANSFER→TRANSFER,
  #4293), scatter → publish incl. counter readback (#4181), and the interaction field's trailing barrier. The field's
  ping-pong (`field_write_half` / previous-half header) is a two-step latch: `record_scatter` only stages the flip in
  `pending_field_commit` when `record_interaction` actually recorded the dispatch (a no-TLAS skip or failed upload must
  not flip it, #6031, 21b9743e0; `a_frame_without_a_recorded_dispatch_does_not_advance_the_field`), and
  `promote_field_commit` commits it through `commit_field_state` only after `queue_submit` returns `Ok`, beside
  `promote_skip_clear_latches` (a tail `Err` that discards the command buffer must not mark a half the GPU never wrote as
  valid, #6291, 96ab07189; `the_groundcover_field_flip_is_promoted_after_submit_not_at_record_time`); the M-LIGHT linear
  capture follows the same shape: `linear_capture_copy_recorded` only stages `pending_copy`, and the frame count + armed
  readback commit through `discard_` / `promote_skip_clear_latches` after `queue_submit` returns `Ok` (#6811, 8f95465c4;
  `the_linear_capture_copy_is_promoted_after_submit_not_at_record_time`) — the screenshot and depth-capture twins still arm at record time;
  `sky_cube.rs::record_bake` runs mid-frame (`context/build_and_upload_instances.rs`) — check its
  publish barrier before the first consumer (FRAGMENT, plus COMPUTE since c1c27b971 for the radiance cache's update pass). Evidence is a `BYRO_VALIDATION` capture, not reading.
- **Passes new since 2026-10-15.** The direct-shadow filter (`shadow_filter.rs`, dispatched inside
  `record_svgf_pass`, or on the SVGF-absent fallback; both go through `record_shadow_filter`, which also brackets
  its own GPU timer pair since fc83608d3) reads the current frame's ReSTIR reservoir buffer that `triangle.frag` wrote (FRAGMENT_WRITE →
  COMPUTE_READ) and writes the correction composite samples (COMPUTE_WRITE → FRAGMENT_READ); its a-trous ping-pong
  needs a barrier per iteration. The SKYAL cloud-shadow bake (`sky_cube/cloud_shadow.rs`, recorded from
  `sky_cube.rs`) feeds scene set 1 binding 24 and a per-FIF host readback of the camera column, which needs its own
  SHADER_WRITE → HOST_READ dependency and must be read only after that slot's fence. Every host readback invalidates non-coherent memory through the one `buffer::invalidate_allocation` (screenshot, depth and linear capture, `GpuBuffer::invalidate_if_needed`; #6960, c19f345b1); `depth_and_linear_capture_readbacks_invalidate_before_mapping` (`context/resources.rs`, #7027, 091023a73) pins invalidate-before-map on the capture twins, so a new readback spelling its own invalidate (or none) is the regression.
- **Ground-cover model tier** (`groundcover_models.rs`, #4413): its compute writes `GpuInstance`s into the
  *tail of the main instance buffer* after `build_and_upload_instances` and before the geometry pass, which
  draws them with indexed-indirect — COMPUTE_WRITE must reach both `VERTEX_SHADER` (instance read) and
  `DRAW_INDIRECT` (args), and the host upload of the frame's own instances must not race the tail.
- **Exposure meter** (`exposure_meter.rs`): post-bloom composite → `exposure_meter.comp` → this frame's
  `ExposureResource` slot, sampled unconditionally by `presentation.frag` and the FSR dispatch — the slot
  write must be published before both consumers, in fixed mode too.
- **Radiance cache (RCG, 65abea8bd; barriers dbb7d35cf; traced update 3212c17c1 / c1c27b971).**
  `VulkanContext::record_radiance_cache` (`context/dispatch_skin_and_cluster.rs`; `context/draw.rs` calls it after the sky
  bake and the ground-cover model tier) records only under `--rt-test-lod-telemetry` and only with this frame's TLAS
  written (925f3ac9e), so neither a default run nor the CI validation lane exercises it. `RadianceCachePipeline::dispatch`
  (`radiance_cache.rs`): entry barrier (previous frame's compute / transfer writes and fragment reads) → `cmd_update_buffer`
  header → TRANSFER → COMPUTE | FRAGMENT → update dispatch (traced paths through `include/path_walk.glsl`; binds the
  texture, scene and cache sets; skipped when `cache_update_stride` is 0) → COMPUTE → COMPUTE → resolve dispatch, one invocation per
  entry (accumulates and evicts, 35ad5fa2d) → COMPUTE → TRANSFER, header copy to a host readback, TRANSFER → HOST (harvested in
  `sync_and_acquire_frame.rs` under the same flag) → COMPUTE → FRAGMENT for `triangle.frag`'s set 2 lookup. The update
  pass is a COMPUTE reader of this frame's TLAS and sky bake, so both publishes must reach `COMPUTE_SHADER`. One
  device-local SSBO serves both frame slots, riding the all-slots wait (rider 17 in `sync.rs`); the telemetry readback is
  8 bytes per slot (`telemetry_slot_offset`, #7871 cd6d248ce, `each_frame_slot_reads_back_its_own_telemetry`), so it needs
  no rider and a harvest after its own fence never reads the other slot's copy — a shared readback offset is the
  regression. The entry barrier rested on reading, not validation, when measured on the pre-3212c17c1 scaffold: removing it
  raised no hazard on lavapipe, while removing the post-header barrier raised READ_AFTER_WRITE. Resource usage and
  initialisation are `/audit-safety` Dim 5.
- **Combustion local grid (#6533, d3e3acc7b).** `volumetrics/local_grid.rs` `record_frame` (the `volumetrics_local_sim.comp`
  atlas sim, Stage B2 of `VolumetricsPipeline::dispatch`) runs BEFORE the froxel injection, which reads this frame's atlas
  and writes the irradiance field; Stage F's `composite_barriers` (atlas state + optical + irradiance, COMPUTE → FRAGMENT)
  and `record_publish_bricks` publish them to composite's close-range fire march. All of the grid's work is gated on a live
  box (`has_work`, #6839, 0ef0bde86): with none, `record_frame` returns before any barrier, `volumetrics_inject.comp` skips
  both irradiance stores and Stage F publishes only the integrated volume, so composite must not march — it binds
  `LocalFireMode::Disabled` unless `record_volumetrics_pass` ran and a box is live (#6838, 94574cd4a). The previous slot's
  irradiance is barriered and sampled only after a submitted inject filled it (`irradiance_history_valid`, passed as
  `sun_dir.w`; set in `commit_history` after submit, cleared by `invalidate_history` / `clear`;
  `irradiance_history_requires_a_submitted_live_frame`). The sim's cell-count / hash readback is opt-in
  (`BYRO_LOCAL_GRID_DEBUG=stats`, #6840, 12451d3c8). The atlas / irradiance images
  are double-buffered per FIF slot like the froxel fields. Sim → inject visibility, and what a skipped / neutral frame
  leaves in the atlas, are for a `BYRO_VALIDATION` capture, not reading. #6835 (a missing FRAGMENT → TRANSFER edge on the
  brick buffer's fill) was closed on such a capture with zero hazards, the all-slots wait covering the reuse, and no code
  change; re-derive it when #5365 narrows that wait.
- **Global memory barriers** are built only by `descriptors::memory_barrier` (#7495, 9edc63d7d; the terrain-patch pair moved
  onto it with the same masks); `global_memory_barriers_use_the_shared_helper` fails a raw `vk::MemoryBarrier` built
  elsewhere in the renderer. It checks the spelling, not the stage / access masks at the call site.
- **Terrain displacement patches (#7152 TSD-4.1, 84f04205f; #7221 TSD-4.2, ff339f658).** `terrain_patch.rs` `TerrainPatchPass::record`, called from
  `VulkanContext::record_terrain_patches` (`context/dispatch_skin_and_cluster.rs`; `draw.rs` calls it right after
  `upload_terrain_tiles_if_dirty` and BEFORE `dispatch_skin_and_cluster`, the module docs and SAFETY comment name that order since #7244, a75402b05),
  re-displaces each resident slot IN PLACE in reserved ranges of the one global vertex buffer (not per-FIF) with
  `terrain_patch.comp`; a base mesh the bound global buffers do not hold yet gets no dispatch, patch BLAS or draw
  (`is_geometry_resident`, #7562, ce468e9e6). Its barrier pair is the compute half of the contract: before = TRANSFER write (readback zero-fill, geometry upload, tile copy) +
  the previous frame's VERTEX_INPUT / VERTEX / FRAGMENT / COMPUTE reads of the patch ranges → COMPUTE (no AS_BUILD source stage: the previous
  frame's patch-BLAS build read of the vertices is ordered only transitively, see rider 16); after = SHADER_WRITE →
  VERTEX_ATTRIBUTE_READ | SHADER_READ | HOST_READ at VERTEX_INPUT / VERTEX / FRAGMENT / COMPUTE / ACCELERATION_STRUCTURE_BUILD / HOST (AS-build geometry
  reads are SHADER_READ at the AS_BUILD stage, the 507945d8 rule). The recording order tiles → patch compute →
  patch BLAS → TLAS is source-pinned by `the_terrain_patch_frame_order_is_tiles_then_compute_then_blas_then_tlas`
  (`context/draw.rs`, #7379, 795f0d2d7). The per-FIF host readback
  (seam samples + largest displacement) is `harvest`ed one frame later behind that slot's fence with `invalidate_if_needed`, and
  `bound[frame]` re-writes the descriptor set only when the vertex / tile buffer or its generation changed. Stage 4.2 puts the patches in the TLAS:
  `record_terrain_patches` ends by calling `record_terrain_patch_blas`, which fills the manager's kept request list and calls
  `AccelerationManager::record_terrain_patch_blas` (`acceleration/blas_terrain_patch.rs`) — ONE batched
  `cmd_build_acceleration_structures` for every build and refit of the frame, over disjoint aligned regions of the set's own
  `scratch` buffer (so no per-BLAS serialize barrier), bracketed by an AS_BUILD write → AS_BUILD read|write barrier before and an
  AS write → AS_BUILD | FRAGMENT | COMPUTE read barrier after, before the TLAS build in `dispatch_skin_and_cluster`. A mesh refits (`UPDATE`, `src == dst`)
  while it shows the same square at the same pool addresses and builds otherwise (at most two builds a frame, a rebuild after 600
  refits); a deferred or failed patch is simply absent from `ready`, and `tlas.rs` skips a patch draw whose BLAS is not `ready_address` (no stale-BLAS
  instance; `plan_patch_blas_ops` is unit-tested). A patch BLAS's `content` (the planner's only refit-or-build input) is a submit-time fact, not a record-time one (#7360, 980530b5e, the skinned set's #3991 class): the record stages each entry's prior value (`StagedPatchContent`), `commit_terrain_patch_blas` forgets it in `promote_skin_frame_state` once `queue_submit` returns `Ok`, and `rollback_terrain_patch_blas` puts it back (and empties `ready`) in `rollback_skin_frame_state` on the tail-`Err` sites, so a discarded first BUILD is planned as a BUILD again, never an UPDATE refit of an unbuilt AS (`the_patch_blas_content_is_settled_with_the_skin_state_after_submit` in `context/draw.rs`, `a_discarded_frames_first_build_is_planned_as_a_build_again`; a new write of `entry.content` outside the record and these two hooks is the regression). A stage neither hook settled (a return between the record and the tail) is handed back by the next record, which calls `rollback_terrain_patch_blas` before it plans, never cleared (#7373, b8a088440; `a_submitted_frame_forgets_its_stage_and_an_unsettled_one_is_handed_back`). The tile SSBO the pass reads follows the same shape (#7361, 2d691b1da): `upload_terrain_tiles_if_dirty` clears `terrain_tiles_dirty` at record time, `note_terrain_tile_upload` stages `terrain_tiles_upload_staged` (or re-arms the flag at once when the copy failed to record), `promote_skip_clear_latches` commits it, and `discard_pending_skip_clear_latches` at the top of the next frame re-arms the flag for a copy that never reached the queue (`a_tile_copy_that_never_reached_the_queue_re_arms_the_dirty_flag`; `the_tile_upload_is_settled_by_the_skip_clear_latch_hooks` in `context/resources.rs` confines commit / discard to one hook each, #7379). The patch meshes are skipped by the static-BLAS restore path. One `scratch`
  buffer serves both frame slots, and only a GROWN scratch is retired through `pending_destroy_scratch`; the in-place vertex rewrite, the AS refit and the
  shared scratch rest on the all-slots wait plus the barrier chain (`sync.rs` rider 16, #7245, cc5e64d4b; pinned by
  `frames_in_flight_contract_names_every_dependent_resource`), so re-derive them in the change that narrows the wait (#5365). The per-frame lists live on
  `PatchBlasFrame` (#7246, 6c293b8d6) and are `mem::take`n out of the set for the record and put back whatever the outcome. The pass's own per-frame lists persist the same way (#7263, 2725b3aea): `record` clears `pending[frame]` after `harvest` has read it, before any early return, so `blas_requests` sees only this frame's dispatches. Overlap with a validation capture
  is the evidence; the TSD-4.2 commit's own measurement was sync-validation-clean at the tundra and FNV positions.
- **MaterialBuffer SSBO.** upload is `HOST_WRITE → VERTEX/FRAGMENT_READ`, before draw recording; flag only if it moves into a mid-frame compute path.
- **Volumetrics skip path (#4780, fixed d213521ef).** The #3685 skip-clear latch owns only the GPU clear
  (`record_neutral_frame`), and it (with the caustic twin) is staged in `pending_*_cleared_on_skip` and promoted only
  after `queue_submit` succeeds — a tail `Err` that discards the command buffer must not leave it set (#5956, f025a4b2d;
  `skip_clear_latches_are_promoted_after_submit_not_at_record_time`). The temporal reset is `record_skipped_frame`, run on EVERY not-dispatched frame
  (incl. the dispatch `Err` arm). Guard: `every_skipped_frame_drops_the_temporal_history_not_just_the_first`.
  The combustion occupancy mask is host-zeroed per slot and rides the all-slots fence wait (`sync.rs` rider
  list, #5215); its device RAW rests on `record_volumetrics_pass`'s global COMPUTE barrier — narrowing that
  barrier is a needs-syncval change.
- Closed not-reproduced (#4989, not a fix): back-to-back narrowed palette dispatches into one SSBO with no
  barrier — zero SYNC-HAZARD on four games incl. a forced two-run plan. Re-raise only with a `BYRO_VALIDATION` hazard.
**Output**: `/tmp/audit/concurrency/dim_2.md`

### Dimension 3: ECS Lock Ordering & Deadlock (system level)
Paths: `crates/core/src/ecs/{world,lock_tracker}.rs`, `byroredux/src/systems/`, `byroredux/src/extensions/`, `byroredux/src/memory_report/`, `.github/workflows/ci.yml`
First step: `BYRO_LOCK_ORDER_CHECK=1 cargo test -p byroredux` and the same with `-p byroredux-scripting` — the binary's graph is where every recent cycle lived (#4982–#4984, #5025, #5371, #5372, #5535, #5954, #6101, #6208, #6209, #6561, #6618, #7063, #7093, the two pre-baseline questions of the 2026-11-22 ECS audit (fad27f4fe, f3c78ac2f, below), the door pair of 4288659fa, #7802 and #7806, and the untracked `live_body` / `live_forms` pool-before-component cycle that kept the lane red from 98aa53db9 to 4c1d54cc0; core alone stays green) — then CI's form, the `cargo test (lock-order detector enabled)` step of the `cargo-test` job (`cargo test --workspace --no-fail-fast` with `BYRO_LOCK_ORDER_CHECK=1`, the same package selection as the plain step so the binaries are reused; the separate *lock-order-check* job and its `--exclude byroredux-ui` are gone, 0f2156f7c). A nonzero failure count is a hard regression; the lane was red for exactly that from the XCT door-fade test (98aa53db9, 2026-11-14) until 4c1d54cc0, so a red detector step is a real inversion, not CI noise. Re-run the First step for the current state; no past green count stands in for it. The last red states were the `ActorValues` → `ActorValueNames` → `ActorValues` cycle in `obscript_effects::tests::actor_value_commands_translate_the_code_and_set_mod_damage_and_restore` (#7063, fixed in 4cad5d974: `reset_health` in `obscript_actor_values.rs` drops the `ActorValueNames` guard before `clear_actor_value_damage`) and the `Door` → `TwoStateActivator` → `Door` cycle that failed eight door tests (`systems::door::tests::*` plus `interaction::tests::door_prompts_and_motion_share_the_lock_order`): the `door.state` command (`commands/door.rs`, 180080de7) held a `world.get::<Door>` guard across `world.get::<TwoStateActivator>`, the reverse of the sorted `query_2_mut::<TwoStateActivator, Door>` in `door_motion_system`. Regression guard: fixed in 04d1e99ae (#7093, the command now reads the activator, lock and form ID first and `Door` last), pinned by `door_state_and_door_motion_share_the_lock_order` (`commands/door.rs`, fails alone under the detector against the old order). The scripting lane was red again after that measurement: `worn_form` held `EquipmentSlots` while taking `Inventory`, a pair `query_2_mut_mut` locks in `TypeId` order, which moves with the unified feature set, so only the `-p byroredux-scripting` lane failed (#7468, fixed in 5f5dbc586) — a green workspace lane does not clear the per-crate ones. The converse held from 86e8a2f8b (#7837, 2026-12-09): `inventory::tests::a_non_playable_item_is_not_listed_and_stays_on_its_source` held two `Inventory` guards across `world.get::<EquipmentSlots>`, the reverse of `transfer_loot`'s `TypeId`-sorted pair in the workspace build, so only CI's workspace lane failed while `-p byroredux` stayed green (#7992, 0389e0ac4; the test drops its guards first)
Machinery — TypeId-sorted pairs, tracker-scope arming, `lock_tracker` internals (check-before-insert,
`GRAPH` poison recovery, recursive-read warning) and poison resolution — is `/audit-ecs` Dim 1; do not
re-audit it here. This dimension owns how *systems* use it.
**Checklist**:
- **Static proof first.** For the parallel batch, `undeclared_parallel_count() == 0` +
  `unknown_pair_count() == 0` + `known_conflict_count() == 0` means no cross-thread blocking edge, hence
  no ABBA among declared parallel systems. Enforced in every build by `install_runtime_registries`
  (release `assert_eq!`) and in tests by `build_scheduler_reports_zero_access_conflicts` and
  `scheduler_access_invariants_hold_on_the_real_schedule`. Declaration completeness is
  `/audit-ecs` Dim 5's guard; its blind spots are Dim 4 below.
- **Dynamic supplement, reachability-bounded.** `BYRO_LOCK_ORDER_CHECK=1` (debug-only, opt-in graph)
  covers what declarations cannot: exclusive/cross-stage paths and hand-ordered N-lock holds. CI runs it
  twice — the `cargo test (lock-order detector enabled)` step of the `cargo-test` job (hand-built worlds, rerun over the binaries the plain step built; since #4993 it takes cargo's own status via PIPESTATUS, so any
  test failure reddens it, pinned by `lock_order_step_enables_the_detector_and_propagates_cargo_status`) and
  `vulkan-validation` (the only job where rayon dispatches the real parallel batch against a real world;
  pinned by `vulkan_validation_job_enables_the_lock_order_detector`, `vulkan_validation_job_fails_on_a_panic`
  and `vulkan_validation_job_resolves_lavapipe_and_fails_on_init_failure` in
  `byroredux/src/scheduler_access_tests.rs`). Since #4987 (6d5d8fa5f) the lane hard-fails unless the bench
  log carries the `Selected GPU:` line (`vulkan_validation_job_requires_a_selected_device`), so a green run
  did reach a device, and since #5261 (59115f54c) on an `rt-integrity: … rt_flag=1 … tlas_build=1` line, so the RT
  consumers ran (`vulkan_validation_job_requires_live_rt`, #5416) — but it drives a 5-frame `--bench-frames` run of
  the default no-game-data scene, and a green run proves only what it exercised. Its `[Vulkan]` grep is
  severity-blind, so the log lift is scoped to `byroredux_renderer::vulkan::device` (#5263, a88100975; asserted in
  `vulkan_validation_job_requires_a_selected_device`): the messenger stays at the error floor, and a red `[Vulkan]`
  run is an ERROR, not a WARN-level performance warning. A crate-wide `byroredux_renderer=info` lift is the regression.
- **The graph cannot tell `&mut World` from `&World`.** A function holding several read guards at once under
  `&mut World` cannot deadlock but still records edges and reddens the lane (#4982, the unload capture
  passes). The fix is the same snapshot-then-acquire shape, not an exemption.
- **A new system body is the usual source of the next cycle (#5535, 1cb12fb3d).** The lane went red on five cycles across
  26 tests, three of them production inversions in just-landed code: `eat_sleep`'s batched gather took
  `GlobalTransform → WalkSpeed → Transform` (every other mover takes `Transform` first), hair head-mount's
  `common_shape_rotation` held `MeshHandle` + `Children` across `bind_transform_relative_to`'s `Transform → Parent`, and the
  #5501 seated restore held `Furniture` across a `GlobalTransform` read (sandbox takes `GlobalTransform → Furniture`). The
  other two were test bodies holding a guard across a second read (#5032 shape, fixed in 3bc60e0be). A refactor can
  re-open a closed one: #5713 routed `common_shape_rotation`'s walk through `collect_subtree` (which takes `Children`
  internally) while the `MeshHandle` guard was alive, re-recording the edge #5535 removed (#5954, 7a4f6c1a2) — a shared
  helper that acquires internally counts as an acquisition at the call site. The same shape keeps recurring in new AI/idle
  systems: `idle_clip_playback_system` / `idle_resume_system` took `AnimationClipRegistry` under their `AnimationPlayer` guard
  while `animation_system_inner` holds the registry outermost (#6208, 1e37a7536 — resolve clip facts under one registry
  read, drop it, then take the player guard); the unload walk held `ParticleEmitter` across a `TextureHandle` read (#6209,
  a49073cc9); `material_rows` took `Material` then `MeshHandle` as two independent read queries (#6618, 2b9571e02);
  `improve_plan` held the player's `Inventory` guard while `stack_quality` took `ItemInstancePool`, the reverse of the save
  path's pool-then-Inventory order (#6561, 3c9dca757); `SetRelationshipRank` raised `CHRR` inside the quest-stage /
  objective pair, so the raise now queues on `DeferredFragmentEffects` and fires at the flush (#6572, 076de275e);
  `select_info` held `QuestStageState` across `evaluate()`, a recursive read behind a possibly-parked writer (#6615,
  6af13ef37 — the tracker now prints the first holder's stack under `RUST_BACKTRACE`, and skips the benign
  `CommandRegistry` re-read in `help`, #6617 bcab15f47); the door interaction prompt read `Door` under its `TwoStateActivator` query while `door_motion_system` takes the pair sorted (#7059, 4288659fa: snapshot the activators first; pinned by `door_prompts_and_motion_share_the_lock_order`); `find_package` held a `SceneAliasCandidate` query across `is_pickup_target` (→ `InventoryCatalog`) and
  `flee_package` read `AiCombatState` under `Transform` (ce22fcbcf — read cross-lock state before taking the guard); the actor-graph lazy clip loader read a registered clip's sync points under `StringPool` and then took `AnimationClipRegistry`, against `start_cli_animation` (registry, then pool; fad27f4fe — `registered_sync_points` takes the registry first, pinned by `the_sync_point_lookup_takes_the_registry_before_the_pool`); `collect_groundcover_disturbers` read each actor's `CharacterController` under `ActorValues` + `GlobalTransform`, closing the #3260 cycle against `character_controller_system` / propagation on every disturber-collecting frame (f3c78ac2f — it now records the candidate entities in `GroundCoverCollectScratch`, drops both guards, then reads the capsule radii under `CharacterController` alone; pinned by `the_disturber_gather_reads_controllers_after_dropping_global_transform`); `live_body` / `live_forms`
  (`cell_loader/relocated.rs`, reached from the door-fade `fade_in`) took the `FormIdPool` resource before the
  `FormIdComponent` query, closing `FormIdComponent → FormIdPool → FormIdComponent` against every other holder of the pair
  (4c1d54cc0: query first, then pool — the process-wide order); and the first ECS concurrency audit since 08-12 (dfcbcafd5, 2026-11-15)
  closed five more, all main-thread (so none could deadlock, but each panics the detector on a real world): `eat_sleep`'s diner gather
  took `GlobalTransform` before `WalkSpeed` while escort / follow / flee / travel / guard hold `WalkSpeed` across a `GlobalTransform` read
  (`the_diner_gather_takes_walk_speed_before_global_transform`), `submersion_system` kept a `WaterBedField` guard across the `WaterVolume` /
  `ParticleEmitter` write (`submersion_with_a_bed_field_takes_its_locks_in_one_order`), `kf_idle_work_pending` held `ActorCinematicState`
  over an `IdleClipCatalog` read (the reverse of `idle_clip_playback_system`), the SDK capture (`extensions/capture.rs`) held `Inventory`
  before `InventoryCatalog` (the reverse of `encumbrance_system`), and the unload walk read `AnimatedTextureFlip` after
  `MaterialTextureHandles` / `TerrainTileSlot` (now its own pass, as #6209). The sandbox seat pass read `CreatureActor` last, after `GlobalTransform` / `Furniture` / `Seated`, while other code holds a `CreatureActor` read across `ActorValues` then `GlobalTransform`; `a_creature_actor_never_takes_furniture` aborted the ABBA lane until ace99c164 took `CreatureActor` first (`sandbox_seat_system_inner`, `systems/sandbox.rs`). Attribution recipe: a temporary edge logger
  in `record_and_check`, `--test-threads=1 --nocapture`; fix by gathering under one guard, dropping it, then composing.
  The 2026-11-28 ECS audit batch is fixed too. #7467 (2b6b5daf7) was a same-thread re-entry that panicked in debug and release:
  `hit_event_system` held `EquippedWeapon` across `OnHit`, which writes it when a stack empties
  (`an_on_hit_may_remove_the_weapon_it_was_struck_with`). The order inversions: Inventory / `EquipmentSlots` (#7468, never
  nested by hand), `mines_in_player_cell`'s `CellRoot` over the FormID pair (#7469, 8b25bada8), `named_descendant`, now
  `Children` → `Name` → `StringPool` (#7470, 624bcbb92), script / package / trigger tables that VM natives read being held
  by code that then read quest state (#7471, b7822141e), `env.health` and the frame builder nesting sky, lighting and weather (#7473,
  4ec9346b2), the collider / door / camera / travel console diagnostics (#7474, 33d70b125 — console commands share the
  per-frame graph) and `collect_stage_mesh_handles` holding `MeshHandle` across its subtree walk (#7475, 978fc7dee). A new
  test for such a pair records the production order by hand first, so it fails alone under the detector.
  A 2026-12 batch (d6e2f30e5, 13 failing tests; none could deadlock live) fixed six more: `Ragdoll` / `Parent` taken late in
  presentation sampling, the replay capsule's `Transform` before `CharacterController`, the cinematic route holding
  `PackageTargetRegistry` over component locks, the door fade reading `CrossSpaceHop` under the `AnimatedAlpha` write,
  character spawn's `DoorTeleport` before `Transform`, and a test holding `Transform` while reading `InputState`.
  After it, both seat passes asked who owns a candidate while holding `SeatReservations` (the sandbox pass `GlobalTransform`
  too), closing a cycle; they now search a copy of the reservations and write claims afterwards (43035208a).
  Since then: #7802 (b5574303c) — an `IsEssential()` fragment guard runs under the `QuestStageState` / `QuestObjectiveState` write guards and its alias fallback took a second `QuestStageState` guard on the same thread (a re-entry the tracker panics on; the held stages now pass through `is_essential_with_stages`), while the Story Manager walk held `SceneQuestAliasRegistry` across condition reads of `QuestStageState`, the reverse of the fragment path (it now copies the required `FromEvent` slots out first); #7806 (4b0ed76d5) — `SpeechTarget::bind` held `Name` + `StringPool` across `collect_subtree`'s `Children`, the reverse of the subtree name map, and the placed-water walk collected under its water guards the same way (walk first, then take `Name`). #7945 (520133db8) is tidying, not a cycle: `retry_cinematic_readoption` walked the re-adoption subtrees under `Transform` / `CellRoot` / `Parent` and the `CinematicReAdoption` resource, edges the recorded order already implied; it now collects the player subtree first and walks after the guards drop.
- **Report walkers hold one lock at a time.** The `mem:` line, `mem` and `phys.shapes` walk many storages and resources
  (`byroredux/src/memory_report/`): each set is collected and its guard dropped before the next acquisition
  (`dead_role_texture_bytes` held `MaterialTextureHandles` while taking `Material`, panicking the tracker in the
  `vulkan-validation` bench summary; dbe518a9e). No test pins this, and the dead-texture walk needs a renderer, so a new
  owner walk is checked by reading. `World::storage_heap_bytes` uses an untracked `try_read` that skips a write-locked
  storage rather than waiting.
- **`FormIdPool`'s entity index is a leaf mutex (#6338, ab3a604bf).** `FormIdPool::entity_with_local` rebuilds a lazily
  cached `local → entity` map under an interior `Mutex` keyed on `FormIdComponent`'s structural generation + pool length;
  `resolve_entity_by_global_form_id` (`crates/scripting/src/condition/eval.rs`) calls it per actor per frame with the
  `FormIdComponent` read guard and `FormIdPool` read guard both held (storage first, then pool — the order its comment
  records). Nothing may be acquired while that mutex is held, and a new caller must take the pair in the same order (`live_body` / `live_forms` did not until 4c1d54cc0 — the pair is
  the commonest reverse-order site, since the pool reads like a plain lookup table).
- **Two resources held nested take them TypeId-sorted** (`resource_2_mut`, or its read twin `try_resource_2`), never two
  `try_resource` calls in code order: TypeIds shift with the unified feature set, so a code-order pair agrees with the
  sorted sites in one build and closes an ABBA in another — deterministic per build configuration, so it looks
  transient (#6101, 824c620a5: the quest stage / objective pair in `evaluate_guard_guard_free`, red only in the
  multi-crate `-p byroredux-core -p byroredux-physics -p byroredux-scripting --lib` lane; pinned by
  `try_resource_2_does_not_deadlock_against_resource_2_mut` in `crates/core/src/ecs/world_tests.rs`, which carries
  `#[cfg_attr(miri, ignore)]` — a lock-order test, not pointer provenance, #6234 5dc642ee7). The graph is process-wide, so a
  core test holding two fixtures in plain code order closes a cycle against any sorted user of the same pair, intermittently
  (#6808 b88ff14da `resource_2_mut_both_writable`; #6809 80b2a7d56 gave the plain-order query tests private `PlainA` / `PlainB`
  fixtures — never hold the shared `Health` / `Position` pair in plain order).
- **A fixture records only the edges its storages allow.** #5372 (1c15a2270) closed
  `LoadedCellIndex → StoryEvent → LoadedCellIndex` (the hello location resolved under the `StoryEvent` guard), which the
  lane never saw because the dialogue fixture lacked the Story Manager storages and `raise_hello_story_event` returned
  at its first line. A test world that skips the boot's registrations hides that chain from the detector, so check it (the disturber cycle above sat unseen because no fixture gave a disturber a `CharacterController`; the sync-point cycle because no test process ran both orders together).
- **Canonical order.** `docs/engine/ecs.md` § Lock-ordering policy is the arbiter for hand-ordered
  holds (`StringPool` is a sink: acquired last, nothing beneath it). New multi-lock code follows it. Its "Settled pairs" table (#7365, 86fa4449e) records the direction each cycle above was fixed in — `InventoryCatalog` → `Inventory`, `WalkSpeed` → `GlobalTransform`, `CreatureActor` → `Furniture` / `Seated` / `GlobalTransform`, `RapierHandles` → `WaterContact` → `ActorVitals`, `ActorValues` → `ActorValueNames`, `FormIdComponent` → `FormIdPool`, both of those → `CellRoot` (#7469), `QuestStageState` → `QuestOwnScripts` / `QuestScriptInstances` / `PackageRegistry` / `TriggerOccupancyState` (#7471), `WeatherDataRes` → `CellLightingRes` / `SkyParamsRes` and `SkyParamsRes` → `CellLightingRes` (#7473) — plus its "Never overlapped by hand" rule for `Inventory` / `EquipmentSlots` (#7468). Check a new gather against both first and add a row when a fix settles a new pair.
- **Guard lifetime in system bodies.** No `query_mut` / `resource_mut` guard held across a call that
  re-enters the same storage/resource or acquires a pair the other way; nested patterns drop the first guard or
  use `query_2_mut`; no structural mutation (`World::insert` / `spawn` need `&mut self`) inside a system.
- **Guard ↔ sandbox boundary.** `byroredux/src/extensions/` hosts untrusted WASM behind an
  `Arc<Mutex<ExtensionHost>>` (`ExtensionHostSlot`, `extensions/systems.rs`). Every dispatch path snapshots
  ECS state before guest entry, drops every ECS guard, enters the guest, and commits its returned command
  batch afterwards (`extensions/dispatch.rs` module doc; `commands.rs::enter_guest`). Since #5592 (91a28a4c9) the
  eight `dispatch_*` families share one `ExtensionHost::deliver` body (grant + status gate, guest entry, log drain,
  commit), so audit that body once and the per-family select closures for what they capture; on the system side the
  same eight share `with_extension_host` (`extensions/systems.rs`, #5810 78cfa46df: acquire → lock → dispatch → apply
  commands → drop → emit, with the SKSE mod-event queueing collected under the lock and queued only after it drops). The
  deferred world writes apply there, one callback at a time (`apply_pending_world_commands`, #7634, 5459e1f58): ECS
  guards are taken under the host `Mutex`, after guest entry has returned. The save capture also asks the world under
  that lock, through `World::has_any_component`, which only `try_read`s each storage and so never blocks (#7770,
  e6139d799). A host `Mutex`
  guard or ECS guard held across guest entry — or a host function that re-acquires ECS storage the
  caller already holds — is a deadlock/reentrancy finding. Trust-boundary questions are `/audit-safety` Dim 8.
**Output**: `/tmp/audit/concurrency/dim_3.md`

### Dimension 4: Scheduler Proof Soundness (regression guard)
Paths: `byroredux/src/boot/schedule/`, `byroredux/src/boot/registries.rs`, `byroredux/src/scheduler_access_tests.rs`, `crates/core/src/ecs/{scheduler,access}.rs`
First step: `cargo test -p byroredux -- scheduler_access system_access_declaration`
The access model and the mechanical declaration guard (`system_access_declaration_tests`,
`PARALLEL_SYSTEMS`) are owned by `/audit-ecs` Dim 5 — one guard line here, then aim at what it cannot see.
`sys.accesses` (`byroredux/src/commands/world_info.rs`) is the operator view of the same report.
**Checklist**:
- **Confirm the proof is live**: the two tests above are not `#[ignore]`d, the report's non-vacuity floors
  (≥8 parallel systems, ≥6 pairs) still hold, and `PARALLEL_SYSTEMS.len()` equals the `add_to_with_access` registration count (`the_parallel_system_table_covers_every_parallel_registration`). Registration lives in `byroredux/src/boot/schedule/`: `register_update_systems` is five contiguous order segments called in file order (#6359, 4ab5766e3), and since #5802's wave the segment functions, `register_post_update_systems` and `register_late_systems` are flat lists of calls into one file per subsystem (`update/<domain>/`, `post_update/`, `late/` — #6703 22e0f71fc, #6704 49aa54e36; the Late hub pin fell 858 → 16), each hub pinned by `per_frame_driver_functions_stay_within_their_size_pins` (code lines only, #6720). `register_pre_physics_systems` (`pre_physics.rs`, `Stage::PrePhysics`, after PostUpdate and before Physics, 8f082597c) is exclusive-only: `push_kinematic_blocking`, `player_controller_system` (moved out of Early's parallel batch), then the AI movers as `NamedSystem`-wrapped closures with the gait / walk-animation / transition and graph-locomotion drivers, combat feedback, and last a second transform-propagation instance, `pre_physics_transform_propagation_system` (#8042, ea7b259dc), so the movers' `Transform` writes reach `GlobalTransform` the same frame; a mover registered after it is the regression (`the_second_propagation_runs_after_every_prephysics_mover`). `WorldBound`s still fold only in PostUpdate and trail by a frame. Order that file position used to carry is now a named constraint beside the later system: `Scheduler::run_before` / `run_after`, applied by `resolve_order` (#6702, 065aac9c4; an unknown name, a forbidden cross-stage/phase edge or a cycle panics at `build_scheduler`). A moved system keeps its declared access (`Access::with` lets a subsystem export its own declarations, #6701), so after any such move diff `system_names()` / `access_report()`. The ordering guards in `boot/schedule/mod.rs` (`schedule_order`) read the BUILT schedule, not registration text (#6684, 2a02c5446): `runs_before` counts two parallel systems in one stage as unordered, and a renamed or env-gated-off name panics rather than passing (`BYRO_NO_AI_LOCOMOTION` drops the AI movers). The kill-switch / timing pins stay text scans because they cover env-gated source branches.
- **Blind spots of the guard** (audit by hand): since #6685 (c98a4552f) the scan is a `syn` syntax-tree walk
  (`byroredux/src/acquisition_scan.rs`, test-only; `syn` is a dev-dependency of the bin) — comments, strings and
  `#[cfg(test)]` items cannot match, a helper's acquisitions are followed through the call (depth-limited), a
  function-pointer spelling counts, macro arguments are parsed as expressions with a token-walk fallback, and the
  declaration side reads the registration's access expression (following helpers like `bridged_script_getter_reads` and
  `.with(delegate)` paths). A listed `(source, entry)` pair whose source no longer defines `entry` fails the scan instead
  of reading nothing (#7489, a906dbdea, when `refresh_action_state` moved to `input_actions.rs`), and the effect scan's
  `FRAGMENT_EFFECTS_SRC` is held to every file under `fragment/effects/` by `fragment_effects_src_covers_every_effect_file`
  (#7478, 1223ccccb, as `condition_src_covers_every_condition_file` does for the evaluator); `COMBAT_SRC`, the concat of
  the `combat/` production files (split in c1b44da3d), has no such guard, so a new file there is unscanned until listed. It still reads turbofish `query` / `query_mut` / `resource` / `resource_mut` (+ `try_`),
  `world.get` / `get_mut` / `has`, `PlayerEntity::get`, `drain_into_resource` (#6707) and generic `remove_component` /
  `insert_component` (#4994, #4821) — not `query_2_mut`, `resource_2_mut` or inferred types; it follows calls
  within a listed file but cross-file hops only where `PARALLEL_SYSTEMS` lists them (#4994,
  `cross_file_hops_and_get_forms_reach_their_acquisitions`); closures; exclusive systems (twenty-four have their own
  completeness scan, `player_controller_system` among them via `PLAYER_CONTROLLER_SURFACE`; `*_declares_everything_it_acquires`, `npc_dialogue_selection_declares_everything_the_spoken_fragment_path_acquires` or
  `extension_custom_event_dispatch_declares_its_snapshot_queues_and_commands`, new with #7480, 1223ccccb, which also widened the
  combat AI / combat input hop lists for #7479 — `npc_combat_ai_system`, `interaction_system`, `container_loot_system` and `combat_damage_system` (#6546,
  5129240c4: M43 made their rows under-declare; a new read in one of these must reach its row in the same change — `supports_rest`'s `CharacterRuleset` read is declared on `interaction_system` since #7212, 188bb4535, and `combat_damage_system`'s #7195 unarmed-creature rule (2c5c264dc) adds `CreatureActor` / `EquippedWeapon` reads its row already declared; #7809 (ed8e66a66, the death item: `PendingDeathItem` on the damage row, an `Inventory` write and `CharacterLevel` read on the scripted-combat exclusive) and #7865 (8fde9b0a1, `FleeState` / `ActorControlState` / `AiSuspended` / `Bleedout` reads on the combat-input and detection rows) each landed their declarations with the new read; #7318, 40b2cda36, listed its kill-branch hops `raise_kill_story_event` / `note_death` / `entity_global_form_id` / `mod_misc_stat` / `challenges::note` and the `interaction_system` hops `jail::player_in_jail` / `supports_rest`, whose rows had missed `KillRecords`, `MiscStats`, `ChallengeState`, `OnDeathEvent` and the cell contexts), `papyrus_provider_system` (`papyrus_activations` is a second scan root, so its `NativeActivation` read is seen, #7311 2d62dccad), `legacy_obscript_load_order_system`,
  `equipment_appearance_system` (its mid-life import surface, #5069), and
  `npc_dialogue_selection_system`, whose scan follows the spoken-INFO fragment path into the scripting crate, #5307 (a spoken
  `EquipItem` of a weapon queues on `PendingNonArmorEquips`, undeclared until 3890897e3),
  `apply_selection`'s voice / AHEL hops `play_line_voice` + `raise_hello_story_event`, #5414 9d8fd4cc9, and the condition
  evaluator `evaluate_function` — 18 acquisitions incl. the `StoryManagerRng` write, #5649 197a9e245, and the
  deferred-effects flush `apply_at_depth`, which the old over-reading text scan reached by accident and the syntax walk
  lists explicitly, exposing 13 undeclared types now carried by `fragment_effect_family_access`, #6685;
  others only by the non-empty-access tests, e.g. `footstep_declares_its_physics_reads`, #5556; #7319, 623fccb8c, added the six declared exclusives that had none — `detection_tick_system`, `sneak_stance_system`, `player_cast_system`, `combat_input_system`, `player_bow_system` (the two spenders declare `remove_items`'s equipment / alias / scene claims) and `player_seat_system` — each had under-declared except the last; #7345 (7e9f6cb9c) added `stance_use_system` (its `PlayerMode` / `Dead` / `PlayerControlState` / `ActorControlState` / `VatsState` gate reads came from #7281, with `player_movement_input_drives_body` a listed cross-file hop), `skill_use_system` and `oblivion_level_system`; most of the other exclusive rows still have no completeness scan (the other 12 `extension_*` systems, the water / audio / footstep ticks, `jail_bed_system`, ... — #7362 (d1a8560f1) added scans for the two script XP systems, `reconcile_pending_dead_actors_system` and the faction-hostility tick after the first two had drifted by `UiLabels` and the notice queue) and the ambient-AI package systems (`make_sandbox_seat_system`, `make_wander_system`, ...) and `bed_use_system` are bare `add_exclusive`s with no row at all, as is a hop an unlisted cross-file callee reaches, e.g. `interaction_system`'s perk-activate `run_activate_choice`, whose result scripts have no enumerable footprint). The table and these scans live in `system_access_declaration_tests`
  (`byroredux/src/boot/schedule/mod.rs`; `PARALLEL_SYSTEMS.len()` is checked against `parallel_registration_count`, a method-call count).
  An under-declared parallel system makes `known_conflict_count() == 0` unsound (the same-session
  `fly_camera_system` `GlobalTransform` write is the precedent, commit ac1d44f5c; #5641, 17a84f442, was the drowning
  death in `player_controller_system` raising the KILL story event without declaring `StoryEvent` + the cell-context
  reads — now a `raise_kill_story_event` hop in `PLAYER_CONTROLLER_SURFACE`; the cross-crate hop behind it, the scripting crate's
  `note_death` — a `KillRecords` write plus `SceneAliasCandidate` / `CreatureActor` / `FormIdComponent` / `FormIdPool` /
  `PapyrusPlayerEntity` reads — is a listed hop too, #6217 ef48dbd03; a new CTDA arm's reads must be declared on
  `npc_dialogue_selection` the same way, 561541d6c; `player_controller_system` reached `LimbEffects` through `limbs::locomotion_mult` undeclared
  until dfcbcafd5, which declared it and made `limbs.rs` a listed cross-file hop; its fall and jump skill-use paths are listed hops too, #7363 8c00c34d2: `on_jump` / `on_fall` reach scripting's `queue_skill_use` (`CharacterRuleset` read, `PendingSkillUse` write) and `fall_landing` reaches `detection::actor_value` (`ActorValueNames` read) — the declarations were right but no file the scan follows held them). All three story-event
  producers (CLOC, AHEL, KILL) go through `raise_story_event` since #5647 (eca0c4709): the first event on an entity takes the
  `StoryEvent` marker, a second for the same entity appends to `PendingScriptStoryEvents` (marker guard released first, so the
  two never nest). `raise_story_event` lives in the scripting crate and has no turbofish at the call site, so #6447 (1ebb38bce)
  added it as a listed cross-file hop (`STORY_MANAGER_SRC`) and `player_controller_system`'s row now declares
  `writes_resource::<PendingScriptStoryEvents>()` — verified red without the declaration; every row reaching
  `raise_kill_story_event` is now an exclusive. Regression guard: any new parallel producer of a story event must declare the queue write.
- **Cross-stage sequencing is invisible to the analyzer** (`analyze_pair` reasons within one stage). A
  consumer in an earlier stage than its single producer silently reads last frame's value while every KPI
  stays green. Pinned today: `player_wind_read_is_declared_and_weather_writer_is_exclusive` (WindField:
  weather stays an Early exclusive, and the player controller, now in PrePhysics, reads this frame's wind; the
  accepted one-frame lag of #4186 ended with 8f082597c), `input_snapshot_refreshes_in_early_before_every_action_consumer` (#8041, 6f3d5cff2: `refresh_action_state_system` is the first Early exclusive; `player_controller_system` only reads `ActionState`), `billboard_runs_after_camera_follow_in_late`,
  `footstep_runs_after_camera_follow_in_late`, `submersion_runs_after_camera_follow_and_before_water_audio`
  (#3652/#3180/#4185 — each was a real one-frame-stale bug; `stage_results_run_before_and_after_the_quest_ticks` (1ffe8a959) pins `obscript_stage_result_system` run twice around the ObScript quest ticks (the first pass registered as `obscript_stage_results_before_quest_ticks`, #7558), so a stage set late last frame has its result applied before `GameMode` reads it; the water-interaction bridge → `water_audio_system` edge that registration order alone carried is a named `run_after` and asserted by it since #7280, e2a4c54cc), `door_motion_runs_before_the_activator_that_drains_its_batch` (#7321, af9c6f55d: swapped, the activator drains every `TwoStateTransitionBatch` before a door sees it and no door animates; the same commit adds `door_motion_system`, `player_seat_system`, `bed_use_system` and `jail_bed_system` to `activation_flush_is_scheduled_before_every_activate_event_consumer`), `player_body_facing_runs_in_update_before_propagation`
  (#4995), `story_dispatch_and_forcegreet_update_ordering_is_pinned` (#5415, a9f94455d: CLOC producer → Story
  Manager dispatch → `quest_alias_refresh_system`, and `ambient_ai_package_system` → `forcegreet_system` → Late
  dialogue selection), `hit_event_consumers_run_after_every_producer` (ee6468fd1: `HitEvent` is a one-frame marker
  `event_cleanup_system` drains in Late, so `combat_damage_system` / `hit_event_system` registered ahead of the
  projectile-flight and VM `ProcessTrapHit` producers dropped every dart-trap hit; a registration-order bug the
  access analyzer cannot see; the ObScript `obscript_hit_system` consumer joined the same test as a split-out system, #6293
  6208348f7. VATS hits are raised by the Early exclusive `vats_playback_system` after `vats_mode_system` (`vats_confirm`
  only charges AP and starts playback, from the menu or the console); both producer lists in these tests name
  it since #7735, c7b8eb627; the debug-drain guard is `console_raised_activations_are_queued_after_the_frame_cleanup`
  (#7320), about the `ActivateEvent` `script.activate` inserts), `provocation_follows_the_damage_pass_and_precedes_the_hit_cleanup` (#7678, 36f96b474),
  `dialogue_equipment_events_reach_consumers_before_cleanup` (#7481, 0b08b706b),
  `item_script_equipment_events_reach_every_reader` (#7732, 4bd5c124d: `obscript_item_system` appends to the item and
  equipment batches, so it runs after dialogue selection and ahead of every reader), `no_system_name_is_registered_twice`
  (#7558, 6b7b68a44), `vats_mode_is_written_after_the_early_movement_gate_and_before_its_action_consumers`
  (`VatsState`, #6812; the name predates 8f082597c: the writer is an Early exclusive that must stay after the `ActionState`
  edges and before `player_controller_system` (PrePhysics), `combat_input_system` and `interaction_system`; only the app
  loop's `dt` scaling still reads the previous frame's mode), and the spoken-INFO path in Stage::Late must not claim the fragment journal cursor
  its same-frame `QuestStageAdvancedBatch` drains unread (#5297, 68a06509a). For any NEW single-writer / multi-reader resource,
  check writer-stage ≤ reader-stage and that a test like these pins it; fix by moving the *consumer* to
  a Late exclusive after the writer, not by moving the writer.
- **Exclusives** run serially after the parallel batch and are never paired; undeclared ones are by design (a
  system demoted to exclusive to clear a conflict stays exclusive). Flag only a *parallel* system that lost its declaration.
**Output**: `/tmp/audit/concurrency/dim_4.md`

### Dimension 5: RwLock Patterns — Resource↔Storage & Physics Step
Paths: `crates/physics/src/{sync,components,config}.rs`, `crates/physics/src/world/`, `byroredux/src/cell_loader/unload.rs`, `byroredux/src/systems/{character,forcegreet,eat_sleep}.rs`, `byroredux/src/ragdoll.rs`
First step: `cargo test -p byroredux-physics sync` and `BYRO_LOCK_ORDER_CHECK=1 cargo test -p byroredux-physics`
**Checklist**:
- **TypeId sorting does not cover Resource↔Storage.** A `resource_mut` and a `query`/`query_mut` are an
  unordered pair, so no `resource_mut::<PhysicsWorld>()` guard may span a storage-query iteration or
  vice versa. `physics_sync_system` phases (numbered in its own comments): 1 collect newcomers +
  register, 2 push kinematic, 2.5 water buoyancy (`crate::water::apply_buoyancy`), 3 Rapier step, 4 pull
  dynamic. Phase 1 `collect_newcomers` collects to a `Vec` under read guards and **drops them** before
  `register_newcomers` converts shapes across the rayon pool (touching no `World`) and only then takes the
  `PhysicsWorld` + `RapierHandles` write guards — pinned by `register_newcomers_parallel_section_holds_no_world_guard` (#4997). Since MRS-COL-001 (70251a454) the conversion is two parallel maps — a content `ShapeKey` per newcomer, then one build per key the weak `ShapeCache` lacks — with two short `PhysicsWorld` write scopes between them (sweep and look up, then insert what was built); no guard spans either rayon map, but the pin reads only the first acquisition against the first `collect`, so the second map is checked by reading. `release_water_contacts` (`crates/physics/src/water.rs`, #7850 e44b77b43; called from `systems/revive.rs` for the freed bones and `systems/cinematic.rs` for a body moved off Dynamic) has the snapshot-then-acquire shape: it reads `WaterContact`, then `RapierHandles` + `RigidBodyData`, then `PhysicsWorld`, dropping each group before the next, and writes `WaterContact` last — a caller holding any of them across it is the finding.
- **Fix shape for every closed cycle: snapshot, then acquire** — never "hold both and be careful". A
  cycle here is almost never two systems disagreeing on an order; it is one site holding a guard *across a
  call* that acquires the pair the other way. `docs/engine/ecs.md` records the canonical direction; guards to
  confirm are live: `pull_dynamic_does_not_close_transform_global_transform_lock_cycle`
  (`crates/physics/src/sync.rs`, `Transform -> GlobalTransform`) and
  `get_actor_value_does_not_hold_actor_values_across_ruleset` (`crates/scripting/src/condition/tests.rs`,
  `CharacterRuleset -> ActorValues`), `unload_captures_do_not_invert_production_lock_orders` and
  `picked_up_restore_walks_meshes_before_taking_the_marker` (`byroredux/src/cell_loader/reference_state.rs`,
  #4982/#4983), `view_restamp_does_not_close_the_render_skip_lock_cycle` (`byroredux/src/player_body.rs`,
  #4991). The count of closed cycles is open and growing — the CI
  lock-order job (Dim 3) is what finds the next one; a second site acquiring `StringPool` mid-graph is the same class.
- **Helper order.** `set_linear_velocity` / `set_kinematic_translation` read `RapierHandles` via
  `world.query::<RapierHandles>()…copied()` (guard drops with the expression), *then* take
  `resource_mut::<PhysicsWorld>()`; callers (e.g. `character_controller_system`) must not already hold a
  `PhysicsWorld` guard. `PhysicsWorld` is a sink like `StringPool` (last, nothing taken under it — `docs/engine/ecs.md`):
  #5371 (f0c683ef1) was `forcegreet_system` / `eat_sleep_system` holding it across storage reads and the dialogue open,
  closing `Transform → PhysicsWorld → Transform` against `ragdoll_writeback_system`; pinned by
  `forcegreet_walk_with_real_physics_world` and `eat_walk_with_real_physics_world` under the detector. The same class
  elsewhere: `footstep_system` took `FootstepConfig` under the `AudioWorld` write guard (an `AudioWorld → FootstepConfig`
  edge on every footstep); the table is now cloned before the guard and `select_footstep_sound` is pure (#5556, ac710964e).
- **`ContactConfig`** is read via `try_resource` and snapshotted once per batch in `register_newcomers`, not re-locked per newcomer.
- **Cell-unload teardown (#1520).** unload first gives still-pending newcomers their handles
  (`register_pending_newcomers`, no query-pipeline refresh, #7962 892172532); `release_victim_rapier_bodies` (`unload.rs`) then collects victims'
  `RapierHandles` under the read guard, drops it, then removes bodies from `PhysicsWorld`, before the despawn loop drops the handles.
- **Placement.** `physics_sync_system` is a Physics-stage parallel system after transform propagation and
  must not be co-scheduled with another system touching `PhysicsWorld` / `RapierHandles` / `Transform`
  (a declared conflict would already fail Dim 4's proof). Ahead of the movers, the PrePhysics
  exclusive `push_kinematic_blocking` runs `pose_blocking_colliders`, which moves the changed bone colliders at once so the
  sweeps see this tick's pose and records each previous pose in `PhysicsWorld`; phase 2 `push_kinematic` restores those
  before pushing (#8044, 65c937919). Both gather through `keyframed_targets` with its storage guards dropped before the
  `PhysicsWorld` write guard.
**Output**: `/tmp/audit/concurrency/dim_5.md`

### Dimension 6: Resource Lifecycle (GPU teardown ordering)
Paths: `crates/renderer/src/vulkan/context/{teardown,resize}.rs`, `crates/renderer/src/vulkan/{buffer,image,egui_pass,material}.rs`, `crates/renderer/src/vulkan/{acceleration,scene_buffer}/`
First step: `grep -n 'load-bearing' -B4 -A12 crates/renderer/src/vulkan/context/teardown.rs`
**Checklist**:
- **Destruction order is NOT reverse-creation.** After the `device_wait_idle` its contract requires,
  `destroy_allocator_owned_resources` (`context/teardown.rs`) imposes no cross-subsystem order. Only
  **three** orderings are load-bearing, each commented at its site: `skin_slots` before `skin_compute`
  (a real `VUID-vkFreeDescriptorSets-descriptorPool-parameter` otherwise); `frame_upscaler::destroy_allocations`
  after `destroy_device_objects`; `exposure` before the `Arc::try_unwrap`. The 1×1 placeholders are
  allocator-backed (destroy before `allocator.take()`) but not order-constrained (#4188). Flag a violation of one
  of those, an allocator-freed-early / `Arc::try_unwrap` hazard, or a resource that needs the allocator destroyed
  after it — not a "reverse-creation" mismatch.
- **Swapchain recreate.** G-buffer, SVGF, TAA, caustic, water-caustic, volumetrics, bloom, composite, ReSTIR
  reservoir buffers, the shadow filter and egui framebuffers are rebuilt; per-FIF history/accumulator images freed for
  every in-flight slot (`resize.rs`). The shadow filter's recreate submits nothing and its layout walk runs as a separate
  step, so a `may_be_in_flight` failure leaks the pass instead of destroying images the submit may still touch (#6063, 4a6128389).
  Since #6146 (4cd4bacbd) every pass's `initialize_layouts` goes through the shared `texture::submit_initial_layouts`, and the
  water-caustic / SVGF / caustic / TAA init arms plus the water-caustic and TAA resize arms release a failed pass through
  `release_after_failed_submit` (destroy only on `NotSubmitted`, leak otherwise); two source scans pin it
  (`every_initialize_layouts_body_uses_the_shared_submit`, `no_initialize_layouts_caller_destroys_without_the_in_flight_check`
  — since #6348, ad04a66b2, the second reads all six caller files incl. the pass-internal `taa.rs` / `svgf.rs` / `caustic.rs` /
  `shadow_filter.rs`, classifies every call site as guarded destroy, keep-alive arm that returns the error, or chained result,
  and pins per-file shape counts so a new caller fails instead of being skipped). A failed one-time layout walk fails
  closed (#6343, 9be0666fd): the G-buffer and bloom init/resize arms dispose through `release_after_failed_submit` and
  return `Err`, and the SVGF / TAA / caustic `recreate_on_resize` bodies return the error rather than `Ok(())` over
  UNDEFINED images (`a_failed_layout_walk_fails_closed_instead_of_warning_and_continuing`, `context/resize.rs`; source-shape
  only — no fault-injection hook exists, so the VUID before/after is unproven).
- **AS cleanup on shutdown.** All `BlasEntry` buffers, `TlasState` buffers and scratch released; per-entity skin outputs kept until the entity is destroyed.
- **Other GPU cleanup.** `scene_buffer`, `MaterialBuffer`, texture registry (incl. the `dynamic_rgba` staging
  arena), `EguiPass::destroy()` (`Option<EguiPass>` taken in `Drop`; its texture retirements are a
  frames-in-flight rider, #4988), a partially-built object's error arm (`GpuPerFrameTimers::new`, #4998), `TerrainPatchPass::destroy` (per-FIF readbacks, then pool / pipeline / layouts; the reserved patch meshes belong to the mesh registry) and `destroy_terrain_patch_blas` (every patch BLAS + the shared scratch, called from `AccelerationManager::destroy`),
  `RadianceCachePipeline::destroy`, and `GpuImage` (`vulkan/image.rs`), which routes most passes' image
  create/bind/destroy through one lock rule: a poisoned allocator lock is recovered, not unwrapped (#4089).
- **Per-frame leaks.** Any descriptor / command-buffer / staging allocation created per frame but not freed or reset is HIGH.
**Output**: `/tmp/audit/concurrency/dim_6.md`

### Dimension 7: Worker Threads & Thread-Safety Bounds
Paths: `byroredux/src/worker_pool/`, `byroredux/src/streaming/`, `byroredux/src/texture_streamer.rs`, `byroredux/src/legacy_mask.rs`, `byroredux/src/cell_loader/references/tree_geometry.rs`, `byroredux/src/asset_provider/texture_prefetch.rs`, `byroredux/src/terrain_height.rs`, `byroredux/src/asset_provider/material/cdb.rs`, `byroredux/src/cell_loader/load_order.rs`, `crates/plugin/src/esm/cell/placed_source.rs`, `byroredux/src/render/mod.rs`, `crates/bsa/src/read_at.rs`, `crates/video/src/lib.rs`, `crates/debug-server/src/{listener,system}.rs`, `crates/renderer/src/vulkan/allocator.rs`, `crates/ui/src/player.rs`, `crates/audio/src/`, `crates/xwma/src/`, `crates/bink2/src/{lib,filters}.rs`, `crates/core/src/atomic_file.rs`, `byroredux/src/boot/registries.rs`, `byroredux/src/asset_provider/archive.rs`, `tools/byro-dbg/src/tui.rs`, `tools/byro-launcher/src/engine.rs`
First step: `grep -rnE 'thread::(spawn|Builder|scope)|rayon::|mpsc::' --include='*.rs' crates byroredux tools | grep -v test` and `grep -rnE '\.(spawn_coordinator|spawn|submit)\(' byroredux/src` for pool work (a new worker thread outside this list is a coverage gap, and engine background work belongs on the worker pool: `scenario_6_nothing_else_builds_a_pool_or_a_background_thread` in `worker_pool/tests.rs` fails a thread or pool built elsewhere in `byroredux/src` or `crates/*/src` except the video and debug-server listener threads, and does not look at `thread::scope`, rayon scopes or `tools/`; `crates/spt/src/recon/fit.rs`'s scoped rival threads sit behind the offline `recon` feature, which only a `byroredux-plugin` dev-dependency turns on)
**Checklist**:
- **Engine worker pool** (`byroredux/src/worker_pool/`, [design](../../../docs/engine/worker-pool.md); shipped as #7792, #7794–#7796, all closed 2026-12-07). One
  `Mutex` + `Condvar` scheduler over `byro-worker-{i}` threads, half the hardware threads and never rayon's global pool:
  three classes, per-kind and per-class caps, per-class byte budgets (an oversized job runs alone), and, with two or more
  workers, worker 0 takes Visible only (`WKP-RES-001`). A job is a `Send + 'static` closure with its input moved in. Two
  delivery paths: `submit` parks the result until `apply` runs it on the owning thread, with no pool lock held
  (`legacy_mask`, whose job may also read its normal map from a cloned `ArchiveSet` on the worker, b83efe25f;
  `texture_read`; `terrain_height` — each needs an apply site every frame, because the capture gates wait
  on `pending_jobs`, and a kind nobody applies hangs them); `spawn` delivers into the job's own channel or cache
  (`nif_parse`, `texture_prefetch`, `tree_growth`, `cdb_index`). A job must never wait for another job: a waiter is a
  coordinator (`spawn_coordinator`) or the owning thread. Panics are caught on the worker (`Outcome::Failed`; a spawned
  job's channel disconnects). `WorkerPool::drop` drops queued closures, so waiters wake, then joins running workers with
  no timeout. Boot rebuilds the pool from the `workers.*` settings (`apply_settings`, `main.rs`) before
  `register_engine_pool`; nothing may be submitted before the rebuild. Guards in `worker_pool/tests.rs`
  (`dropping_the_pool_drops_queued_jobs_and_refuses_new_ones`,
  `a_panicking_spawned_job_disconnects_its_channel_and_the_pool_goes_on`).
- **Streaming worker shutdown.** The `byro-cell-stream` thread is a pool coordinator. `WorldStreamingState::shutdown` takes the `worker` handle first, then
  sets the shared `cancel` flag and drops `request_tx` (#5491: dropping the sender alone does NOT stop the
  worker — `mpsc::recv` keeps returning every queued request until the queue is empty, and `payload_rx`
  outlives the join, so a backlog kept parsing; the worker checks `cancel` in `recv_next_live_request`),
  *then* `join_with_timeout` (poll on
  `is_finished`, no watcher thread); `Drop` only calls `shutdown(1 s)` as a safety net, so a prior explicit
  shutdown short-circuits it. The worker runs each cell under `catch_unwind`
  (`pre_parse_cell_panic_safe`), and each NIF's parse (`parse_one_nif`) and archive extraction (`extract_guarded`,
  #6119 3c57697c8) under its own, so one panicking file reads as a negative entry instead of discarding the whole
  cell's payload. With the tree-geometry preview on, the coordinator reads the cell's `.spt` definitions and waits for a
  `tree_growth` job (`grow_cell_variants`); each variant grows under its own guard, so a panic is staged as that key's
  failure (#7756, a309daf61), and the dispatch's `batch_keys` memo (shared with models, #3670) skips a variant an earlier cell of the same
  batch already grew (#7859, 3d924405a: 7 724 growths for 160 variants and up to 2.5 GiB of duplicate mesh data in the unbounded payload channel before). An interior load promotes its job to Visible and either polls (`GrowingTrees::defers`) or
  blocks in `GrowingTrees::stage`, which takes `&mut World` so no ECS guard spans the wait.
- **Worker ↔ main flow.** Parsed payloads move to the main thread over a channel; no shared `&mut World`.
  The coordinator submits one `nif_parse` job per model and waits on their channel, so they stay Streaming; results
  are re-sorted into input order (`a_cells_parses_run_on_pool_workers_in_input_order`,
  `waiting_for_a_cells_parses_leaves_them_streaming`). The index the coordinator reads holds no unloaded cell's
  references (the shared parse releases them before it wraps the index in `Arc`, `release_unloaded_references`, #8035 /
  #8040 8907c0c02; nothing releases on unload): the coordinator decodes them with `references_of` from the plugin file
  (`PluginSource::File`) and ships them in the payload (`incoming_references_decode_off_the_frame_thread`). Jobs share `Arc<TextureProvider>`; BSA/BA2/CSG extraction is lock-free positional
  reads (`crates/bsa/src/read_at.rs`, `ReadAt`, commit 1b8b21f3f — concurrent on Unix, kernel-serialised on
  Windows, #4999). A shared-cursor seek+read reintroduced anywhere returns interleaved wrong bytes (threaded tests per archive, #5000).
  The shared-archive registry (`open_shared`, `byroredux/src/asset_provider/archive.rs`) reuses a parsed reader only while its
  `ArchiveStamp` matches — length + mtime everywhere, plus `(dev, ino, ctime)` on Unix, since a same-length rewrite that
  restores the mtime otherwise served another entry's bytes as `Ok` (#5663, 04036a6fb). Each provider pool's `ArchiveSet`
  (`byroredux/src/asset_provider/archive_set.rs`) memoises its path index in a second process-wide `Mutex`
  (`sealed_indexes`, keyed by the ordered `Archive::identity` list, holding the archives so an identity cannot be reused),
  dropped across the index build (two racing builders both build, benign). The path-keyed Starfield CDB caches
  in `asset_provider/material/cdb.rs` are documented process-lifetime and never re-stamped. Their index build is also
  prefetched as a `cdb_index` job (`prefetch_cdb_material_index`, through the process-wide `engine_pool()`): the slot is
  installed before the job is queued; a lookup that arrives before the job starts builds on its own thread and one that
  finds a running build parks on the slot; a shared build gate serialises both (each holds a ~105 MB blob); with no pool
  or a refused submit the first lookup builds; and a panicking build is memoised, not retried per lookup (#5665, 988402d25).
  M39 texture promotions are the `texture_read` kind (`texture_streamer.rs`; `step` applies finished reads, starts at most
  `MAX_READS_IN_FLIGHT` and raises a queued read of a drawn texture to Visible; the registry's `queue_promotion_bytes`
  runs on the main thread). The streamer owns its own
  `TextureProvider`, so the shared archive registry's `ArchiveStamp` rule applies. The pool catches a job's panic
  (#6810; `a_panicking_read_is_reported_unreadable_not_fatal`), so a panicking read lands as an unreadable entry and
  leaves `in_flight` (else, since 78c95f40c, the registry's `reads_in_flight` entry would hold its texture-budget bytes
  until the texture is released) — a read started outside `submit_read` is the regression. A read that returns nothing or `Unusable` bytes backs the texture off for `READ_FAILURE_RETRY_FRAMES` (600) through `note_promotion_read_failed` instead of re-reading every frame (#7129, 590aded9e). The streamer's `TextureProvider` is rebuilt, on the main thread in `app_frame.rs`, when `asset_provider::archive_replacements()` has moved since it was built (`refresh_provider`, one atomic load per frame; #7144 99eee822c, the test drives explicit generations since #7164); in-flight reads land from the OLD file on the textures they were read for. Each `TextureProvider` records the archive generation it opened (`None` if that moved during the open, and such a provider streams no floors), a floor is stamped with its supplying provider's generation (`enqueue_dds_from_generation`; `set_source_generation_counter` is only the default for bytes with no provider), and the registry promotes a floor only under the generation of the streamer's own provider (`set_promotable_generation`, #7169 522793dbb, #7380 5486818cf; `a_floor_promotes_only_under_the_generation_it_was_read_from`) — a promotion mixing mips from two files is the finding.
  Streamed NIFs' textures are prefetched as `texture_prefetch` jobs (`prefetch_textures`, `PrefetchStore`): a panicking
  read must still complete its slot, and a still-queued key is withdrawn and read inline, never waited on. Terrain-layer height maps (#6195) are the `terrain_height`
  kind (`TerrainHeightService`, `terrain_height.rs`) over a cloned `texture_archive_snapshot()`; the pool resource is
  locked before the service in both paths, a panicking job is reported `Failed` and the layer renders without height
  (#6233; `a_panicking_height_job_is_reported_failed`), and the on-disk cache write is the shared state to check. External-material
  resolution (`merge_external_material`, which takes `&mut ImportedMaterial` + `&mut MaterialProvider` +
  `&mut StringPool`) is main-thread-only — moving it needs a real synchronisation story. The NIF import
  cache is read-only on the worker with write-back deferred to main.
- **Movie decode (`crates/video`).** Each `Movie` owns one `movie-decode` thread, spawned only by `spawn_reader` (pinned by
  `spawn_reader_is_the_only_reader_thread`; Bink 1 through `mercs2_bink`, Bink 2 through `byroredux-bink2`, whose slices fan out
  on up to `BINK2_THREADS` = 4 `std::thread::scope` threads) feeding a `sync_channel(FRAME_RING)`; `advance` drains it on the main
  thread, and `Drop` closes the ring (`rx = None`) before joining so a reader blocked in `send` wakes. No ECS guard or `World`
  reference crosses into the thread. The decode loop runs under `guard_decoder` (`catch_unwind`), so a decoder panic is sent as
  the frame failure and the movie ends `Failed` with a reason, not `Finished` (BIK-DEC-004, aa193bd9e, #6959/#6991; pinned by
  `a_decoder_panic_ends_the_movie_as_failed`). `Drop` still ignores the join result by design; a new reader path outside
  `spawn_reader` would lose the guard. `Movie::open` / `probe` run on the CALLER's thread (the frame loop) and go through `guard_open`, so a panic in the container parse, decoder setup or the whole-soundtrack decode ends the request as `VideoError::Decode` (#7128, 9e45e0261; `the_open_path_runs_under_the_open_guard`); the soundtrack WAV is a `TempPath` owned by `Audio` / `Movie`, removed on every exit including a panic (#7158, #7172 956aa1310; `the_soundtrack_wav_is_removed_on_every_way_out`). `TempPath` runs no destructor on SIGKILL, an OOM kill or a driver crash, so boot also sweeps what a dead process left: `install_runtime_registries` (`boot/registries.rs`) calls `atomic_file::reclaim_stale_temp_files_in_temp_dir` with the one kind the engine creates through `create_temp_file`, `byroredux_video::SOUNDTRACK_TEMP_FILE` (#7366, d5cd11146; the `.fuz` xWMA temp it also named went away with the host-`ffmpeg` bridge, cd7988507); it removes only regular files named `{stem}-{pid}-{nanos}-{counter}.{ext}` by ANOTHER pid and at least `STALE_TEMP_AGE` (2 h) old, because a younger one may be a live engine's soundtrack in the shared temp directory. A new `create_temp_file` caller needs its kind in that list (`the_boot_sweep_names_every_temp_file_kind_the_engine_creates`; since 230f84e16 the match against the WAV the soundtrack path really writes runs in `crates/video`, `the_boot_sweep_reclaims_the_soundtrack_wav_by_its_published_kind`; `the_sweep_removes_only_dead_processes_old_temp_files_of_the_named_kinds`).
- **Audio and decoder helper threads.** No host `ffmpeg` child or pipe-reader thread exists since cd7988507 (#7415): `fuz::voice_container` unwraps the `.fuz` and `load_named_sound_from_bytes` (`crates/audio/src/cache.rs`) decodes xWMA in process through `byroredux-xwma` on the CALLING thread — for a voice line the main thread, inside `VoiceSoundCache::get_or_load_dialogue` under the cache write guard, with the `SoundArchiveProvider` read taken inside the loader (the #5383 cache → provider order). There is no deadline, so the stall bound is size: `load_xwma_sound` refuses a declared PCM size over `MAX_PCM_BYTES` before decoding, behind the RIFF parser's input / packet / duration caps (`crates/xwma/src/riff.rs`). `SoundFailures`' report `Mutex` is a leaf taken under the cache guard (`record` drops it before logging). `XwmaStream` and `ClaimCheckedDecoder` (`crates/audio/src/stream_decoder.rs`, plus the `LoopedStream` wrapper for authored music loops, which seeks on the same thread) are kira `Decoder`s that run on kira's own streaming decode-scheduler thread (kira 0.12, *sound/streaming/sound/decode_scheduler.rs*), not ours: they must stay `Send`, touch no ECS state, and answer a stream whose container claims more frames than its data holds with an error rather than a panic or a spin (#6945); kira hands that error back only through the handle's `pop_error`, which the main thread drains per voice (`AudioWorld::take_music_voice_error`, `take_movie_sound_error`; #7827, 834c642ff), so a decode failure ends the playlist file and is logged once instead of replaying forever. The xWMA half rests on `unsafe impl Send for Codec` (`crates/xwma/src/codec.rs`): the FFmpeg context / packet / frame are solely owned, every stateful call takes `&mut self`, there is no `Sync` impl, and the shim sets `thread_count = 1` (`wmav2.c`), so libavcodec adds no threads; its one process-global write, the log level, sits behind a `Once` before the first context. The bink2 decoder fans out on `std::thread::scope` at two sites, both inside the `movie-decode` thread: `lib.rs` hands each scoped thread a disjoint `&mut frame::Rows` slice per wave, and `filters.rs` `run` drains one `Mutex`-guarded queue of disjoint `Band`s; the scope joins before the frame is published, and a worker panic surfaces on the decode thread (`join().expect` in `lib.rs`, the scope itself in `filters.rs`) and ends the movie `Failed` through `guard_decoder`.
- **Loose-asset registry.** `Archive::open_loose` (`byroredux/src/asset_provider/archive.rs`) memoises each `Data` directory's loose index in a process-wide `Mutex<HashMap>` and drops the lock across the directory walk (`LooseDir::index`): two racing callers both index and the last insert wins — benign, same shape as `SHARED_PARSE` below; the mutex recovers from poison and nothing acquires an ECS guard under it.
- **Tooling threads (outside the engine's ECS).** `tools/byro-dbg/src/tui.rs` `spawn_net_thread` (`byro-dbg-net`) owns the TCP stream and talks to the UI loop over two `mpsc` channels (request/response pairing is strictly alternating; it exits when either channel closes or a wire error occurs), and `tools/byro-launcher/src/engine.rs` pumps the child engine's stderr on one reader thread into an `Arc<Mutex<VecDeque>>` log tail — the pipe must stay drained for the child's lifetime (`pump_lines`: a closed read end would make the engine's next `eprintln!` panic) and a poisoned log drops a line rather than stop draining. Neither shares state with the engine process.
- **Debug server (thread/lock shape only; command surface is `/audit-tooling`).** Per-client TCP threads
  never touch the `World`: they enqueue into a bounded queue (`MAX_QUEUED_COMMANDS`, client cap
  `MAX_CONCURRENT_CLIENTS`, `listener.rs`) and `DebugDrainSystem` (Late exclusive) executes on the main
  thread. Screenshot readback completes on a fence wait — check the drain/present race. The listener binds synchronously and
  retries an `AddrInUse` port every 100 ms for `BIND_RETRY_WINDOW` (5 s, b9749eb46) on the calling (main) thread, so startup
  can stall that long behind a dying previous engine; `--bench-hold` exits when the bind still fails (`main.rs`).
- **Allocator sharing.** `SharedAllocator = Arc<Mutex<Allocator>>` is cloned into the egui pass,
  volumetrics, SSAO, scene buffers, etc.; no holder keeps it locked across a queue submit or a
  fence wait. The egui pass takes the queue as a `Mutex` so its lock scopes to the `set_textures` submit (#1713).
- **`Send + Sync` bounds.** Component/Resource storage is reached only through World guards; no raw
  pointer crosses threads; Ruffle's `Player` (`crates/ui`, owned by `UiManager`) is not `Send` (non-`Send` video /
  audio backends), so it lives in the main loop outside the ECS and stays on one thread; kira runs its own audio thread behind `AudioWorld` — no ECS guard is held across a kira call.
- **Other rayon fan-outs.** `build_render_data` (`byroredux/src/render/mod.rs`) runs nested `rayon::join`
  branches that take ECS guards on pool threads — every branch must be read-only, or a write in one branch vs.
  a read in another is a cross-thread ABBA no CI lane drives. The plugin load-order walk
  (`cell_loader/load_order.rs`, `rayon::in_place_scope`, #3813) walks plugins in parallel; the `merge_from`
  fold must follow load order, never completion order. Its result is memoised in a process-wide
  `static SHARED_PARSE: SharedParseCache` (a `Mutex<Option<…>>` holding the session's `Arc<EsmIndex>` /
  `Arc<LoadOrder>`, #6123 588c87bc4); the lock must stay dropped across the parse itself (two racing callers both parse,
  last write wins — benign), and nothing acquires an ECS guard while holding it.
- Out of scope: parse-time `Material` translation is single-threaded (`/audit-nifal`).
**Output**: `/tmp/audit/concurrency/dim_7.md`

## Phase 3: Merge

1. Read all `/tmp/audit/concurrency/dim_*.md`. 2. Combine into `docs/audits/AUDIT_CONCURRENCY_<TODAY>.md`. 3. Remove cross-dimension duplicates.

Suggest: `/audit-publish docs/audits/AUDIT_CONCURRENCY_<TODAY>.md` (domain label *concurrency* for CPU-side
lock ordering / access declarations, *sync* for GPU-side semaphore/fence/barrier findings).
