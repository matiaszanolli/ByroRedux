//! Benchmark summaries and frame capture for the application loop.

use byroredux_core::ecs::{DebugStats, RtIntegrityStats, SkinCoverageStats};

use crate::{App, bench_frame_distribution, bench_gpu_inactive_token};

/// M-LIGHT RLT-PERF-005 — bench frames excluded from the adaptive-tier
/// histogram while the controller settles after load. The controller
/// cold-starts at tier 0 and climbs one tier per 45 stable frames plus a
/// 30-frame cooldown (`AdaptiveRayBudget`), so reaching tier 3 takes 225
/// frames. The bench line and baselines manifest record the warm-up.
const BENCH_RT_TIER_WARMUP_FRAMES: u32 = 240;

impl App {
    /// The `--bench-frames` summary: the `bench:` line and the telemetry rows
    /// that follow it. Printed once the timed window has closed, so reading
    /// the scene state here cannot feed back into the frame time it reports.
    /// (#6143, split out of `about_to_wait`.)
    pub(super) fn emit_bench_summary(&self) {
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
        let worker_tokens = self
            .world
            .try_resource::<crate::worker_pool::WorkerPool>()
            .map_or_else(|| "workers=0 wait_max_ms=0.00".to_owned(), |pool| pool.bench_tokens());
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
             spatial_stage=atrous \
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
             skin_spill_budget={} skin_spill_no_span={} skin_copy_bytes={} {} loose_files={}",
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
            // WKP-OBS-002 — appended (#3629 rule): the worker count and the
            // largest wait of any job, so an A/B run shows queueing.
            worker_tokens,
            crate::asset_provider::loose_file_count(&crate::cli_args::effective_args()),
        );
        if let Some(line) = rt_integrity_line {
            println!("{line}");
        }
        // MRS-TEL-001 — process, allocator and per-owner bytes, read once the
        // timed window has closed (the owner walks are not frame-cheap).
        let memory = crate::memory_report::collect(&self.world, self.renderer.as_ref());
        println!("{}", memory.line());
        println!("{}", memory.other.line());
        println!("{}", crate::memory_report::other::CacheEntries::take(&self.world).line());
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
    pub(super) fn advance_screenshot_request(&mut self) -> bool {
        // --screenshot: queue a capture request and defer
        // the event-loop exit until the PNG lands (or the
        // frame-budget elapses). The screenshot flow takes
        // 2+ frames: frame N kicks the staging copy, N+1
        // encodes the PNG. We re-enter this branch up to
        // SCREENSHOT_DEADLINE_FRAMES times before giving
        // up.
        //
        // A capture waits for the worker pool's jobs (derived specular-mask pairs, promoted
        // texture levels, terrain height maps), so the image does not depend on how fast they ran
        // (RLT-IBL-015, WKP-DEL-003).
        if self.capture.screenshot_path.is_some()
            && !self.capture.screenshot_requested
            && crate::worker_pool::pending_jobs(&self.world) > 0
        {
            return true; // keep running frames
        }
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
        // first-rendered-frame hook. It waits for the worker pool, so a material whose specular
        // mask is still being derived is not reported as `legacy_no_signal`.
        if self.capture.material_dump_path.is_some()
            && crate::worker_pool::pending_jobs(&self.world) > 0
        {
            return;
        }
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
    pub(super) fn advance_linear_capture(&mut self) -> bool {
        let pose = self.linear_capture_camera_pose();
        let (Some(capture), Some(ctx)) = (self.capture.linear_capture.as_mut(), self.renderer.as_mut())
        else {
            return false;
        };
        // Held while a worker-pool job is unapplied (RLT-IBL-015, WKP-DEL-003).
        if !capture.started() && crate::worker_pool::pending_jobs(&self.world) > 0 {
            return true;
        }
        capture.advance(ctx, pose) == crate::linear_capture::LinearCaptureStep::Pending
    }

    /// Drive `--bench-capture-every`: collect the PNG of the capture in flight,
    /// then request the next one when the current frame is due. Shares the
    /// `ScreenshotBridge` (CLI owner) with the final `--screenshot`, so it never
    /// requests inside `TAIL_GUARD_FRAMES` of the end of the run. Returns `true`
    /// while a capture is still in flight, so the bench summary waits for it.
    pub(super) fn advance_frame_sequence_capture(&mut self) -> bool {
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
    pub(super) fn report_frame_sequence_capture(&self) {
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
}
