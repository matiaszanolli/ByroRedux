//! Frame-start synchronization + swapchain acquire — extracted from
//! `draw.rs` (#3282 / TD1-2026-08-24-01) to shrink `draw_frame`. Covers the
//! in-flight fence wait, the per-frame deferred-destroy tick, and the
//! swapchain image acquire; the recording order (fence wait → CPU-side
//! telemetry/readback drains → swapchain acquire → deferred-destroy tick →
//! RT geometry-descriptor re-point) is unchanged from the pre-split
//! `draw_frame`.

use super::{FrameTimings, VulkanContext};
use anyhow::{Context, Result};
use ash::vk;
use std::time::Instant;

impl VulkanContext {
    /// Wait for this frame-in-flight slot's fence, drain per-frame CPU-side
    /// telemetry / readbacks, acquire the next swapchain image, and tick
    /// deferred-destroy for resources whose countdown reached zero. Extracted
    /// verbatim from `draw_frame` — the recording/wait order is unchanged.
    ///
    /// Returns `Ok(None)` when the swapchain came back `ERROR_OUT_OF_DATE_KHR`
    /// — the original `draw_frame` returned `Ok(true)` directly from this
    /// point, so the caller must do the same on `None`. Returns
    /// `Ok(Some((frame, img, suboptimal)))` on the normal path.
    pub(super) fn sync_and_acquire_frame(
        &mut self,
        t: &mut FrameTimings,
    ) -> Result<Option<(usize, usize, bool)>> {
        let frame = self.current_frame;
        // #1197 / PERF-DIM7-03 — reset per-frame descriptor-writes
        // counters on both skin compute pipelines. The dispatch
        // bodies bump these only when they actually call
        // `vkUpdateDescriptorSets`; steady state stays at 0.
        if let Some(ref p) = self.skin.compute {
            p.reset_descriptor_writes_counter();
        }
        if let Some(ref p) = self.skin.palette {
            p.reset_descriptor_writes_counter();
        }

        // Wait for EVERY frame-in-flight slot to be available. SVGF's
        // temporal pass reads the previous slot's G-buffer images (mesh_id,
        // motion, raw_indirect) — without waiting on the other slot's fence,
        // a read-after-write hazard exists when the GPU hasn't finished that
        // slot's render pass. See #282.
        //
        // #3442 — this used to wait on `frame` plus `(frame + 1) % N`, which
        // names the *previous* slot only at exactly `N == 2`. `sync.rs`'s
        // `MAX_FRAMES_IN_FLIGHT == 2` assertion made that safe, but this site
        // carries more than temporal history: it is the "GPU is idle with
        // respect to every prior submission" premise that three synchronous
        // destroys cite (`pending_skin_unload_victims`,
        // `pending_morph_unload_victims`, and the deferred-destroy tick). At
        // `N == 3` the old form left the immediately-previous frame unwaited
        // and turned those into use-after-free. Waiting on the whole array is
        // remedy (b) from `sync.rs` and is N-agnostic, so the premise holds
        // however the sync tier is later raised.
        //
        // Identical safety at today's `N == 2` (both slots, same order).
        // #4606 — the cost is NOT zero, and the old claim here was
        // backwards: on a GPU-bound frame the "other" fence belongs to
        // frame N-1, the submission the GPU is STILL executing, so this
        // wait drains the queue before the CPU records anything. The
        // frame period becomes max(T_pre, GPU) + T_post instead of
        // max(T_pre + T_post, GPU); the engine keeps one frame in flight
        // at this boundary, not two. Bench-of-record medians
        // (`BENCH_stepped-camera_4c9a5b36`): fence_ms / wall_ms =
        // 10.59/13.08 (Prospector TAA), 7.53/10.74 (Whiterun TAA),
        // 16.12/37.64 (MedTek TAA) — the wait dominates. Narrowing to
        // `in_flight[frame]` alone is the fix, but ONLY after every rider
        // on the all-slots wait is migrated per-FIF or defer-destroyed
        // (the nine-entry #870/#3643/#4601 list; the argument is pinned
        // by `the_all_slots_wait_argument_is_pinned` in `sync.rs`) and
        // the SVGF previous-slot G-buffer read (#282) carries an
        // in-command-buffer barrier — then validated with
        // `BYRO_VALIDATION=1` on both upscaler modes per the
        // speculative-Vulkan rule. #5117 — that throughput half is
        // tracked, with these preconditions as acceptance criteria, as
        // #5365; #4606 itself remains closed on its doc half.
        let fence_t0 = Instant::now();
        // SAFETY: every entry of `in_flight` is a live fence — the vec is built with exactly `MAX_FRAMES_IN_FLIGHT` `create_fence` calls and `recreate_in_flight_for_frame` replaces rather than nulls (only `images_in_flight` is ever `Fence::null()`). All were signal-targets of prior `queue_submit`s or created pre-signaled, so the wait cannot deadlock. This frame's `cmd` is not re-recorded until this wait returns, so the GPU is done with the prior recording.
        unsafe {
            self.device
                .wait_for_fences(&self.frame_sync.in_flight, true, u64::MAX)
                .context("wait_for_fences")?;
        }
        t.fence_wait_ns = fence_t0.elapsed().as_nanos() as u64;

        self.flush_pending_morph_weights()?;

        // EX-05 / #2736 — harvest this slot's image-health counters from the
        // *prior* use of the slot, then zero them for the frame about to be
        // recorded. The fence wait above proves submission completed
        // (device-side access scope only) — it does NOT by itself prove the
        // GPU write is host-visible; that additionally requires the memory
        // to be host-coherent (or an explicit invalidate). See
        // `collect_image_health`'s doc comment for why that holds here.
        // #2740 (REN-D4-04).
        self.collect_image_health(frame);
        if let Some(ref mut cluster_cull) = self.cluster_cull {
            cluster_cull.collect_telemetry(&self.device, frame);
        }
        if self.renderer_config.rt_test_lod_telemetry {
            self.radiance_cache.collect_telemetry(&self.device, frame);
        }
        match self
            .scene_buffers
            .collect_hair_walk_exhausted(&self.device, frame)
        {
            Ok(count) => self.diag.hair_walk_exhausted = count,
            Err(error) => log::warn!("hair walk counter readback failed: {error}"),
        }
        match self
            .scene_buffers
            .collect_selected_ray_probe(&self.device, frame)
        {
            Ok(Some(record)) => {
                let mut result =
                    super::super::render_debug::SelectedRayProbeResult::from_gpu(record);
                self.diag.selected_ray_probe_entity_maps[frame].resolve(&mut result);
                self.diag.selected_ray_probe_result = Some(result);
            }
            Ok(None) => {}
            Err(error) => log::warn!("selected-ray probe readback failed: {error}"),
        }
        if self.renderer_config.rt_test_lod_telemetry {
            match self
                .scene_buffers
                .collect_rt_lod_telemetry(&self.device, frame)
            {
                Ok(sample) if sample.fragments > 0 => {
                    // `gi.cache` reads the latest sample (RCG-DBG-003); the log line is every 60th.
                    self.diag.rt_lod_sample = Some(sample);
                    if self.frame_counter.is_multiple_of(60) {
                        let scale = self
                            .renderer_config
                            .rt_test_lod_scale_bits
                            .map(f32::from_bits)
                            .unwrap_or(6.0);
                        log::info!(
                            "rt-lod-telemetry: scale={scale:.6} fragments={} bins={:?} \
                             reflection_traced={} reflection_lod_culled={} gi_traced={} \
                             gi_lod_culled={} cache_resolved={} cache_misses={}",
                            sample.fragments,
                            sample.bins,
                            sample.reflection_traced,
                            sample.reflection_lod_culled,
                            sample.gi_traced,
                            sample.gi_lod_culled,
                            sample.cache_resolved,
                            sample.cache_misses,
                        );
                    }
                }
                Ok(_) => {}
                Err(error) => log::warn!("RT-LOD telemetry readback failed: {error}"),
            }
        }

        // #1194 — read this slot's TIMESTAMP results (from the prior
        // cycle's use of this slot), then reset the pool for the
        // upcoming frame. The fence wait above proves the prior
        // submission for this slot is complete, so query results
        // are guaranteed available — no host stall here. First-cycle
        // reads return zero (active_bits never set yet); steady-state
        // reads are one MAX_FRAMES_IN_FLIGHT cycle behind, which is
        // fine for per-pass instrumentation.
        if let Some(ref mut timers) = self.gpu_timers {
            timers.read_and_reset(&self.device, frame);
        }

        // If a screenshot was captured last frame, the GPU is done — read it back.
        self.screenshot_finish_readback();
        // #3308 — same fence-proven timing as the screenshot readback above.
        self.depth_capture_finish_readback();
        // M-LIGHT RLT-REF-007 — same fence-proven timing; accumulates one
        // frame of a multi-frame scene-linear average.
        self.linear_capture_finish_readback();

        // Acquire next swapchain image. Bracketed (Phase 9) so a
        // FIFO-present-mode block waiting for the next image is
        // surfaced in `CpuFrameTimings.acquire_ms` rather than
        // disappearing into the gap between fence_wait and
        // cmd_record. The acquire itself blocks until the image
        // is available; on most desktop drivers + Wayland/X11
        // compositors this is also where vsync ends up.
        let acquire_t0 = Instant::now();
        // SAFETY: swapchain + loader are live; `image_available[frame]` is an unsignaled binary semaphore (its prior signal was consumed by last cycle's submit wait on this slot) so acquiring into it is legal. The OUT_OF_DATE arm bails before the semaphore is depended on.
        let (image_index, suboptimal) = unsafe {
            match self.swapchain.state.swapchain_loader.acquire_next_image(
                self.swapchain.state.swapchain,
                u64::MAX,
                self.frame_sync.image_available[frame],
                vk::Fence::null(),
            ) {
                Ok((idx, suboptimal)) => (idx, suboptimal),
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => return Ok(None),
                Err(e) => anyhow::bail!("acquire_next_image: {:?}", e),
            }
        };
        t.acquire_ns = acquire_t0.elapsed().as_nanos() as u64;

        let img = image_index as usize;

        // From here through `queue_submit` below, `image_available[frame]`
        // is signal-pending (set by the acquire above) and any `?`-
        // propagated error would leak the signal into the next acquire,
        // tripping VUID-vkAcquireNextImageKHR-semaphore-01779. Each
        // fallible call between this point and the submit recovers via
        // `recreate_image_available_for_frame` — sibling to the
        // `in_flight` fence recovery already wired through
        // `recreate_for_swapchain` (#908). See #910 / REN-D5-NEW-01.

        // If this swapchain image is still in use by a different frame, wait.
        let image_fence = self.frame_sync.images_in_flight[img];
        if image_fence != vk::Fence::null() && image_fence != self.frame_sync.in_flight[frame] {
            // SAFETY: `image_fence` is a live fence belonging to whichever frame last used this swapchain image; it was a `queue_submit` signal-target, so the wait terminates. Guarantees that image's prior frame finished before we reuse it. On error we clear the pending acquire signal before propagating.
            unsafe {
                if let Err(e) = self
                    .device
                    .wait_for_fences(&[image_fence], true, u64::MAX)
                    .context("wait for image fence")
                {
                    let _ = self
                        .frame_sync
                        .recreate_image_available_for_frame(&self.device, frame);
                    return Err(e);
                }
            }
        }
        self.frame_sync.images_in_flight[img] = self.frame_sync.in_flight[frame];

        // #952 / REN-D1-NEW-04 — `reset_fences` MOVED to immediately
        // before `queue_submit`. Pre-fix this ran here, then ~2200
        // lines of `?`-propagated fallible work followed before the
        // submit re-signaled the fence. Any error in that window left
        // the fence UNSIGNALED with no pending submit, and the next
        // frame's both-slots `wait_for_fences(..., u64::MAX)` at
        // lines 174-183 blocked forever — logical deadlock matching
        // the resize-path window closed by #908. Reorder narrows the
        // window to a single fallible call; the submit-failure error
        // arm below additionally recreates the fence to cover that
        // residual case.

        // Deferred-destroy tick. Runs AFTER `wait_for_fences` so every
        // resource whose countdown reaches zero this frame is
        // guaranteed unreferenced by any in-flight command buffer.
        // Pre-#418 this ran at the TOP of `draw_frame`, before the
        // fence wait — `AccelerationManager::tick_deferred_destroy`
        // (and the `mesh_registry` / `texture_registry` siblings, all
        // three destroy GPU resources) could free a BLAS / buffer /
        // image the previous frame's TLAS or blit was still reading.
        // Latent because `MAX_FRAMES_IN_FLIGHT`-conservative countdowns
        // kept the window from ever closing, but a policy change that
        // shortened the countdown would have turned this into a
        // sync2-validated use-after-free.
        //
        // `texture_registry.begin_frame` advances the internal frame
        // counter that the tick compares against — must run BEFORE the
        // tick so the counter reflects "this frame" during the
        // deferred-destroy decision.
        self.texture_registry.begin_frame(&self.device, frame);
        if let Some(ref alloc) = self.allocator {
            self.mesh_registry
                .tick_deferred_destroy(&self.device, alloc);
            self.texture_registry
                .tick_deferred_destroy(&self.device, alloc);
            if let Some(ref mut accel) = self.accel_manager {
                accel.tick_deferred_destroy(&self.device, alloc);
            }
            self.scene_buffers
                .tick_retired_instance_buffers(&self.device, alloc);
        }

        // Re-point the RT-shading global-geometry descriptor (bindings 8/9)
        // to the CURRENT global SSBO for THIS frame-in-flight, every frame.
        // The global vertex/index SSBO is reallocated to a brand-new
        // `VkBuffer` whenever cell-stream growth marks geometry dirty
        // (`MeshRegistry::rebuild_geometry_ssbo`), but the binding was
        // written only ONCE at scene setup (`scene.rs::setup_scene`). Without
        // this per-frame refresh the descriptor keeps naming the OLD buffer,
        // which `rebuild_geometry_ssbo` defers to the destroy queue and
        // `tick_deferred_destroy` (just above) frees `MAX_FRAMES_IN_FLIGHT`
        // frames later — at which point the next RT hit-fetch
        // (`getHitUV` / `getHitTriNormal`, bindings 8/9, on the
        // reflection / refraction / GI paths) dereferences freed device
        // memory → GPU page fault → ~TDR → `VK_ERROR_DEVICE_LOST`. The
        // raster path never hit this because it re-fetches the buffer fresh
        // each frame (`cmd_bind_vertex_buffers` below); only the once-bound
        // RT descriptor dangled. Mirrors `write_tlas` (binding 2, re-pointed
        // every frame): safe because `in_flight[frame]` was just waited on,
        // so this frame's descriptor set is idle. See WATAL §0 device-loss
        // hunt. (bindings 8/9 are PARTIALLY_BOUND, so the None case — no
        // geometry yet / headless — leaves them validly unbound: they were
        // never written, and with the RT flag dropped (dispatch_skin_and_
        // cluster's geometry-dead arm, #5188) no shader dynamically uses
        // them. #5188 — that now also covers the post-failure case: a
        // rebuild that allocated after the old pair was retired leaves
        // these fields `None` while the sets STILL name the retired
        // `VkBuffer`s; the else arm closes the caustic gate and the RT
        // flag keeps every read path off the stale descriptors.)
        if let (Some(vb), Some(ib)) = (
            self.mesh_registry.global_vertex_buffer.as_ref(),
            self.mesh_registry.global_index_buffer.as_ref(),
        ) {
            self.scene_buffers.write_geometry_buffers(
                &self.device,
                frame,
                vb.buffer,
                vb.size,
                ib.buffer,
                ib.size,
            );
            if let Some(ref caustic) = self.post.caustic {
                caustic.write_geometry_buffers(
                    &self.device,
                    frame,
                    vb.buffer,
                    vb.size,
                    ib.buffer,
                    ib.size,
                );
            }
        } else if let Some(ref caustic) = self.post.caustic {
            // #5188 — no live global geometry pair: close #5064's one-way
            // latch so `record_caustic_splat_pass` skips instead of
            // dispatching against the retired bindings 9/10. The frame's
            // RT flag is dropped by `dispatch_skin_and_cluster`'s
            // geometry-dead arm; `app_frame` keeps retrying the rebuild
            // (`geometry_dirty` stays set until one succeeds).
            caustic.clear_geometry_bound(frame);
        }

        Ok(Some((frame, img, suboptimal)))
    }
}

