//! The receding-plane lab (RCG-VAL-005): a reproducible, game-data-free exterior whose only
//! content is a flat Lambertian ground plane running from the camera's near clamp to the far plane,
//! under the engine's procedural-fallback sky and one fixed sun. Activated with `--recede-lab`
//! (handled in [`crate::scene::setup_scene`]).
//!
//! It exists to measure two things the radiance cache's level of detail owes the owner:
//!
//! - RCG-LOD-002: a receding flat receiver must show no luminance step across a cache level boundary,
//!   so the capture must hold nothing that changes the plane's brightness but distance;
//! - RCG-PERF-004: the traced-share cost per eligible pixel must be flat across distance, so the
//!   pixels must be one material from the foot of the frame to the horizon.
//!
//! The camera stands at eye height over the plane's centre and looks along `-Z` at the horizon, so
//! the plane fills the lower half of the frame and a pixel's world footprint grows from centimetres at
//! the bottom edge to kilometres at the horizon. The sun stands to the side (`+X`), so every point of
//! the plane is lit at the same angle and nothing casts a shadow onto it: a brightness change along
//! the view is the sky and indirect term and the cache's level scheme, not the lab. (With the canopy
//! below, the strips shade the plane in stripes that run along the view, so the shadow is still
//! constant along it.)
//!
//! The plane alone never reaches the radiance cache: the main pass looks the cache up at the first
//! surface a bounce path shades, and a bounce off a flat plane under open sky finds none (the cache
//! resolves 657 of 459,520 fragments at 5 m eye height). `--recede-lab-canopy` therefore adds a canopy
//! of thin strips above the plane for RCG-LOD-002, so about half of each plane pixel's bounce paths
//! hit a surface at about the pixel's own camera distance (see [`CANOPY_HEIGHT_M`]). It is a variant:
//! without it the lab is the plane alone, which RCG-PERF-004's flatness figure was measured on. No local light is
//! installed and the weather system rewrites the exterior environment every frame, so the lab sets
//! no medium of its own (the same choice as the shaft lab).
use super::*;
use byroredux_core::ecs::components::DEFAULT_RENDER_DISTANCE;

/// Sun elevation of the lab, degrees. High enough that the plane is well lit and the sun's angle on
/// it is the same everywhere; low enough that the sky term is not the whole signal.
pub(crate) const RECEDE_LAB_SUN_ELEVATION_DEG: f32 = 35.0;
/// Camera eye height over the plane, metres.
pub(crate) const RECEDE_LAB_EYE_HEIGHT_M: f32 = 1.7;
/// How far ahead the camera looks, metres. Far enough that the view is level.
const LOOK_AHEAD_M: f32 = 1000.0;
/// Thickness of the plane's slab, metres. The plane's top face sits at `y = 0`.
const PLANE_HALF_THICKNESS_M: f32 = 0.05;
const GROUND_COLOR: [f32; 3] = [0.5, 0.5, 0.5];

/// Underside height of the canopy strips over the plane, metres. Above the eye (1.7 m), so the view
/// along the plane passes under them, and low enough that a bounce path's first hit lies within a few
/// metres of the plane pixel's own camera distance, which is what sets the cache level of the lookup.
pub(crate) const CANOPY_HEIGHT_M: f32 = 4.0;
/// Strip width across the view, metres.
pub(crate) const CANOPY_STRIP_WIDTH_M: f32 = 3.0;
/// Centre-to-centre spacing of the strips across the view, metres: half the plane under a strip.
pub(crate) const CANOPY_PITCH_M: f32 = 6.0;
/// Strip thickness, metres.
const CANOPY_STRIP_THICKNESS_M: f32 = 0.1;
/// Strips are laid at `±CANOPY_STRIPS_EACH_SIDE` gaps either side of the centre line: 33 strips of
/// 6 m reach 198 m across, wider than the central columns see at 320 m, the farthest boundary measured.
const CANOPY_STRIPS_EACH_SIDE: i32 = 33;
/// Strip length along the view, metres, starting 50 m behind the camera: 500 m, past the level-3
/// boundary (22,400 world units, 320 m).
const CANOPY_LENGTH_M: f32 = 500.0;
const CANOPY_BEHIND_CAMERA_M: f32 = 50.0;

