//! `impl ApplicationHandler for App` — the winit event-loop translation,
//! split out of `main.rs` under #2731 (TD1-2026-08-12-01) when that file
//! crossed the 2000-LOC threshold.
//!
//! Everything winit hands the process lands here: `resumed` (window +
//! renderer bring-up), `window_event` (input, resize, close, redraw),
//! `device_event` (raw mouse deltas for the fly camera), and
//! `about_to_wait` (the game tick — scheduler, streaming steppers, frame
//! request). The work each arm dispatches to lives in
//! [`crate::app_step`] and [`crate::app_frame`]; `App` itself and its
//! construction stay in `main.rs`.
//!
//! Moved verbatim: the split is a relocation, not a rewrite.

use byroredux_core::ecs::{
    ActiveCamera, Camera, DebugStats, DeltaTime, EngineConfig, RtIntegrityStats, ScratchRow,
    ScratchTelemetry, ShadowMaskCensus, SkinCoverageStats, TotalTime,
};
use byroredux_core::settings::SettingsRegistry;
use byroredux_platform::window::{self, WindowConfig};
use byroredux_renderer::VulkanContext;
use byroredux_ui::UiManager;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::WindowId;

use crate::cell_loader;
use crate::components::InputState;
use crate::helpers::world_resource_set;
use crate::systems::toggle_player_mode;
use crate::video;
use crate::App;
use crate::{bench_frame_distribution, bench_gpu_inactive_token};

/// `GroundCoverCollectScratch`'s containers, named `<App field>.<its field>`
/// (#4610). Split out of `about_to_wait` (#5096).
fn groundcover_collect_scratch_rows(
    gc: &crate::render::groundcover::GroundCoverCollectScratch,
) -> [ScratchRow; 10] {
    [
        vec_row("groundcover.collect_scratch.resident_cells", &gc.resident_cells),
        vec_row("groundcover.collect_scratch.candidates", &gc.candidates),
        map_row("groundcover.collect_scratch.emitted", &gc.emitted),
        vec_row("groundcover.collect_scratch.disturber_found", &gc.disturber_found),
        vec_row("groundcover.collect_scratch.disturber_entities", &gc.disturber_entities),
        vec_row("groundcover.collect_scratch.layout_order", &gc.layout_order),
        // #4906 — the model tier's per-cell cover masks and the cover's record
        // FormID index.
        vec_row("groundcover.collect_scratch.cell_covers", &gc.cell_covers),
        vec_row("groundcover.collect_scratch.cover_form_ids", &gc.cover_form_ids),
        // The view wedge's grow-in policy: the resident-cell sets of the
        // previous and the current frame.
        set_row("groundcover.collect_scratch.previous_cells", &gc.previous_cells),
        set_row("groundcover.collect_scratch.current_cells", &gc.current_cells),
    ]
}

/// One [`ScratchRow`] for a `Vec`. The element type is inferred from the field,
/// so a row cannot report a size for a type the field no longer has.
#[allow(clippy::ptr_arg)] // `capacity()` is the whole point; a slice has none.
fn vec_row<T>(name: &'static str, vec: &Vec<T>) -> ScratchRow {
    ScratchRow {
        name,
        len: vec.len(),
        capacity: vec.capacity(),
        elem_size_bytes: std::mem::size_of::<T>(),
    }
}

/// [`vec_row`] for a hash map. Like the renderer's own hash-container rows,
/// `capacity x elem_size` under-counts a hash table's real footprint (no
/// control bytes, no load-factor slack): a proportional signal, not an
/// allocator-exact figure.
fn map_row<K, V, S>(name: &'static str, map: &std::collections::HashMap<K, V, S>) -> ScratchRow {
    ScratchRow {
        name,
        len: map.len(),
        capacity: map.capacity(),
        elem_size_bytes: std::mem::size_of::<(K, V)>(),
    }
}

/// [`map_row`] for a hash set.
fn set_row<K, S>(name: &'static str, set: &std::collections::HashSet<K, S>) -> ScratchRow {
    ScratchRow {
        name,
        len: set.len(),
        capacity: set.capacity(),
        elem_size_bytes: std::mem::size_of::<K>(),
    }
}

fn record_about_to_wait_timings(
    world: &byroredux_core::ecs::World,
    atw_pre_ns: u64,
    atw_scheduler_ns: u64,
    atw_post_t0: Instant,
) {
    const NS_TO_MS: f32 = 1.0e-6;
    let mut cpu_t = world.resource_mut::<byroredux_core::ecs::CpuFrameTimings>();
    cpu_t.atw_pre_ms = atw_pre_ns as f32 * NS_TO_MS;
    cpu_t.atw_scheduler_ms = atw_scheduler_ns as f32 * NS_TO_MS;
    cpu_t.atw_post_ms = atw_post_t0.elapsed().as_nanos() as f32 * NS_TO_MS;
}

/// A non-window frontend (the `engine.quit` console command) requesting the
/// shared orderly shutdown.
///
/// The window close button and the pause menu's Quit action call
/// [`App::shutdown`] directly from their own event arms. A console command
/// cannot: it executes inside `DebugDrainSystem` on the scheduler, which has
/// no `ActiveEventLoop`. It flips this pre-registered flag instead, and the
/// top of the *next* `about_to_wait` performs the same shutdown. Polling one
/// frame later is deliberate — the requesting frame still finishes, so player
/// save actions deferred alongside the quit (`input.press quicksave` +
/// `engine.quit` in one batch) execute in that frame's post-scheduler step
/// before the teardown begins.
///
/// #7353 — "executes in that frame" stopped being true when SAVE-4 let a quicksave wait up to
/// `MAX_SAVE_DEFERRALS` ticks for a queued actor move, so the next poll would tear the world down with the save still
/// queued, losing it with no message. The poll therefore holds the shutdown while a player save action is queued
/// ([`quit_waits_for_a_queued_save`]), at most [`QUIT_SAVE_WAIT_TICKS`] polls, counted in the second field.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct GracefulExitRequested(pub bool, pub u32);

/// How many polls the shutdown holds for a queued player save: the drain defers a quicksave at most
/// `MAX_SAVE_DEFERRALS` ticks and runs it on the next, plus one for the tick the quit was requested in.
pub(crate) const QUIT_SAVE_WAIT_TICKS: u32 = crate::save_io::MAX_SAVE_DEFERRALS + 2;

/// Whether the orderly shutdown `engine.quit` requested is due this tick: it was requested, and no player save is still
/// waiting out SAVE-4's deferral ([`quit_waits_for_a_queued_save`], #7353), which drains in this frame's post-scheduler
/// step so the next poll shuts down.
pub(crate) fn graceful_exit_due(world: &byroredux_core::ecs::World) -> bool {
    world.try_resource::<GracefulExitRequested>().is_some_and(|request| request.0) && !quit_waits_for_a_queued_save(world)
}

/// Whether the shutdown `engine.quit` requested should wait one more tick because a player save action is still queued
/// (#7353). Counts the waits, so a queue that never empties cannot keep the process alive.
pub(crate) fn quit_waits_for_a_queued_save(world: &byroredux_core::ecs::World) -> bool {
    if !crate::save_io::player_save_actions_pending(world) {
        return false;
    }
    let Some(mut request) = world.try_resource_mut::<GracefulExitRequested>() else {
        return false;
    };
    if request.1 >= QUIT_SAVE_WAIT_TICKS {
        return false;
    }
    request.1 += 1;
    true
}


/// M-LIGHT RLT-PERF-005 — bench frames excluded from the adaptive-tier
/// histogram while the controller settles after load. The controller
/// cold-starts at tier 0 and climbs one tier per 45 stable frames plus a
/// 30-frame cooldown (`AdaptiveRayBudget`), so reaching tier 3 takes 225
/// frames; the warm-up covers that climb. Stated in the bench line and in
/// the baselines manifest, as the PRD's settled-tier definition requires.
pub(crate) const BENCH_RT_TIER_WARMUP_FRAMES: u32 = 240;

impl byroredux_core::ecs::Resource for GracefulExitRequested {}

impl App {
    /// Shared orderly shutdown for both the OS close button and the native
    /// pause menu's Quit action.
    pub(crate) fn shutdown(&mut self, event_loop: &ActiveEventLoop) {
        log::info!("Shutdown requested");
        crate::extensions::shutdown_extension_host(&self.world);
        self.cancel_interior_cell_apply();
        if let (Some(ref mut state), Some(ref mut ctx)) =
            (self.streaming.as_mut(), self.renderer.as_mut())
        {
            let cells: Vec<_> = state.loaded.drain().collect();
            log::info!(
                "Streaming shutdown: unloading {} streamed cells before ctx destroy",
                cells.len()
            );
            // #3386 — the same one-batch rule as `drain_streaming_state`:
            // `unload_cell`'s `finish_unload_batch` half is a whole-engine
            // pass (`shrink_storages` + the full `blas_entries` walk in
            // `shrink_blas_scratch_to_fit`), and this sweep hands it the
            // entire resident set rather than the eviction ring's three.
            let roots: Vec<_> = cells
                .into_iter()
                .map(|((_gx, _gy), slot)| slot.cell_root)
                .collect();
            cell_loader::unload_cells(&mut self.world, ctx, &roots);
            ctx.flush_pending_destroys();
        }
        if let Some(mut state) = self.streaming.take() {
            state.shutdown(std::time::Duration::from_secs(1));
        }
        self.world
            .remove_resource::<byroredux_renderer::vulkan::allocator::AllocatorResource>();
        self.renderer.take();
        self.window.take();
        event_loop.exit();
    }

