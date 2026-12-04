//! Camera view-projection + frustum setup — extracted from
//! `build_render_data` per #1115.
//!
//! Assembles the per-frame camera matrices from the `ActiveCamera`
//! resource + the camera entity's `Camera` and `Transform` components.
//! Falls back to identity matrices when any of those are missing
//! (engine just opened, no active camera, missing components).
//!
//! Also owns the `FrustumPlanes` type — derived from the assembled
//! view-projection matrix and consumed by the static-mesh loop for
//! per-entity sphere-vs-frustum culling.

use byroredux_core::ecs::{ActiveCamera, Camera, Transform, World};
use byroredux_core::math::camera::rh::view::look_at_mat4;
use byroredux_core::math::{Mat4, Vec3, Vec4};

/// 6-plane camera frustum, normalized so a plane-distance comparison
/// against radius is direct. Built by [`assemble_camera`] from the
/// per-frame view-projection.
///
/// Stored unnormalized at extraction; we normalize once at construction
/// so the sphere test can compare directly against the entity's
/// `WorldBound::radius`.
pub(crate) struct FrustumPlanes {
    planes: [Vec4; 6],
}

impl FrustumPlanes {
    pub(crate) fn from_view_proj(m: Mat4) -> Self {
        let r0 = m.row(0);
        let r1 = m.row(1);
        let r2 = m.row(2);
        let r3 = m.row(3);

        let mut planes = [
            r3 + r0, // left
            r3 - r0, // right
            r3 + r1, // bottom
            r3 - r1, // top
            r3 + r2, // near
            r3 - r2, // far
        ];

        for p in &mut planes {
            let len = Vec3::new(p.x, p.y, p.z).length();
            if len > 1e-10 {
                *p /= len;
            }
        }

        Self { planes }
    }

    pub(crate) fn contains_sphere(&self, center: Vec3, radius: f32) -> bool {
        for p in &self.planes {
            let dist = p.x * center.x + p.y * center.y + p.z * center.z + p.w;
            if dist < -radius {
                return false;
            }
        }
        true
    }
}

/// Per-frame camera matrices + culling frustum, ready for the main
/// render loop.
pub(super) struct CameraView {
    /// Column-major flat array for the renderer-side UBO upload.
    pub view_proj: [f32; 16],
    /// 6-plane frustum derived from `view_proj`.
    pub frustum: FrustumPlanes,
    /// Square matrix for shader-side clip-space math (sort_depth,
    /// particle pos_clip, …).
    pub vp_mat: Mat4,
    /// World-space camera position — captured for particle billboard
    /// face-camera rotation.
    pub cam_pos: Vec3,
    /// Camera-relative render origin (#markarth-precision) — cell-grid-
    /// snapped `cam_pos` via `snap_render_origin`. Computed exactly once
    /// here and threaded through `RenderFrameView` / `FrameInputs` to
    /// `context::draw::draw_frame` (#2043 / PERF-D9-04) so the relative
    /// `view_proj` built below and the per-instance model rebasing in
    /// `draw_frame` are guaranteed to agree on the same origin — pre-fix
    /// `draw_frame` independently recomputed this from a separately-
    /// threaded `camera_pos`, an invariant only convention enforced.
    pub render_origin: Vec3,
    /// Camera right vector in world space (unit length).
    pub cam_right: Vec3,
    /// Camera up vector in world space (unit length).
    pub cam_up: Vec3,
    /// Camera forward vector in world space (unit length, points into the scene).
    pub cam_forward: Vec3,
    /// Perspective projection matrix (column-major, Vulkan clip space with Y-flip).
    /// Stored separately so the renderer can apply a DOF-jittered view matrix and
    /// recompute view_proj without re-running the full camera assembly.
    pub proj_mat: Mat4,
    /// Authored perspective parameters. These are kept separately because
    /// recovering a very distant far plane from the f32 projection matrix is
    /// numerically unstable, while temporal upscalers need the exact values.
    pub camera_near: f32,
    pub camera_far: f32,
    pub camera_fov_y: f32,
    /// Lens aperture half-radius (world units). `0.0` = pinhole / DOF disabled.
    pub aperture: f32,
    /// Focal distance (world units). Surfaces at this depth are in sharp focus.
    pub focus_dist: f32,
}

