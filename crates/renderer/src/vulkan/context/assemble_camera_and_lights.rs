//! Per-frame camera + light assembly — extracted from `draw.rs` (#3282 /
//! TD1-2026-08-24-01) to shrink `draw_frame`. Covers draining the
//! transported-combustion light field, uploading lights, TAA/FSR jitter,
//! DOF, camera-cut detection, the `GpuCamera`/DALC UBO uploads, and the
//! frame-over-frame camera-state bookkeeping; the recording order is
//! unchanged from the pre-split `draw_frame`.

use super::super::frame_upscaler::FsrFrameParameters;
use super::super::scene_buffer;
use crate::shader_constants::{
    HISTORY_MODE_MOVING, HISTORY_MODE_PARKED, HISTORY_MODE_RIG_STATIC, HISTORY_MODE_SCENE_STATIC,
};
use super::frame_params::{
    FrameInputs,
    build_fsr_frame_parameters, camera_frame_deltas, dof_effective_view_proj, fsr_gated_dof,
    is_camera_cut, origin_corrected_prev_view_proj, taa_jitter, CameraFrameDeltas,
};
use super::VulkanContext;
use anyhow::Result;

/// Pack the two normalized weather-surface channels into the structured
/// debug lane of `GpuCamera`. Keeping this as two u16 values gives the
/// terrain shader enough precision for gradual wetting/melting without
/// changing the CameraUBO size or its GLSL member list.
pub(super) fn pack_weather_surface(wetness: f32, snow: f32) -> u32 {
    fn pack(value: f32) -> u32 {
        if value.is_finite() {
            (value.clamp(0.0, 1.0) * 65535.0 + 0.5) as u32
        } else {
            0
        }
    }
    pack(wetness) | (pack(snow) << 16)
}

/// #4513 — whether the TAA arm may put the Halton sub-pixel offset on this
/// frame's projection: only when the pipeline exists, has not permanently
/// failed (#1932), AND the frame is not a raw-output correctness view. The
/// last conjunct mirrors #3632's fold into `is_fsr_dispatch_active`:
/// `record_taa_pass` skips the resolve entirely under a raw view, so a
/// jittered frame would reach the screen with nothing to reconstruct it
/// back out of — exactly the shimmer those views exist to exclude. The
/// debug flags are frame-stable (console/env-driven, never mid-frame), so
/// this reads the same predicate the dispatch gate will. Free function so
/// the rule is unit-testable without a live `VulkanContext`.
fn taa_jitter_gate(taa_present: bool, taa_failed: bool, raw_output_view: bool) -> bool {
    taa_present && !taa_failed && !raw_output_view
}

/// Output of [`VulkanContext::assemble_camera_and_lights`] — the locals
/// later phases (or `draw_frame`'s own tail, after `record_geometry_pass`)
/// still need. A struct rather than a long tuple: 9 fields of similar
/// primitive types (several `[f32; N]` / `[f32; 16]`) would be easy to
/// transpose positionally at the call site.
pub(super) struct CameraAssemblyOutput {
    /// Lights for this frame, including any transported-combustion
    /// contribution — owned so it can survive back to `draw_frame`'s tail
    /// (`self.scratch.frame_lights_scratch` amortization), which reads it well
    /// after `record_geometry_pass`. `draw_frame` re-derives the `lights`
    /// slice via `.as_slice()` wherever a later phase needs it, exactly as
    /// the pre-split code re-bound the same local.
    pub(super) frame_lights: Vec<scene_buffer::GpuLight>,
    pub(super) camera_cut: bool,
    pub(super) camera_static: bool,
    /// The jittered/DOF view-projection actually uploaded this frame
    /// (`vp` in the pre-split code was `&effective_vp`; returned owned here
    /// since a borrow can't outlive this function).
    pub(super) effective_vp: [f32; 16],
    /// Origin-corrected previous-frame view-projection (`pvp`).
    pub(super) pvp: [f32; 16],
    pub(super) inv_vp_arr: [[f32; 4]; 4],
    pub(super) render_origin: byroredux_core::math::Vec3,
    pub(super) previous_camera_position: [f32; 3],
    pub(super) fsr_frame: Option<FsrFrameParameters>,
}

/// View depths (clip `w`, world units) at which [`view_proj_is_static`]
/// reprojects its probes: a surface ~46 cm away (the 5-unit near plane
/// is closer, but a standing player keeps more room than that), room
/// scale, and far.
const VIEW_PROJ_STATIC_PROBE_DEPTHS: [f64; 3] = [32.0, 256.0, 2048.0];
/// NDC positions of the probes: the centre, where a translation reads
/// cleanest, and the four corners, where a rotation moves pixels furthest.
const VIEW_PROJ_STATIC_PROBE_NDC: [[f64; 2]; 5] = [
    [0.0, 0.0],
    [-1.0, -1.0],
    [1.0, -1.0],
    [-1.0, 1.0],
    [1.0, 1.0],
];
/// Largest screen shift, in render-resolution pixels, any probe may make
/// between frames while the camera still counts as parked: half the
/// ≈ 0.5 px at which a parked pixel would visibly slide. The standing
/// capsule wobble (~2.1e-3 units of camera Y, #5370) shifts the nearest
/// probe ~0.13 px at 2160 lines; a 0.05-unit step shifts it ~1 px at 720.
const VIEW_PROJ_STATIC_MAX_SHIFT_PX: f64 = 0.25;

