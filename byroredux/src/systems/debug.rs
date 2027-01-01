//! Debug / demo systems — spinning cube, stats logging.

use byroredux_core::ecs::{
    format_gpu_bracket_ms, CpuFrameTimings, DebugStats, DeltaTime, SchedulerSystemTimings,
    SkinCoverageStats, TotalTime, Transform, World,
};
use byroredux_core::math::Quat;

use crate::components::Spinning;

/// Rotates only entities marked with the Spinning component.
pub(crate) fn spin_system(world: &World, dt: f32) {
    if let Some((sq, mut tq)) = world.query_2_mut::<Spinning, Transform>() {
        for (entity, _) in sq.iter() {
            if let Some(transform) = tq.get_mut(entity) {
                let rotation = Quat::from_rotation_y(dt * 1.0) * Quat::from_rotation_x(dt * 0.3);
                transform.rotation = rotation * transform.rotation;
            }
        }
    }
}

/// A single frame slower than this (milliseconds) is logged at WARN with
/// the GPU per-pass breakdown — a frame anywhere near the ~2 s OS/NVIDIA
/// GPU watchdog (TDR) is one device-loss away from killing the renderer,
/// so surfacing the heavy frames *before* the fatal one is how we catch
/// the culprit pass. 200 ms ≈ 5 fps: well below the watchdog but far above
/// any healthy frame, so this only fires on genuine hitches (cell-load
/// spikes, RT-cost balloons), not steady state. See `docs/engine/watal.md`
/// §0 (the "near water" device-loss was a TDR, not a water fault).
const SLOW_FRAME_WARN_MS: f32 = 200.0;

/// Did this frame cross a whole-wall-clock-second boundary? `total` is
/// `TotalTime` AFTER this frame's `dt` was added; `prev = total - dt` is
/// what it was last frame. Shared by every once-per-second diagnostic
/// cadence: `log_stats_system`'s summary line below, and `about_to_wait`'s
/// `meshes_in_use` / `textures_in_use` dedup-walk throttle (PERF-D1-NEW-01
/// / #1801) — both want "roughly 1 Hz" rather than a frame-count modulo
/// that drifts with framerate. Note this is a per-*wall-clock*-second
/// cadence, not per-frame: from a fresh `TotalTime` start it doesn't fire
/// until `total` first reaches 1.0, same as it always has for
/// `log_stats_system`'s first summary line.
pub(crate) fn crosses_one_second_boundary(total: f32, dt: f32) -> bool {
    let prev = total - dt;
    prev < 0.0 || total.floor() != prev.floor()
}

/// Should the current frame log the per-frame SLOW-FRAME warning? Pulled
/// out of `log_stats_system` as a pure predicate (#2115 / D9-01) so the
/// `gpu`/`cpu` breakdown-gating decision it feeds into is testable without
/// standing up a `World`. Skips the first few frames: the initial scene
/// load (parse ESM + load the startup cell ring) is counted as one giant
/// "frame 0" delta (seconds), with all per-pass timers still zero — a
/// benign false-positive, not an in-game hitch. `frames_recorded` is
/// [`DebugStats::frames_recorded`]: the wrapping `frame_index` cursor used to
/// be passed here, which also muted 4 of every 128 later frames.
fn is_slow_frame(frame_time_ms: f32, frames_recorded: usize) -> bool {
    frame_time_ms > SLOW_FRAME_WARN_MS && frames_recorded > 3
}