// Cell-grid snap for the camera-relative render origin: the shared
// `RENDER_ORIGIN_SNAP` imported above (#1494 — single source of truth with
// `context::draw::draw_frame`, which must agree on the origin). Keeping the
// origin on the 4096-unit cell grid means it only moves when the camera
// crosses a cell boundary. A crossing does NOT reset TAA/SVGF temporal
// history — the renderer tracks `prev_render_origin` and uploads an
// origin-corrected previous view-projection (`prev_vp · translation(O₂ −
// O₁)`, see `origin_corrected_prev_view_proj` in `vulkan/context/frame_params.rs`),
// so motion vectors stay valid across crossings (#1489 / REN2-04).

/// Assemble the active camera's view-projection matrices + frustum.
///
/// Returns identity matrices and a degenerate frustum when no active
/// camera is set (engine just opened, between cell loads, or missing
/// `Transform` / `Camera` components on the active entity).
pub(super) fn assemble_camera(world: &World, presentation_position: Option<Vec3>) -> CameraView {
    let mut cam_pos = Vec3::ZERO;
    let mut cam_right = Vec3::X;
    let mut cam_up = Vec3::Y;
    let mut cam_forward = -Vec3::Z;
    let mut proj_mat = Mat4::IDENTITY;
    let mut camera_near = 0.0f32;
    let mut camera_far = 0.0f32;
    let mut camera_fov_y = 0.0f32;
    let mut aperture = 0.0f32;
    let mut focus_dist = 20.0f32;
    let mut render_origin = Vec3::ZERO;

    let (view_proj, frustum, vp_mat) = if let Some(active) = world.try_resource::<ActiveCamera>() {
        let cam_entity = active.0;
        drop(active);
        // VATS-PLAY-003 — a staged shot draws from its own pose and lens; the camera entity stays at the eye.
        let shot = world.try_resource::<crate::components::VatsCameraRig>().and_then(|rig| rig.pose);

        let cam_q = world.query::<Camera>();
        let transform_q = world.query::<Transform>();

        // Absolute view-projection (full-magnitude camera translation).
        // Consumed by the CPU-side frustum cull + sort-depth, which compare
        // against ABSOLUTE world positions (`WorldBound.center`), so this
        // must stay absolute — only the GPU-uploaded matrix goes relative.
        let vp_abs = match (cam_q, transform_q) {
            (Some(cq), Some(tq)) => {
                let cam = cq.get(cam_entity);
                let t = tq.get(cam_entity);
                match (cam, t) {
                    (Some(c), Some(t)) => {
                        let c = shot.map_or(*c, |shot| Camera { fov_y: shot.fov_y, ..*c });
                        cam_pos = shot.map_or(presentation_position.unwrap_or(t.translation), |shot| shot.position);
                        // Extract world-space basis from the Transform rotation.
                        // Camera local axes: X=right, Y=up, -Z=forward (look direction).
                        let rot = shot.map_or(t.rotation, |shot| shot.rotation);
                        cam_right = rot * Vec3::X;
                        cam_up = rot * Vec3::Y;
                        cam_forward = rot * (-Vec3::Z);
                        proj_mat = c.projection_matrix();
                        camera_near = c.near;
                        camera_far = c.far;
                        camera_fov_y = c.fov_y;
                        aperture = c.aperture;
                        focus_dist = c.focus_dist;
                        let render_pose = Transform {
                            translation: cam_pos,
                            rotation: rot,
                            ..*t
                        };
                        proj_mat * Camera::view_matrix(&render_pose)
                    }
                    _ => Mat4::IDENTITY,
                }
            }
            _ => Mat4::IDENTITY,
        };
        // Camera-relative view-projection (#markarth-precision): snap the
        // origin to the cell grid and rebuild the view with the camera near 0,
        // so the GPU clip-space f32 math avoids the precision cliff at large
        // worldspace offsets (Markarth at world X ≈ -176000, where f32 carries
        // only ~0.015-unit precision → fine carved detail collapses to spikes).
        // This matrix is uploaded to `GpuCamera.view_proj`; per-instance model
        // translations are rebased by the same origin in `draw_frame`, and the
        // vertex shader reconstructs absolute world position as
        // `worldPos_rel + render_origin`.
        let o = byroredux_renderer::vulkan::scene_buffer::snap_render_origin(cam_pos);
        render_origin = o;
        let eye_rel = cam_pos - o;
        let vp_rel = proj_mat * look_at_mat4(eye_rel, eye_rel + cam_forward, cam_up);
        let frustum = FrustumPlanes::from_view_proj(vp_abs);
        (vp_rel.to_cols_array(), frustum, vp_abs)
    } else {
        (
            Mat4::IDENTITY.to_cols_array(),
            FrustumPlanes::from_view_proj(Mat4::IDENTITY),
            Mat4::IDENTITY,
        )
    };
    CameraView {
        view_proj,
        frustum,
        vp_mat,
        cam_pos,
        render_origin,
        cam_right,
        cam_up,
        cam_forward,
        proj_mat,
        camera_near,
        camera_far,
        camera_fov_y,
        aperture,
        focus_dist,
    }
}