/// Is the camera parked? True when no probe point moves more than
/// [`VIEW_PROJ_STATIC_MAX_SHIFT_PX`] render pixels between `prev` and `vp`.
///
/// #5370 — this used to be an ABSOLUTE `1e-6` compare. A matrix entry of
/// magnitude ≥ 8 cannot even resolve that (f32 ULP at 879 is 6e-5), and a
/// standing player capsule's camera wobbles by ~1.6e-3 units frame to frame
/// (kinematic-controller grounding, period 3 on the Institute), so
/// `camera_static` was false in every real interior session: the ReSTIR
/// direct-light EMA stayed on the moving-camera cap (16) and 0.1 floor, the
/// standing per-pixel speckle over every bright surface.
///
/// #5766 — the per-entry RELATIVE tolerance that followed still depended on
/// where the camera stood: the matrices are relative to the 4096-snapped
/// render origin, so the translation entries grow with the camera's offset
/// from an arbitrary grid plane rather than with pixel motion. A level
/// camera under 160 units above the plane never read parked; near the
/// origin's far side a surface 10 units away could creep ~2.9 px a frame
/// and still read parked. The test is now the reprojection itself:
/// probe points at fixed view depths along fixed NDC rays are unprojected
/// through `vp` and reprojected through `prev`, in f64, and the largest
/// screen shift is compared in pixels — independent of the origin. A
/// singular `vp` or a probe behind `prev`'s eye (the zeroed first-frame
/// history) is not parked.
pub(super) fn view_proj_is_static(vp: &[f32; 16], prev: &[f32; 16], extent: [f32; 2]) -> bool {
    use byroredux_core::math::{DMat4, DVec2, DVec4};
    if vp == prev {
        return true;
    }
    let to_f64 = |m: &[f32; 16]| DMat4::from_cols_array(&m.map(f64::from));
    let (cur, prev) = (to_f64(vp), to_f64(prev));
    let det = cur.determinant();
    if det == 0.0 || !det.is_finite() {
        return false;
    }
    let inv = cur.inverse();
    let w_row = cur.row(3);
    let half_extent = DVec2::new(f64::from(extent[0]), f64::from(extent[1])) * 0.5;
    VIEW_PROJ_STATIC_PROBE_NDC.iter().all(|&[x, y]| {
        let ndc = DVec2::new(x, y);
        // Two points on this NDC ray (both depth values are finite under
        // either depth mapping), then the clip `w` each sits at.
        let unproject = |z: f64| {
            let h = inv * DVec4::new(x, y, z, 1.0);
            h.truncate() / h.w
        };
        let (a, b) = (unproject(0.25), unproject(0.75));
        let (wa, wb) = (w_row.dot(a.extend(1.0)), w_row.dot(b.extend(1.0)));
        VIEW_PROJ_STATIC_PROBE_DEPTHS.iter().all(|&depth| {
            let point = a + (b - a) * ((depth - wa) / (wb - wa));
            let clip = prev * point.extend(1.0);
            let shift_px = ((clip.truncate().truncate() / clip.w - ndc) * half_extent).length();
            clip.w > 0.0 && shift_px <= VIEW_PROJ_STATIC_MAX_SHIFT_PX
        })
    })
}

/// #4942/#5369 — `GpuCamera.dof_params.w`, read by `triangle.frag` as two
/// thresholds only (`> 0.5` = parked: GI seed advances; `> 1.5` = deep
/// direct-light history):
///
/// - `0.0` — camera moving.
/// - `1.0` — parked, but the last build saw a change that moves shadows
///   (occluder moved, light moved/re-coloured, set changed).
/// - `2.0` — parked and fully static (`caustic_scene_static`, the signal
///   SVGF's progressive mode uses since #4046).
/// - `3.0` — parked with the light rig's GEOMETRY static but its
///   intensities flickering (fire, fluorescent hum): the Heitz-2018 ratio
///   estimator cancels intensity in numerator/denominator, so the
///   direct-light EMA keeps its deep parked tail (3.0 > 1.5) while the
///   caustic/SVGF accumulators — which hold raw energy, where flicker is
///   signal — legitimately re-accumulate. Pre-#5369 these scenes sat at
///   `1.0`'s 0.1 refresh floor forever: the permanent penumbra speckle of
///   the Cornell fire lab and the FO4 Institute.
///
/// The ReSTIR direct-light EMA took its deep history from the bare camera
/// flag before #4942, so an occluder moving, an object being looted or a
/// light moving in front of a parked player kept direct lighting on a
/// ~40-frame lag that SVGF's indirect had already dropped.
pub(super) fn restir_history_mode(
    camera_static: bool,
    scene_static: bool,
    rig_static: bool,
) -> f32 {
    match (camera_static, scene_static, rig_static) {
        (false, _, _) => HISTORY_MODE_MOVING,
        (true, true, _) => HISTORY_MODE_SCENE_STATIC,
        (true, false, true) => HISTORY_MODE_RIG_STATIC,
        (true, false, false) => HISTORY_MODE_PARKED,
    }
}