/// Format the per-pass GPU timer breakdown from [`SkinCoverageStats`] (the
/// canonical landing pad for every `GpuPerFrameTimers` bracket, #1194).
/// Values lag the live frame by `MAX_FRAMES_IN_FLIGHT` (≈2 frames) — so on
/// a *sudden* single-frame spike the numbers reflect the moments just
/// before it; the diagnostic value is the trend as a heavy area is
/// approached. `main_render` is the per-fragment RT loop (shadow/GI/
/// reflection rays + ReSTIR), `tlas` the acceleration-structure rebuild on
/// cell-load frames, `svgf` the à-trous denoiser.
pub(crate) fn gpu_breakdown(cov: &SkinCoverageStats) -> String {
    // #2821 — `n/a` for a bracket that did not run this snapshot cycle. This
    // is the primary hitch-triage surface: reading `svgf=0.0` as "the
    // denoiser is free" when the dispatch was skipped entirely sends the
    // reader hunting in the wrong pass, which is exactly the ambiguity the
    // `_active` mirrors were plumbed through to close.
    let ms = |value: f32, active: bool| format_gpu_bracket_ms(value, active, 1);
    format!(
        "main_render={} depth_history_copy={} tlas={} svgf={} composite={} cluster_cull={} \
         ssao={} bloom={} caustic={} volumetrics={} skin={} blas_refit={} \
         taa={} skin_palette={} upscale={} presentation={} sky_cube={} \
         groundcover_scatter={} exposure_meter={} groundcover_models={} volumetrics_inject={} volumetrics_integrate={} volumetrics_local_sim={} shadow_filter={} cloud_shadow={} far_sun={} cache_update={} cache_resolve={} terrain_patch={} terrain_patch_blas={} spatial_stage={} fire_candidates={} rt_tier={} volumetric_light_cap={} froxel_extent={}x{}x{} transport_armed={} fog_volume_count={} fog_cluster_max_density={} fog_cluster_max_portal={} local_grid_boxes={} local_grid_cells={} local_grid_hash={:08x}",
        ms(cov.gpu_main_render_ms, cov.gpu_main_render_active),
        ms(
            cov.gpu_depth_history_copy_ms,
            cov.gpu_depth_history_copy_active
        ),
        ms(cov.gpu_tlas_build_ms, cov.gpu_tlas_build_active),
        ms(cov.gpu_svgf_ms, cov.gpu_svgf_active),
        ms(cov.gpu_composite_ms, cov.gpu_composite_active),
        ms(cov.gpu_cluster_cull_ms, cov.gpu_cluster_cull_active),
        ms(cov.gpu_ssao_ms, cov.gpu_ssao_active),
        ms(cov.gpu_bloom_ms, cov.gpu_bloom_active),
        ms(cov.gpu_caustic_splat_ms, cov.gpu_caustic_splat_active),
        ms(cov.gpu_volumetrics_ms, cov.gpu_volumetrics_active),
        ms(cov.gpu_skin_dispatch_ms, cov.gpu_skin_dispatch_active),
        ms(cov.gpu_skin_blas_refit_ms, cov.gpu_skin_blas_refit_active),
        ms(cov.gpu_taa_ms, cov.gpu_taa_active),
        ms(cov.gpu_skin_palette_ms, cov.gpu_skin_palette_active),
        ms(cov.gpu_upscale_ms, cov.gpu_upscale_active),
        ms(cov.gpu_presentation_ms, cov.gpu_presentation_active),
        ms(cov.gpu_sky_cube_ms, cov.gpu_sky_cube_active),
        ms(
            cov.gpu_groundcover_scatter_ms,
            cov.gpu_groundcover_scatter_active,
        ),
        ms(cov.gpu_exposure_meter_ms, cov.gpu_exposure_meter_active),
        ms(cov.gpu_groundcover_models_ms, cov.gpu_groundcover_models_active),
        ms(cov.gpu_volumetrics_inject_ms, cov.gpu_volumetrics_inject_active),
        ms(cov.gpu_volumetrics_integrate_ms, cov.gpu_volumetrics_integrate_active),
        ms(cov.gpu_volumetrics_local_sim_ms, cov.gpu_volumetrics_local_sim_active),
        ms(cov.gpu_shadow_filter_ms, cov.gpu_shadow_filter_active),
        ms(cov.gpu_cloud_shadow_ms, cov.gpu_cloud_shadow_active),
        ms(cov.gpu_far_sun_ms, cov.gpu_far_sun_active),
        ms(cov.gpu_cache_update_ms, cov.gpu_cache_update_active),
        ms(cov.gpu_cache_resolve_ms, cov.gpu_cache_resolve_active),
        ms(cov.gpu_terrain_patch_ms, cov.gpu_terrain_patch_active),
        ms(cov.gpu_terrain_patch_blas_ms, cov.gpu_terrain_patch_blas_active),
        ms(cov.gpu_spatial_stage_ms, cov.gpu_spatial_stage_active),
        ms(cov.gpu_fire_candidates_ms, cov.gpu_fire_candidates_active),
        cov.volumetrics_state.rt_tier,
        cov.volumetrics_state.light_cap,
        cov.volumetrics_state.froxel_extent[0],
        cov.volumetrics_state.froxel_extent[1],
        cov.volumetrics_state.froxel_extent[2],
        u32::from(cov.volumetrics_state.transport_armed),
        cov.volumetrics_state.fog_volume_count,
        cov.volumetrics_state.max_density_count,
        cov.volumetrics_state.max_portal_count,
        cov.volumetrics_state.local_grid_boxes,
        cov.volumetrics_state.local_grid_cells,
        cov.volumetrics_state.local_grid_hash,
    )
}