    /// The `--bench-frames` summary: the `bench:` line and the telemetry rows
    /// that follow it. Printed once the timed window has closed, so reading
    /// the scene state here cannot feed back into the frame time it reports.
    /// (#6143, split out of `about_to_wait`.)
    fn emit_bench_summary(&self) {
        // Capture the renderer-facing state only after the timed
        // window has closed. Hashing a large bone palette can be
        // measurable CPU work, so it must not feed back into the
        // frame time being reported.
        let scene_state = crate::bench::capture_scene_state(
            &self.world,
            &self.draw_commands,
            &self.water_commands,
            &self.gpu_lights,
            &self.gpu_fog_volumes,
            &self.bone_world,
        );
        let bench_mode = self
            .bench.mode
            .expect("every finite benchmark resolves a named mode");
        let bench_camera = self
            .bench.camera
            .map_or_else(|| "free".to_owned(), |path| path.to_string());
        let stats = self.world.resource::<DebugStats>();
        let elapsed_secs = self
            .bench.start
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(1.0);
        let wall_fps = self.bench.frames_count as f64 / elapsed_secs;
        let wall_ms = elapsed_secs * 1000.0 / self.bench.frames_count as f64;
        let [frame_p50_ms, frame_p95_ms, frame_max_ms] =
            bench_frame_distribution(&self.bench.cpu_frame_ms);
        let n = self.bench.frames_count as f64;
        let ticks_per_frame = self.bench.systems_ticks as f64 / n;
        let systems_ms = if self.bench.systems_ticks > 0 {
            self.bench.systems_ns as f64 / self.bench.systems_ticks as f64 / 1e6
        } else {
            0.0
        };
        let brd_ms = self.bench.build_render_ns as f64 / n / 1e6;
        let ui_ms = self.bench.ui_ns as f64 / n / 1e6;
        let draw_ms = self.bench.render_ns as f64 / n / 1e6;
        let ft = &self.bench.frame_timings;
        let fence_ms = ft.fence_wait_ns as f64 / n / 1e6;
        // #3629 — the HOST-side TLAS build cost, from
        // `FrameTimings`. Printed as `cpu_tlas_ms=` (renamed from
        // the bare `tlas_ms=`) because the device-side bracket
        // `gpu_tlas_build=` now appears on the same line, and the
        // old name was the only `tlas` token a harness could
        // extract — inviting the host number to be read as the
        // device one.
        let cpu_tlas_ms = ft.tlas_build_ns as f64 / n / 1e6;
        let ssbo_ms = ft.ssbo_build_ns as f64 / n / 1e6;
        let pipeline_compile_ms = ft.pipeline_compile_ns as f64 / n / 1e6;
        let parameter_upload_ms = ft.parameter_upload_ns as f64 / n / 1e6;
        let fog_cluster_ms = ft.fog_cluster_ns as f64 / n / 1e6;
        let post_present_ms = ft.post_present_ns as f64 / n / 1e6;
        // #3467 — the resumable geometry-rebuild slice. Reported
        // here so `GEOMETRY_REBUILD_CHUNK_BYTES` can finally be
        // re-picked against a measured number instead of the
        // "chosen conservatively pending live tuning" its own doc
        // still carries.
        let geom_rebuild_ms = ft.geometry_rebuild_ns as f64 / n / 1e6;
        let cmd_ms = ft.cmd_record_ns as f64 / n / 1e6;
        let submit_ms = ft.submit_present_ns as f64 / n / 1e6;
        let accounted = systems_ms * ticks_per_frame + brd_ms + ui_ms + draw_ms;
        let unaccounted_ms = (wall_ms - accounted).max(0.0);
        // #1194 — per-pass GPU timer snapshot. The
        // SkinCoverageStats resource is filled at the end
        // of every `draw_frame`; values here are from the
        // last completed frame and represent one
        // `MAX_FRAMES_IN_FLIGHT` cycle of pipeline lag.
        // Reads 0.0 across the board when the driver
        // lacks `timestampComputeAndGraphics` or no
        // skinned/TAA work fired on the snapshot frame.
        // Surfaces `gpu_skin_disp` / `gpu_blas_refit` /
        // `gpu_taa` so PERF-DIM7-01/-02/-03 (#1195/#1196/
        // #1197) can measure rather than guess.
        // Full per-pass GPU breakdown. The FSR benchmark matrix
        // (execution phase 7) needs the render-resolution passes
        // and the output-resolution ones separable, because only
        // the former shrink with a preset — reporting a frame-time
        // win without netting out presentation and the upscale
        // dispatch would overstate what a player actually gets.
        // #2821 — the `_active` mirrors travel with the values.
        // A bracket that did not run reports `0.000` here like any
        // other, because widening a numeric field to `n/a` would
        // break every `key=<float>` extractor across the four
        // sweep harnesses; instead the companion `gpu_inactive=`
        // token below names the brackets whose zero is "skipped",
        // so a skipped pass no longer lands in the TSV as a hard
        // 0.000 indistinguishable from a measured one.
        // #6337 — key, milliseconds and ran-flag travel as one row per
        // bracket (`bench_gpu_samples`), and the line's tokens and the
        // `gpu_inactive=` names are both read off those rows, so the three
        // hand-ordered lists that could silently transpose no longer exist.
        let gpu_samples = self
            .world
            .try_resource::<SkinCoverageStats>()
            .map(|s| crate::bench_gpu_samples(&s))
            .unwrap_or_else(|| crate::bench_gpu_samples(&SkinCoverageStats::default()));
        let gpu_tokens = crate::bench_gpu_tokens(&gpu_samples);
        let gpu_inactive = bench_gpu_inactive_token(gpu_samples.map(|(_, _, active)| active));
        let rt_tier = self
            .renderer
            .as_ref()
            .map(|ctx| {
                ctx.scene_buffers
                    .current_ray_budget(ctx.renderer_config.rt_test_ray_quality_tier)
                    .quality_tier
            })
            .unwrap_or(0);
        let vol_state = self.world.try_resource::<SkinCoverageStats>()
            .map(|s| s.volumetrics_state).unwrap_or_default();
        let (upscaler_token, render_extent_token, output_extent_token) = self
            .renderer
            .as_ref()
            .map(|ctx| {
                let e = &ctx.frame_extents;
                (
                    ctx.renderer_config.upscaler.to_string(),
                    format!("{}x{}", e.render.width, e.render.height),
                    format!("{}x{}", e.output.width, e.output.height),
                )
            })
            .unwrap_or_else(|| ("none".into(), "0x0".into(), "0x0".into()));
        let rt_integrity_line = self
            .world
            .try_resource::<RtIntegrityStats>()
            .map(|snapshot| snapshot.machine_line());
        println!(
            "bench: mode={} gate={} dt={} camera={} frames={} \
             wall_fps={:.1} wall_ms={:.2} \
             frame_p50_ms={:.2} frame_p95_ms={:.2} frame_max_ms={:.2} \
             frame_max_over_p95={:.1} \
             brd_ms={:.2} ui_ms={:.2} draw_ms={:.2} \
             [fence={:.2} cpu_tlas_ms={:.2} ssbo={:.2} geom_rebuild={:.2} \
             cmd={:.2} submit={:.2} pipeline_compile_ms={:.2} \
             parameter_upload_ms={:.2} fog_cluster_ms={:.2} post_present_ms={:.2}] \
             [{}] \
             gpu_inactive={} \
             systems_ms={:.2} ticks_per_frame={:.1} unaccounted_ms={:.2} \
             camera_pos={:.3},{:.3},{:.3} camera_forward={:.6},{:.6},{:.6} \
             sim_time_s={:.6} entities={} meshes={} textures={} \
             draws={}/{}b/{}c bench_draws_raster_cmds={} \
             lights={} tlas={} state_hash={:016x} \
             skin={}/{}+{} rt_tier={} volumetric_rt_tier={} volumetric_light_cap={} froxel_x={} froxel_y={} froxel_z={} transport_armed={} fog_volume_count={} fog_cluster_max_density={} fog_cluster_max_portal={} local_grid_boxes={} local_grid_cells={} local_grid_hash={:08x} \
             upscaler={} render_extent={} output_extent={} \
             rt_tier_hist={}/{}/{}/{} rt_tier_warmup={} \
             skin_bones_live={}/{} skin_bones_dirty={}/{} \
             skin_spill_budget={} skin_spill_no_span={} skin_copy_bytes={}",
            bench_mode,
            bench_mode.gate_label(),
            bench_mode.dt_label(),
            bench_camera,
            self.bench.frames_count,
            wall_fps,
            wall_ms,
            frame_p50_ms,
            frame_p95_ms,
            frame_max_ms,
            // #3559 — appended as its own token so a harness can
            // gate on the relationship rather than a per-scene
            // millisecond threshold. `frame_max_ms` alone cannot
            // tell a heavy scene from one blocked frame.
            crate::bench_frame_max_over_p95([frame_p50_ms, frame_p95_ms, frame_max_ms]),
            brd_ms,
            ui_ms,
            draw_ms,
            fence_ms,
            cpu_tlas_ms,
            ssbo_ms,
            geom_rebuild_ms,
            cmd_ms,
            submit_ms,
            pipeline_compile_ms,
            parameter_upload_ms,
            fog_cluster_ms,
            post_present_ms,
            gpu_tokens,
            gpu_inactive,
            systems_ms,
            ticks_per_frame,
            unaccounted_ms,
            scene_state.camera_position[0],
            scene_state.camera_position[1],
            scene_state.camera_position[2],
            scene_state.camera_forward[0],
            scene_state.camera_forward[1],
            scene_state.camera_forward[2],
            scene_state.simulated_time_s,
            scene_state.entities,
            stats.mesh_count,
            stats.texture_count,
            // #1258 — `draws=N/Mb/Kc` = N input DrawCommands
            // / M post-merge batches / K actual GPU calls.
            // Pre-fix this was a single `draws=N` that
            // looked like a GPU call count but was actually
            // the input. Format change preserves the
            // existing first number for audit comparability.
            scene_state.draws,
            stats.batch_count,
            stats.indirect_call_count,
            stats.raster_draw_command_count,
            scene_state.lights,
            scene_state.tlas_eligible,
            scene_state.state_hash,
            // #4417 — appended after the existing bench fields,
            // same #3629 rule. The
            // once-a-second `engine::stats` line is gated on
            // `TotalTime` crossing a boundary, and
            // `renderer-static` freezes `dt`, so that line never
            // fires inside the bench window and a capture can
            // quit before `--bench-hold` produces one. Reading
            // the pool here ties the `skin_pool_*` baseline rows
            // to the measured frame like every other column.
            stats.skin_pool_live,
            stats.skin_pool_max,
            stats.skin_pool_overflow_attempts,
            // #4808 — append the adaptive RT quality tier so the
            // FSR harness can group GPU timings by active tier.
            rt_tier,
            vol_state.rt_tier,
            vol_state.light_cap,
            vol_state.froxel_extent[0],
            vol_state.froxel_extent[1],
            vol_state.froxel_extent[2],
            u32::from(vol_state.transport_armed),
            vol_state.fog_volume_count,
            vol_state.max_density_count,
            vol_state.max_portal_count,
            vol_state.local_grid_boxes,
            vol_state.local_grid_cells,
            vol_state.local_grid_hash,
            // #4947 — the reconstruction path this run actually
            // exercised. A persisted `render.upscaler` can replace
            // the no-flag default, so a harness must read the
            // effective mode here, not assume it from the CLI.
            upscaler_token,
            render_extent_token,
            output_extent_token,
            // M-LIGHT RLT-PERF-005 — appended (#3629 rule): frames spent at
            // each adaptive tier after the warm-up; the settled tier is the
            // mode, the oscillation the share at any other tier.
            self.bench.rt_tier_hist[0],
            self.bench.rt_tier_hist[1],
            self.bench.rt_tier_hist[2],
            self.bench.rt_tier_hist[3],
            BENCH_RT_TIER_WARMUP_FRAMES,
            // BPP-TEL-001…003 — appended (#3629 rule). `bound/reserved`
            // bones: `1 − bound/reserved` is the padding fraction over the
            // live skinned entities and over the spans the frame's staging
            // copy moved. The spill counters are `skin=`'s `S` split by
            // cause; `skin_copy_bytes` is the sum of the copy regions.
            stats.skin_bound_bones_live,
            stats.skin_reserved_bones_live,
            stats.skin_bound_bones_dirty,
            stats.skin_reserved_bones_dirty,
            stats.skin_pool_overflow_budget,
            stats.skin_pool_overflow_no_span,
            stats.skin_bone_world_copy_bytes,
        );
        if let Some(line) = rt_integrity_line {
            println!("{line}");
        }
        // M39 TXS-TEL-002 — texture streaming's per-session line, printed
        // with streaming off too: its `floor_ready_ms` is then the A6 control.
        if let Some(residency) = self
            .world
            .try_resource::<byroredux_core::ecs::TextureResidencyTelemetry>()
        {
            let settle = self
                .texture_streamer
                .as_ref()
                .map(crate::texture_streamer::TextureStreamer::settle_reading);
            println!(
                "{}",
                crate::texture_streamer::tex_stream_bench_line(&residency, settle)
            );
        }
        drop(stats);
        if let Some(streaming) = self.streaming.as_ref() {
            println!("{}", streaming.telemetry.bench_line());
        }

        // #4053 — TLAS membership by policy verdict. Printed
        // unconditionally, because its value is as a *diff*: the
        // failure mode in this area is "something quietly entered
        // or left the TLAS", which no test sees and no frame-time
        // graph shows. A row that is always present is one a
        // before/after comparison can rely on being there.
        println!("{}", self.tlas_policy.bench_line());

        // #4054 — the scatter's own telemetry, including §11.3's
        // `d_ground` histogram. The design is explicit that the
        // density field cannot be unit-tested (it exists only in
        // GLSL, deliberately), and that this histogram over real
        // cells is what pins it instead.
        if let Some(ref ctx) = self.renderer {
            if let Some(stats) = ctx.groundcover_stats() {
                println!("{}", stats.bench_line());
            }
            // #4413 — the authored-model tier's last placement:
            // instances the placed plants asked for, and how many
            // fit the tail budget.
            if let Some(models) = ctx.groundcover_model_stats() {
                println!(
                    "groundcover-models: demanded={} emitted={}",
                    models.demanded, models.emitted
                );
            }
        }

        // #4052 — EXAL ground cover §11.1. One row per measured
        // variant plus the bake row. Printed as their own lines
        // rather than folded into the `bench:` line because there
        // are five of them and each carries its own sample count;
        // an existing `bench:` extractor sees nothing new.
        if self.groundcover.bench.is_some()
            && let Some(ref ctx) = self.renderer {
                if ctx.groundcover_bench_has_samples() {
                    for line in ctx.groundcover_bench_report() {
                        println!("{line}");
                    }
                } else {
                    // An all-zero report would read as a result.
                    // The overwhelmingly likely cause is an
                    // interior cell: §11.1 is about LAND terrain,
                    // and there is none to sample indoors.
                    println!(
                        "groundcover-bench: no samples — the bench needs a loaded \
                         exterior worldspace (try --grid X,Y --radius N)"
                    );
                }
            }
    }

    /// Drive the `--screenshot` capture across frames: queue the request on the
    /// first call, then poll for the PNG. Returns `true` while the capture is
    /// still pending — the caller publishes its timings and keeps pumping
    /// frames — and `false` once it has landed, been skipped or timed out.
    /// (#6143, split out of `about_to_wait`.)
    fn advance_screenshot_request(&mut self) -> bool {
        // --screenshot: queue a capture request and defer
        // the event-loop exit until the PNG lands (or the
        // frame-budget elapses). The screenshot flow takes
        // 2+ frames: frame N kicks the staging copy, N+1
        // encodes the PNG. We re-enter this branch up to
        // SCREENSHOT_DEADLINE_FRAMES times before giving
        // up.
        if let Some(path) = self.capture.screenshot_path.clone() {
            if !self.capture.screenshot_requested
                && let Some(bridge) = self
                    .world
                    .try_resource::<byroredux_core::ecs::ScreenshotBridge>()
                {
                    // #1006 — claim ownership atomically.
                    // If the debug-server already holds
                    // the bridge (rare: byro-dbg attached
                    // before the CLI's first frame issues
                    // its screenshot command), bail with a
                    // clear error so the user knows the
                    // collision happened instead of silently
                    // racing for the result slot.
                    if !bridge
                        .try_claim(byroredux_core::ecs::resources::SCREENSHOT_OWNER_CLI)
                    {
                        eprintln!(
                            "screenshot: bridge already claimed (debug-server owns it) — skipping CLI capture"
                        );
                        self.capture.screenshot_path = None;
                    } else {
                        drop(bridge);
                        self.capture.screenshot_requested = true;
                        self.capture.screenshot_deadline_frames = 60;
                        return true; // keep running frames
                    }
                }

            // Poll the result slot until the PNG arrives.
            // Owner-gated take so a debug-server screenshot
            // racing past the CLI claim can't steal our bytes.
            let maybe_bytes = self
                .world
                .try_resource::<byroredux_core::ecs::ScreenshotBridge>()
                .and_then(|b| {
                    b.take_result_for(
                        byroredux_core::ecs::resources::SCREENSHOT_OWNER_CLI,
                    )
                });
            if let Some(bytes) = maybe_bytes {
                self.capture.store_screenshot(&path, &bytes);
            } else if self.capture.screenshot_deadline_frames > 0 {
                self.capture.screenshot_deadline_frames -= 1;
                return true; // keep pumping
            } else {
                eprintln!("screenshot: timed out waiting for PNG result",);
            }
            // Finished either way. Later ticks re-enter here while a
            // `--linear-capture` is pending, and must not poll again.
            self.capture.screenshot_path = None;
        }
        false
    }

    /// M-LIGHT RLT-PERF-005: count one adaptive-tier sample per rendered
    /// bench frame past [`BENCH_RT_TIER_WARMUP_FRAMES`], for the bench line's
    /// `rt_tier_hist`. Called once per `render_one_frame`; a call that did not
    /// advance the bench frame count samples nothing.
    pub(crate) fn sample_bench_rt_tier(&mut self) {
        let frame = self.bench.frames_count;
        if frame == self.bench.rt_tier_sampled_frame {
            return;
        }
        self.bench.rt_tier_sampled_frame = frame;
        if frame <= BENCH_RT_TIER_WARMUP_FRAMES {
            return;
        }
        if let Some(ctx) = self.renderer.as_ref() {
            let tier = ctx
                .scene_buffers
                .current_ray_budget(ctx.renderer_config.rt_test_ray_quality_tier)
                .quality_tier
                .min(3) as usize;
            self.bench.rt_tier_hist[tier] += 1;
        }
    }