impl VulkanContext {
    /// Drain combustion-field lights, upload lights + camera + DALC UBOs,
    /// resolve TAA/FSR jitter and DOF, detect camera cuts, and update the
    /// frame-over-frame camera bookkeeping. Extracted verbatim from
    /// `draw_frame` — the recording order is unchanged.
    pub(super) fn assemble_camera_and_lights(
        &mut self,
        frame: usize,
        inputs: &FrameInputs,
    ) -> Result<CameraAssemblyOutput> {
        let FrameInputs {
            lights,
            light_ids,
            fog_volumes,
            view_proj,
            camera_pos,
            render_origin: input_render_origin,
            ambient_color,
            fog_color,
            fog_near,
            fog_far,
            fog_extinction_per_meter,
            sky_params,
            dof,
            frame_time_delta_ms,
            ..
        } = *inputs;
        // Drain the completed transported combustion field before uploading
        // scene lights. This is intentionally a renderer boundary: the app
        // submits canonical medium primitives, while only the renderer owns
        // the advected/cooled field that actually emits this delayed light.
        let mut frame_lights = std::mem::take(&mut self.scratch.frame_lights_scratch);
        // #5055 — the ReSTIR remap identities ride a parallel CPU-side vec;
        // they must survive this merge and the re-sort below in lockstep.
        let mut frame_light_ids = std::mem::take(&mut self.scratch.frame_light_ids_scratch);
        frame_lights.clear();
        frame_lights.extend_from_slice(lights);
        frame_light_ids.clear();
        frame_light_ids.extend_from_slice(light_ids);
        if let Some(ref mut volumetrics) = self.post.volumetrics {
            if crate::vulkan::volumetrics::derived_lights_disabled() {
                // Debug A/B (`BYRO_LOCAL_GRID_DEBUG=no_derived_lights`).
            } else if let Err(error) = volumetrics.append_combustion_surface_lights(
                &self.device,
                frame,
                fog_volumes,
                &mut frame_lights,
            ) {
                log::warn!("combustion surface-light readback failed: {error}");
            }
        }
        // #5204 — the resize is OUTSIDE the `if let`: appended field lights
        // have no persistent emitter identity, but the lengths must be equal
        // by construction on every path into `upload_lights` below — with it
        // inside, a volumetrics-absent frame only matched if the caller kept
        // the vecs matched, and a mismatch panicked at `identities[..count]`
        // in release.
        frame_light_ids.resize(frame_lights.len(), [0; 4]);
        // The app already sorts authored local lights by `gi_priority_score`
        // so `upload_lights`' MAX_LIGHTS clamp drops the lowest-scoring tail
        // (#4017 retired the fixed-prefix GI scan that ordering first served).
        // Re-sort after adding field-derived lights using the canonical score
        // carried by GpuLight itself; directional lights remain pinned.
        // #5055/#5204 — the shared decorate-sort carries the identity beside
        // each light so the parallel vec takes the same permutation; it is
        // the same helper `collect_lights` uses, so the invariant has one
        // tested implementation.
        let mut resort = std::mem::take(&mut self.scratch.light_resort_scratch);
        scene_buffer::sort_lights_by_priority_with_ids(
            &mut frame_lights,
            &mut frame_light_ids,
            &mut resort,
        );
        self.scratch.light_resort_scratch = resort;
        let lights = frame_lights.as_slice();

        // Upload scene data (lights + camera) BEFORE the render pass begins.
        self.scene_buffers
            .upload_lights(&self.device, frame, lights, &frame_light_ids)
            .unwrap_or_else(|e| log::warn!("Failed to upload lights: {e}"));
        // #5055 — the identities' last consumer this frame is the upload's
        // remap above; hand the scratch back before any error path below so
        // it cannot be dropped (mirrors the #3837 rule for `frame_lights`).
        self.scratch.frame_light_ids_scratch = frame_light_ids;
        // `tlas_written[frame]` lags one frame per FIF slot — on the
        // first frame each slot gets a successful TLAS, this still reads
        // `false` because `write_tlas` runs later in `draw_frame` (see
        // the `patch_camera_rt_flag` site post-TLAS-build). The first-
        // frame fallback to `rt_flag = 0.0` is corrected in-place after
        // `write_tlas` flips the bit, so frame 0 still gets RT-enabled
        // shading at GPU-submit time. See #1227 / REN-D8-NEW-21.
        let rt_flag = if self.scene_buffers.tlas_written[frame] {
            1.0
        } else {
            0.0
        };

        // TAA sub-pixel jitter via Halton(2,3) sequence. Each frame shifts
        // the projection by a different sub-pixel offset in NDC so that
        // temporal blending reconstructs a super-sampled result. The offset
        // is applied in the vertex shader AFTER motion vector computation so
        // reprojection is jitter-free.
        //
        // Period 16 (#1093 / REN-D11-002) — see `taa_jitter`'s doc comment
        // for the corrected rationale (2026-08-31): the "natural period"
        // framing this comment used to repeat here was mathematically
        // false and misidentified which sample % 8 misses; do not re-quote
        // it, the real reason for 16 over 8 is not re-derived.
        // #1932 / TAA-D13-01 — gate on `!self.post_state.taa_failed` too, matching the
        // dispatch gate above and `upload_params`. Without it, a permanent
        // TAA failure would leave composite reading raw un-resolved HDR
        // (per #479's fallback) while geometry kept rendering with a
        // per-frame Halton sub-pixel offset — full-frame shimmer instead of
        // a stable pinhole fallback image.
        let (jx, jy, fsr_jitter_pixel, fsr_reset_pending) = match self.renderer_config.upscaler {
            super::super::upscaling::UpscalerMode::Taa => {
                // M-LIGHT RLT-REF-020 — `--rt-test-no-jitter` pins the final
                // view to the pixel centres too; the linear capture is read
                // before TAA, so it then holds no temporal reconstruction.
                let jitter_active = taa_jitter_gate(
                    self.post.taa.is_some(),
                    self.post_state.taa_failed,
                    crate::shader_constants::render_debug_requires_raw_output(
                        self.render_debug_flags,
                        self.render_debug_mode.shader_value(),
                    ) || self.renderer_config.rt_test_no_jitter,
                );
                let (jx, jy) = taa_jitter(
                    jitter_active,
                    self.post_state.taa_failed,
                    self.frame_counter,
                    self.frame_extents.render.width as f32,
                    self.frame_extents.render.height as f32,
                );
                (jx, jy, None, false)
            }
            super::super::upscaling::UpscalerMode::Fsr3(_) => {
                if !self.is_fsr_dispatch_active() {
                    // TEMP noise-bisection override — remove before commit.
                    if std::env::var_os("BYRO_TMP_JITTER_IN_DEBUG").is_some() {
                        let (jx, jy) = taa_jitter(
                            true,
                            false,
                            self.frame_counter,
                            self.frame_extents.render.width as f32,
                            self.frame_extents.render.height as f32,
                        );
                        (jx, jy, None, false)
                    } else {
                        (0.0, 0.0, None, false)
                    }
                } else {
                    let fsr = self
                        .post
                        .fsr_temporal
                        .as_ref()
                        .expect("FSR mode must own temporal state");
                    let sample = fsr.current();
                    (
                        sample.ndc[0],
                        sample.ndc[1],
                        Some(sample.pixel),
                        fsr.reset_pending(),
                    )
                }
            }
        };

        // Camera-relative render origin (#markarth-precision). Computed
        // ONCE by `render::camera::assemble_camera` (the same un-jittered
        // camera position it used to build the RELATIVE `view_proj`) and
        // threaded in via `FrameInputs::render_origin` (#2043 / PERF-D9-04)
        // — this consumer no longer recomputes `snap_render_origin`
        // independently, so the rebased per-instance models below and the
        // uploaded matrices are structurally guaranteed to agree on the
        // origin rather than relying on both call sites happening to be
        // passed the same value. Uploaded `view_proj` / `inv_view_proj` are
        // relative; the vertex shader reconstructs the absolute world
        // position as `worldPos_rel + renderOrigin`. Passes that
        // reconstruct world from an inverse VP either add the origin back
        // where absolute space is required (cluster_cull, caustic_splat,
        // volumetrics_inject) or stay fully relative with a relative
        // camera position (ssao, composite — origin-invariant differences
        // only). See `GpuCamera::render_origin` (#1492).
        let render_origin = byroredux_core::math::Vec3::from_array(input_render_origin);
        // DOF aperture-disk jitter, or the pinhole pass-through. Why this
        // cannot produce bokeh through TAA (#4967) and the #1525
        // degenerate-`focus_dist` guard live in `dof_effective_view_proj`.
        // FSR forces the pinhole path — rationale in `fsr_gated_dof`.
        //
        // #2518 — gate on FSR actually *dispatching*, not merely on FSR
        // mode being selected. `fsr_temporal` is `Some` for the whole of
        // `UpscalerMode::Fsr3(..)`, including when the FSR context never got
        // created or `dispatch_failure` has latched. In those states the
        // frame runs completely unjittered on the native blit (the jitter
        // gate above sets `fsr_jitter_pixel = None` and `jx/jy = 0.0` on
        // exactly this predicate), so the stated rationale — that the
        // independent Halton(5,7) lens sequence would conflict with FSR's
        // own projection jitter — does not apply, yet authored DOF was
        // still being silently dropped. Both facts now come from one
        // predicate so they cannot diverge again.
        let active_dof = fsr_gated_dof(dof, self.is_fsr_dispatch_active());
        let (effective_vp, effective_cam_pos) = dof_effective_view_proj(
            &active_dof,
            self.frame_counter,
            camera_pos,
            render_origin,
            view_proj,
        );
        let vp = &effective_vp;
        let mut fsr_frame = match build_fsr_frame_parameters(
            &active_dof,
            fsr_jitter_pixel,
            fsr_reset_pending,
            frame_time_delta_ms,
        ) {
            Ok(params) => params,
            Err(e) => {
                let _ = unsafe {
                    // SAFETY: this early-return happens after the swapchain
                    // image acquire but before any batch is submitted this
                    // frame (the `return` below aborts before `queue_submit`),
                    // `frame < MAX_FRAMES_IN_FLIGHT` per the caller's frame
                    // index, and `self.device` is the same device that
                    // allocated the existing semaphore.
                    self.frame_sync
                        .recreate_image_available_for_frame(&self.device, frame)
                };
                // #3837 — this function vacated `frame_lights_scratch` with
                // `mem::take` above and normally hands it back via
                // `CameraAssemblyOutput`. On this early return that never
                // happens, so give the field its capacity back explicitly
                // rather than dropping it and regrowing 0 -> MAX_LIGHTS next
                // frame.
                self.scratch.frame_lights_scratch = frame_lights;
                return Err(e);
            }
        };
        // Automatic camera-cut detection catches debug teleports and scripted
        // snaps that do not flow through the cell-transition reset hooks.
        // Signal derivation + rationale in `camera_frame_deltas`.
        let previous_camera_position = self.history.prev_camera_position;
        let CameraFrameDeltas {
            camera_delta,
            cam_forward_dot,
            vp_max_abs_delta,
        } = camera_frame_deltas(
            camera_pos,
            self.history.prev_camera_position,
            active_dof.cam_forward,
            self.history.prev_cam_forward,
            vp,
            &self.history.prev_view_proj,
        );
        let camera_cut = is_camera_cut(self.frame_counter, camera_delta, cam_forward_dot);
        if camera_cut {
            self.signal_temporal_discontinuity(8);
            if let Some(ref mut frame) = fsr_frame {
                frame.reset = true;
            }
        }
        // #1489 / REN2-04 — `prev_view_proj` is relative to LAST frame's
        // render origin O₁; this frame's geometry (per-instance models, bone
        // palettes) is rebased by the CURRENT origin O₂. On a 4096-grid
        // crossing the two differ and every motion vector would be off by
        // ΔO — a one-frame full-screen TAA flash + SVGF history drop per
        // crossing. Right-multiplying by `translation(O₂ − O₁)` makes the
        // uploaded matrix consume current-origin positions exactly:
        // `M·(x − O₂) = prev_vp·(x − O₁)`. Off the jump frame ΔO = 0 and
        // the correction is the identity.
        let pvp = if camera_cut {
            // Reset history and emit zero velocity on the cut frame. Keeping
            // the old matrix here would feed extreme motion into the
            // disocclusion filters even though their history was flushed.
            *vp
        } else {
            origin_corrected_prev_view_proj(
                &self.history.prev_view_proj,
                self.history.prev_render_origin,
                [render_origin.x, render_origin.y, render_origin.z],
            )
        };
        // Precompute inverse(viewProj) once on the CPU so shaders
        // (cluster culling, SSAO) can read it directly from the UBO
        // instead of computing a ~100 ALU-op matrix inverse per invocation.
        let vp_mat = byroredux_core::math::Mat4::from_cols_array(vp);
        let inv_vp = vp_mat.inverse();
        let inv_vp_cols = inv_vp.to_cols_array();
        let inv_vp_arr = [
            [
                inv_vp_cols[0],
                inv_vp_cols[1],
                inv_vp_cols[2],
                inv_vp_cols[3],
            ],
            [
                inv_vp_cols[4],
                inv_vp_cols[5],
                inv_vp_cols[6],
                inv_vp_cols[7],
            ],
            [
                inv_vp_cols[8],
                inv_vp_cols[9],
                inv_vp_cols[10],
                inv_vp_cols[11],
            ],
            [
                inv_vp_cols[12],
                inv_vp_cols[13],
                inv_vp_cols[14],
                inv_vp_cols[15],
            ],
        ];
        // Camera-static detection for progressive temporal accumulation.
        // The view-proj here is jitter-free (TAA sub-pixel jitter is applied
        // later in the vertex shader), so a matrix unchanged frame-to-frame
        // means a parked camera. Computed BEFORE the camera UBO is built so
        // the flag can ride `dof_params.w` into triangle.frag's GI-seed
        // decorrelation, and BEFORE `prev_view_proj` is overwritten below.
        let camera_static = view_proj_is_static(
            vp,
            &self.history.prev_view_proj,
            [
                self.frame_extents.render.width as f32,
                self.frame_extents.render.height as f32,
            ],
        );
        let camera = scene_buffer::GpuCamera {
            view_proj: [
                [vp[0], vp[1], vp[2], vp[3]],
                [vp[4], vp[5], vp[6], vp[7]],
                [vp[8], vp[9], vp[10], vp[11]],
                [vp[12], vp[13], vp[14], vp[15]],
            ],
            prev_view_proj: [
                [pvp[0], pvp[1], pvp[2], pvp[3]],
                [pvp[4], pvp[5], pvp[6], pvp[7]],
                [pvp[8], pvp[9], pvp[10], pvp[11]],
                [pvp[12], pvp[13], pvp[14], pvp[15]],
            ],
            inv_view_proj: inv_vp_arr,
            // w = monotonic frame counter for temporal jitter seed in
            // shadow rays. Masked to the bottom 24 bits before the
            // `u32 → f32` cast so consecutive frames remain
            // distinguishable for the full uptime of the process:
            // f32's mantissa stops resolving ±1 increments above 2^24,
            // so a raw cast at frame 16_777_217 would map to the same
            // `cameraPos.w` as frame 16_777_216 and the RT noise
            // patterns (reservoir streaming, shadow / reflection /
            // refraction jitter, GI hemisphere) would freeze. Wrap at
            // 2^24 instead — the noise pattern repeats every ~3.2 days
            // at 60 FPS (acceptable; TAA accumulation absorbs the
            // discontinuity). See #1161 / REN-D9-NEW-08.
            position: [
                effective_cam_pos[0],
                effective_cam_pos[1],
                effective_cam_pos[2],
                // RLT-REF-013 — the seed offset shifts sampling only.
                super::frame_params::rt_sampling_frame_index(
                    self.frame_counter,
                    self.renderer_config.rt_test_seed_offset,
                ) as f32,
            ],
            flags: [
                rt_flag,
                ambient_color[0],
                ambient_color[1],
                ambient_color[2],
            ],
            screen: [
                self.frame_extents.render.width as f32,
                self.frame_extents.render.height as f32,
                fog_near,
                fog_far,
            ],
            fog: [
                fog_color[0],
                fog_color[1],
                fog_color[2],
                if fog_extinction_per_meter > 0.0 {
                    1.0
                } else {
                    0.0
                }, // fog enabled flag
            ],
            // jitter[2] carries the debug-bypass bitmask for the
            // fragment shader (see `parse_render_debug_flags_env` and
            // `triangle.frag`'s `floatBitsToUint(jitter.z)` branches).
            // Zero-bits → free no-op; non-zero → debug paths active.
            //
            // jitter[3] carries the per-frame `is_exterior` flag
            // (#1125 / REN-D9-NEW-01). 1.0 = exterior cell (real TOD-
            // driven SkyParamsRes loaded), 0.0 = interior cell (or no
            // exterior load yet — `SkyParamsRes` absent so
            // `build_sky_params` returned `SkyParams::default()` with
            // clear-noon-blue zenith). The shader uses this to gate
            // `skyTint`-blended fallbacks in `traceReflection` /
            // refraction miss so sealed interiors don't bleed
            // daylight tint into glass refractions.
            jitter: [
                jx,
                jy,
                // REND-#1451 — OR the runtime legacy-attenuation toggle
                // (console-driven via LightTuning) onto the env-set
                // debug bitmask so both paths reach the shader's
                // `DBG_LEGACY_LIGHT_ATTEN` branch.
                f32::from_bits(
                    self.render_debug_flags
                        | if self.light_atten_legacy {
                            crate::shader_constants::DBG_LEGACY_LIGHT_ATTEN
                        } else {
                            0
                        },
                ),
                if sky_params.is_exterior { 1.0 } else { 0.0 },
            ],
            // #925 / REN-D15-NEW-03 — mirror the composite's
            // `sky_zenith.xyz` here so triangle.frag's window-portal
            // escape transmits a sky tint matching whatever
            // `compute_sky` paints behind the world. Same source of
            // truth → same TOD/weather cross-fade behaviour at no
            // extra upload cost.
            //
            // w = sun_angular_radius (rad). Plumbed from SkyParams so
            // PCSS-lite directional-shadow disk jitter in triangle.frag
            // is tunable per-cell / per-TOD without a shader recompile.
            // See #1023 / REN-D20-NEW-01.
            sky_tint: [
                sky_params.zenith_color[0],
                sky_params.zenith_color[1],
                sky_params.zenith_color[2],
                sky_params.sun_angular_radius,
            ],
            // #3323 — the exterior sky, carried through interior cells so
            // the window-portal escape in `triangle.frag` transmits the
            // live TOD colour instead of `SkyParams::default()`'s
            // clear-noon blue. Deliberately a separate lane from
            // `sky_tint` above: widening `zenith_color` itself on
            // interiors would also move `CompositeParams::sky_zenith`,
            // which is the interior sky leak #2226 removed.
            exterior_sky_tint: [
                sky_params.exterior_zenith_color[0],
                sky_params.exterior_zenith_color[1],
                sky_params.exterior_zenith_color[2],
                // SKYAL — sky-cubemap ready flag. The bake is an optional
                // pass and set 1 / binding 20 is PARTIALLY_BOUND, so
                // `raytrace.glsl` must know whether the descriptor was ever
                // written. Derived from the pipeline's presence rather than
                // from a per-frame signal: `record_bake` runs unconditionally
                // before the geometry pass whenever the pipeline exists, and
                // its own pre-barrier discards from UNDEFINED, so there is no
                // first-frame window where it is present but unbaked.
                if self.post.sky_cube.is_some() {
                    1.0
                } else {
                    0.0
                },
            ],
            // #1210 — sun direction + intensity, plumbed for water.frag's
            // caustic synthesis (shadow ray to sun → refract on miss).
            // SkyParams.sun_direction is already unit-length and in
            // world space. w carries authored intensity so the caustic
            // splat scales with TOD / weather (dawn / dusk = dimmer
            // caustics, noon = peak).
            sun_direction: [
                sky_params.sun_direction[0],
                sky_params.sun_direction[1],
                sky_params.sun_direction[2],
                sky_params.sun_intensity,
            ],
            // x = aperture half-radius (0.0 → pinhole, DOF jitter skipped),
            // y = focal distance.
            // z = REND-#1451 point/spot attenuation knee fraction,
            // consumed by `pointSpotAtten` in triangle.frag (0 → shader
            // default 0.5). Live-tunable via the `light.atten` console
            // command for the controlled bench.
            // w = history mode (`restir_history_mode`): 0 = camera moving,
            // 1 = parked, 2 = parked with an unchanged scene, 3 = parked
            // with static light geometry under intensity flicker (#5369).
            // triangle.frag's GI seed reads `> 0.5` (advance the noise seed
            // every frame when parked, so the dark indirect-lit floor
            // converges ~4× faster — TARGET 1); the ReSTIR direct EMA reads
            // `> 1.5` (#4942 — modes 2 and 3 both qualify).
            dof_params: [
                active_dof.aperture,
                active_dof.focus_dist,
                self.light_atten_knee,
                restir_history_mode(
                    camera_static,
                    self.scene_static_last_build,
                    self.restir_rig_static_last_build,
                ),
            ],
            // #markarth-precision — camera-relative render origin in xyz.
            // Vertex/deferred shaders add this back to recover the absolute
            // world position from the relative `view_proj` space.
            //
            // `w` is NOT padding (REN-LOW L-10 / #2164): it carries the
            // FSR one-frame-reset flag, read by `triangle.frag`'s FSR-reset
            // debug view. Any shader that treats this as a free slot will
            // fight that consumer — same trap as #1928's
            // `VolumetricsParams.render_origin.w`.
            render_origin: [
                render_origin.x,
                render_origin.y,
                render_origin.z,
                if fsr_reset_pending { 1.0 } else { 0.0 },
            ],
            render_debug: [
                self.render_debug_mode.shader_value(),
                self.renderer_config.rt_test_lod_scale_bits.unwrap_or(0),
                // Bit 0 RT-LOD telemetry, bit 1 `--rt-test-no-gi-clamp`
                // (M-LIGHT RLT-GI-006), bit 2 `--rt-test-no-reservoir-clamp`
                // (RLT-SHD-005), bit 3 the frame's static draws include a
                // daylight-backdrop surface (#7963).
                u32::from(self.renderer_config.rt_test_lod_telemetry)
                    | (u32::from(self.renderer_config.rt_test_no_gi_clamp) << 1)
                    | (u32::from(self.renderer_config.rt_test_no_reservoir_clamp) << 2)
                    | (u32::from(sky_params.interior_daylight_backdrop) << 3),
                // Low 16 bits = rain wetness; high 16 bits = snow coverage.
                // The terrain shader decodes this only for exterior LAND
                // surfaces, so the structured debug mode/telemetry lanes
                // remain unchanged.
                pack_weather_surface(
                    sky_params.weather.surface_wetness,
                    sky_params.weather.surface_snow,
                ),
            ],
            // RLT-IBL-006 — the composite's own interior sky mode.
            interior_sky: [super::sky_apertures::interior_sky_mode(sky_params), 0.0, 0.0, 0.0],
        };
        self.rt_flag_last_frame =
            match self
                .scene_buffers
                .upload_camera(&self.device, frame, &camera)
            {
                Ok(()) => rt_flag > 0.5,
                Err(error) => {
                    log::warn!("Failed to upload camera: {error}");
                    false
                }
            };
        // #993 — upload the per-TOD-lerped 6-axis directional ambient
        // cube (Skyrim WTHR.DALC). When the cell carries no DALC
        // (FNV / FO3 / Oblivion), `sky_params.dalc_cube` is `None`;
        // we upload a disabled cube so the fragment shader stays on
        // its AMBIENT_AO_FLOOR fallback path. The `flags.x` field is
        // the runtime gate the shader reads.
        let dalc_gpu = if let Some(cube) = sky_params.dalc_cube {
            super::super::scene_buffer::GpuDalcCube {
                pos_x: [cube.pos_x[0], cube.pos_x[1], cube.pos_x[2], 0.0],
                neg_x: [cube.neg_x[0], cube.neg_x[1], cube.neg_x[2], 0.0],
                pos_y: [cube.pos_y[0], cube.pos_y[1], cube.pos_y[2], 0.0],
                neg_y: [cube.neg_y[0], cube.neg_y[1], cube.neg_y[2], 0.0],
                pos_z: [cube.pos_z[0], cube.pos_z[1], cube.pos_z[2], 0.0],
                neg_z: [cube.neg_z[0], cube.neg_z[1], cube.neg_z[2], 0.0],
                specular_fresnel: [
                    cube.specular[0],
                    cube.specular[1],
                    cube.specular[2],
                    cube.fresnel_power,
                ],
                flags: [1.0, 0.0, 0.0, 0.0],
            }
        } else {
            super::super::scene_buffer::GpuDalcCube::default()
        };
        self.scene_buffers
            .upload_dalc(&self.device, frame, &dalc_gpu)
            .unwrap_or_else(|e| log::warn!("Failed to upload DALC cube: {e}"));
        // `camera_static` was computed above (before the camera UBO was
        // built) so the flag could ride `dof_params.w` into triangle.frag's
        // GI-seed decorrelation; it is reused here for the SVGF / TAA /
        // caustic param uploads. Store this frame's viewProj as next frame's
        // "previous" for motion vectors — together with the origin it was
        // built against, so next frame's upload can origin-correct it
        // (#1489 / REN2-04).
        // #2171 — capture the origin delta BEFORE `prev_render_origin` is
        // overwritten on the next line. The trace below used to subtract
        // the field after the assignment, so it printed exactly zero every
        // frame — actively arguing "no origin crossing happened" on
        // precisely the frames the ghosting investigation was looking at.
        let origin_delta = [
            render_origin.x - self.history.prev_render_origin[0],
            render_origin.y - self.history.prev_render_origin[1],
            render_origin.z - self.history.prev_render_origin[2],
        ];

        self.history.prev_view_proj = *vp;
        self.history.prev_camera_position = camera_pos;
        self.history.prev_render_origin = [render_origin.x, render_origin.y, render_origin.z];
        self.history.prev_cam_forward = active_dof.cam_forward;
        if let Some(filter) = self.post.shadow_filter.as_mut() {
            filter.set_camera_fov_y(active_dof.camera_fov_y);
        }

        // #1874 diagnostic — ghosted diagonal double-image investigation.
        // Cheap, stateless (uses only locals already computed above) trace
        // of the exact values Dim 10 reasoned about statically: the
        // render-origin/view-proj delta this frame carries and whether a
        // discontinuity-recovery window is active. Enable via
        // `RUST_LOG=byroredux_renderer::vulkan::context::draw=trace` to
        // correlate a live repro's cell-transition frame against these
        // numbers instead of guessing from static analysis alone. Safe to
        // leave in — trace level, zero new state, filtered out by default.
        log::trace!(
            "camera frame={} static={} svgf_recovery_frames={} render_origin_delta=({:.3},{:.3},{:.3}) vp_max_abs_delta={:.6}",
            self.frame_counter,
            camera_static,
            self.post_state.svgf_recovery_frames,
            origin_delta[0],
            origin_delta[1],
            origin_delta[2],
            vp_max_abs_delta,
        );

        Ok(CameraAssemblyOutput {
            frame_lights,
            camera_cut,
            camera_static,
            effective_vp,
            pvp,
            inv_vp_arr,
            render_origin,
            previous_camera_position,
            fsr_frame,
        })
    }
}