/// `--recede-lab-canopy`. Exact match only, and only read together with `--recede-lab`.
pub(crate) fn recede_lab_canopy_mode(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--recede-lab-canopy")
}

/// Across-the-view centres of the canopy strips, metres: offset by half a pitch so the camera, on the
/// centre line, stands under a gap and not under a strip.
pub(crate) fn canopy_strip_centers_m() -> Vec<f32> {
    (-CANOPY_STRIPS_EACH_SIDE..CANOPY_STRIPS_EACH_SIDE)
        .map(|k| (k as f32 + 0.5) * CANOPY_PITCH_M)
        .collect()
}

/// `--recede-lab`. Exact match only, so `--recede-lab-extra` selects nothing.
pub(crate) fn recede_lab_mode(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--recede-lab")
}

/// The unit direction TO the sun in the engine's Y-up convention: elevation
/// [`RECEDE_LAB_SUN_ELEVATION_DEG`], toward `+X`, so it is perpendicular to the view direction.
pub(crate) fn recede_lab_sun_direction() -> [f32; 3] {
    let elevation = RECEDE_LAB_SUN_ELEVATION_DEG.to_radians();
    [elevation.cos(), elevation.sin(), 0.0]
}

/// Half-extent of the plane in world units, in both horizontal directions: the camera's far plane
/// ([`DEFAULT_RENDER_DISTANCE`]), so the plane reaches the horizon along every view ray.
pub(crate) fn recede_lab_half_extent() -> f32 {
    DEFAULT_RENDER_DISTANCE
}