/// Pixels one world unit spans at unit depth, for a viewport `height` pixels
/// tall with vertical field of view `fov_y` (radians): `height / (2 tan(fov_y/2))`.
/// A length `l` at depth `d` projects to `l · this / d` pixels. Shared by the
/// texture streamer's mip footprint (swapchain extent) and the TSD patch level
/// rule (render extent, §7.3), so the projection is written once.
pub(crate) fn px_per_unit_at_unit_depth(height: u32, fov_y: f32) -> f32 {
    height as f32 * 0.5 / (fov_y * 0.5).tan().max(1.0e-4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_renderer::vulkan::scene_buffer::{RENDER_ORIGIN_SNAP, snap_render_origin};

    /// VATS-PLAY-003 — a staged shot is what is drawn, and the camera entity is left at the eye.
    #[test]
    fn a_staged_vats_shot_draws_from_its_own_pose_and_lens() {
        let mut world = World::new();
        let entity = world.spawn();
        world.insert(entity, Camera::default());
        world.insert(entity, Transform::from_translation(Vec3::ZERO));
        world.insert_resource(ActiveCamera(entity));
        let pose = crate::components::VatsCameraPose {
            position: Vec3::new(10.0, 20.0, 30.0),
            rotation: byroredux_core::math::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            fov_y: 0.5,
        };
        world.insert_resource(crate::components::VatsCameraRig { pose: Some(pose), shot: None });
        let view = assemble_camera(&world, Some(Vec3::splat(999.0)));
        assert_eq!((view.cam_pos, view.camera_fov_y), (pose.position, 0.5));
        assert!(view.cam_forward.abs_diff_eq(Vec3::NEG_X, 1.0e-5));
        assert_eq!(world.get::<Transform>(entity).unwrap().translation, Vec3::ZERO);

        world.resource_mut::<crate::components::VatsCameraRig>().pose = None;
        let view = assemble_camera(&world, None);
        assert_eq!((view.cam_pos, view.camera_fov_y), (Vec3::ZERO, Camera::default().fov_y));
    }

    #[test]
    fn presentation_position_drives_culling_and_render_origin_without_writing_the_world() {
        let mut world = World::new();
        let entity = world.spawn();
        let camera = Camera::default();
        let translation = Vec3::X * (RENDER_ORIGIN_SNAP + 1.0);
        let presentation = translation - Vec3::X * 2.0;
        world.insert(entity, camera);
        world.insert(entity, Transform::from_translation(translation));
        world.insert_resource(ActiveCamera(entity));

        let view = assemble_camera(&world, Some(presentation));
        let origin = snap_render_origin(presentation);
        assert_eq!(view.cam_pos, presentation);
        assert_eq!(view.render_origin, origin);
        assert_ne!(view.render_origin, snap_render_origin(translation));
        let camera = world.get::<Camera>(entity).unwrap();
        let projection = camera.projection_matrix();
        assert_eq!(
            view.vp_mat,
            projection * Camera::view_matrix(&Transform::from_translation(presentation)),
        );
        assert_eq!(
            view.view_proj,
            (projection * Camera::view_matrix(&Transform::from_translation(presentation - origin)))
                .to_cols_array(),
        );
        assert_eq!(
            world.get::<Transform>(entity).unwrap().translation,
            translation
        );
    }
}