#[cfg(test)]
mod weather_surface_pack_tests {
    use super::pack_weather_surface;

    #[test]
    fn packs_wetness_low_and_snow_high() {
        let packed = pack_weather_surface(0.5, 1.0);
        assert_eq!(packed & 0xFFFF, 32_768);
        assert_eq!(packed >> 16, 65_535);
    }

    #[test]
    fn clamps_invalid_surface_inputs_to_safe_range() {
        assert_eq!(pack_weather_surface(-1.0, f32::NAN), 0);
        assert_eq!(pack_weather_surface(2.0, f32::INFINITY), 0x0000_FFFF);
    }
}

#[cfg(test)]
mod taa_jitter_gate_tests {
    use super::taa_jitter_gate;

    /// #4513 — raw-output view + TAA mode ⇒ no jitter. `record_taa_pass`
    /// skips the resolve entirely under a raw correctness view, so the
    /// projection must be unjittered too; before this gate the TAA arm
    /// applied Halton jitter to a frame nothing temporally reconstructs,
    /// leaving permanent shimmer on the raw oracles.
    #[test]
    fn raw_output_view_leaves_taa_mode_unjittered() {
        assert!(!taa_jitter_gate(true, false, true));
    }

    /// The pre-existing gates keep their shape: a healthy pipeline jitters,
    /// and a missing or failed one stays unjittered (#1932) regardless of
    /// the debug view.
    #[test]
    fn healthy_taa_jitters_and_missing_or_failed_stays_unjittered() {
        assert!(taa_jitter_gate(true, false, false));
        assert!(!taa_jitter_gate(false, false, false));
        assert!(!taa_jitter_gate(true, true, false));
        assert!(!taa_jitter_gate(true, true, true));
    }

