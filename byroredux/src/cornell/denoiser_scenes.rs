//! Seeded procedural scene set for the neural denoiser measurement
//! (NDN-DATA-004). Engine-owned primitives, generated from a seed, beside
//! the Cornell showcase. Every seed produces a deterministic scene so the
//! same capture can be regenerated bit-for-bit (NDN-DATA-003).
//!
//! Scene family:
//!   * `cornell_demo` (seed 0) — the held-out scene (NDN-DATA-013): never
//!     used for training, scored only by A4.
//!   * seeds 1..=4 — training scenes sharing the same room recipe with
//!     different object placement, light intensity, cut-out pattern and
//!     wall colouring.
//!
//! Each scene covers the five NDN-DATA-004 categories: thin geometry,
//! high-contrast emitters, coloured inter-reflection, alpha-tested
//! cut-outs and large flat walls (the Dugout Inn stain case).

use super::builders::{emissive, matte, spawn_object, spawn_point_light, MeshBuilder};
use super::reference::cutout_pixels;
use super::*;
use byroredux_core::ecs::{LightSource, Material, TextureHandle, Transform, GlobalTransform};
use byroredux_core::math::{Quat, Vec3};
use byroredux_renderer::VulkanContext;
use crate::components::MaterialTextureHandles;

/// Seed designated as held out (NDN-DATA-013): scored by A4, never used
/// as a training pair.
pub(crate) const HELD_OUT_SEED: u32 = 0;

/// Room scale in metres, matching the reference rungs' convention.
const M: f32 = byroredux_core::lighting::BETHESDA_UNITS_PER_METER;
/// Room half-extent: 4 m across, 3 m tall.
const ROOM_HALF: f32 = 4.0 * M;
const ROOM_HEIGHT: f32 = 3.0 * M;
/// Wall slab thickness.
const WALL_T: f32 = 0.05 * M;

/// Simple xorshift32 RNG: deterministic, small, no external crate.
#[derive(Clone, Copy)]
struct SeedRng(u32);

impl SeedRng {
    fn new(seed: u32) -> Self {
        // Avoid the degenerate state 0.
        Self(seed.max(1))
    }
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Uniform f32 in [0, 1).
    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / 16777216.0
    }
    /// Uniform f32 in [lo, hi].
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + self.unit() * (hi - lo)
    }
}

/// One generated scene: the room plus probes, plus the camera pose.
pub(crate) struct DenoiserScene {
    /// Camera position for the bench harness.
    pub camera_pos: Vec3,
    pub camera_target: Vec3,
    /// Human-readable name for metadata / reporting.
    pub name: String,
}