    /// `--export-mitsuba DIR` (M51 PTR-VAL-004, #6600): write the scene to a
    /// Mitsuba 3 directory after the first rendered frame, once. A refused
    /// export (PTX-005) is reported and the run continues.
    pub(crate) fn advance_mitsuba_export(&mut self) {
        // Runs at `render_one_frame`'s tail, after the drawn frame's count
        // advanced: `count == F + 1` means frame F is the one just drawn,
        // whose ECS state (bone transforms, camera) this exports.
        if self.bench.frames_count <= self.capture.export_mitsuba_frame {
            return;
        }
        // M-LIGHT A9 (RLT-IBL-008) — the material-class dump shares this
        // first-rendered-frame hook.
        if let Some(path) = self.capture.material_dump_path.take() {
            match crate::material_dump::write_material_dump(&self.world, &path) {
                Ok(rows) => println!("material-dump: wrote {} ({rows} rows)", path.display()),
                Err(e) => eprintln!("material-dump: failed: {e}"),
            }
        }
        let (Some(dir), Some(ctx)) = (self.capture.export_mitsuba_dir.take(), self.renderer.as_ref()) else {
            return;
        };
        let outcome = crate::cornell::mitsuba_export::gather_export_scene(
            &self.world,
            ctx.render_extent(),
        )
        .and_then(|scene| {
            let sources = self
                .world
                .try_resource::<crate::cornell::mitsuba_export::CornellMeshSources>()
                .ok_or("the scene recorded no mesh sources (PTX-003)")?;
            let textures = self
                .world
                .try_resource::<crate::cornell::mitsuba_export::CornellTextureSources>();
            let empty = crate::cornell::mitsuba_export::CornellTextureSources::default();
            crate::cornell::mitsuba_export::export_mitsuba(
                &scene,
                &sources,
                textures.as_deref().unwrap_or(&empty),
                &dir,
            )
        });
        match outcome {
            Ok(report) => println!(
                "export-mitsuba: wrote {} ({} shapes, {} emitters)",
                report.scene_xml.display(),
                report.shapes,
                report.emitters
            ),
            Err(e) => eprintln!("export-mitsuba: refused: {e}"),
        }
    }

    /// Drive `--linear-capture` (see `linear_capture`). Returns `true` while
    /// the capture still owes frames, like `advance_screenshot_request`.
    fn advance_linear_capture(&mut self) -> bool {
        let (Some(capture), Some(ctx)) = (self.capture.linear_capture.as_mut(), self.renderer.as_mut())
        else {
            return false;
        };
        capture.advance(ctx) == crate::linear_capture::LinearCaptureStep::Pending
    }

    /// Drive `--bench-capture-every`: collect the PNG of the capture in flight,
    /// then request the next one when the current frame is due. Shares the
    /// `ScreenshotBridge` (CLI owner) with the final `--screenshot`, so it never
    /// requests inside `TAIL_GUARD_FRAMES` of the end of the run. Returns `true`
    /// while a capture is still in flight, so the bench summary waits for it.
    fn advance_frame_sequence_capture(&mut self) -> bool {
        use byroredux_core::ecs::resources::SCREENSHOT_OWNER_CLI;
        let Some(target) = self.bench.frames_target else {
            return false;
        };
        let frame = self.bench.frames_count;
        let Some(cap) = self.bench.capture.as_mut() else {
            return false;
        };
        let Some(bridge) = self
            .world
            .try_resource::<byroredux_core::ecs::ScreenshotBridge>()
        else {
            return false;
        };

        if let Some((idx, left)) = cap.pending {
            if let Some(bytes) = bridge.take_result_for(SCREENSHOT_OWNER_CLI) {
                let path = cap.path_for(idx);
                match std::fs::create_dir_all(&cap.dir).and_then(|()| std::fs::write(&path, &bytes))
                {
                    Ok(()) => cap.written += 1,
                    Err(e) => eprintln!("bench-capture: failed to write {}: {e}", path.display()),
                }
                cap.pending = None;
            } else if left == 0 {
                eprintln!("bench-capture: frame {idx} timed out waiting for its PNG");
                bridge.cancel();
                cap.skipped += 1;
                cap.pending = None;
            } else {
                cap.pending = Some((idx, left - 1));
            }
        }

        if cap.last_seen != Some(frame) {
            cap.last_seen = Some(frame);
            if cap.frame_due(frame, target) {
                if cap.pending.is_none() && bridge.try_claim(SCREENSHOT_OWNER_CLI) {
                    cap.pending =
                        Some((frame, crate::bench_capture::CAPTURE_DEADLINE_FRAMES));
                } else {
                    eprintln!("bench-capture: frame {frame} skipped, bridge busy");
                    cap.skipped += 1;
                }
            }
        }
        cap.pending.is_some()
    }

    /// One line at the end of a capture run: how many frames landed and whether
    /// the sequence has gaps.
    fn report_frame_sequence_capture(&self) {
        if let Some(cap) = self.bench.capture.as_ref() {
            println!(
                "bench-capture: wrote {} frames to {} (every {}), {} skipped",
                cap.written,
                cap.dir.display(),
                cap.every,
                cap.skipped
            );
        }
    }

    /// Mirror the per-frame engine and renderer telemetry into the resources the
    /// console, the debug server and the bench summary read: frame-time and
    /// handle-count stats, scratch-Vec rows, image health, skin / RT / shadow /
    /// upscaler counters and the live GPU memory budget. Runs before the
    /// scheduler, so every sample is the previous frame's. (#6143, split out of
    /// `about_to_wait`.)
    fn refresh_frame_telemetry(&mut self, wall_dt: f32, dt: f32) {
        // Update debug stats.
        //
        // #637 / FNV-D5-02 — `mesh_count` / `texture_count` are
        // registry-wide and don't drop on cell unload. The new
        // `meshes_in_use` / `textures_in_use` counts walk the ECS
        // `MeshHandle` / `TextureHandle` queries and dedupe non-zero
        // handles, so a regression that retains a registry entry past
        // the last live consumer shows up as `registry > in_use`. Done
        // in two scopes because the queries need an immutable world
        // borrow that can't coexist with `resource_mut::<DebugStats>`.
        //
        // PERF-D1-NEW-01 / #1801 — this walk used to run unconditionally
        // every frame, but both consumers (the `stats` console command
        // and the debug-server entity evaluator) are on-demand, not
        // per-frame; `log_stats_system` doesn't print these fields
        // either. Throttled to the same once-per-wall-clock-second
        // boundary `log_stats_system` already uses for its own summary
        // line, so a console/debug-server read is at most ~1 second
        // stale — indistinguishable from before for a human operator,
        // for a cost paid once/second instead of every frame.
        let total = self.world.resource::<byroredux_core::ecs::TotalTime>().0;
        let should_refresh_handle_counts = crate::systems::crosses_one_second_boundary(total, dt);
        if should_refresh_handle_counts {
            // #1584 — reuse persistent scratch sets (clear() keeps the
            // allocation, drops the contents) so this dedup walk does
            // zero steady-state heap allocations.
            self.in_use_mesh_scratch.clear();
            if let Some(q) = self.world.query::<byroredux_core::ecs::MeshHandle>() {
                for (_, h) in q.iter() {
                    if h.0 != 0 {
                        self.in_use_mesh_scratch.insert(h.0);
                    }
                }
            }
            self.in_use_tex_scratch.clear();
            if let Some(q) = self.world.query::<byroredux_core::ecs::TextureHandle>() {
                for (_, h) in q.iter() {
                    if h.0 != 0 {
                        self.in_use_tex_scratch.insert(h.0);
                    }
                }
            }
        }
        // #2689 — read before the `DebugStats` write-lock block opens
        // (not nested inside it) so this stays a plain sequential pair of
        // resource acquisitions rather than a `DebugStats` write held
        // across a second, independent resource read.
        let (anim_clip_count, anim_clip_stub_count) = {
            let registry = self
                .world
                .resource::<byroredux_core::animation::AnimationClipRegistry>();
            (
                registry.len() as u32,
                registry.stub_slot_count() as u32,
            )
        };
        {
            let mut stats = self.world.resource_mut::<DebugStats>();
            // Wall clock, not the simulation `dt`: a finite bench fixes `dt`
            // at 1/60 s (and a loading screen holds it at 0), which made the
            // FPS readouts claim 60 and hid every bench hitch from the
            // SLOW FRAME warning — the frames it exists to catch.
            stats.push_frame_time(wall_dt);
            stats.entity_count = self.world.next_entity_id();
            // Off-cadence frames keep the previous values (still fresh to
            // within ~1 second) rather than stale-to-zero.
            if should_refresh_handle_counts {
                stats.meshes_in_use = self.in_use_mesh_scratch.len() as u32;
                stats.textures_in_use = self.in_use_tex_scratch.len() as u32;
            }
            if let Some(ref ctx) = self.renderer {
                stats.mesh_count = ctx.mesh_registry.len() as u32;
                stats.texture_count = ctx.texture_registry.len() as u32;
                // #4920 — the model tier's truncation, visible without
                // `--bench-*`.
                let models = ctx.groundcover_model_stats().unwrap_or_default();
                stats.groundcover_model_demanded = models.demanded;
                stats.groundcover_model_emitted = models.emitted;
            }
            // #1284 — mirror SkinSlotPool telemetry into DebugStats so
            // `log_stats_system` (ECS, no App access) can surface it.
            stats.skin_pool_live = self.skin_slot_pool.live_slot_count();
            stats.skin_pool_max = self.skin_slot_pool.max_slot();
            stats.skin_pool_overflow_attempts = self.skin_slot_pool.overflow_attempt_count();
            // Bone-palette packing PRD, BPP-TEL-001…003: what the palette
            // reserves against what skinned entities bind, split live /
            // copied this frame, and the spills by cause. This refresh runs
            // before the frame's draw, so the copy figures are the previous
            // frame's, read together with the pool state that frame drew from.
            stats.skin_pool_overflow_budget = self
                .skin_slot_pool
                .overflow_count(byroredux_core::ecs::resources::SkinSpillCause::BudgetExhausted);
            stats.skin_pool_overflow_no_span = self
                .skin_slot_pool
                .overflow_count(byroredux_core::ecs::resources::SkinSpillCause::NoFreeSpan);
            stats.skin_bound_bones_live = self.skin_slot_pool.live_bound_bones();
            stats.skin_reserved_bones_live = self.skin_slot_pool.live_reserved_bones();
            let (mut bound_dirty, mut reserved_dirty, mut copy_bytes) = (0u32, 0u32, 0u64);
            if let Some(ref ctx) = self.renderer {
                for (start, _end) in ctx.bone_world_copy_ranges() {
                    if let Some((bound, reserved)) = self.skin_slot_pool.span_at(start) {
                        bound_dirty += bound;
                        reserved_dirty += reserved;
                    }
                }
                copy_bytes = ctx.bone_world_copy_bytes();
            }
            stats.skin_bound_bones_dirty = bound_dirty;
            stats.skin_reserved_bones_dirty = reserved_dirty;
            stats.skin_bone_world_copy_bytes = copy_bytes;
            // #2689 (SAFE-D8-01) — surface the AnimationClipRegistry's
            // permanently-stranded stub-slot count so the `stats` console
            // command makes the evict/reload leak observable.
            stats.anim_clip_count = anim_clip_count;
            stats.anim_clip_stub_count = anim_clip_stub_count;
        }

        // Refresh renderer-side scratch-Vec telemetry (R6). Reuses the
        // resource's `rows` Vec so this is amortized to ~zero allocs
        // after the first frame; capacity stabilises at the count of
        // declared scratches in `VulkanContext::fill_scratch_telemetry`.
        if let Some(ref ctx) = self.renderer {
            let mut tlm = self.world.resource_mut::<ScratchTelemetry>();
            ctx.fill_scratch_telemetry(&mut tlm.rows);
            tlm.renderer_row_count = tlm.rows.len();

            // #3694 — the engine binary's own `build_render_data` scratches
            // (`render/mod.rs`'s own doc names this set as "owned by the
            // caller and cleared on entry"). Appended after
            // `fill_scratch_telemetry`'s rows rather than folded into it:
            // that function only ever sees renderer-owned fields, and
            // `draw_commands` in particular is the quantity five of its
            // own rows (`gpu_instances_scratch`, `previous_models_scratch`,
            // `batches_scratch`, both rigid-motion maps) are `reserve()`d
            // against, so it belongs in the same report even though it
            // lives on `App`, not `VulkanContext`.
            //
            // #4610 — every container field of `App` is either a row here or
            // named, with its reason, in `app_scratch_telemetry_coverage_tests`
            // at the bottom of this file, which derives that set from
            // `main.rs`. The ground-cover collectors, the ground-cover model
            // tier and the handle-dedup sets used to have no row at all.
            let gc = &self.groundcover.collect_scratch;
            tlm.rows.extend([
                vec_row("draw_commands", &self.draw_commands),
                vec_row("groundcover.cover_template_draws", &self.groundcover.cover_template_draws),
                vec_row("groundcover.model_records", &self.groundcover.model_records),
                vec_row("groundcover.model_selection", &self.groundcover.model_selection),
                vec_row("water_commands", &self.water_commands),
                vec_row("gpu_lights", &self.gpu_lights),
                vec_row("light_ids", &self.light_ids),
                vec_row("gpu_fog_volumes", &self.gpu_fog_volumes),
                vec_row("light_sort_scratch", &self.light_sort_scratch),
                vec_row("bone_world", &self.bone_world),
                map_row("skin_offsets", &self.skin_offsets),
                vec_row("groundcover.cells", &self.groundcover.cells),
                vec_row("groundcover.chunks", &self.groundcover.chunks),
                vec_row("groundcover.species", &self.groundcover.species),
                vec_row("groundcover.species_table", &self.groundcover.species_table),
                vec_row("groundcover.disturbers", &self.groundcover.disturbers),
                // `GroundCoverCollectScratch`'s containers, one row each.
                // They live in `groundcover_collect_scratch_rows` so
                // `about_to_wait` stays inside its size pin (#5096).
                set_row("in_use_mesh_scratch", &self.in_use_mesh_scratch),
                set_row("in_use_tex_scratch", &self.in_use_tex_scratch),
            ]);
            tlm.rows.extend(groundcover_collect_scratch_rows(gc));
        }

        // EX-05 / #2736 — mirror the pre-tonemap non-finite pixel counters so
        // the console and bench summary can read them without renderer access.
        if let Some(ref ctx) = self.renderer {
            let ((last_rgb, last_alpha), (total_rgb, total_alpha)) = ctx.image_health();
            let mut health = self
                .world
                .resource_mut::<byroredux_core::ecs::ImageHealth>();
            health.last_non_finite_rgb = last_rgb;
            health.last_non_finite_alpha = last_alpha;
            health.total_non_finite_rgb = total_rgb;
            health.total_non_finite_alpha = total_alpha;
        }

        // EX-08 / #2374 — refresh the cross-subsystem ownership snapshot on the
        // same throttled cadence as the handle counts above. It reuses the
        // scratch sets those already populated rather than re-walking the ECS,
        // so the added per-sample cost is a handful of `len()` calls; off-
        // cadence frames keep the previous sample.
        if should_refresh_handle_counts {
            let snapshot = crate::ownership_sample::sample_all(
                &self.world,
                self.renderer.as_ref(),
                self.in_use_mesh_scratch.len(),
                self.in_use_tex_scratch.len(),
            );
            self.world
                .resource_mut::<byroredux_core::ecs::OwnershipTelemetry>()
                .current = snapshot;
        }

        // Refresh skinned-BLAS coverage stats — captures last frame's
        // dispatches / first-sight / refit counters from the renderer
        // so `skin.coverage` reflects the just-drawn frame. Mirrors the
        // scratch-telemetry pattern; the `failed_entity_ids` Vec is
        // bounded to 16 entries inside `fill_skin_coverage_stats`.
        if let Some(ref ctx) = self.renderer {
            let mut cov = self.world.resource_mut::<SkinCoverageStats>();
            ctx.fill_skin_coverage_stats(&mut cov);
        }
        let live_vulkan_memory = self
            .renderer
            .as_mut()
            .and_then(VulkanContext::sample_live_memory_budget);
        if let Some((usage_bytes, budget_bytes)) = live_vulkan_memory {
            self.world
                .resource_mut::<byroredux_renderer::vulkan::allocator::GpuMemoryBudget>()
                .update_live(usage_bytes, budget_bytes);
        }
        if let Some(ref ctx) = self.renderer {
            let mut integrity = self.world.resource_mut::<RtIntegrityStats>();
            ctx.fill_rt_integrity_stats(&mut integrity);
        }
        if let Some(ref ctx) = self.renderer {
            let mut census = self.world.resource_mut::<ShadowMaskCensus>();
            ctx.fill_shadow_mask_census(&mut census);
        }
        if let Some(ref ctx) = self.renderer {
            ctx.fill_gi_cache_stats(&mut self.world.resource_mut::<byroredux_core::ecs::GiCacheStats>());
        }

        // Refresh the upscaler line `ctx.upscaler` prints — the FSR provider
        // version and the SDK's own GPU reservation, which live outside
        // `gpu-allocator` and so never appear in `ctx.memory`.
        if let Some(ref ctx) = self.renderer {
            let mut telemetry = self
                .world
                .resource_mut::<byroredux_core::ecs::UpscalerTelemetry>();
            ctx.fill_upscaler_telemetry(&mut telemetry);
        }
        // M39 — what `tex.residency` prints (TXS-TEL-001).
        if let Some(ref mut ctx) = self.renderer {
            let mut telemetry = self
                .world
                .resource_mut::<byroredux_core::ecs::TextureResidencyTelemetry>();
            ctx.fill_texture_residency_telemetry(&mut telemetry);
        }
    }