    /// Pins the wiring, not just the predicate: the raw-output policy must
    /// be evaluated inside the TAA arm of the upscaler match and folded
    /// into the `taa_jitter` decision (the call itself needs a live
    /// `VulkanContext`, so this mirrors the source-scan convention of
    /// `draw.rs`'s `is_fsr_dispatch_active_tests`).
    #[test]
    fn taa_arm_feeds_the_raw_output_gate_into_taa_jitter() {
        let src = crate::source_scan::production_text(include_str!(
            "assemble_camera_and_lights.rs"
        ));
        let arm_start = src
            .find("UpscalerMode::Taa => {")
            .expect("the upscaler match must still have a Taa arm");
        let arm_end = src[arm_start..]
            .find("UpscalerMode::Fsr3(_)")
            .map(|rel| arm_start + rel)
            .expect("the Fsr3 arm must follow the Taa arm");
        let arm = &src[arm_start..arm_end];
        let gate = arm
            .find("taa_jitter_gate(")
            .expect("the TAA arm must route its jitter through taa_jitter_gate");
        let call = arm
            .find("taa_jitter(")
            .expect("the TAA arm must still derive its offset from taa_jitter");
        assert!(
            gate < call,
            "the jitter decision (taa_jitter_gate, folding in the raw-output \
             policy) must be made before taa_jitter runs — #3632 fixed the \
             FSR arm's is_fsr_dispatch_active only"
        );
        assert!(
            arm.contains("render_debug_requires_raw_output("),
            "the TAA arm must consult the shared raw-output policy (#4513)"
        );
    }
}