/// Generate a denoiser measurement scene from `seed`. Deterministic for
/// every seed: same seed → same scene, bit-for-bit.
pub(crate) fn setup_denoiser_scene(
    world: &mut World,
    ctx: &mut VulkanContext,
    seed: u32,
) -> DenoiserScene {
    let mut rng = SeedRng::new(seed);
    let held_out = seed == HELD_OUT_SEED;

    // ── Environment: no sky, no directional light, fog pushed out of range ──
    world.insert_resource(CellLightingRes::bare(
        [0.03, 0.03, 0.03],
        [0.0; 3],
        [0.0, -1.0, 0.0],
        true,
        [0.0; 3],
        100_000.0,
        1_000_000.0,
    ));

    let neutral = TextureHandle(ctx.texture_registry.neutral_fallback());
    let mut builder = MeshBuilder::new(ctx);

    // ── Room shell: large flat walls (Dugout Inn stain case) ──
    let cy = ROOM_HEIGHT * 0.5;
    let floor = builder.box_mesh([ROOM_HALF, WALL_T, ROOM_HALF]);
    let ceiling = builder.box_mesh([ROOM_HALF, WALL_T, ROOM_HALF]);
    let back_wall = builder.box_mesh([ROOM_HALF, cy, WALL_T]);
    let side_wall = builder.box_mesh([WALL_T, cy, ROOM_HALF]);

    // Coloured walls for coloured inter-reflection. The held-out scene uses
    // saturated complementary colours; training scenes use a seeded pastel
    // palette so the set varies without being adversarial.
    let (left_color, right_color, floor_color) = if held_out {
        ([0.8, 0.1, 0.1], [0.1, 0.1, 0.8], [0.7, 0.7, 0.7])
    } else {
        (
            [rng.range(0.2, 0.7), rng.range(0.1, 0.4), rng.range(0.1, 0.4)],
            [
                rng.range(0.1, 0.4),
                rng.range(0.1, 0.4),
                rng.range(0.2, 0.7),
            ],
            [rng.range(0.5, 0.8); 3],
        )
    };

    let walls: &[(MeshHandle, Vec3, [f32; 3], &str)] = &[
        (floor, Vec3::new(0.0, -WALL_T, 0.0), floor_color, "floor"),
        (ceiling, Vec3::new(0.0, ROOM_HEIGHT + WALL_T, 0.0), [0.75; 3], "ceiling"),
        (
            back_wall,
            Vec3::new(0.0, cy, -ROOM_HALF - WALL_T),
            [0.75; 3],
            "back_wall",
        ),
        (
            side_wall,
            Vec3::new(-ROOM_HALF - WALL_T, cy, 0.0),
            left_color,
            "left_wall",
        ),
        (
            side_wall,
            Vec3::new(ROOM_HALF + WALL_T, cy, 0.0),
            right_color,
            "right_wall",
        ),
    ];
    for &(mesh, pos, color, name) in walls {
        spawn_object(
            world, mesh, neutral, pos, Quat::IDENTITY, matte(color), name,
        );
    }

    // ── High-contrast emitters ──
    // A bright ceiling panel + a small intense point light. Held out uses a
    // fixed extreme intensity; training scenes vary it with the seed.
    let panel = builder.box_mesh([1.0, 0.02, 1.0]);
    let panel_mult = if held_out { 12.0 } else { rng.range(4.0, 10.0) };
    spawn_object(
        world, panel, neutral,
        Vec3::new(0.0, ROOM_HEIGHT - 0.03, 0.0), Quat::IDENTITY,
        emissive([1.0, 0.95, 0.9], panel_mult), "ceiling_panel",
    );
    spawn_point_light(
        world,
        Vec3::new(0.0, ROOM_HEIGHT - 0.4, 0.0),
        35.0,
        if held_out { [2.0, 1.8, 1.6] } else { [1.6, 1.55, 1.45] },
        "ceiling_light",
    );
    // A second, coloured emitter for inter-reflection testing.
    let emit_pos = Vec3::new(
        rng.range(-2.0, 2.0) * M,
        rng.range(0.8, 1.6) * M,
        rng.range(-2.0, -0.5) * M,
    );
    let emit_color = if held_out {
        [1.0, 0.3, 0.1]
    } else {
        [
            rng.range(0.5, 1.0),
            rng.range(0.1, 0.5),
            rng.range(0.05, 0.3),
        ]
    };
    spawn_point_light(
        world, emit_pos, 20.0, emit_color, "accent_light",
    );

    // ── Thin geometry: a tall thin block + a thin rod ──
    let thin_block = builder.box_mesh([0.04 * M, 1.2 * M, 0.04 * M]);
    spawn_object(
        world, thin_block, neutral,
        Vec3::new(-1.2 * M, 0.6 * M, -0.8 * M), Quat::IDENTITY,
        matte([0.85; 3]), "thin_block",
    );
    let thin_rod = builder.box_mesh([0.02 * M, 0.02 * M, 0.8 * M]);
    spawn_object(
        world, thin_rod, neutral,
        Vec3::new(1.0 * M, 0.05 * M, 0.5 * M), Quat::IDENTITY,
        matte([0.85; 3]), "thin_rod",
    );

    // ── Alpha-tested cut-outs ──
    // A vertical panel with alpha slots (like a slatted window / security grille).
    let cutout_size = 32u32;
    let cutout_tex = builder.register_normal_map(
        cutout_size, cutout_size, cutout_pixels(cutout_size),
    );
    let cutout_panel = builder.box_mesh([1.6 * M, 0.02 * M, 1.0 * M]);
    let cutout_entity = spawn_object(
        world, cutout_panel, neutral,
        Vec3::new(0.0, 1.4 * M, 1.5 * M), Quat::IDENTITY,
        matte([0.9; 3]), "cutout_panel",
    );
    world.insert(
        cutout_entity,
        MaterialTextureHandles {
            textures: byroredux_nif::import::MaterialTextureSet {
                normal: cutout_tex,
                ..Default::default()
            },
            normal_has_alpha: false,
            tint_has_alpha: false,
            parallax_height_scale: byroredux_core::ecs::components::material::DEFAULT_PARALLAX_HEIGHT_SCALE,
            parallax_max_passes: byroredux_core::ecs::components::material::DEFAULT_PARALLAX_MAX_PASSES,
        },
    );

    // ── A matte sphere for soft contact shadows / GI bleed ──
    let sphere = builder.sphere(0.5 * M);
    spawn_object(
        world, sphere, neutral,
        Vec3::new(1.4 * M, 0.5 * M, -1.2 * M), Quat::IDENTITY,
        matte([0.8; 3]), "matte_sphere",
    );

    builder.finish();

    // Camera: outside the open front (+Z), looking at the room center.
    let target = Vec3::new(0.0, ROOM_HEIGHT * 0.45, 0.0);
    let pos = Vec3::new(0.0, ROOM_HEIGHT * 0.55, ROOM_HALF + 7.0);
    let name = if held_out {
        "denoiser_held_out".to_owned()
    } else {
        format!("denoiser_train_{seed}")
    };
    DenoiserScene {
        camera_pos: pos,
        camera_target: target,
        name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Determinism: same seed produces the same RNG sequence.
    #[test]
    fn denoiser_scene_rng_is_deterministic_per_seed() {
        let mut a = SeedRng::new(42);
        let mut b = SeedRng::new(42);
        for _ in 0..100 {
            assert_eq!(a.next(), b.next());
            assert_eq!(a.unit(), b.unit());
            assert_eq!(a.range(-1.0, 1.0), b.range(-1.0, 1.0));
        }
        // Different seeds → different sequences (overwhelmingly likely).
        let mut c = SeedRng::new(43);
        let mut differed = false;
        for _ in 0..64 {
            if a.next() != c.next() {
                differed = true;
                break;
            }
        }
        assert!(differed, "seeds 42 and 43 should produce different streams");
    }

    /// Seed 0 is the held-out scene.
    #[test]
    fn held_out_seed_is_zero() {
        assert_eq!(HELD_OUT_SEED, 0);
    }

    /// `unit()` stays in [0, 1).
    #[test]
    fn unit_stays_in_unit_interval() {
        let mut rng = SeedRng::new(7);
        for _ in 0..1000 {
            let v = rng.unit();
            assert!(v >= 0.0 && v < 1.0, "unit() = {v}");
        }
    }

    /// `range()` stays within [lo, hi].
    #[test]
    fn range_stays_in_bounds() {
        let mut rng = SeedRng::new(11);
        for _ in 0..1000 {
            let v = rng.range(-3.5, 2.25);
            assert!(v >= -3.5 && v <= 2.25, "range() = {v}");
        }
    }
}