/// Format the CPU-side per-phase wall-clock breakdown from
/// [`CpuFrameTimings`] (populated unconditionally every frame). This is the
/// decisive localizer for a multi-second frame whose GPU passes are cheap:
/// `pipeline_compile` identifies lazy blend compilation/cache persistence;
/// `fog_cluster` identifies CPU fog preparation and is excluded from
/// `cmd_record`. The residual in `rof_draw_call` includes other host work,
/// so it must not be attributed to driver waits without further evidence.
/// `fence_wait` large ⇒ the GPU is hung on a PRIOR submission (the host is
/// blocked in `wait_for_fences` until the driver resets); `atw_post` large
/// with small `fence_wait` and `rof_*` ⇒ the stall is in the remaining
/// post-scheduler work (for example cell-load steps and uploads). In steady
/// state `atw_post` contains the entire `render_one_frame` interval, including
/// all three `rof_*` phases; `acquire` /
/// `submit_present` large ⇒ compositor / present stall. `between_frames`
/// large with everything else small ⇒ the frame isn't the engine's fault at
/// all (compositor throttling, Wayland frame-callback wait, event-loop
/// sleep) — since #3674, that field is captured at the frame's true start
/// and no longer double-counts this frame's own `rof_*` work. (WATAL §0
/// hunt.)
///
/// The buckets nest, not sum: `atw_post` contains the three `rof_*` phases,
/// and `rof_post_draw` is the remainder of `render_one_frame` after
/// `rof_pre_draw`/`rof_draw_call` close. `atw_pre`, `atw_scheduler`, and
/// `atw_post` are sequential siblings. See each field's own doc in
/// `CpuFrameTimings` for its exact bracket. Adding every field on this line
/// does not reconstruct total frame time; `between_frames` (#3692)
/// is the one bucket that is NOT nested inside another printed one, since
/// it covers the gap outside `render_one_frame` entirely.
fn cpu_breakdown(t: &CpuFrameTimings) -> String {
    format!(
        "fence_wait={:.0} acquire={:.0} submit_present={:.0} ssbo_build={:.0} \
         pipeline_compile={:.0} parameter_upload={:.0} fog_cluster={:.0} post_present={:.0} \
         geom_rebuild={:.0} tlas_build={:.0} cmd_record={:.0} rof_pre_draw={:.0} \
         rof_draw_call={:.0} rof_post_draw={:.0} atw_pre={:.0} atw_scheduler={:.0} \
         atw_post={:.0} between_frames={:.0}",
        t.fence_wait_ms,
        t.acquire_ms,
        t.submit_present_ms,
        t.ssbo_build_ms,
        t.pipeline_compile_ms,
        t.parameter_upload_ms,
        t.fog_cluster_ms,
        t.post_present_ms,
        t.geometry_rebuild_ms,
        t.tlas_build_ms,
        t.cmd_record_ms,
        t.rof_pre_draw_ms,
        t.rof_draw_call_ms,
        t.rof_post_draw_ms,
        t.atw_pre_ms,
        t.atw_scheduler_ms,
        t.atw_post_ms,
        t.between_frames_ms,
    )
}