#[cfg(test)]
mod restir_history_mode_tests {
    use super::restir_history_mode;

    /// #4942 — both shader thresholds must read the lane the way they did
    /// before the scene-static bit existed: `> 0.5` (GI seed) is "camera
    /// parked" regardless of the scene; only `> 1.5` (ReSTIR EMA) adds it.
    #[test]
    fn history_mode_keeps_the_camera_threshold_and_adds_the_scene_one() {
        for scene_static in [false, true] {
            for rig_static in [false, true] {
                assert!(restir_history_mode(false, scene_static, rig_static) < 0.5);
                assert!(restir_history_mode(true, scene_static, rig_static) > 0.5);
            }
        }
        assert!(restir_history_mode(true, false, false) < 1.5);
        assert!(restir_history_mode(true, true, false) > 1.5);
        assert!(restir_history_mode(false, true, true) < 1.5, "a moving camera is never scene-static");
    }

    /// #5369 — mode 3: parked with light-rig GEOMETRY static under
    /// intensity flicker. The ReSTIR EMA's deep tail reads `> 1.5`, so a
    /// flickering fire or fluorescent hum no longer pins the 0.1 refresh
    /// floor (the standing penumbra speckle); a genuinely moving light
    /// (rig geometry changed) or occluder still drops back to mode 1.
    #[test]
    fn flicker_only_changes_keep_the_deep_ema_mode() {
        let mode = restir_history_mode(true, false, true);
        assert!(mode > 1.5, "flicker-only keeps the deep direct-light tail");
        assert!(mode < 4.0, "mode stays inside the documented 0..=3 ladder");
        assert_eq!(mode, 3.0);
        // The full-static ladder is unchanged, and full scene-static
        // outranks the rig signal (same deep tail either way).
        assert_eq!(restir_history_mode(true, true, true), 2.0);
        assert_eq!(restir_history_mode(true, false, false), 1.0);
    }
}