pub(crate) fn setup_recede_lab_scene(
    world: &mut World,
    ctx: &mut VulkanContext,
    canopy: bool,
) -> (Vec3, Vec3) {
    use crate::fog::WORLD_UNITS_PER_METER as UPM;
    install_cornell_lighting(world, true);
    let sun = recede_lab_sun_direction();
    {
        let mut cell = world.resource_mut::<CellLightingRes>();
        cell.is_interior = false;
        cell.directional_dir = sun;
    }
    world.resource_mut::<crate::components::SkyParamsRes>().sun_direction = sun;

    let neutral = TextureHandle(ctx.texture_registry.neutral_fallback());
    let mut builder = MeshBuilder::new(ctx);
    let half_extent = recede_lab_half_extent();
    // One upload per entity: unload releases one mesh reference per holder.
    let mesh = builder.box_mesh([half_extent, PLANE_HALF_THICKNESS_M * UPM, half_extent]);
    spawn_object(
        world,
        mesh,
        neutral,
        Vec3::new(0.0, -PLANE_HALF_THICKNESS_M * UPM, 0.0),
        Quat::IDENTITY,
        matte(GROUND_COLOR),
        "recede_plane",
    );
    if canopy {
        // The strips run along the view (-Z) and the sun stands to the side (+X), so each strip's
        // shadow on the plane is the same at every distance: nothing the plane shows along the view
        // comes from the canopy's shadows, only from what the cache is asked about its underside.
        let strip_half = [
            CANOPY_STRIP_WIDTH_M * 0.5 * UPM,
            CANOPY_STRIP_THICKNESS_M * 0.5 * UPM,
            CANOPY_LENGTH_M * 0.5 * UPM,
        ];
        let y = (CANOPY_HEIGHT_M + CANOPY_STRIP_THICKNESS_M * 0.5) * UPM;
        let z = (CANOPY_BEHIND_CAMERA_M - CANOPY_LENGTH_M * 0.5) * UPM;
        for x_m in canopy_strip_centers_m() {
            let strip = builder.box_mesh(strip_half);
            spawn_object(
                world,
                strip,
                neutral,
                Vec3::new(x_m * UPM, y, z),
                Quat::IDENTITY,
                matte(GROUND_COLOR),
                "recede_canopy_strip",
            );
        }
    }
    builder.finish();

    (
        Vec3::new(0.0, RECEDE_LAB_EYE_HEIGHT_M * UPM, 0.0),
        Vec3::new(0.0, RECEDE_LAB_EYE_HEIGHT_M * UPM, -LOOK_AHEAD_M * UPM),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_flag_is_an_exact_match() {
        assert!(recede_lab_mode(&args(&["--recede-lab"])));
        assert!(recede_lab_mode(&args(&["--bench-frames", "60", "--recede-lab"])));
        assert!(!recede_lab_mode(&args(&["--recede-lab-extra"])));
        assert!(!recede_lab_mode(&args(&["--shaft-lab"])));
        assert!(!recede_lab_mode(&args(&[])));
    }

    #[test]
    fn the_canopy_flag_is_an_exact_match_and_not_the_lab_flag() {
        assert!(recede_lab_canopy_mode(&args(&["--recede-lab", "--recede-lab-canopy"])));
        assert!(!recede_lab_canopy_mode(&args(&["--recede-lab"])));
        assert!(!recede_lab_canopy_mode(&args(&["--recede-lab-canopy-extra"])));
        // The canopy flag does not select the lab: only `--recede-lab` does.
        assert!(!recede_lab_mode(&args(&["--recede-lab-canopy"])));
    }

    #[test]
    fn the_canopy_leaves_the_camera_a_gap_and_covers_half_the_plane() {
        let centers = canopy_strip_centers_m();
        assert_eq!(centers.len(), 2 * CANOPY_STRIPS_EACH_SIDE as usize);
        // The camera stands on x = 0: no strip overhead, and the nearest strips are half a pitch away.
        let nearest = centers.iter().map(|c| c.abs()).fold(f32::MAX, f32::min);
        assert!((nearest - CANOPY_PITCH_M * 0.5).abs() < 1e-4);
        assert!(nearest - CANOPY_STRIP_WIDTH_M * 0.5 > 0.0);
        // Symmetric about the centre line, one pitch apart.
        let (first, last) = (centers[0], *centers.last().unwrap());
        assert!((first + last).abs() < 1e-4);
        assert!(centers.windows(2).all(|w| (w[1] - w[0] - CANOPY_PITCH_M).abs() < 1e-4));
        // Half the plane under strips.
        assert!((CANOPY_STRIP_WIDTH_M / CANOPY_PITCH_M - 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_canopy_is_above_the_eye_and_reaches_past_the_farthest_boundary() {
        const { assert!(CANOPY_HEIGHT_M > RECEDE_LAB_EYE_HEIGHT_M) };
        // Level 3 starts 22,400 world units from the camera (350 * 4^3), 320 m at 70 units per metre.
        let level_3_start_m = 22_400.0 / crate::fog::WORLD_UNITS_PER_METER;
        assert!(CANOPY_LENGTH_M - CANOPY_BEHIND_CAMERA_M > level_3_start_m);
        // Wider than the central half of the frame sees at that distance (about 0.32 per metre).
        let across_m = CANOPY_STRIPS_EACH_SIDE as f32 * CANOPY_PITCH_M;
        assert!(across_m > 0.32 * level_3_start_m);
    }

    #[test]
    fn the_sun_is_a_unit_vector_perpendicular_to_the_view() {
        let [x, y, z] = recede_lab_sun_direction();
        assert!((x * x + y * y + z * z - 1.0).abs() < 1e-6);
        // The camera looks along -Z: no component of the sun along the view, so every point of the
        // plane is lit at the same angle.
        assert_eq!(z, 0.0);
        assert!(x > 0.0 && y > 0.0);
        assert!((y.asin().to_degrees() - RECEDE_LAB_SUN_ELEVATION_DEG).abs() < 1e-3);
    }

    #[test]
    fn the_plane_reaches_the_far_plane_in_every_direction() {
        assert_eq!(recede_lab_half_extent(), DEFAULT_RENDER_DISTANCE);
    }
}