    /// The scheduler's replacement on a frame whose simulation is paused (an open menu, a
    /// movie, a held capture): the MenuMode blocks and the debug-server drain still run.
    /// Split out of `about_to_wait` to hold its size pin (#7065).
    #[cfg_attr(not(feature = "debug-server"), allow(unused_variables))]
    fn run_paused_frame(&mut self, dt: f32, wall_dt: f32, held_simulation_frozen: bool) {
        // GUI-EVT-006 — an open menu pauses the world, but the original
        // runs `Begin MenuMode` blocks exactly then (and their stages'
        // result scripts with them).
        if !held_simulation_frozen {
            crate::menu_stack::run_menu_mode_frame(&self.world, wall_dt);
        }
        // #5141 — the native pause menu used to gate the whole
        // scheduler, taking the debug-server drain with it: commands
        // queued while a Pause/Settings/Inventory page was open sat in
        // the queue, answered "timeout waiting for engine response",
        // then every retried one fired in a burst the moment the menu
        // closed. Keep exactly the drain alive while the simulation is
        // frozen — inspecting (and mutating) the world through the
        // debugger is the most natural thing to do while paused. The
        // dialogue page already opted out of `simulation_paused` for
        // the same reason (766e1746e).
        //
        // #5292 — the name is `DRAIN_SYSTEM_NAME`, the same constant
        // `DebugDrainSystem::name()` returns, not a hand-typed copy: a
        // rename used to leave this literal behind, the call returned
        // `false`, and nothing reported it (the #5141 regression
        // returning unseen). A miss is legitimate only when the server
        // never started (feature off, or bind refused — the drain
        // system is registered solely on `debug_server::start`'s
        // success path), so the debug assert is gated on the handle.
        #[cfg(feature = "debug-server")]
        {
            let drained = self.scheduler.run_exclusive_named(
                &self.world,
                dt,
                byroredux_debug_server::DRAIN_SYSTEM_NAME,
            );
            debug_assert!(
                drained || self.debug_server.is_none(),
                "paused-frame drain did not find the debug-server system \
                 by its shared name"
            );
        }
        #[cfg(not(feature = "debug-server"))]
        {
            // No drain system exists without the debug-server feature;
            // there is nothing to keep alive while paused.
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let mut config = WindowConfig::default();
        match crate::cli_args::parse_window_size(&crate::cli_args::effective_args()) {
            Ok(Some((width, height))) => {
                config.width = width;
                config.height = height;
            }
            Ok(None) => {}
            Err(error) => {
                log::error!("Invalid --window-size: {error}");
                event_loop.exit();
                return;
            }
        }

        let win = match window::create_window(event_loop, &config) {
            Ok(w) => w,
            Err(e) => {
                log::error!("Failed to create window: {e:#}");
                event_loop.exit();
                return;
            }
        };

        let size = win.inner_size();
        let (display, window_handle) = match window::raw_handles(&win) {
            Ok(h) => h,
            Err(e) => {
                log::error!("Failed to get raw handles: {e:#}");
                event_loop.exit();
                return;
            }
        };

        match VulkanContext::new(
            display,
            window_handle,
            [size.width, size.height],
            self.renderer_config,
        ) {
            Ok(ctx) => {
                // #4975 — a failed FSR context promotes to TAA inside
                // `VulkanContext::new` (#2480); the setting must say so.
                crate::record_active_upscaler(&self.world, ctx.renderer_config.upscaler, false);
                // #3308 — depth-capture bridge for the `depth.stats`
                // console command. The renderer copies the depth attachment
                // into a staging buffer on request; `Camera::analyze_depth_
                // field` turns the samples into the resolution report.
                let depth_handle = ctx.depth_capture_handle();
                self.world
                    .insert_resource(byroredux_core::ecs::DepthCaptureBridge {
                        requested: depth_handle.requested,
                        // The SAME `Arc` the renderer publishes into — the
                        // capture type lives in `byroredux_core` precisely so
                        // no translation step sits between the two.
                        result: depth_handle.result,
                        // #4003 — the device's answer to "can this be
                        // captured at all", so `depth.stats` can say no
                        // instead of arming a request the renderer will
                        // refuse with only a `log::warn!` the console
                        // never sees.
                        unsupported_format: depth_handle.unsupported_format,
                    });

                // Create screenshot bridge for debug server access.
                let ss_handle = ctx.screenshot_handle();
                self.world
                    .insert_resource(byroredux_core::ecs::ScreenshotBridge {
                        requested: ss_handle.requested,
                        result: ss_handle.result,
                        // #1006 — owner-tagged claim so the CLI
                        // `--screenshot` deadline loop and the
                        // debug-server `DebugRequest::Screenshot`
                        // can't race on a single result slot.
                        // Starts idle (SCREENSHOT_OWNER_NONE).
                        owner: std::sync::Arc::new(std::sync::atomic::AtomicU8::new(
                            byroredux_core::ecs::resources::SCREENSHOT_OWNER_NONE,
                        )),
                        // #1603 — shared capture generation; the renderer
                        // gates each readback's publish on it so a
                        // cancelled-then-resumed straggler is discarded.
                        generation: ss_handle.generation,
                    });

                // Expose the GPU allocator to the ECS so the
                // `mem.frag` console command can compute a live
                // fragmentation report on demand. Newtype wrapper
                // dodges the orphan rule on `Resource`. See #503.
                if let Some(ref alloc) = ctx.allocator {
                    self.world.insert_resource(
                        byroredux_renderer::vulkan::allocator::AllocatorResource(alloc.clone()),
                    );
                }

                // Cache the VRAM budget once — heap sizes are immutable
                // after device pick. Read by `metrics_sample_system` to
                // compute the `used / budget` ratio without a per-frame
                // `vkGetPhysicalDeviceMemoryProperties` round trip.
                self.world.insert_resource(
                    byroredux_renderer::vulkan::allocator::GpuMemoryBudget::sample(
                        &ctx.instance,
                        ctx.physical_device,
                    ),
                );

                // Match NVML sampling to the Vulkan-selected NVIDIA adapter.
                // Driver monitoring is optional; missing NVML, unsupported
                // vendors, or ambiguous device matches leave its metrics n/a.
                let selected_gpu = unsafe {
                    // SAFETY: `ctx.instance` is live and `ctx.physical_device`
                    // was enumerated from it; the query writes only into the
                    // returned properties struct (the same call the device
                    // picker makes in `vulkan/device.rs`).
                    ctx.instance
                        .get_physical_device_properties(ctx.physical_device)
                };
                // `device_name_as_c_str` reads the spec-guaranteed
                // NUL-terminated `char[VK_MAX_PHYSICAL_DEVICE_NAME_SIZE]`
                // without a raw-pointer cast; the err arm is unreachable for
                // a conforming driver and degrades to an empty name.
                let selected_gpu_name = selected_gpu
                    .device_name_as_c_str()
                    .unwrap_or_default()
                    .to_string_lossy();
                self.world
                    .resource::<crate::systems::MetricsState>()
                    .configure_nvidia_monitor(selected_gpu.vendor_id, &selected_gpu_name);

                // Phase 4 of the debug-UI plan — initialise the
                // egui overlay before the first frame.
                let mut ctx = ctx;
                if let Err(e) =
                    ctx.init_egui(byroredux_renderer::vulkan::sync::MAX_FRAMES_IN_FLIGHT)
                {
                    log::warn!("debug-UI overlay init failed: {e:#}");
                }
                let mut debug_ui_state = byroredux_debug_ui::DebugUiState::new(event_loop, &win);
                debug_ui_state.sync_registered_settings(&self.world.resource::<SettingsRegistry>());
                let mut pending = self.pending_player_messages.drain(..);
                if let Some(first) = pending.next() {
                    debug_ui_state.push_player_message(first);
                }
                for line in pending {
                    debug_ui_state.push_console_line(line);
                }
                self.debug_ui = Some(debug_ui_state);

                // M39 — apply the texture streaming switch before
                // `setup_scene` loads the first cell; the per-frame push in
                // `render_one_frame` only starts with the first frame.
                ctx.texture_registry.set_streaming(crate::setting_bool(
                    &self.world,
                    byroredux_debug_ui::TEXTURE_STREAMING_SETTING_ID,
                    false,
                ));
                self.renderer = Some(ctx);
                self.window = Some(win);
                self.last_frame = Instant::now();
                self.setup_scene();
                if self
                    .world
                    .try_resource::<crate::studio_host::StudioSession>()
                    .is_some()
                {
                    if let Some(ui) = self.debug_ui.as_mut() {
                        ui.open_studio();
                    }
                    self.release_world_input_for_ui();
                }
                crate::sync_camera_setting(&self.world);
                // Preserve the scene/CLI-authored camera before the startup
                // scheduler's character-follow system overwrites it. The
                // frame loop will derive and reapply the requested bench path
                // from this seed on every rendered frame.
                self.seed_bench_camera_origin();
                // M41.0 Phase 1b.x — Prime the scene's transform state
                // BEFORE the event loop starts.
                self.scheduler.run(&self.world, 0.0);
                self.renderer.as_ref().unwrap().log_memory_usage();
                log::info!("Engine ready — entering game loop");
            }
            Err(e) => {
                log::error!("Vulkan init failed: {e:#}");
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        // Focus loss must release gameplay state even if a native/Scaleform
        // menu consumes the event below. Key-up events may go to another
        // application after Alt-Tab; retaining those keys makes movement stick.
        if matches!(event, WindowEvent::Focused(false)) {
            self.loading_screen.focus_lost();
            self.release_world_input_for_ui();
        }
        // A full-screen cover (the loading screen or a movie) holds the game: no
        // gameplay input reaches the dispatch below (#7000 — a movie used to let
        // the inventory key, F, V and the save hotkeys through).
        if self.cover_holds_game()
            && matches!(&event, WindowEvent::KeyboardInput { .. }
                | WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. }
                | WindowEvent::Touch(_) | WindowEvent::Ime(_))
        {
            // A movie owns Escape: it ends an interruptable one and does nothing for one
            // that is not (BIK-PRES-004); either way the pause menu does not open over it.
            if self.video.active() && pressed_key(&event) == Some(KeyCode::Escape) {
                video::VideoPlayer::request_skip(&self.world);
            }
            return;
        }
        // A finite named benchmark owns the measured world state. Matrix runs
        // repeatedly create focus-stealing windows; accepting a coincident E
        // press here can activate a door and turn an interior benchmark into
        // an exterior-streaming benchmark mid-run. Keep lifecycle/rendering
        // events live, but quarantine gameplay input until the summary. A
        // `--bench-hold` session releases this guard immediately afterward.
        if crate::bench::harness_owns_input(self.bench.mode, self.bench.summary_printed)
            && matches!(
                &event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
            )
        {
            return;
        }

        // Debug-UI event forwarding — egui sees every WindowEvent
        // before the camera input layer. When the overlay is
        // visible AND egui claims to have consumed the event (e.g.
        // a click inside an egui window, a keypress targeting a
        // text field), the rest of the dispatch is skipped so the
        // fly camera doesn't move with the cursor that's busy
        // dragging an egui slider. CloseRequested + Resized always
        // run their normal handlers — egui doesn't care about
        // those.
        let egui_consumed = if let (Some(ref mut state), Some(win)) =
            (self.debug_ui.as_mut(), self.window.as_ref())
        {
            state.on_window_event(win, &event).consumed
        } else {
            false
        };

        let pressed_key = pressed_key(&event);
        let game_menu_open = self
            .debug_ui
            .as_ref()
            .is_some_and(byroredux_debug_ui::DebugUiState::game_menu_visible);
        let inventory_pressed = pressed_key.is_some_and(|key| {
            self.world
                .try_resource::<crate::interaction::ActionBindings>()
                .and_then(|bindings| {
                    bindings.key_for_action(crate::interaction::InputAction::Inventory)
                })
                == Some(key)
        });
        if game_menu_open {
            if pressed_key == Some(KeyCode::Escape) {
                self.toggle_game_menu();
                return;
            }
            if inventory_pressed {
                if self
                    .debug_ui
                    .as_ref()
                    .is_some_and(byroredux_debug_ui::DebugUiState::inventory_menu_visible)
                {
                    self.toggle_game_menu();
                } else {
                    self.open_inventory_menu();
                }
                return;
            }
            if !matches!(event, WindowEvent::CloseRequested | WindowEvent::Resized(_)) {
                self.release_world_input_for_ui();
                return;
            }
        }

        // F3 is an engine-global developer binding. Treat the overlay as a
        // modal native surface so it gets a visible cursor and world movement
        // cannot continue behind a slider or text field.
        if pressed_key == Some(KeyCode::F3) {
            self.close_skyrim_console();
            self.ui.console_fallback = false;
            let visible = if let Some(ui) = self.debug_ui.as_mut() {
                ui.toggle();
                ui.visible
            } else {
                false
            };
            if visible {
                self.release_world_input_for_ui();
                if self
                    .world
                    .try_resource::<byroredux_core::ecs::SchedulerSystemTimings>()
                    .is_none()
                {
                    self.world
                        .insert_resource(byroredux_core::ecs::SchedulerSystemTimings::default());
                }
            } else {
                self.capture_world_input();
            }
            return;
        }
        let debug_overlay_open = self.debug_ui.as_ref().is_some_and(|ui| ui.visible);
        if pressed_key == Some(KeyCode::Backquote)
            && (!debug_overlay_open || self.ui.console_fallback)
            && self.toggle_skyrim_console()
        {
            return;
        }
        if debug_overlay_open
            && !matches!(event, WindowEvent::CloseRequested | WindowEvent::Resized(_))
        {
            self.release_world_input_for_ui();
            return;
        }
        if honour_egui_consumed(
            egui_consumed,
            self.debug_ui
                .as_ref()
                .is_some_and(byroredux_debug_ui::DebugUiState::captures_gameplay_input),
            matches!(event, WindowEvent::CloseRequested | WindowEvent::Resized(_)),
        ) {
            return;
        }
        if pressed_key.is_some_and(|key| self.cancel_vats_on_bound_key(key))
            || self.route_scaleform_window_event(&event)
        {
            return;
        }

        let save_action = pressed_key.and_then(|key| {
            self.world
                .try_resource::<crate::interaction::ActionBindings>()
                .and_then(|bindings| bindings.action_for_key(key))
        });
        let queued_save_action = match save_action {
            Some(crate::interaction::InputAction::Quicksave) => {
                Some(crate::save_io::PlayerSaveAction::Quicksave)
            }
            Some(crate::interaction::InputAction::Quickload) => {
                Some(crate::save_io::PlayerSaveAction::Quickload)
            }
            _ => None,
        };
        if let Some(action) = queued_save_action {
            if let Err(error) = crate::save_io::queue_player_save_action(&self.world, action) {
                crate::surface_save_load_output(
                    self.debug_ui.as_mut(),
                    &self.world,
                    action,
                    byroredux_core::console::CommandOutput::error(error),
                );
            }
            return;
        }

        match event {
            WindowEvent::CloseRequested => {
                self.shutdown(event_loop);
            }
            WindowEvent::Resized(size) => {
                if let Some(ref mut ctx) = self.renderer
                    && size.width > 0 && size.height > 0 {
                        if let Err(e) = ctx.recreate_swapchain([size.width, size.height]) {
                            log::error!("Swapchain recreate failed: {e:#}");
                            event_loop.exit();
                        }
                        // Update camera aspect ratio.
                        if let Some(active) = self.world.try_resource::<ActiveCamera>() {
                            let cam_entity = active.0;
                            drop(active);
                            if let Some(mut q) = self.world.query_mut::<Camera>()
                                && let Some(cam) = q.get_mut(cam_entity) {
                                    cam.aspect = size.width as f32 / size.height as f32;
                                }
                        }
                    }
            }
            WindowEvent::RedrawRequested => {
                // Phase 14 — render is now driven by `about_to_wait`,
                // not by the compositor's `RedrawRequested` event.
                // The OS still fires this on window expose / resize /
                // first paint, but we don't render here — the next
                // `about_to_wait` tick will do the work and present
                // the new frame. Keeping the arm empty (not removed)
                // so the match stays exhaustive against the existing
                // dummy match scope; the body is intentionally bare.
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    let view_key_is_vats = code == KeyCode::KeyV && self.is_fallout_vats_binding(code);
                    // The player taking control ends the explicit-start pin
                    // (#5968). Only a press that reached this world-input arm
                    // counts: the loading / movie cover, the bench harness, egui,
                    // the native menus and a focused Scaleform menu all return
                    // above, and a modal opener is not control of the world.
                    if event.state == ElementState::Pressed
                        && press_takes_world_control(code, inventory_pressed)
                    {
                        crate::components::ExplicitStartPin::release(&self.world);
                    }
                    let mut input = self.world.resource_mut::<InputState>();
                    match event.state {
                        ElementState::Pressed => {
                            // Escape opens the native pause menu. Scaleform
                            // focus was routed above, so a compatibility menu
                            // still receives its own Escape first.
                            if code == KeyCode::Escape && !event.repeat {
                                drop(input);
                                self.toggle_game_menu();
                            } else if inventory_pressed && !event.repeat {
                                drop(input);
                                self.open_inventory_menu();
                            } else if code == KeyCode::KeyF && !event.repeat {
                                // M28.5 follow-up — Walk ↔ Fly mode toggle.
                                // Temporary debug binding until an in-engine
                                // console (byro-dbg embed) is available. Models
                                // Bethesda's `tcl` (toggle collision) command:
                                // - Fly → Character: snap the character body to
                                //   the camera's current world position (so the
                                //   player "lands" wherever the freeflight cam
                                //   was looking from). The character_controller
                                //   then takes over from there.
                                // - Character → Fly: no-op on positions —
                                //   `camera_follow_system` had been writing the
                                //   active camera at `body_pos + eye_height`
                                //   anyway, so the fly cam takes over from the
                                //   same place. The character body stays alive
                                //   but `character_controller_system` early-
                                //   returns on FlyCam mode, so it freezes in
                                //   place until the user toggles back.
                                drop(input);
                                toggle_player_mode(&mut self.world);
                            } else if code == KeyCode::KeyV
                                && (!view_key_is_vats || input.keys_held.contains(&KeyCode::ShiftLeft)
                                    || input.keys_held.contains(&KeyCode::ShiftRight))
                            {
                                // P3 player body — first/third-person view
                                // toggle (Shift+V when V is bound to Fallout VATS). Character
                                // mode only: FlyCam has no body to show. The
                                // `player.view` console command calls the same
                                // toggle for smoke gates and byro-dbg sessions.
                                if !event.repeat {
                                    drop(input);
                                    crate::player_body::toggle_third_person(&self.world);
                                }
                            } else {
                                input.keys_held.insert(code);
                            }
                        }
                        ElementState::Released => {
                            input.keys_held.remove(&code);
                        }
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if !self.world.resource::<InputState>().mouse_captured => {
                // Clicking the world to capture the cursor is taking control.
                crate::components::ExplicitStartPin::release(&self.world);
                self.capture_world_input();
            }
            WindowEvent::MouseInput { state, button, .. }
                if self.world.resource::<InputState>().mouse_captured =>
            {
                if state == ElementState::Pressed {
                    crate::components::ExplicitStartPin::release(&self.world);
                }
                let mut input = self.world.resource_mut::<InputState>();
                match state {
                    ElementState::Pressed => {
                        input.mouse_buttons_held.insert(button);
                    }
                    ElementState::Released => {
                        input.mouse_buttons_held.remove(&button);
                    }
                }
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if crate::bench::harness_owns_input(self.bench.mode, self.bench.summary_printed) {
            return;
        }
        if let DeviceEvent::MouseMotion { delta } = event {
            let ui_focused = self
                .ui.manager
                .as_ref()
                .is_some_and(UiManager::has_input_focus);
            let native_ui_focused = self
                .debug_ui
                .as_ref()
                .is_some_and(byroredux_debug_ui::DebugUiState::captures_gameplay_input);
            if ui_focused || native_ui_focused || self.cover_holds_game() {
                self.release_world_input_for_ui();
                return;
            }
            let looking_enabled = self
                .world
                .try_resource::<byroredux_scripting::PlayerControlState>()
                .map(|controls| controls.looking_enabled)
                .unwrap_or(true);
            if !looking_enabled {
                return;
            }
            let mut input = self.world.resource_mut::<InputState>();
            crate::ui_input::apply_mouse_look(
                &mut input,
                delta,
                self.window.as_ref().is_some_and(|window| window.has_focus()),
            );
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // #4992 — every frame below assumes a booted world. When `resumed`
        // bails (Vulkan init failure, window / raw-handle failure, a bad
        // `--window-size`) it only *requests* the exit; winit still delivers
        // this callback, and running the scheduler against a world whose
        // scene setup never ran panics on the first scene resource a system
        // requires (`PapyrusPlayerEntity` in `rumble_on_activate_system`),
        // burying the real error under an unrelated ECS panic. The same holds
        // for the one tick after the close path has dropped the renderer.
        if self.renderer.is_none() {
            return;
        }
        // `engine.quit` (or any future non-window frontend) asked for the
        // orderly shutdown. Same arm as `CloseRequested` and the pause-menu
        // Quit; see `GracefulExitRequested` for the one-frame-later polling.
        if graceful_exit_due(&self.world) {
            self.shutdown(event_loop);
            return;
        }
        if self.loading_screen.take_restore_capture() {
            self.capture_world_input();
        }
        // Keep the engine-owned UI compatibility snapshot current before the
        // scheduler runs provider callbacks: `UI.IsMenuOpen` answers from the
        // menu registry the last frame published (M48 GUI-REG-002).
        crate::extensions::extension_ui_menu_sync(&self.world);

        // Menu focus can change through engine code without a corresponding
        // winit event. Enforce modal ownership before the scheduler reads
        // InputState so a held movement key cannot leak for one frame.
        let native_ui_focused = self
            .debug_ui
            .as_ref()
            .is_some_and(byroredux_debug_ui::DebugUiState::captures_gameplay_input);
        if self.cover_holds_game()
            || native_ui_focused
            || self
                .ui.manager
                .as_ref()
                .is_some_and(UiManager::has_input_focus)
        {
            self.release_world_input_for_ui();
        }

        let atw_pre_t0 = Instant::now();
        let now = atw_pre_t0;
        // Finite benchmarks resolve one named mode before the event loop
        // starts, so delta-time cannot drift independently of camera policy.
        // Outside a finite bench, retain BYROREDUX_FIXED_DT as a diagnostic
        // override for tools that do not emit benchmark conclusions.
        let wall_dt = now.duration_since(self.last_frame).as_secs_f32();
        let held_simulation_frozen = crate::bench::held_simulation_frozen(
            self.bench.frames_target.is_some(),
            self.bench.hold,
            self.bench.summary_printed,
            crate::bench::freeze_held_simulation(),
        );
        let dt = if self.cover_holds_game() {
            // Continue the scheduler's debug drain while holding simulation
            // time still; gameplay input is cleared above on every load tick.
            // A movie holds the game the same way (GECK *PlayBink*: it "appears to
            // stop game time", BIK-PRES-002).
            0.0
        } else if crate::bench::harness_active(self.bench.summary_printed) {
            self.bench.mode.map_or_else(
                || {
                    // Preserve the environment override for non-benchmark
                    // tools. Finite benches resolve it once into a named mode
                    // in boot/schedule/.
                    std::env::var("BYROREDUX_FIXED_DT")
                        .ok()
                        .and_then(|s| s.parse::<f32>().ok())
                        .unwrap_or(wall_dt)
                },
                |mode| mode.delta_time(wall_dt),
            )
        } else {
            // A held session becomes interactive after its finite benchmark:
            // fixed dt (including a legacy environment override resolved by
            // the bench) must no longer suppress walk/fly movement unless
            // the explicit capture diagnostic requests a frozen simulation.
            if held_simulation_frozen {
                0.0
            } else {
                wall_dt
            }
        };
        self.last_frame = now;

        // #6350 — VATS freeze. While any VATS mode is active the world
        // runs at a 0.0 time scale (FO3/FNV freeze solid), on the exact
        // axis the loading cover already pins dt to 0.0 on — the dt=0
        // audit (every divide guarded, every integrator early-returns)
        // is documented on `VatsState::world_time_scale`. `VatsClock`
        // carries the UN-scaled dt so the overlay and camera keep
        // animating (the LoadingCoverClock pattern).
        let vats_scale = self
            .world
            .try_resource::<crate::components::VatsState>()
            .map_or(1.0, |vats| vats.world_time_scale());
        let unscaled_dt = dt;
        let dt = dt * vats_scale;
        let vats_dt = if vats_scale < 1.0 { unscaled_dt } else { 0.0 };
        world_resource_set::<crate::components::VatsClock>(&self.world, |r| r.0 = vats_dt);

        // M48 GUI-REG-010 — the open registry menus' PauseGame flags, whatever
        // their surface (a native page, a movie, a MenuXml document).
        let simulation_paused = held_simulation_frozen
            || crate::menu_stack::simulation_paused(&self.world, self.cover_holds_game());

        // Update time resources.
        world_resource_set::<DeltaTime>(&self.world, |r| r.0 = dt);
        // #5306 — the cover clock carries the frame's wall-clock advance to
        // the loading-model turntable. The loading branch above pins `dt` to
        // 0.0 for exactly the frames a `LoadingModelStage` exists, so the
        // scheduler's dt can never animate the cover; the clock hands the
        // turntable the real frame time instead and stays 0.0 while the
        // cover is down.
        let cover_dt = if self.loading_screen.active() { wall_dt } else { 0.0 };
        world_resource_set::<crate::components::LoadingCoverClock>(&self.world, |r| {
            r.0 = cover_dt
        });
        if !simulation_paused {
            world_resource_set::<TotalTime>(&self.world, |r| r.0 += dt);
        }

        self.refresh_frame_telemetry(wall_dt, dt);

        // Select the deterministic bench-camera pose before the scheduler so
        // camera-dependent systems observe this frame's requested path.
        self.step_bench_camera();

        // End of pre-scheduler phase (Phase 10 bracket).
        let atw_pre_ns = atw_pre_t0.elapsed().as_nanos() as u64;

        // Run all systems.
        let systems_t0 = Instant::now();
        if !simulation_paused {
            self.scheduler.run(&self.world, dt);
        } else {
            self.run_paused_frame(dt, wall_dt, held_simulation_frozen);
        }
        let atw_scheduler_ns = systems_t0.elapsed().as_nanos() as u64;
        if self.bench.frames_target.is_some() && self.renderer.is_some() {
            self.bench.systems_ns += atw_scheduler_ns;
            self.bench.systems_ticks += 1;
        }

        // Post-scheduler phase starts here (Phase 10 bracket).
        let atw_post_t0 = Instant::now();

        // Character-mode camera sync runs inside the scheduler and otherwise
        // replaces an explicit --camera-pos / --bench-camera pose with the
        // player capsule's eye transform. Restore the selected bench pose
        // before both streaming and rendering. This is a no-op outside a
        // deterministic bench.
        self.restore_bench_camera_pose();

        // World cell streaming (M40 Phase 1a). Runs after the
        // scheduler so the scheduler-driven `fly_camera_system` has
        // already published the player's current Transform translation
        // for this frame. No-ops outside `--esm + --grid` exterior
        // mode and when the player hasn't crossed a boundary.
        self.step_streaming();
        // #6309 — the interior counterpart: a forced-weather change while
        // indoors, where `step_streaming` has no session to act on.
        self.step_interior_forced_weather();

        // #4180 — static-BLAS recovery, moved out of the render driver. Must
        // follow `step_streaming`: it shares that step's deadline, and a cell
        // load's own batched builds should land before recovery decides what
        // is still missing.
        self.step_static_blas_restore();

        // Debug-UI load queue (Phase 2 of the debug-UI plan). Drains
        // the `PendingDebugLoadSlot` populated by the debug-server's
        // `LoadNif` / `LoadInteriorCell` / `LoadExteriorCell`
        // handlers. Sequenced BEFORE `step_cell_transition` so a
        // debug load that arrives the same frame as a queued
        // `door.teleport` doesn't trample the transition's mid-load
        // state.
        self.step_debug_loads();
        self.step_studio();
        self.step_upscaler_switch(event_loop);

        // M45.1 refinement — snapshot the player/camera pose now that the
        // scheduler's camera systems have published this frame's Transform,
        // so a `save` triggered this frame records where the player stands.
        crate::save_io::capture_player_pose(&self.world);

        // #3113 — execute F5/F9 and pause-menu requests only after the
        // scheduler's parallel batch has joined. The drain itself drops its
        // queue guard before entering the save registry's wide lock surface.
        self.step_player_save_actions();

        // M45.1 — live save-load: reload the saved cell + overlay saved
        // form-id-keyed deltas. Runs alongside the other deferred drains,
        // no-op when no `load` is queued.
        self.step_save_loads();

        // Cell-transition dispatch (M40 Phase 2 Stage 3). Drains the
        // `PendingCellTransitionSlot` posted by `door.teleport`
        // (and future F-key activate) and dispatches the orchestrator.
        // No-op when the slot is `None` — the common per-frame case.
        self.step_cell_transition();

        // Loading-cover retirement: despawn + GPU-release a model stage
        // whose cover ended this frame (or earlier — the drain is
        // idempotent). Must run after `step_cell_transition` so a
        // dismissal decided inside it is collected the same frame.
        self.step_loading_stage_retirement();

        // Debug-queued inventory actions (inv.equip) go through the native
        // menu's canonical apply_action on the main thread.
        crate::inventory::drain_pending_inventory_actions(&mut self.world);
        // Follow the propagated hand pose even when a paused menu just changed equipment.
        crate::held_torch::held_torch_light_system(
            &mut self.world,
            if simulation_paused { 0.0 } else { dt },
        );

        // Not while a transition/loading screen is remaking the scene —
        // mid-life appearance imports would race the teardown. (A
        // persistent-cell apply in flight is no longer a reason to pause:
        // #5483 reseeded its stamp cursor per advance, so it can no
        // longer claim appearance entities belonging to another cell.)
        if self.interior_transition.is_none() && !self.loading_screen.active()
            && let Some(ctx) = self.renderer.as_mut() {
                self.loot_appearance_loader.step(&mut self.world, ctx, &mut self.appearance_providers);
                self.gear_import_loader.step(&mut self.world, ctx, &mut self.appearance_providers);
            }

        // Update window title with stats (throttled: every 16 frames ≈ 4×/sec at 60fps).
        let config_debug = self.world.resource::<EngineConfig>().debug_logging;
        if config_debug {
            let stats = self.world.resource::<DebugStats>();
            if stats.frame_index().is_multiple_of(16)
                && let Some(ref win) = self.window {
                    // #1258 — `{}/{}b/{}c draws` = input DrawCommands /
                    // post-merge batches / actual GPU calls.
                    win.set_title(&format!(
                        "ByroRedux | {:.0} FPS | {:.1}ms | {} entities | {} meshes | {} textures | {}/{}b/{}c draws",
                        stats.avg_fps(), stats.frame_time_ms,
                        stats.entity_count, stats.mesh_count, stats.texture_count,
                        stats.draw_command_count, stats.batch_count, stats.indirect_call_count,
                    ));
                }
        }

        // Phase 14 — drive rendering directly from `about_to_wait`
        // instead of `win.request_redraw()` → wait for
        // compositor frame callback → `WindowEvent::RedrawRequested`.
        // On Wayland + winit 0.30 the indirection costs ~54 ms per
        // frame at the compositor's pace. Drawing here uncaps the
        // loop; MAILBOX present mode still vsyncs the actual
        // presentation but `between_frames` drops to the
        // GPU+CPU-bound minimum.
        let capture_in_flight = self.advance_frame_sequence_capture();
        if self.window.is_some() && self.renderer.is_some() {
            self.render_one_frame(event_loop);
        }
        if self.bench.frames_target.is_some() {
            let samples = self.bench.cpu_frame_ms.len() as u32;
            if samples < self.bench.frames_count {
                self.bench.cpu_frame_ms
                    .push(atw_pre_t0.elapsed().as_secs_f64() * 1000.0);
            }
        }

        // --bench-frames: once we've rendered the target number of
        // frames, emit a single machine-readable summary line and exit.
        // The renderer must be up (bench counts start after the first
        // real frame); a `--bench-frames N` that never renders (window
        // creation fails, etc.) does nothing here.
        if let Some(target) = self.bench.frames_target
            && self.renderer.is_some() {
                // Guard: under `--bench-hold` we re-enter this branch on
                // every `about_to_wait` tick once the bench window has
                // closed; without the `bench.summary_printed` flag the
                // summary would dump per-tick and the screenshot path
                // would re-fire forever.
                // Both streaming paths run on the logical clock, so both must
                // ask the clock (not the rendered-frame count) whether they are
                // done — otherwise a soak would end mid-boundary and report the
                // in-flight cell as a leaked owner.
                let uses_streaming_clock = matches!(
                    self.bench.camera,
                    Some(crate::bench_camera::BenchCameraPath::GridCross)
                        | Some(crate::bench_camera::BenchCameraPath::GridSoak)
                );
                let path_complete = if uses_streaming_clock {
                    let boundary_in_progress = self
                        .streaming
                        .as_ref()
                        .is_some_and(|state| state.telemetry.boundary_in_progress());
                    crate::bench_camera::grid_cross_complete(
                        self.bench.camera_path_frame,
                        target,
                        boundary_in_progress,
                    )
                } else {
                    self.bench.frames_count >= target
                };
                if path_complete && !self.bench.summary_printed && !capture_in_flight {
                    self.emit_bench_summary();

                    if self.advance_screenshot_request() {
                        record_about_to_wait_timings(
                            &self.world,
                            atw_pre_ns,
                            atw_scheduler_ns,
                            atw_post_t0,
                        );
                        return; // keep running frames
                    }
                    // M-LIGHT RLT-REF-007 — the scene-linear EXR, after the PNG.
                    if self.advance_linear_capture() {
                        record_about_to_wait_timings(
                            &self.world,
                            atw_pre_ns,
                            atw_scheduler_ns,
                            atw_post_t0,
                        );
                        return; // keep running frames
                    }

                    // Latch the summary-once invariant for `--bench-hold`
                    // and only exit when the caller hasn't asked to hold
                    // the engine open. Under hold, the next about_to_wait
                    // ticks render normal frames + service the debug
                    // server (port 9876 by default) so `byro-dbg` can
                    // attach and run console commands against the loaded
                    // scene. See `--bench-hold` in main() and the FNV-D5
                    // audit's coverage gap.
                    self.bench.summary_printed = true;
                    self.report_frame_sequence_capture();
                    if !self.bench.hold {
                        event_loop.exit();
                    } else if let Some(endpoint) = self.debug_server_endpoint() {
                        let mode = if crate::bench::freeze_held_simulation() {
                            "simulation-frozen diagnostic mode"
                        } else {
                            "live interactive mode"
                        };
                        eprintln!(
                            "bench-hold: engine held open in {mode} — \
                             attach via `cargo run -p byro-dbg` \
                             ({endpoint}). Ctrl+C / window close to exit.",
                        );
                    } else {
                        eprintln!(
                            "bench-hold-unavailable: engine is held open, but the debug \
                             server did not bind; byro-dbg cannot attach. Ctrl+C / \
                             window close to exit."
                        );
                    }
                }
            }

        // Phase 10 — write the about_to_wait phase timings into
        // `CpuFrameTimings` so the egui Metrics panel can show
        // where the 501 ms `between_frames` gap (Phase 9) is
        // actually spent inside this handler. Pre / scheduler /
        // post split lets the operator localize without
        // per-system instrumentation.
        //
        // #3674 — that 501 ms figure was measured before
        // `between_frames_ms`'s sample point was fixed to the true
        // frame-start anchor (it used to be re-read after `draw_frame`
        // returned, folding in this frame's own render-path cost). It's
        // kept here as the historical motivation for the pre/scheduler/
        // post split, not as a currently-accurate reference number — a
        // fresh measurement would read lower.
        record_about_to_wait_timings(
            &self.world,
            atw_pre_ns,
            atw_scheduler_ns,
            atw_post_t0,
        );
    }

    /// Last callback with the display connection still open. `run_app` takes
    /// the `EventLoop` by value, so the Wayland connection closes when it
    /// returns — but `App` lives on until `main` returns. Anything bound to
    /// that connection must be released here, on every exit path (pause-menu
    /// Quit, close button, and the error arms that skip `shutdown`).
    ///
    /// The debug UI's `egui_winit::State` is one such thing: when
    /// `egui-winit/clipboard` is unified in (a workspace-wide build pulls it
    /// through `byro-launcher`'s eframe), it owns a `smithay-clipboard` worker
    /// thread on the display. Dropped with `App`, that worker's teardown runs
    /// against the closed connection and the process segfaults after an
    /// otherwise clean shutdown.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.debug_ui.take();
    }
}

/// Whether the input router must skip the rest of its dispatch because
/// egui consumed the event.
///
/// egui-winit consumes the **Tab** key unconditionally ("When
/// pressing the Tab key, egui focuses the first focusable element, hence
/// Tab always consumes" — egui-winit 0.36 `lib.rs:416-419`), and the
/// `DebugUiState` exists for the whole session, so a router that trusts
/// `consumed` outright eats the Tab→Inventory binding on every frame the
/// engine ever runs. `consumed` is therefore honoured only while an
/// interactive egui surface is actually showing —
/// [`byroredux_debug_ui::DebugUiState::captures_gameplay_input`]: the F3
/// overlay (whose tabs include Studio and the embedded console) or any
/// player menu page (pause, settings, inventory, dialogue). A hidden
/// overlay, a closed menu, and the passive player toast all report
/// `false`, so gameplay keys flow. egui's own event forwarding stays
/// unconditional — only the *act* on `consumed` is gated, so
/// modifier/focus/viewport bookkeeping is never lost across a visibility
/// toggle (#2831's rule).
///
/// `lifecycle_event` (CloseRequested / Resized) always runs its normal
/// handlers regardless — egui doesn't care about those.
fn honour_egui_consumed(
    egui_consumed: bool,
    interactive_surface_showing: bool,
    lifecycle_event: bool,
) -> bool {
    egui_consumed && interactive_surface_showing && !lifecycle_event
}

/// The key a fresh (non-repeat) press names, if `event` is one.
fn pressed_key(event: &WindowEvent) -> Option<KeyCode> {
    match event {
        WindowEvent::KeyboardInput { event, .. }
            if event.state == ElementState::Pressed && !event.repeat =>
        {
            match event.physical_key {
                PhysicalKey::Code(code) => Some(code),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether a pressed key that reached the world-input arm is the player
/// taking control of the world (#5968), which ends the explicit-start pin.
/// Escape opens the native pause menu and the Inventory binding opens the
/// inventory page: both hand control to a modal rather than take it, so
/// neither releases the pin.
fn press_takes_world_control(code: KeyCode, inventory_pressed: bool) -> bool {
    code != KeyCode::Escape && !inventory_pressed
}

/// #7353 — the `engine.quit` poll holds the shutdown for a queued player save (see [`GracefulExitRequested`]).
#[cfg(test)]
mod quit_save_wait_tests {
    use super::{graceful_exit_due, GracefulExitRequested};

    #[test]
    fn the_quit_is_due_only_when_requested_and_no_save_is_queued() {
        use crate::save_io::{queue_player_save_action, PendingPlayerSaveActions, PlayerSaveAction};
        let mut world = byroredux_core::ecs::World::new();
        world.insert_resource(PendingPlayerSaveActions::default());
        assert!(!graceful_exit_due(&world), "no quit resource, no shutdown");
        world.insert_resource(GracefulExitRequested::default());
        assert!(!graceful_exit_due(&world), "nobody asked to quit");
        world.insert_resource(GracefulExitRequested(true, 0));
        assert!(graceful_exit_due(&world), "asked, with nothing queued");

        queue_player_save_action(&world, PlayerSaveAction::Quicksave).unwrap();
        world.insert_resource(GracefulExitRequested(false, 0));
        assert!(!graceful_exit_due(&world));
        assert_eq!(world.resource::<GracefulExitRequested>().1, 0, "a queued save costs no wait before a quit");
        world.insert_resource(GracefulExitRequested(true, 0));
        assert!(!graceful_exit_due(&world), "the queued save holds the shutdown");
    }

    /// The frame loop shuts down on exactly that decision. The poll lives in the winit event handler,
    /// which needs an `ActiveEventLoop`, so the call is pinned in source.
    #[test]
    fn the_quit_poll_shuts_down_on_that_decision() {
        let src = byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let poll = src.find("if graceful_exit_due(&self.world)").expect("the poll must use the decision");
        let window = &src[poll..(poll + 120).min(src.len())];
        assert!(window.contains("self.shutdown("), "the decision gates the shutdown: {window}");
    }
}

// Moved here with the `resumed` arm it pins (#2731); see the note in
// `app_frame.rs` for why the `include_str!` target has to follow the code.
/// A deterministic bench must remember the scene/CLI camera before the
/// startup scheduler runs `camera_follow_system`. The per-frame reapply is too
/// late to recover the authored origin if this ordering regresses.
#[cfg(test)]
mod bench_camera_startup_order_tests {
    #[test]
    fn authored_bench_origin_is_seeded_before_startup_scheduler() {
        let src = include_str!("app_events.rs");
        let setup = src
            .find("self.setup_scene();")
            .expect("renderer startup must set up the scene");
        let startup = &src[setup..];
        let seed = startup
            .find("self.seed_bench_camera_origin();")
            .expect("startup must preserve the authored bench camera");
        let scheduler = startup
            .find("self.scheduler.run(&self.world, 0.0);")
            .expect("startup must prime the scheduler");
        assert!(
            seed < scheduler,
            "bench origin must be captured before character camera sync can overwrite it"
        );
    }
}

/// #5968 — the explicit-start pin ends when the player takes control of the
/// world, "the first key or mouse press". `window_event` quarantines input
/// before the world-input arms: the loading / movie cover discards it, a finite bench
/// owns the world, egui and the native menus consume it, a focused Scaleform
/// menu routes it. A press the router swallows is not the player taking
/// control, so releasing the pin ahead of those returns let a stray press on a
/// focus-stealing bench window, or a key that only dismissed a modal, unpin the
/// MQ101 start-up `MoveTo` the pin exists to block.
#[cfg(test)]
mod explicit_start_pin_release_tests {
    use super::*;

    /// Truth table of the predicate: ordinary keys take control; the two
    /// modal openers do not.
    #[test]
    fn only_a_non_modal_key_press_takes_world_control() {
        assert!(press_takes_world_control(KeyCode::KeyW, false));
        assert!(press_takes_world_control(KeyCode::Space, false));
        assert!(!press_takes_world_control(KeyCode::Escape, false));
        // The inventory binding is configurable; whatever key it is bound to
        // opens a modal page, so it is not control of the world.
        assert!(!press_takes_world_control(KeyCode::Tab, true));
    }

    /// Source-order pin: every release in `window_event` sits after each
    /// input quarantine, and the old up-front release is gone.
    #[test]
    fn the_pin_is_released_after_every_input_quarantine() {
        let production =
            byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let start = production
            .find("fn window_event(")
            .expect("window_event must exist");
        let body = &production[start..];
        let release = "ExplicitStartPin::release(";
        let first_release = body
            .find(release)
            .expect("window_event must still release the explicit-start pin");
        for (needle, what) in [
            ("self.cover_holds_game()", "the loading / movie cover input discard"),
            ("harness_owns_input(", "the bench-harness quarantine"),
            ("honour_egui_consumed(", "the egui-consumed gate"),
            ("self.route_scaleform_window_event(&event)", "the Scaleform menu route"),
        ] {
            let at = body
                .find(needle)
                .unwrap_or_else(|| panic!("window_event lost {what} ({needle})"));
            assert!(
                at < first_release,
                "the explicit-start pin is released before {what}: a press that \
                 branch swallows would unpin the start (#5968)"
            );
        }
        // #7000 — the movie cover discards input, so its Escape-to-skip must sit
        // inside that discard, ahead of the bench quarantine; after it, Escape
        // could never reach `request_skip`.
        let cover = body.find("self.cover_holds_game()").unwrap();
        let skip = body
            .find("VideoPlayer::request_skip(")
            .expect("window_event must still let Escape skip a movie");
        let bench = body.find("harness_owns_input(").unwrap();
        assert!(
            cover < skip && skip < bench,
            "a movie's Escape-to-skip must be handled inside the cover discard"
        );
    }
}

/// #4610 — `about_to_wait` publishes a `ScratchTelemetry` row for every
/// persistent scratch on `App`, so a buffer that grows with the scene is
/// visible in `ctx.scratch`. The maintenance rule used to be "remember to add
/// one", which is how the ground-cover collectors, the ground-cover model tier
/// and the handle-dedup sets shipped with none.
///
/// This derives the set to cover from `main.rs` instead: every container field
/// of `App` must be a row below, or be named in [`NOT_SCRATCH`] with the reason
/// it is not a scratch. A new container field therefore forces a decision.
#[cfg(test)]
mod app_scratch_telemetry_coverage_tests {
    /// Container fields of `App` that are deliberately not per-frame scratch.
    const NOT_SCRATCH: [(&str, &str); 7] = [
        (
            "ui.reported_host_methods",
            "a dedup set capped by MAX_DISTINCT_HOST_METHOD_NAMES (#2964), not a per-frame buffer",
        ),
        (
            "ui.dropped_host_calls",
            "one latch per open Scaleform movie, pruned to the open layers every frame (#2969 / M48)",
        ),
        (
            "ui.movie_calls",
            "one entry per driven movie layer (the dialogue and message box movies), its drained host calls taken whole by the driver's next step, the entry removed when the movie closes (M48 GUI-PAGE-004, Q1)",
        ),
        (
            "ui.menu_documents",
            "the menus open on their MenuXml documents (at most the dialogue document and a message box), each closed with its menu (M48 GUI-PAGE-004, Q1)",
        ),
        (
            "ui.host_reports",
            "one host-call report per open Scaleform movie, pruned to the open layers every frame; its name sets are capped by MAX_DISTINCT_HOST_METHOD_NAMES (M48 GUI-OPS-002)",
        ),
        (
            "bench.cpu_frame_ms",
            "one sample per rendered frame of the finite --bench window, dropped at exit",
        ),
        (
            "pending_player_messages",
            "drained by the resume path (`.drain(..)`), so it holds nothing across frames",
        ),
    ];

    /// Structs an `App` field can hold whose own container fields are scratch,
    /// with the source that declares them. A row is named
    /// `<App field>.<struct field>`. A container inside a group is covered the
    /// same way a top-level one is: a row, or a `NOT_SCRATCH` entry under the
    /// dotted name (`bench.cpu_frame_ms`).
    const SCRATCH_GROUPS: [(&str, &str); 4] = [
        (
            "GroundCoverCollectScratch",
            include_str!("render/groundcover.rs"),
        ),
        ("BenchState", include_str!("bench_state.rs")),
        ("GroundCoverState", include_str!("groundcover_state.rs")),
        ("UiState", include_str!("ui_state.rs")),
    ];

    const CONTAINERS: [&str; 6] = [
        "Vec",
        "VecDeque",
        "FxHashMap",
        "FxHashSet",
        "HashMap",
        "HashSet",
    ];

    /// The text between the braces of `struct <name> {`.
    fn struct_body<'a>(src: &'a str, header: &str) -> &'a str {
        let start = src
            .find(header)
            .unwrap_or_else(|| panic!("`{header}` not found"))
            + header.len();
        let mut depth = 1;
        for (offset, c) in src[start..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return &src[start..start + offset];
            }
        }
        panic!("`{header}` is never closed");
    }

    /// `(name, type)` of each field, splitting on commas outside any bracket so
    /// `HashMap<K, V>` and multi-line types stay whole. Comment lines are
    /// dropped first.
    fn fields(body: &str) -> Vec<(String, String)> {
        let code: String = body
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let (mut out, mut current, mut depth, mut prev) = (Vec::new(), String::new(), 0i32, ' ');
        let mut flush = |current: &mut String| {
            if let Some((name, ty)) = current.split_once(':') {
                let ty = ty.split_whitespace().collect::<Vec<_>>().join(" ");
                out.push((
                    name.trim().trim_start_matches("pub(crate) ").to_string(),
                    ty,
                ));
            }
            current.clear();
        };
        for c in code.chars() {
            match c {
                '<' | '(' | '[' | '{' => depth += 1,
                // `->` inside a `Fn() -> T` type is not a closing bracket.
                '>' if prev == '-' => {}
                '>' | ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
            if c == ',' && depth == 0 {
                flush(&mut current);
            } else {
                current.push(c);
            }
            prev = c;
        }
        flush(&mut current);
        out
    }

    /// The last path segment of a type, before any generics.
    fn head(ty: &str) -> &str {
        let base = ty.split('<').next().unwrap_or(ty);
        base.rsplit("::").next().unwrap_or(base).trim()
    }

    fn is_container(ty: &str) -> bool {
        CONTAINERS.contains(&head(ty))
    }

    /// Every container field of the group struct `ty` held at the dotted path
    /// `path` must be a `"<path>.<field>"` row or a `NOT_SCRATCH` entry of the
    /// same name. A field that is itself a group is walked the same way, so
    /// `groundcover.collect_scratch.candidates` is checked as a path of three.
    fn check_group(
        path: &str,
        ty: &str,
        rows: &str,
        seen: &mut Vec<String>,
        problems: &mut Vec<String>,
    ) {
        let (group, group_src) = SCRATCH_GROUPS
            .iter()
            .find(|(g, _)| *g == head(ty))
            .expect("check_group is only called for a listed group");
        let inner = fields(struct_body(group_src, &format!("struct {group} {{")));
        seen.extend(inner.iter().map(|(f, _)| format!("{path}.{f}")));
        for (field, field_ty) in &inner {
            let dotted = format!("{path}.{field}");
            if is_container(field_ty) {
                let excused = NOT_SCRATCH.iter().any(|(f, _)| *f == dotted);
                let has_row = rows.contains(&format!("\"{dotted}\""));
                if excused && has_row {
                    problems.push(format!("`{dotted}` is both a row and in NOT_SCRATCH"));
                } else if !excused && !has_row {
                    problems.push(format!(
                        "`{group}::{field}: {field_ty}` (App::{path}) has no \
                         `\"{dotted}\"` row and is not in NOT_SCRATCH"
                    ));
                }
            } else if SCRATCH_GROUPS.iter().any(|(g, _)| *g == head(field_ty)) {
                check_group(&dotted, field_ty, rows, seen, problems);
            }
        }
    }

    /// `App` state groups (#6680): the `App` field that holds each one, the type
    /// it holds, and which field names belong inside it rather than on `App`.
    /// A field matching the predicate on `App` itself would quietly rebuild the
    /// sprawl the group replaced.
    /// (group, owning type path, predicate naming the group's former `App` fields).
    type StateGroup = (&'static str, &'static str, fn(&str) -> bool);
    const APP_STATE_GROUPS: [StateGroup; 4] = [
        ("bench", "crate::bench_state::BenchState", |n| {
            n.starts_with("bench_") || n == "pending_soak_cycle"
        }),
        ("groundcover", "crate::groundcover_state::GroundCoverState", |n| {
            n.starts_with("groundcover_") || n == "cover_template_draws"
        }),
        ("capture", "crate::capture_state::CaptureState", |n| {
            n.starts_with("screenshot_")
                || n.starts_with("export_mitsuba_")
                || n.ends_with("_override")
                || matches!(n, "linear_capture" | "material_dump_path")
        }),
        ("ui", "crate::ui_state::UiState", |n| {
            n.starts_with("ui_")
                || matches!(n, "hud" | "scaleform_hud" | "objective_hud_cache")
        }),
    ];

    #[test]
    fn app_state_groups_own_their_fields() {
        let app_fields = fields(struct_body(include_str!("main.rs"), "\nstruct App {"));
        let mut problems = Vec::new();
        for (group, path, belongs_in_group) in APP_STATE_GROUPS {
            match app_fields.iter().find(|(n, _)| n == group) {
                Some((_, ty)) if ty == path => {}
                Some((_, ty)) => problems.push(format!("`App::{group}` is `{ty}`, not `{path}`")),
                None => problems.push(format!("`App::{group}: {path}` is missing")),
            }
            for (name, _) in app_fields.iter().filter(|(n, _)| belongs_in_group(n)) {
                problems.push(format!("`App::{name}` belongs on `{path}` (App::{group})"));
            }
        }
        assert!(problems.is_empty(), "\n{}", problems.join("\n"));
    }

    #[test]
    fn every_container_field_of_app_is_a_scratch_row_or_named_not_scratch() {
        let main_src = include_str!("main.rs");
        let app_fields = fields(struct_body(main_src, "\nstruct App {"));

        // The rows this file publishes, and nothing else it says: the test
        // module below spells every name it looks for.
        let production =
            byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let rows_start = production
            .find("tlm.rows.extend([")
            .expect("about_to_wait must publish the App scratch rows");
        let rows = &production[rows_start..];
        let rows = &rows[..rows.find("]);").expect("the row list is closed")];
        // The ground-cover collect scratch's rows live in a helper so
        // `about_to_wait` stays inside its size pin (#5096); they are rows
        // all the same.
        let helper_start = production
            .find("fn groundcover_collect_scratch_rows(")
            .expect("the ground-cover collect scratch rows helper");
        let helper = &production[helper_start..];
        let helper = &helper[..helper.find("\n}\n").expect("the helper is closed")];
        let rows = format!("{rows}\n{helper}");

        // Liveness: a parser that stopped matching would pass vacuously.
        let names: Vec<&str> = app_fields.iter().map(|(n, _)| n.as_str()).collect();
        for sentinel in [
            "draw_commands",
            "skin_offsets",
            "groundcover",
            "bench",
            "ui",
        ] {
            assert!(
                names.contains(&sentinel),
                "the App field scan no longer finds `{sentinel}`; fix the scan first"
            );
        }

        let mut problems = Vec::new();
        let mut group_fields_seen: Vec<String> = Vec::new();
        for (name, ty) in &app_fields {
            if is_container(ty) {
                let excused = NOT_SCRATCH.iter().any(|(field, _)| field == name);
                let has_row = rows.contains(&format!("\"{name}\", &self.{name})"));
                if excused && has_row {
                    problems.push(format!("`{name}` is both a row and in NOT_SCRATCH"));
                } else if !excused && !has_row {
                    problems.push(format!(
                        "`App::{name}: {ty}` has no ScratchTelemetry row and is not in NOT_SCRATCH"
                    ));
                }
            } else if SCRATCH_GROUPS.iter().any(|(g, _)| *g == head(ty)) {
                check_group(
                    name,
                    ty,
                    &rows,
                    &mut group_fields_seen,
                    &mut problems,
                );
            } else if head(ty).ends_with("Scratch") {
                problems.push(format!(
                    "`App::{name}: {ty}` looks like a scratch group; add it to SCRATCH_GROUPS \
                     so its containers are covered"
                ));
            }
        }

        // An entry naming a field that is gone would silently excuse a future
        // field of the same name.
        for (field, _) in NOT_SCRATCH {
            if !names.contains(&field) && !group_fields_seen.iter().any(|f| f == field) {
                problems.push(format!(
                    "NOT_SCRATCH names `{field}`, which is no longer an App field"
                ));
            }
        }

        assert!(
            problems.is_empty(),
            "\n{}\n(add a row in `about_to_wait`, or a NOT_SCRATCH entry saying why it is not a scratch — #4610)",
            problems.join("\n")
        );
    }
}

#[cfg(test)]
mod screenshot_timing_tests {
    use super::*;

    #[test]
    fn screenshot_waits_publish_all_cpu_phases_before_returning() {
        let source = include_str!("app_events.rs");
        // The wait itself lives in `advance_screenshot_request`, which reports
        // "still pending" as `true` instead of returning from `about_to_wait`
        // (#6143). Both pending exits must stay that, and the one call site
        // must publish every CPU phase before it returns for them.
        let screenshot = source
            .split("fn advance_screenshot_request(&mut self) -> bool {")
            .nth(1)
            .unwrap()
            .split("screenshot: timed out")
            .next()
            .unwrap();
        assert_eq!(screenshot.matches("return true; // keep").count(), 2);
        assert!(
            !screenshot.contains("return;"),
            "a bare return would leave about_to_wait without publishing its timings"
        );
        let call_site = source
            .split("if self.advance_screenshot_request() {")
            .nth(1)
            .unwrap()
            .split("return; // keep running frames")
            .next()
            .unwrap();
        assert!(call_site.contains("record_about_to_wait_timings("));
        for phase in ["atw_pre_ns", "atw_scheduler_ns", "atw_post_t0"] {
            assert!(call_site.contains(phase));
        }
        let mut world = byroredux_core::ecs::World::new();
        world.insert_resource(byroredux_core::ecs::CpuFrameTimings::default());
        let started = Instant::now() - std::time::Duration::from_millis(1);
        record_about_to_wait_timings(&world, 2_000_000, 3_000_000, started);
        let timing = world.resource::<byroredux_core::ecs::CpuFrameTimings>();
        assert_eq!(timing.atw_pre_ms, 2.0);
        assert_eq!(timing.atw_scheduler_ms, 3.0);
        assert!(timing.atw_post_ms >= 1.0);
    }
}

/// #4208: the `CpuFrameTimings` field docs and `cpu_breakdown` state that the
/// three `about_to_wait` brackets are sequential siblings and that `atw_post`
/// contains the whole `render_one_frame` call. Moving a bracket edge makes
/// both docs wrong again without any compile error, so pin the order.
#[cfg(test)]
mod atw_bracket_nesting_tests {
    #[test]
    fn atw_brackets_are_siblings_and_atw_post_contains_render_one_frame() {
        let production =
            byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let body = &production[production
            .find("fn about_to_wait(")
            .expect("App must still implement about_to_wait")..];
        let body = &body[..body.find("\n    }\n").expect("about_to_wait's closing brace")];
        let pos = |needle: &str| {
            body.find(needle)
                .unwrap_or_else(|| panic!("about_to_wait no longer contains `{needle}`"))
        };

        let order = [
            pos("let atw_pre_t0 = Instant::now();"),
            pos("let atw_pre_ns = atw_pre_t0.elapsed()"),
            pos("let systems_t0 = Instant::now();"),
            pos("self.scheduler.run(&self.world, dt);"),
            pos("let atw_scheduler_ns = systems_t0.elapsed()"),
            pos("let atw_post_t0 = Instant::now();"),
            pos("self.render_one_frame(event_loop);"),
            body.rfind("record_about_to_wait_timings(")
                .expect("about_to_wait must publish its timings at the tail"),
        ];
        assert!(
            order.windows(2).all(|w| w[0] < w[1]),
            "about_to_wait's brackets moved: atw_pre must close before the scheduler \
             starts, atw_scheduler before atw_post starts, and render_one_frame must \
             run inside atw_post. Update the CpuFrameTimings and cpu_breakdown docs \
             to match (#4208)."
        );
    }

    /// #4992 — a failed `resumed` (Vulkan init, window, raw handles, bad
    /// `--window-size`) only requests the exit; winit still calls
    /// `about_to_wait`. The no-renderer early return must precede the
    /// scheduler run, or the unbooted world panics on its first missing scene
    /// resource and masks the real init error (it was what failed the
    /// vulkan-validation CI lane, #4987).
    #[test]
    fn about_to_wait_skips_the_scheduler_without_a_renderer() {
        let production =
            byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let body = &production[production
            .find("fn about_to_wait(")
            .expect("App must still implement about_to_wait")..];
        let body = &body[..body.find("\n    }\n").expect("about_to_wait's closing brace")];
        let gate = body
            .find("if self.renderer.is_none() {\n            return;\n        }")
            .expect("about_to_wait lost its no-renderer early return (#4992)");
        let scheduler = body
            .find("self.scheduler.run(&self.world, dt)")
            .expect("about_to_wait no longer runs the scheduler");
        assert!(
            gate < scheduler,
            "the no-renderer early return must come before the scheduler run (#4992)"
        );
    }
}

/// #4896 (REN-D5-2026-09-26-18) — `VulkanContext::Drop` calls
/// `Arc::try_unwrap` on the GPU allocator, so the ECS clone
/// (`AllocatorResource`) must leave the `World` before the renderer is
/// taken. Both teardown paths do this today — `App::shutdown` (close button,
/// pause-menu Quit) and `Drop for App` (panic unwind, every other exit) —
/// but only an "INVARIANT" comment guarded it. Swapping the two lines in
/// either body re-arms the #665 leak-guard branch (device, surface and
/// instance leaked; a `debug_assert!` panic in debug builds) with no compile
/// error, so pin the order in both production bodies.
#[cfg(test)]
mod allocator_teardown_order_tests {
    /// Byte range of the body opening at `header`, up to the first line that
    /// closes a block at `indent`.
    fn body<'a>(src: &'a str, header: &str, indent: &str) -> &'a str {
        let start = src
            .find(header)
            .unwrap_or_else(|| panic!("`{header}` no longer exists"));
        let rest = &src[start..];
        let close = format!("\n{indent}}}\n");
        &rest[..rest
            .find(&close)
            .unwrap_or_else(|| panic!("`{header}` has no closing brace at `{indent}`"))]
    }

    fn assert_allocator_released_before_renderer(body: &str, site: &str) {
        // Composed at runtime so the needles never appear verbatim in this
        // module's own source.
        let removal = format!(
            "remove_resource::<{}::{}>()",
            "byroredux_renderer::vulkan::allocator", "AllocatorResource"
        );
        let take = format!("self.{}.take();", "renderer");
        let removal_at = body
            .find(&removal)
            .unwrap_or_else(|| panic!("{site} no longer removes the ECS allocator clone (#1477)"));
        let take_at = body
            .find(&take)
            .unwrap_or_else(|| panic!("{site} no longer takes the renderer"));
        assert!(
            removal_at < take_at,
            "{site} must remove AllocatorResource BEFORE dropping VulkanContext — \
             the reverse order leaves an extra Arc strong count when \
             VulkanContext::Drop calls Arc::try_unwrap (#1406, #1477, #4896)"
        );
    }

    #[test]
    fn shutdown_releases_allocator_resource_before_renderer() {
        let production =
            byroredux_core::source_scan::production_text(include_str!("app_events.rs"));
        let shutdown = body(
            production,
            "pub(crate) fn shutdown(&mut self, event_loop: &ActiveEventLoop)",
            "    ",
        );
        assert_allocator_released_before_renderer(shutdown, "App::shutdown");
    }

    #[test]
    fn drop_for_app_releases_allocator_resource_before_renderer() {
        let main = include_str!("main.rs");
        let drop_impl = body(main, &format!("impl {} for App {{", "Drop"), "");
        assert_allocator_released_before_renderer(drop_impl, "Drop for App");
    }
}

/// egui-winit consumes the Tab key unconditionally, and the
/// `DebugUiState` exists for the whole session, so the input router may
/// only honour `consumed` while an interactive egui surface is showing.
#[cfg(test)]
mod egui_consumed_gate_tests {
    use super::*;

    /// The routing predicate's truth table. The first row is the reported
    /// bug: egui claims Tab, nothing is on screen, and the press must
    /// reach the Tab→Inventory binding. The second row is the other half
    /// of the contract: with a surface up (overlay, or any player menu
    /// page) egui keeps the key even without a focused text field.
    #[test]
    fn consumed_is_only_honoured_while_an_interactive_surface_shows() {
        // egui claims the key, nothing on screen → gameplay gets it.
        assert!(!honour_egui_consumed(true, false, false));
        // Overlay open (debug panels / Studio / console tabs), or any
        // player menu page (pause, settings, inventory, dialogue) →
        // `captures_gameplay_input` is true and egui owns the event.
        assert!(honour_egui_consumed(true, true, false));
        // egui not claiming it → nothing to honour either way.
        assert!(!honour_egui_consumed(false, true, false));
        assert!(!honour_egui_consumed(false, false, false));
        // Lifecycle events always run their normal handlers.
        assert!(!honour_egui_consumed(true, true, true));
        assert!(!honour_egui_consumed(true, false, true));
    }

    /// Source pin (#2831 precedent): `window_event` must route the gate
    /// through [`super::honour_egui_consumed`] with
    /// `captures_gameplay_input` as the surface operand, and the old bare
    /// `if egui_consumed { return; }` must not come back.
    #[test]
    fn window_event_gates_consumed_through_the_predicate() {
        let source = include_str!("app_events.rs");
        let (router, predicate) = source
            .split_once("fn honour_egui_consumed(")
            .expect("the honour_egui_consumed predicate must exist");
        assert!(
            router.contains("honour_egui_consumed("),
            "window_event must call honour_egui_consumed"
        );
        assert!(
            router.contains("captures_gameplay_input"),
            "the surface operand must be DebugUiState::captures_gameplay_input"
        );
        assert!(
            !source.contains(&format!("if {} && !matches!(event", "egui_consumed")),
            "the bare egui_consumed gate regressed — Tab→Inventory dies again"
        );
        assert!(
            predicate.contains(&format!(
                "{} && {} && !{}",
                "egui_consumed", "interactive_surface_showing", "lifecycle_event"
            )),
            "the predicate's conjunction changed — re-check the truth-table test"
        );
    }
}