#[cfg(test)]
mod view_proj_static_tests {
    use super::view_proj_is_static;
    use crate::vulkan::scene_buffer::snap_render_origin;
    use byroredux_core::ecs::components::Camera;
    use byroredux_core::math::camera::rh::view::look_at_mat4;
    use byroredux_core::math::{Quat, Vec3};

    const HD: [f32; 2] = [1280.0, 720.0];
    const UHD: [f32; 2] = [3840.0, 2160.0];

    /// The Institute's measured matrix (#5370): translation column
    /// `[-4536.442, 879.368, 2114.9124, 2119.8857]`; the standing capsule's
    /// camera Y flickered `364.24606 / .24765 / .24597`, moving `vp[13]`
    /// between `879.368 / 879.37177 / 879.36774`.
    fn institute_vp(y_entry: f32) -> [f32; 16] {
        let mut vp = [0.0f32; 16];
        vp[0] = 1.06;
        vp[5] = 1.88;
        vp[10] = -1.0;
        vp[11] = -1.0;
        vp[12] = -4536.442;
        vp[13] = y_entry;
        vp[14] = 2114.9124;
        vp[15] = 2119.8857;
        vp
    }

    /// The origin-relative view-projection the app uploads for a camera at
    /// absolute `eye` with `yaw` / `pitch` (radians), built the way
    /// `render::camera` builds it: snap the origin, then `proj ·
    /// look_at(eye − origin, …)` with the engine's 5-unit near plane.
    fn camera_vp(eye: Vec3, yaw: f32, pitch: f32) -> [f32; 16] {
        let proj = Camera::new(1.0, 16.0 / 9.0, 5.0, 400_000.0).projection_matrix();
        let rel = eye - snap_render_origin(eye);
        let forward = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch) * -Vec3::Z;
        (proj * look_at_mat4(rel, rel + forward, Vec3::Y)).to_cols_array()
    }

    #[test]
    fn a_capsule_wobble_does_not_defeat_the_parked_camera_flag() {
        for (a, b) in [
            (879.368, 879.37177),
            (879.37177, 879.36774),
            (879.36774, 879.368),
        ] {
            assert!(
                view_proj_is_static(&institute_vp(a), &institute_vp(b), HD),
                "{a} -> {b} is a sub-pixel wobble"
            );
        }
        assert!(view_proj_is_static(
            &institute_vp(879.368),
            &institute_vp(879.368),
            HD
        ));
    }

    /// #5766 — the wobble must read parked wherever the camera stands
    /// relative to the 4096-snapped origin. The old per-entry relative
    /// tolerance cleared the flag for a level camera under ~160 units above
    /// the snapped plane, so these heights (60 and 128) failed it.
    #[test]
    fn the_wobble_reads_parked_at_any_height_above_the_snapped_origin() {
        for height in [60.0, 128.0, 364.0, 4000.0] {
            for pitch in [-0.35, 0.0, 0.35] {
                for extent in [HD, UHD] {
                    let eye = Vec3::new(8192.0 + 1500.0, height, -4096.0 + 2000.0);
                    let wobbled = eye + Vec3::new(0.0, 2.1e-3, 0.0);
                    assert!(
                        view_proj_is_static(
                            &camera_vp(wobbled, 0.7, pitch),
                            &camera_vp(eye, 0.7, pitch),
                            extent,
                        ),
                        "height {height}, pitch {pitch}, extent {extent:?}"
                    );
                }
            }
        }
    }

    /// #5766 — the converse: 2000 units from the origin the old tolerance
    /// let a 0.05-unit step (~1 px at the nearest probe) read parked.
    #[test]
    fn a_small_step_far_from_the_origin_still_clears_it() {
        let eye = Vec3::new(2000.0, 128.0, 300.0);
        for step in [Vec3::X, Vec3::Z, -Vec3::X] {
            assert!(
                !view_proj_is_static(
                    &camera_vp(eye + step * 0.05, 0.0, 0.0),
                    &camera_vp(eye, 0.0, 0.0),
                    HD,
                ),
                "step {step}"
            );
        }
    }

    #[test]
    fn real_motion_still_clears_it() {
        // One pixel of vertical motion at this view is ~2119.9/640 ≈ 3.3 in
        // vp[13]: a thousand times the wobble.
        assert!(!view_proj_is_static(
            &institute_vp(879.368),
            &institute_vp(879.368 + 3.3),
            HD,
        ));
        // A 1e-3 rad turn moves even the centre probe ~0.66 px at 1280
        // wide; a 1e-5 rad drift moves it ~0.007 px.
        let eye = Vec3::new(100.0, 128.0, 100.0);
        let parked = camera_vp(eye, 0.3, 0.0);
        assert!(!view_proj_is_static(
            &camera_vp(eye, 0.3 + 1.0e-3, 0.0),
            &parked,
            HD
        ));
        assert!(view_proj_is_static(
            &camera_vp(eye, 0.3 + 1.0e-5, 0.0),
            &parked,
            HD
        ));
    }

    /// The zeroed first-frame history and a singular matrix are not parked.
    #[test]
    fn degenerate_history_is_not_parked() {
        let vp = camera_vp(Vec3::new(10.0, 128.0, 10.0), 0.0, 0.0);
        assert!(!view_proj_is_static(&vp, &[0.0; 16], HD));
        assert!(!view_proj_is_static(&[0.0; 16], &vp, HD));
    }
}