/// The `n` slowest systems from [`SchedulerSystemTimings`] (already sorted
/// descending), as `name=ms` pairs.
fn top_systems(systems: &[(&'static str, f32)], n: usize) -> String {
    systems
        .iter()
        .take(n)
        .map(|(name, ms)| format!("{name}={ms:.1}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Logs engine stats once per second using DebugStats; additionally warns
/// on any single frame slower than [`SLOW_FRAME_WARN_MS`] with the GPU
/// per-pass breakdown (TDR-hunting instrumentation, WATAL §0).
///
/// Writes at `log::info!` / target `engine::stats`, so `env_logger`'s
/// default filter (info) surfaces it in release builds without needing
/// `--debug`. Users who want a quieter console can set
/// `RUST_LOG=warn` or target-filter
/// `RUST_LOG=info,engine::stats=warn`. See #366.
pub(crate) fn log_stats_system(world: &World, _dt: f32) {
    let total = world.resource::<TotalTime>().0;
    let dt = world.resource::<DeltaTime>().0;

    let stats = world.resource::<DebugStats>();

    // #2115 / D9-01 — decide once whether either consumer below will
    // actually read the breakdown Strings, so `gpu_breakdown` /
    // `cpu_breakdown` only run `format!` on a slow frame or the
    // once-a-second boundary line. Pre-fix both were built
    // unconditionally every frame and discarded on the overwhelming
    // majority (~120 wasted String allocs/s at 60 fps) — erosion of the
    // once-a-second gating intent the surrounding comments describe.
    //
    let slow_frame = is_slow_frame(stats.frame_time_ms, stats.frames_recorded());
    let boundary = crosses_one_second_boundary(total, dt);
    let want_breakdown = slow_frame || boundary;

    // GPU per-pass timers live on `SkinCoverageStats` (absent on the
    // headless / no-renderer demo path — then the breakdown is skipped).
    let gpu = want_breakdown
        .then(|| world.try_resource::<SkinCoverageStats>())
        .flatten()
        .map(|cov| gpu_breakdown(&cov));
    // CPU per-phase wall-clock — the decisive localizer for a slow frame
    // whose GPU passes are cheap (is the stall a GPU-hang fence_wait or
    // CPU cell-load atw_post?).
    let cpu = want_breakdown
        .then(|| world.try_resource::<CpuFrameTimings>())
        .flatten()
        .map(|t| cpu_breakdown(&t));
    // When per-system timings are armed (`BYRO_PROFILE=1` or the Metrics
    // panel), name the systems behind the hitch: an `atw_scheduler`-heavy
    // SLOW FRAME is otherwise unattributable. The scheduler rewrites the
    // resource at the end of each run, so this frame's Late stage still
    // sees the slow frame's timings, the same frame `cpu` describes.
    let systems = slow_frame
        .then(|| world.try_resource::<SchedulerSystemTimings>())
        .flatten()
        .map(|t| top_systems(&t.systems, 6));

    // Per-frame slow-frame warning — fires on hitches regardless of the
    // once-per-second boundary, so a cell-load / RT-cost spike that walks
    // the frame toward the GPU watchdog is visible right before a crash.
    if slow_frame {
        log::warn!(
            target: "engine::stats",
            "SLOW FRAME dt={:.1}ms (watchdog ~2000ms)\n  gpu[lag~2f]: {}\n  cpu_ms: {}{}",
            stats.frame_time_ms,
            gpu.as_deref().unwrap_or("unavailable"),
            cpu.as_deref().unwrap_or("unavailable"),
            systems
                .map(|top| format!("\n  systems_ms: {top}"))
                .unwrap_or_default(),
        );
    }

    if boundary {
        // #1258 — `draws=N/Mb/Kc` = N input DrawCommands / M post-merge
        // batches / K actual GPU calls. Pre-fix this was a single `draws=N`
        // that read like a GPU call count but stored the batcher input.
        // #1284 — `skin=L/M+S` exposes SkinSlotPool live-slot count,
        // cap, and cumulative overflow demand so cap-sizing decisions
        // are data-driven. `S=0` is the healthy state.
        log::info!(
            target: "engine::stats",
            "fps={:.0} avg={:.0} dt={:.2}ms entities={} meshes={} textures={} draws={}/{}b/{}c skin={}/{}+{}",
            stats.fps, stats.avg_fps(), stats.frame_time_ms,
            stats.entity_count, stats.mesh_count, stats.texture_count,
            stats.draw_command_count, stats.batch_count, stats.indirect_call_count,
            stats.skin_pool_live, stats.skin_pool_max, stats.skin_pool_overflow_attempts,
        );
        // GPU per-pass breakdown on its own line so the primary stats line
        // stays parseable by existing log scrapers. Surfaces the
        // RT-loop / TLAS / denoiser cost trend that the WATAL §0 TDR
        // analysis needs to confirm the device-loss culprit.
        if let Some(ref gpu) = gpu {
            log::info!(target: "engine::stats", "gpu_ms: {gpu}");
        }
        // CPU per-phase breakdown on the once-per-second line too (not just
        // the per-frame SLOW-FRAME warn, which can be missed). `fence_wait`
        // large ⇒ a GPU submission hung; `atw_post`/`ssbo_build` large with
        // small `fence_wait` ⇒ CPU cell-load stall. WATAL §0 device-loss hunt.
        if let Some(ref cpu) = cpu {
            log::info!(target: "engine::stats", "cpu_ms: {cpu}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The very first frame from a fresh `TotalTime` start (`total ==
    /// dt`, so `prev == 0.0`) does NOT cross a boundary — matches
    /// `log_stats_system`'s existing behavior of not printing its first
    /// summary line until wall-clock time actually reaches 1.0s.
    #[test]
    fn first_frame_does_not_refresh() {
        assert!(!crosses_one_second_boundary(0.1, 0.1));
    }

    /// Mid-second: two frames that don't cross a whole-second boundary
    /// must not refresh.
    #[test]
    fn same_second_does_not_refresh() {
        assert!(!crosses_one_second_boundary(1.2, 0.1));
        assert!(!crosses_one_second_boundary(1.9, 0.05));
    }

    /// Crossing from e.g. 0.95s to 1.02s must refresh exactly once, on
    /// the frame that lands past the boundary.
    #[test]
    fn crossing_a_second_boundary_refreshes() {
        assert!(crosses_one_second_boundary(1.02, 0.07));
    }

    /// A frame landing exactly ON a whole second must refresh (matches
    /// `log_stats_system`'s pre-existing `!=` comparison semantics).
    #[test]
    fn landing_exactly_on_the_boundary_refreshes() {
        assert!(crosses_one_second_boundary(2.0, 0.03));
    }

    /// PERF-D1-NEW-01 / #1801 — over many frames at a plausible
    /// variable-dt cadence, the boundary must fire exactly once per
    /// whole second crossed, not zero and not more than once (which
    /// would defeat the point of throttling to ~1 Hz).
    #[test]
    fn fires_once_per_second_over_many_frames() {
        let mut total = 0.0f32;
        let dt = 1.0 / 63.0; // an irregular frame time, not a clean divisor
        let mut refresh_count = 0u32;
        let seconds_to_simulate = 5;
        while total < seconds_to_simulate as f32 {
            let new_total = total + dt;
            if crosses_one_second_boundary(new_total, dt) {
                refresh_count += 1;
            }
            total = new_total;
        }
        assert_eq!(
            refresh_count, seconds_to_simulate,
            "expected exactly one refresh per whole second crossed"
        );
    }

    // ── #2115 / D9-01 — breakdown-gating predicate ──────────────────

    #[test]
    fn is_slow_frame_false_under_threshold() {
        assert!(!is_slow_frame(SLOW_FRAME_WARN_MS - 1.0, 100));
    }

    #[test]
    fn is_slow_frame_true_over_threshold_past_startup() {
        assert!(is_slow_frame(SLOW_FRAME_WARN_MS + 1.0, 100));
    }

    #[test]
    fn is_slow_frame_false_during_startup_grace_window() {
        // Frame 0's giant startup-load delta must not fire the warning
        // even though it's far over the threshold.
        assert!(!is_slow_frame(SLOW_FRAME_WARN_MS + 5000.0, 0));
        assert!(!is_slow_frame(SLOW_FRAME_WARN_MS + 5000.0, 3));
    }

    #[test]
    fn is_slow_frame_true_first_frame_past_grace_window() {
        assert!(is_slow_frame(SLOW_FRAME_WARN_MS + 1.0, 4));
    }

    // ── #3692 (PERF-D9-2026-08-30-04) ────────────────────────────────

    /// The console `cpu_ms:` line must surface `between_frames` — the one
    /// bucket that isn't nested inside another printed field, i.e. the
    /// only one that can tell a `byro-dbg` / `--bench-hold` / headless-log
    /// operator "this frame's cost is outside the engine entirely"
    /// (compositor / OS / event-loop, per `CpuFrameTimings::
    /// between_frames_ms`'s own doc). Pre-fix it was the one field of
    /// thirteen the egui Metrics overlay printed that this line omitted.
    #[test]
    fn cpu_breakdown_prints_between_frames() {
        let t = CpuFrameTimings {
            between_frames_ms: 42.0,
            ..Default::default()
        };
        let line = cpu_breakdown(&t);
        assert!(
            line.contains("between_frames=42"),
            "cpu_breakdown must print between_frames_ms — the only field \
             this line has that isn't nested inside another one it also \
             prints, and the one that answers 'is this frame the \
             compositor's fault or mine?' (#3692), got: {line}"
        );
    }

    #[test]
    fn cpu_preparation_costs_reach_every_telemetry_consumer() {
        let timings = CpuFrameTimings {
            pipeline_compile_ms: 11.0,
            parameter_upload_ms: 12.0,
            fog_cluster_ms: 13.0,
            post_present_ms: 14.0,
            ..Default::default()
        };
        let line = cpu_breakdown(&timings);
        let frame = byroredux_core::source_scan::production_text(include_str!("../app_frame.rs"));
        let bench = byroredux_core::source_scan::production_text_or_whole(include_str!("../app_events/harness.rs"));
        let metrics = byroredux_core::source_scan::production_text(include_str!("metrics.rs"));
        for (name, value) in [
            ("pipeline_compile", 11),
            ("parameter_upload", 12),
            ("fog_cluster", 13),
            ("post_present", 14),
        ] {
            assert!(line.contains(&format!("{name}={value}")), "{line}");
            assert!(frame.contains(&format!("cpu_t.{name}_ms = ft.{name}_ns")));
            assert!(frame.contains(&format!("b.{name}_ns += ft.{name}_ns")));
            assert!(bench.contains(&format!("let {name}_ms = ft.{name}_ns")));
            assert!(bench.contains(&format!("{name}_ms={{:.2}}")));
            assert!(metrics.contains(&format!("\"{name}\".to_string(), cpu.{name}_ms")));
        }
    }


}