#[cfg(test)]
mod geometry_dead_invalidation_tests {
    /// #5188 — a failed `build_geometry_ssbo` leaves the global geometry
    /// fields `None` while the scene-set bindings 8/9 and the caustic
    /// bindings 9/10 still name the retired `VkBuffer`s. The re-point's
    /// else arm must close #5064's one-way caustic latch, and the TLAS
    /// block must drop to non-RT shading so no shader dynamically reads
    /// the stale descriptors (the PARTIALLY_BOUND posture covers only
    /// never-dynamically-used descriptors).
    #[test]
    fn geometry_dead_closes_the_caustic_gate_and_drops_rt() {
        let sync_src = crate::source_scan::production_text(include_str!("sync_and_acquire_frame.rs"));
        let caustic_src = crate::source_scan::production_text(include_str!("../caustic.rs"));
        let dispatch_src =
            crate::source_scan::production_text(include_str!("dispatch_skin_and_cluster.rs"));

        let else_pos = sync_src
            .find("} else if let Some(ref caustic) = self.post.caustic {")
            .expect("the re-point must gain an else arm — #5064's latch is \
                     one-way and the failure window needs it closed (#5188)");
        let clear_pos = sync_src[else_pos..]
            .find("caustic.clear_geometry_bound(frame);")
            .map(|p| else_pos + p)
            .expect("the else arm must close the caustic gate (#5188)");
        assert!(else_pos < clear_pos);

        assert!(
            caustic_src.contains("pub fn clear_geometry_bound(&self, frame: usize)"),
            "CausticPipeline must expose the gate's closing half (#5188)"
        );

        let dead_pos = dispatch_src
            .find("let geometry_dead = self.mesh_registry.global_vertex_buffer.is_none();")
            .expect("the TLAS block must detect dead geometry globals (#5188)");
        let guard_pos = dispatch_src
            .find("if !tlas_build_failed && !geometry_dead {")
            .expect("the RT-enable path must be skipped while geometry is dead (#5188)");
        let patch_pos = dispatch_src[dead_pos..]
            .find("patch_camera_rt_flag(&self.device, frame, 0.0)")
            .map(|p| dead_pos + p)
            .expect("the geometry-dead arm must drop the frame's RT flag (#5188)");
        assert!(dead_pos < patch_pos && patch_pos < guard_pos);
    }
}
