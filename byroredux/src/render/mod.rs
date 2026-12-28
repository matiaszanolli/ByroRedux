//! Per-frame render data collection from ECS queries.

use byroredux_core::ecs::{
    resources::SkinSlotPool, ActiveCamera, EntityId, Material, ParticleEmitter, Transform, World,
};
use byroredux_core::math::Vec3;
use byroredux_physics::PhysicsWorld;
use byroredux_renderer::vulkan::context::DrawCommand;
use byroredux_renderer::vulkan::water::WaterDrawCommand;
use byroredux_renderer::{MaterialTable, SkyParams};
use rayon::slice::ParallelSliceMut;
use rustc_hash::FxHashMap;

use crate::components::CellLightingRes;

static FRAME_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Interior ground probes stay local to avoid finding unrelated distant floors.
const FOG_HEIGHT_REFERENCE_RAY_MAX_DISTANCE: f32 = 4096.0;

/// Outdoors, a fly camera can be far above terrain. Search to the camera's
/// normal far plane so the reference does not jump to eye height merely
/// because the ground is farther away than an indoor floor probe.
const EXTERIOR_FOG_HEIGHT_REFERENCE_RAY_MAX_DISTANCE: f32 =
    byroredux_core::ecs::components::camera::DEFAULT_RENDER_DISTANCE;

/// #5158 — scale applied to an interior's authored XCLL ambient before it
/// reaches the scene UBO. Pass-through strength lifts every unlit surface
/// equally, which the auto-exposure meter then normalizes into a uniformly
/// bright, bleached room (measured on the FNV Prospector Saloon: the frame
/// metered ~5× brighter than the same pipeline's exterior operating point,
/// with the fixed-sweep "correct look" sitting 2+ stops below auto). Halving
/// the flat fill keeps the room's light balance on the key lights and the
/// path-traced GI instead — unlit corners read dark, the way the authored
/// space looks in-game. Exteriors (weather-driven ambient) and Skyrim
/// interiors (DALC cube) do not pass through this scale.
const INTERIOR_AMBIENT_SCALE: f32 = 0.5;

/// Cached answer for [`scene_has_effect_soft_material`], keyed on the
/// structural generations of the two storages it scans.
///
/// #3836 — the scan is O(all `Material`) + O(all `ParticleEmitter`) and
/// `.any()` short-circuits on the first match, so the *common* case (a scene
/// with none) is the expensive one: it walks the full set every frame to
/// conclude `false`. The answer only changes when content loads or unloads.
///
/// **The generation key alone is not sufficient**, which is why this is a
/// resource with an explicit [`Self::invalidate`] rather than a private local.
/// `structural_generation()` moves on add/remove, not on in-place mutation, and
/// the `mat.set <id> material_flags <u32>` console command writes
/// `Material::effect_shader_flags` directly (`commands/scene.rs`). That site
/// calls `invalidate()`; any future in-place writer of this field must too.
#[derive(Default)]
pub struct SceneEffectSoftCache {
    key: Option<(u64, u64)>,
    value: bool,
}

impl byroredux_core::ecs::Resource for SceneEffectSoftCache {}

impl SceneEffectSoftCache {
    /// Drop the cached answer. Call after mutating `effect_shader_flags` (or
    /// a `ParticleEmitter`'s) without adding or removing a component.
    pub fn invalidate(&mut self) {
        self.key = None;
    }
}

/// Scene-level feature bit for the soft-particle depth-history copy.
///
/// This intentionally inspects loaded ECS material sources rather than the
/// frustum-filtered draw list. A material can be newly visible on this frame,
/// while its owning entity or emitter was already loaded before collection;
/// using the scene state lets the copy gate be decided without making the
/// post-geometry call site rediscover features from draw commands. Particle
/// emitters are included because their authored BGEM flags are the material
/// source for particle `DrawCommand`s.
///
/// Answered from [`SceneEffectSoftCache`] when the scene is structurally
/// unchanged (#3836); [`scene_has_effect_soft_material_uncached`] is the scan.
fn scene_has_effect_soft_material(world: &World) -> bool {
    // Each storage/resource lock is taken and released in its own scope so
    // this never holds a storage read lock while acquiring the resource.
    let key = {
        let materials = world
            .query::<Material>()
            .map(|q| q.storage().structural_generation())
            .unwrap_or(0);
        let emitters = world
            .query::<ParticleEmitter>()
            .map(|q| q.storage().structural_generation())
            .unwrap_or(0);
        (materials, emitters)
    };

    if let Some(cache) = world.try_resource::<SceneEffectSoftCache>()
        && cache.key == Some(key) {
            return cache.value;
        }

    let value = scene_has_effect_soft_material_uncached(world);

    // Absent resource (tests, `--cmd` worlds) simply means no caching — the
    // recomputed value above is still correct.
    if let Some(mut cache) = world.try_resource_mut::<SceneEffectSoftCache>() {
        cache.key = Some(key);
        cache.value = value;
    }
    value
}

fn scene_has_effect_soft_material_uncached(world: &World) -> bool {
    let mesh_materials_have_soft_effect = world.query::<Material>().is_some_and(|materials| {
        materials.iter().any(|(_, material)| {
            material.effect_shader_flags
                & byroredux_renderer::vulkan::material::material_flag::EFFECT_SOFT
                != 0
        })
    });
    if mesh_materials_have_soft_effect {
        return true;
    }

    world.query::<ParticleEmitter>().is_some_and(|emitters| {
        emitters.iter().any(|(_, emitter)| {
            emitter.effect_shader_flags
                & byroredux_renderer::vulkan::material::material_flag::EFFECT_SOFT
                != 0
        })
    })
}

#[cfg(test)]
mod scene_effect_feature_tests {
    use super::scene_has_effect_soft_material;
    use byroredux_core::ecs::{Material, ParticleEmitter, World};
    use byroredux_renderer::vulkan::material::material_flag::EFFECT_SOFT;

    // #3836 — the cached path must agree with the uncached one, and must
    // notice an in-place flag write that no structural generation observes.

    /// With the cache resource present, a scene that gains a soft material by
    /// SPAWN is picked up: the structural generation moves.
    #[test]
    fn cache_follows_a_structural_change() {
        let mut world = World::new();
        world.insert_resource(super::SceneEffectSoftCache::default());
        assert!(!scene_has_effect_soft_material(&world));

        let entity = world.spawn();
        world.insert(
            entity,
            Material {
                effect_shader_flags: EFFECT_SOFT,
                ..Default::default()
            },
        );
        assert!(
            scene_has_effect_soft_material(&world),
            "adding a soft Material moves the structural generation, so the \
             cached answer must be recomputed (#3836)"
        );
    }

    /// The trap this cache had to be designed around: `mat.set material_flags`
    /// writes the field IN PLACE, which leaves both structural generations
    /// unchanged. Without an explicit `invalidate()` the cache would keep
    /// answering with the pre-edit value.
    #[test]
    fn cache_is_stale_after_an_in_place_flag_write_until_invalidated() {
        let mut world = World::new();
        world.insert_resource(super::SceneEffectSoftCache::default());
        let entity = world.spawn();
        world.insert(
            entity,
            Material {
                effect_shader_flags: 0,
                ..Default::default()
            },
        );
        // Prime the cache with `false`.
        assert!(!scene_has_effect_soft_material(&world));

        // Mutate in place, exactly as the console command does.
        {
            let mut q = world.query_mut::<Material>().unwrap();
            q.get_mut(entity).unwrap().effect_shader_flags = EFFECT_SOFT;
        }

        assert!(
            !scene_has_effect_soft_material(&world),
            "documents WHY invalidate() exists: an in-place write moves no \
             structural generation, so the cache legitimately cannot see it"
        );

        world
            .try_resource_mut::<super::SceneEffectSoftCache>()
            .unwrap()
            .invalidate();
        assert!(
            scene_has_effect_soft_material(&world),
            "after invalidate() the next call must recompute and see the flag \
             — this is the call `mat.set` makes (#3836)"
        );
    }

    /// No cache resource (tests, `--cmd` worlds) must still be correct, just
    /// uncached.
    #[test]
    fn absent_cache_resource_still_answers_correctly() {
        let mut world = World::new();
        let entity = world.spawn();
        world.insert(
            entity,
            Material {
                effect_shader_flags: EFFECT_SOFT,
                ..Default::default()
            },
        );
        assert!(scene_has_effect_soft_material(&world));
    }

    #[test]
    fn scene_feature_is_false_without_soft_material_sources() {
        let world = World::new();
        assert!(!scene_has_effect_soft_material(&world));
    }

    #[test]
    fn scene_feature_finds_soft_mesh_material_even_when_not_drawn() {
        let mut world = World::new();
        let entity = world.spawn();
        world.insert(
            entity,
            Material {
                effect_shader_flags: EFFECT_SOFT,
                ..Default::default()
            },
        );
        assert!(scene_has_effect_soft_material(&world));
    }

    #[test]
    fn scene_feature_finds_authored_soft_particle_material() {
        let mut world = World::new();
        let entity = world.spawn();
        world.insert(
            entity,
            ParticleEmitter {
                effect_shader_flags: EFFECT_SOFT,
                ..Default::default()
            },
        );
        assert!(scene_has_effect_soft_material(&world));
    }
}

/// World-space Y used as the height-fog reference altitude (REN-D16-01 /
/// #2225). Both `proceduralDensityScale` (froxel injection) and
/// `heightFogOpticalDepth` (beyond-grid aerial-perspective continuation)
/// used the camera's own eye height before this fix, so fog density
/// always peaked at eye level and followed the player vertically instead
/// of thinning with real altitude — climbing a hill never cleared the
/// fog, and vertical-only camera motion (stairs, an elevator, the fly
/// camera) changed density at a fixed world point for reasons temporal
/// reprojection can't model, producing ghost bands.
///
/// A single downward ray-cast from the camera against static collision
/// (mirrors `systems::locomotion`'s ground-snap ray) anchors the reference
/// to the ground/floor near the camera instead: pure vertical motion at a
/// fixed XZ no longer moves the reference at all, and walking up a slope
/// tracks the slope's own height rather than the camera's eye height.
/// Falls back to the camera's own Y — the pre-fix behavior — when no
/// ground is found below (open sky, no `PhysicsWorld` resource yet).
pub(crate) fn fog_height_reference(world: &World, cam_pos: Vec3) -> f32 {
    // Diagnostic only: hold the reference altitude fixed for comparisons
    // across camera positions. Normal rendering uses the ground query below.
    static OVERRIDE: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    if let Some(height) = *OVERRIDE.get_or_init(|| {
        let value = std::env::var("BYRO_FOG_HEIGHT_REFERENCE").ok()?;
        let parsed = parse_fog_height_override(&value);
        if parsed.is_none() {
            log::warn!("invalid BYRO_FOG_HEIGHT_REFERENCE; using terrain reference");
        }
        parsed
    }) {
        return height;
    }
    // The player capsule must be excluded (#2859). In `PlayerMode::Character`
    // the camera is pinned to `body_pos + eye_height*Y` at the body's own XZ,
    // and `CharacterController::HUMAN` is deliberately sized so the eye sits
    // INSIDE the capsule (`eye_height 52 < half_height 46 + radius 18`). The
    // capsule is `KinematicPositionBased`, which `exclude_dynamic()` does not
    // filter, so with `solid = true` the ray returned a `toi = 0` self-hit —
    // i.e. exactly `cam_pos.y`, numerically identical to the fallback below.
    // That silently reverted this whole function to the pre-#2225 behaviour
    // it exists to remove, with no log and no test failure.
    let excluded_body = crate::components::PlayerEntity::get(world)
        .and_then(|entity| {
            world
                .query::<byroredux_physics::RapierHandles>()
                .and_then(|handles| handles.get(entity).map(|h| h.body))
        });
    let max_distance = if world
        .try_resource::<CellLightingRes>()
        .is_some_and(|lighting| !lighting.is_interior)
    {
        EXTERIOR_FOG_HEIGHT_REFERENCE_RAY_MAX_DISTANCE
    } else {
        FOG_HEIGHT_REFERENCE_RAY_MAX_DISTANCE
    };
    world
        .try_resource::<PhysicsWorld>()
        .and_then(|pw| {
            pw.cast_ray_down(cam_pos, max_distance, excluded_body)
        })
        .unwrap_or(cam_pos.y)
}

fn parse_fog_height_override(value: &str) -> Option<f32> {
    value.parse::<f32>().ok().filter(|v| v.is_finite())
}

#[cfg(test)]
mod fog_height_reference_tests {
    use super::*;

    #[test]
    fn fog_height_override_accepts_finite_world_coordinates() {
        assert_eq!(parse_fog_height_override("-123.5"), Some(-123.5));
        assert_eq!(parse_fog_height_override("NaN"), None);
        assert_eq!(parse_fog_height_override("inf"), None);
        assert_eq!(parse_fog_height_override("bad"), None);
    }
    use byroredux_core::ecs::components::collision::CollisionShape;
    use byroredux_core::ecs::components::{GlobalTransform, RigidBodyData};
    use byroredux_core::math::Quat;
    use byroredux_physics::{physics_sync_system, RapierHandles};

    /// REN-D16-01 / #2225 — no `PhysicsWorld` resource at all (e.g. the
    /// bench demo scene, or before the first cell load) must fall back to
    /// the camera's own Y, the pre-fix behavior, rather than panicking or
    /// silently returning some other value.
    #[test]
    fn falls_back_to_camera_y_without_a_physics_world() {
        let world = World::new();
        let cam_pos = Vec3::new(100.0, 250.0, -40.0);
        assert_eq!(fog_height_reference(&world, cam_pos), cam_pos.y);
    }

    /// An empty `PhysicsWorld` (registered, but no colliders synced in
    /// yet) must also fall back to the camera's own Y — `cast_ray_down`
    /// returns `None` on an empty query pipeline, not a false hit at Y=0.
    #[test]
    fn falls_back_to_camera_y_with_an_empty_physics_world() {
        let mut world = World::new();
        world.insert_resource(PhysicsWorld::new());
        let cam_pos = Vec3::new(0.0, 500.0, 0.0);
        assert_eq!(fog_height_reference(&world, cam_pos), cam_pos.y);
    }

    /// With a real static floor collider below the camera, the reference
    /// must be the floor's height, not the camera's — the entire point of
    /// this fix. Spawns a collider entity through the same ECS path the
    /// cell loader uses (`CollisionShape` + `RigidBodyData` +
    /// `GlobalTransform`, synced via `physics_sync_system`), matching
    /// `rapier_release_tests.rs`'s established test pattern.
    #[test]
    fn returns_floor_height_when_a_static_collider_is_below_the_camera() {
        let mut world = World::new();
        world.insert_resource(PhysicsWorld::new());
        world.register::<RapierHandles>();

        let floor = world.spawn();
        world.insert(floor, CollisionShape::Ball { radius: 16.0 });
        world.insert(floor, RigidBodyData::static_body());
        world.insert(
            floor,
            GlobalTransform::new(Vec3::new(0.0, 100.0, 0.0), Quat::IDENTITY, 1.0),
        );
        physics_sync_system(&world, 0.0);
        world.resource_mut::<PhysicsWorld>().update_query_pipeline();

        // Camera is far above the floor's centre (Y=100 + radius 16 = 116
        // top surface); same XZ column so the downward ray hits it.
        let cam_pos = Vec3::new(0.0, 800.0, 0.0);
        let reference = fog_height_reference(&world, cam_pos);
        assert!(
            (reference - 116.0).abs() < 0.1,
            "expected the floor's top surface (~116.0), got {reference}"
        );
        assert_ne!(
            reference, cam_pos.y,
            "must not fall back to camera Y when a floor exists"
        );
    }

    #[test]
    fn exterior_probe_finds_terrain_beyond_the_interior_limit() {
        let mut world = World::new();
        world.insert_resource(PhysicsWorld::new());
        world.register::<RapierHandles>();
        let floor = world.spawn();
        world.insert(floor, CollisionShape::Ball { radius: 16.0 });
        world.insert(floor, RigidBodyData::static_body());
        world.insert(
            floor,
            GlobalTransform::new(Vec3::new(0.0, 100.0, 0.0), Quat::IDENTITY, 1.0),
        );
        physics_sync_system(&world, 0.0);
        world.resource_mut::<PhysicsWorld>().update_query_pipeline();
        world.insert_resource(CellLightingRes::bare(
            [0.0; 3], [0.0; 3], [0.0, -1.0, 0.0], false, [0.0; 3], 0.0, 1000.0,
        ));

        let camera = Vec3::new(0.0, 6000.0, 0.0);
        assert!((fog_height_reference(&world, camera) - 116.0).abs() < 0.1);
        world.resource_mut::<CellLightingRes>().is_interior = true;
        assert_eq!(fog_height_reference(&world, camera), camera.y);
    }

    /// #2859 — in `PlayerMode::Character` the camera sits INSIDE the player
    /// capsule by design (`eye_height 52 < half_height 46 + radius 18`), and
    /// the capsule is `KinematicPositionBased`, which `exclude_dynamic()`
    /// does not filter. With `solid = true` the ray returned a `toi = 0`
    /// self-hit — i.e. exactly `cam_pos.y`, numerically identical to the
    /// fallback — so the whole #2225 height-fog fix was a silent no-op in
    /// every gameplay cell. The three tests above cannot see it because none
    /// of them registers a player body.
    #[test]
    fn excludes_the_player_capsule_the_camera_sits_inside() {
        use byroredux_core::ecs::components::MotionType;

        let mut world = World::new();
        world.insert_resource(PhysicsWorld::new());
        world.register::<RapierHandles>();

        let floor = world.spawn();
        world.insert(floor, CollisionShape::Ball { radius: 16.0 });
        world.insert(floor, RigidBodyData::static_body());
        world.insert(
            floor,
            GlobalTransform::new(Vec3::new(0.0, 100.0, 0.0), Quat::IDENTITY, 1.0),
        );

        // Player capsule centred at 300 spans [236, 364]; the eye sits at
        // 352, inside it — exactly the production geometry.
        let player = world.spawn();
        world.insert(
            player,
            CollisionShape::Capsule {
                half_height: 46.0,
                radius: 18.0,
            },
        );
        world.insert(
            player,
            RigidBodyData {
                motion_type: MotionType::CharacterKinematic,
                ..RigidBodyData::static_body()
            },
        );
        world.insert(
            player,
            GlobalTransform::new(Vec3::new(0.0, 300.0, 0.0), Quat::IDENTITY, 1.0),
        );

        physics_sync_system(&world, 0.0);
        world.resource_mut::<PhysicsWorld>().update_query_pipeline();
        world.insert_resource(crate::components::PlayerEntity(Some(player)));

        let cam_pos = Vec3::new(0.0, 352.0, 0.0);
        let reference = fog_height_reference(&world, cam_pos);
        assert_ne!(
            reference, cam_pos.y,
            "self-hit on the player capsule — the #2859 regression"
        );
        assert!(
            (reference - 116.0).abs() < 0.1,
            "expected the floor's top surface (~116.0), got {reference}"
        );
    }
}

/// Convert an `f32` to a `u32` key whose unsigned ordering matches
/// IEEE 754 total ordering of the source values across the full real
/// domain (negatives, zero, subnormals, positives, infinities, and
/// canonical NaNs). The standard two-step:
///
/// - If the sign bit is clear (value ≥ +0.0): flip the sign bit only,
///   so +0.0 sorts just above the largest negative.
/// - If the sign bit is set (value < +0.0): invert all 32 bits, so
///   more-negative values end up smaller in the unsigned ordering.
///
/// Pre-#306 the sort keys in `build_render_data` stored `f32::to_bits()`
/// directly, which orders correctly for positive floats only; the
/// transparent back-to-front path used `!bits` which fails on negatives.
/// Frustum culling kept the pathological inputs out of the sort in
/// practice, but NaN/denormal/negative-w edge cases could silently
/// mis-order whenever they slipped past. See #306 (D3-03).
#[inline]
fn f32_sortable_u32(value: f32) -> u32 {
    let bits = value.to_bits();
    if bits & 0x8000_0000 != 0 {
        !bits
    } else {
        bits ^ 0x8000_0000
    }
}

/// Number of high-order sortable-depth bits retained by the opaque
/// within-mesh tiebreaker. Camera motion can change the full clip-space-W
/// value without changing which opaque surface should be submitted first;
/// retaining only this coarse bucket prevents that harmless change from
/// permuting otherwise identical instance slices every frame (#3663).
const OPAQUE_DEPTH_BUCKET_BITS: u32 = 10;

#[inline]
fn opaque_depth_bucket(sort_depth: u32) -> u32 {
    sort_depth >> (u32::BITS - OPAQUE_DEPTH_BUCKET_BITS)
}

/// Quantization step count shared by every continuous per-frame value fed
/// into a `material_hash`/`hash_gpu_material_fields` dedup key: the
/// particle color fade (`particles.rs`, #1795 / D2-NEW-02) and the
/// animated material sinks (`static_meshes.rs`, #3246 / D7-01).
const COLOR_FADE_STEPS: f32 = 32.0;

/// Snap a continuous value to [`COLOR_FADE_STEPS`] discrete steps so
/// nearly-identical values collapse onto the same quantized output — and
/// therefore the same dedup hash — instead of each producing a distinct
/// `MaterialTable` slot.
///
/// Originally particle-fade-only (#1795 / D2-NEW-02: same-emitter
/// particles at nearly-identical ages collapsing onto ≤32 materials
/// instead of one per particle per frame). #3246 / D7-01 reuses it for
/// `static_meshes.rs`'s animated material sinks (`AnimatedAlpha`,
/// `AnimatedShaderColor`/`Float`, `Animated{Ambient,Diffuse,Emissive,
/// Specular}Color`): instances of the same clip attaching on different
/// frames (streaming spawn, not a synchronized batch) otherwise hash to
/// as many distinct `MaterialTable` slots as there are live phase offsets.
/// Applied only to the animated-controller output, never to a static
/// `Material`-sourced fallback, so authored (non-animated) precision is
/// untouched. Domain is not restricted to `0.0..=1.0` — HDR emissive
/// sinks can exceed 1.0 and still quantize correctly, just at the same
/// absolute step size.
#[inline]
fn quantize_fade(t: f32) -> f32 {
    (t * COLOR_FADE_STEPS).round() / COLOR_FADE_STEPS
}

/// Pack per-draw depth state (plus the wireframe pipeline-bind boundary)
/// into a single u8 so consecutive same-state draws cluster: bit 0 =
/// z_test, bit 1 = z_write, bit 2 = wireframe, bits 4-7 = z_function.
///
/// D2-NEW-05 (#1806): `wireframe` folded into this slot's spare bit 2 —
/// #869 made it a `PipelineKey` axis (`Opaque { wireframe }` /
/// `Blended { .., wireframe }`), a pipeline-bind boundary the sort key
/// must respect the same way it already respects blend factors and
/// depth state, or a wireframe draw interleaved among fill draws would
/// split an otherwise-contiguous batch and force extra binds.
fn pack_depth_state(cmd: &DrawCommand) -> u8 {
    (cmd.z_test as u8)
        | ((cmd.z_write as u8) << 1)
        | ((cmd.wireframe as u8) << 2)
        | ((cmd.z_function & 0x0F) << 4)
}

/// #4192 — the blended pipeline's `dst` and `preserve_opaque_gbuffer` axes
/// in one sort slot.
///
/// `PipelineKey::Blended` builds a distinct pipeline for refractive glass
/// (`is_refractive_glass`). Without that axis in the key, two draws agreeing
/// on every other sorted slot could interleave by mesh and re-bind the
/// pipeline once per run. Only the state-primary branches (additive,
/// `no_sorter`) use this slot: the depth-primary alpha-over branch cannot
/// cluster on pipeline state anyway. `dst_blend` is a Gamebryo blend enum
/// below 256, so bit 8 is free.
fn blend_pipeline_slot(cmd: &DrawCommand) -> u32 {
    cmd.dst_blend as u32 | (byroredux_renderer::is_refractive_glass(cmd) as u32) << 8
}

/// Apply the optional `BYRO_FOG_NEAR` / `BYRO_FOG_FAR` distance overrides
/// (Bethesda units) to the authored fog ramp. See the call site in
/// `build_render_data` for rationale. Each override is parsed once and
/// cached (the values can't change within a process), so the per-frame
/// cost is two atomic loads. `None` (unset / unparseable / negative)
/// leaves the corresponding authored value untouched.
fn apply_fog_overrides(near: f32, far: f32) -> (f32, f32, bool) {
    use std::sync::OnceLock;
    static OVERRIDES: OnceLock<(Option<f32>, Option<f32>)> = OnceLock::new();
    let (n_ovr, f_ovr) = OVERRIDES.get_or_init(|| {
        let env_f32 = |key: &str| {
            std::env::var(key)
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite() && *v >= 0.0)
        };
        let o = (env_f32("BYRO_FOG_NEAR"), env_f32("BYRO_FOG_FAR"));
        if o.0.is_some() || o.1.is_some() {
            log::info!(
                "BYRO_FOG override active: fog_near={:?} fog_far={:?} (authored values bypassed)",
                o.0,
                o.1
            );
        }
        o
    });
    (
        n_ovr.unwrap_or(near),
        f_ovr.unwrap_or(far),
        n_ovr.is_some() || f_ovr.is_some(),
    )
}

/// `BYRO_INTERIOR_AMBIENT_SCALE` diagnostic override of
/// [`INTERIOR_AMBIENT_SCALE`], for ambient sweeps against a reference
/// capture. Parsed once and cached like [`apply_fog_overrides`]; unset,
/// unparseable or negative keeps the constant.
fn interior_ambient_scale() -> f32 {
    use std::sync::OnceLock;
    static SCALE: OnceLock<f32> = OnceLock::new();
    *SCALE.get_or_init(|| {
        match std::env::var("BYRO_INTERIOR_AMBIENT_SCALE")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
        {
            Some(v) => {
                log::info!(
                    "BYRO_INTERIOR_AMBIENT_SCALE override active: {v} (default {INTERIOR_AMBIENT_SCALE})"
                );
                v
            }
            None => INTERIOR_AMBIENT_SCALE,
        }
    })
}

/// Daytime peak of `SkyParamsRes::sun_intensity` (per `compute_sun_arc` in `systems/weather.rs`,
/// hours 7..=17). Used by [`compute_directional_upload`] to normalise
/// the 0..4 ramp into a 0..1 contribution multiplier.
///
/// Tracked here (not as a `pub const` next to `weather_system`) because
/// the consumer is the directional-light upload.
///
/// #2813 — an alias for the canonical declaration, not a third copy. The
/// pin test below used to be the only thing holding this equal to the
/// producer's literal, and it asserted against its own hardcoded `4.0`, so
/// a one-sided bump stayed green while re-introducing a daytime brightness
/// regression.
const SUN_INTENSITY_PEAK: f32 = crate::env_translate::SUN_INTENSITY_PEAK;

/// Project the cell's authored directional colour into the value the
/// renderer pushes to the per-frame `GpuLight` SSBO.
///
/// Interior arm: authored `directional_fade` is the source-strength
/// multiplier, independent of `sun_intensity` because interior XCLL is cell
/// lighting rather than the exterior weather sun. Formats without that field
/// retain the established 0.6 fallback.
///
/// Exterior arm: ramp the contribution by `sun_intensity / SUN_INTENSITY_PEAK`
/// so surfaces fade in lockstep with the composite sun disc
/// (`composite.frag:217`). Normalised to keep daytime brightness at
/// pre-#798 magnitude — the `SUN_INTENSITY_PEAK = 4.0` value was tuned
/// for the disc's perceptual brightness (where it multiplies `sun_col`
/// alongside other compositing terms), not for surface BRDF input.
///
/// Pre-#798 the exterior arm uploaded `directional_color` raw regardless
/// of TOD; at midnight `sun_dir = (0, -1, 0)` per `compute_sun_arc` in `systems/weather.rs`
/// and ceilings/overhangs received the full TOD-NIGHT `SKY_SUNLIGHT`
/// colour. The WRS shadow ray subtracts when occluded, but at distances
/// Beyond the renderer's shared shadow fade start, `shadowFade` decays
/// to zero, leaving the unshadowed contribution un-cancelled.
///
/// Both arms remain physical directional sources. Interior XCLL keeps its
/// authored/fallback strength calibration, but its ambient irradiance is the
/// separate flat/cube term on `CellLightingRes`/`GpuDalcCube`; reclassifying
/// the directional colour as ambient would bypass N.L and visibility.
///
/// The exterior value is the sun ABOVE the clouds. The renderer's cloud-shadow
/// map (`cloud_shadow.comp`) takes out what the sky's cloud layers block, per
/// receiver position, so clear patches keep the full key and shadowed ground
/// loses it. A weather-wide `exp(-2.5 * coverage)` used to stand in for that
/// here, which cut 63% of the sun even under a "pleasant" sky (coverage 0.40)
/// and lit the clouds themselves with the dimmed value although their march
/// already self-shadows.
pub(crate) fn compute_directional_upload(
    directional_color: &[f32; 3],
    is_interior: bool,
    sun_intensity: f32,
    directional_fade: Option<f32>,
) -> [f32; 3] {
    let source_scale = if is_interior {
        const LEGACY_INTERIOR_DIRECTIONAL_SOURCE_SCALE: f32 = 0.6;
        directional_fade
            .filter(|fade| fade.is_finite())
            .unwrap_or(LEGACY_INTERIOR_DIRECTIONAL_SOURCE_SCALE)
            .max(0.0)
    } else {
        (sun_intensity / SUN_INTENSITY_PEAK).clamp(0.0, 1.0)
    };
    [
        directional_color[0] * source_scale,
        directional_color[1] * source_scale,
        directional_color[2] * source_scale,
    ]
}

/// Sort key for `DrawCommand`s — the batch-merge pass in
/// `VulkanContext::draw_frame` relies on consecutive identical
/// (alpha_blend, render_layer, two_sided, depth_state, mesh, …) runs
/// to fold into single instanced draws. Owned here so the field order
/// can't silently drift from an assert in a downstream crate.
///
/// #2459 — `DrawCommand` has no per-draw "keep file order" hint. NIF's
/// `NiAVObject::DISABLE_SORTING` bit (parsed into
/// `byroredux_core::ecs::components::SceneFlags::DISABLE_SORTING`, see
/// that constant's doc for the verified Gamebryo semantics) never
/// reaches this key — every alpha-blended draw goes through the global
/// back-to-front sort below regardless *unless* it opted out via
/// `no_sorter` (see slot 3, #3797). `no_sorter` is a coarser opt-out
/// than `DISABLE_SORTING` (state-clustered fallback, not real file
/// order — this key still has no file-order data source) but it is the
/// one authored per-shape control the mapping actually reads.
///
/// All branches return the same 12-tuple shape so the compiler accepts
/// a single key closure. Per-branch semantics:
///   Slot 0       = `!in_raster` priority bit — `0` for in-frustum
///                 (rasterized) draws, `1` for off-frustum RT-only
///                 occluders. Out-of-frustum entities ride in the SSBO
///                 / TLAS so on-screen fragments' shadow / reflection /
///                 GI rays can hit them, but they don't render to the
///                 raster pipeline. Clustering them at the END of the
///                 sorted array means when `MAX_INSTANCES` cap fires
///                 it drops RT-only entries first — raster never gets
///                 dropped, and the dropped RT-only contributions
///                 degrade gracefully (those entries are off-screen
///                 by definition, so direct visual impact is bounded
///                 to shadow / reflection / GI from beyond the
///                 frustum). See `MAX_INSTANCES` doc + Option B of
///                 the transparent-draw-flicker root-cause writeup.
///   Slot 1       = composition phase: opaque (`0`), fire-refraction
///                 proxies (`1`), then ordinary transparent/effect draws
///                 (`2`). The middle phase lets heat haze replace the
///                 opaque scene before its associated flame cards composite
///                 over it.
///   Slot 2       = transparent blend class: additive (`0`) before true
///                 alpha-over (`1`). Opaque also uses `0`.
///   Slot 3       = `no_sorter` partition (#3797, `NiAlphaProperty.flags`
///                 bit 13, "No Sorter"). Only meaningful for true
///                 alpha-over (slot 2 == 1): `0` keeps the existing
///                 global back-to-front order (slot 4 = `!sort_depth`),
///                 `1` switches that draw to the SAME state-clustered
///                 shape the additive branch uses (slots 4-10 =
///                 render_layer/two_sided/blend/depth_state/mesh, then
///                 `sort_depth` only as a within-mesh tiebreaker) — the
///                 best available fallback for "the author said don't
///                 depth-sort me" given this key has no real file-order
///                 data. The two groups do NOT interleave by raw depth
///                 against each other; that partition is the necessary
///                 cost of honouring the opt-out. Opaque and additive
///                 always write `0` here — the slot exists only to keep
///                 arity uniform across branches. It must not carry the
///                 raw flag there (#4191): slot 3 outranks render_layer /
///                 two_sided / depth_state / mesh, so one `no_sorter` draw
///                 (Oblivion's alpha-tested bit-13 shapes reach the opaque
///                 branch) would cut its whole population in two and
///                 duplicate the state ladder for nothing.
///   Opaque      — slots 4/5 = render layer/two-sided; slot 6 = early-test
///                 shader eligibility; slot 7 unused; slot 8 = depth_state; slot 9 =
///                 mesh (cluster key); slot 10 = the high 10 bits of
///                 sortable `sort_depth` (coarse front-to-back); slot 11 =
///                 entity_id tiebreaker (#506). The coarse bucket keeps
///                 small camera-driven depth changes from permuting the
///                 instance slice that the SSBO dirty gates hash (#3663).
///   Additive    — order-independent, so slots 4–10 retain state/mesh
///                 clustering: render layer, two-sided, blend factors,
///                 depth_state, mesh, then sort_depth. This keeps particles
///                 instance-batchable (#1649/#1994).
///   Alpha-over, sorted (slot 3 == 0) — slot 4 = !sort_depth (global
///                 back-to-front order), then render layer, two-sided,
///                 blend factors, depth_state and mesh as tie-breakers in
///                 slots 5–10. Depth must precede every raster-state
///                 boundary: grouping by render layer first lets a
///                 distant puddle/decal draw after nearer glass and
///                 appear as a rectangular patch on the glass.
///   Alpha-over, no_sorter (slot 3 == 1) — slots 4–10 mirror the Additive
///                 shape (state-clustered, depth only a tiebreaker at
///                 slot 10). See slot 3's note above for why.
///
/// D2-NEW-05 (#1806): every branch's `depth_state` slot (8 for Opaque and
/// additive Transparent, 9 for sorted alpha-over Transparent) also carries
/// the `wireframe` pipeline-bind boundary, packed into `pack_depth_state`'s
/// spare bit 2 — see that function's doc comment. Without it a wireframe
/// draw could land mid-run among fill draws of the same mesh/depth state
/// and split the batch.
///
/// Opaque/additive slot 4 widened from `is_decal as u8` to
/// `render_layer as u32` (#renderlayer), matching the per-layer depth-bias
/// state-change boundary in `DrawBatch`. Sorted alpha-over deliberately
/// places this boundary after depth for correct compositing.
///
/// The entity_id final slot makes `par_sort_unstable_by_key` behave
/// deterministically across runs: without it, rayon's work-stealing
/// could reorder commands whose 12-tuple prefix tied, breaking
/// capture/replay and screenshot-diff workflows on scenes with many
/// identical-mesh / identical-depth entries (e.g. exterior rock
/// fields at a fixed camera distance).
pub(crate) fn draw_sort_key(
    cmd: &DrawCommand,
) -> (u8, u8, u8, u8, u32, u32, u32, u32, u32, u32, u32, u32) {
    // Off-frustum RT-only entries cluster at the END of the sorted
    // array. Cap-on-overflow at `upload_instances` drops them first,
    // never raster draws. See the doc comment above + the
    // `MAX_INSTANCES` writeup in `scene_buffer.rs`.
    let rt_only = (!cmd.in_raster) as u8;
    if cmd.alpha_blend {
        // Fire-refraction proxies must compose after the opaque scene but
        // before their associated flame cards (`MATERIAL_KIND_EFFECT_SHADER`).
        // Sorting them in the normal alpha-over phase puts a nearer proxy
        // after its flame cards (global back-to-front order), so the proxy
        // covers the flames it is meant only to distort around.
        //
        // Scoped to `EFFECT_SHADER` specifically (REN-D12-02, #2237):
        // forcing *every* non-fire alpha-blend draw (glass, generic
        // transparents) into this later phase made a fire-refraction proxy
        // globally invert back-to-front order against unrelated
        // transparents sharing its screen space, e.g. a window pane behind
        // a torch. Draw commands don't carry a link from a flame card back
        // to the specific proxy it belongs to, so a fully general per-pair
        // fix isn't possible with this key-based sort (there is a provable
        // cycle: fire-before-flame, fire-vs-glass-by-depth, and
        // glass-vs-flame-by-depth cannot all hold at once for arbitrary
        // depths). Folding glass/generic transparents into the same phase
        // as fire-refraction fixes the common case (depth-correct against
        // fire) at the cost of also sorting them before flame cards
        // unconditionally — narrower than the previous blanket rule, and
        // a smaller-impact residual than the bug it replaces.
        let composition_phase =
            if cmd.material_kind == byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER {
                2u8
            } else {
                1u8
            };
        // Additive blending (Gamebryo `dst_blend == ONE`, value 0 — see
        // `gamebryo_to_vk_blend_factor`) is order-independent: the HDR
        // target accumulates `src*srcF + dst*1` commutatively, so
        // same-mesh particles need no back-to-front sort. For that subset
        // the pipeline-bind boundary (depth_state, which folds in
        // `wireframe` — D2-NEW-05 / #1806) dominates mesh, mirroring the
        // Opaque branch below — otherwise a wireframe draw interleaved
        // among fill draws of the same mesh forces extra pipeline binds
        // instead of two contiguous fill/wireframe runs (#1994 / DIM2-01).
        // Mesh still dominates *within* one depth_state, so same-mesh
        // billboards stay contiguous and the CPU batch-merge collapses
        // them into a single instanced indirect draw (#1649). True
        // alpha-over (e.g. ONE_MINUS_SRC_ALPHA = 7) keeps depth dominant
        // over even the pipeline-bind boundary — its compositing order is
        // visible, so correctness wins over bind-count efficiency there.
        const GAMEBRYO_BLEND_ONE: u8 = 0;
        if cmd.dst_blend == GAMEBRYO_BLEND_ONE {
            // State dominates → contiguous fill/wireframe and mesh runs;
            // full sort_depth remains the deterministic within-mesh
            // tiebreaker for additive draws.
            (
                rt_only,
                composition_phase,
                0u8, // additive before alpha-over
                0u8, // #3797 / #4191 — additive is already order-independent;
                // `no_sorter` has no meaning here, and writing it would split
                // the state-clustered population in two.
                cmd.render_layer as u32,
                cmd.two_sided as u32,
                cmd.src_blend as u32,
                blend_pipeline_slot(cmd),
                pack_depth_state(cmd) as u32,
                cmd.mesh_handle,
                cmd.sort_depth,
                cmd.entity_id,
            )
        } else if cmd.no_sorter {
            // #3797 — `NiAlphaProperty.flags` bit 13 ("No Sorter"): the
            // shape author opted out of the global back-to-front sort
            // below. `DrawCommand` carries no real "accumulation/file
            // order" hint today (see the #2459 note above), so the best
            // available fallback is the SAME state-clustered shape the
            // additive branch above uses — render_layer/two_sided/blend/
            // depth_state/mesh dominate, and `sort_depth` is only a
            // within-mesh tiebreaker. This restores batchability for
            // opted-out draws instead of forcing them through a sort
            // their own author asked to skip. Slot 3 (`no_sorter_flag`)
            // still partitions this run from the depth-sorted run below
            // it — the two groups do NOT interleave by raw depth against
            // each other, which is the necessary cost of honouring the
            // opt-out: the flag is a statement that this shape's authored
            // layering does not depend on the global back-to-front order.
            (
                rt_only,
                composition_phase,
                1u8, // still composites after additive transparent draws
                cmd.no_sorter as u8,
                cmd.render_layer as u32,
                cmd.two_sided as u32,
                cmd.src_blend as u32,
                blend_pipeline_slot(cmd),
                pack_depth_state(cmd) as u32,
                cmd.mesh_handle,
                cmd.sort_depth,
                cmd.entity_id,
            )
        } else {
            // Global depth dominates → back-to-front across render layers,
            // cull modes, blend factors and depth states. Those state axes
            // only break ties within one quantized depth bucket.
            //
            // RT-1 / #2215 — THIS is the real mechanism behind the
            // fnv/oblivion/fo4 `bench_draws_gpu_calls`/`bench_draws_batches`
            // rise that #2165/8e55a714 misattributed to
            // `needs_two_sided_blend_split`. Depth-primary order means
            // draws that would otherwise share `group_state` (same
            // pipeline/layer/cull/depth) are no longer contiguous in the
            // sorted array whenever a different-state alpha-over draw sits
            // at an intervening depth — each interruption forces a new
            // `DrawBatch` / indirect-merge boundary. Confirmed by direct
            // experiment: forcing this branch back to state-primary order
            // (matching the additive branch's shape) drops FNV
            // `FreesideAtomicWrangler` from 25 to 8 GPU calls, matching the
            // pre-883f57cd baseline almost exactly.
            //
            // This is NOT a bug to revert — it's the deliberate, correct
            // cost of the #1804/#2237 fix for a real compositing artifact
            // (a farther decal/puddle drawing after a nearer glass pane and
            // showing through as a rectangular patch). Global back-to-front
            // order for true alpha-over is required for correctness; a
            // state-primary sort can only be correct when the interleaved
            // draws never visually overlap on screen, which this key alone
            // can't determine. Treat the current `bench_draws_*` baselines
            // as the accepted cost, not a regression to chase again — see
            // `.claude/audit-baselines/runtime/`.
            (
                rt_only,
                composition_phase,
                1u8, // after additive transparent draws
                0u8, // no_sorter is false in this branch
                !cmd.sort_depth,
                cmd.render_layer as u32,
                cmd.two_sided as u32,
                cmd.src_blend as u32,
                cmd.dst_blend as u32,
                pack_depth_state(cmd) as u32,
                cmd.mesh_handle,
                cmd.entity_id,
            )
        }
    } else {
        (
            rt_only,
            0u8,
            0u8,
            0u8, // #3797 / #4191 — opaque draws never reach the alpha-over
            // back-to-front sort, so `no_sorter` (which alpha-tested
            // Oblivion shapes do carry) must not partition this branch.
            cmd.render_layer as u32,
            cmd.two_sided as u32,
            cmd.allows_early_fragment_tests() as u32, // distinct shader/batch
            0,
            pack_depth_state(cmd) as u32,
            cmd.mesh_handle,                     // group identical meshes
            opaque_depth_bucket(cmd.sort_depth), // coarse front-to-back within group
            cmd.entity_id,
        )
    }
}

/// Partition RT-only occluders behind raster-visible draws, then sort only
/// the raster prefix that the draw-batch builder consumes.
///
/// RT-only entries still need an instance slot and a TLAS entry so rays from
/// visible fragments can hit them, but `draw_frame` deliberately excludes
/// them from raster batches. Sorting that tail by pipeline, mesh, and depth
/// therefore burns CPU without changing either raster output or ray-query
/// identity. The in-place partition retains the cap-on-overflow contract:
/// `MAX_INSTANCES` always drops off-frustum entries before raster draws.
///
/// Returns the length of the sorted raster prefix.
pub(crate) fn sort_draw_commands(draw_commands: &mut [DrawCommand]) -> usize {
    let mut raster_len = 0;
    for index in 0..draw_commands.len() {
        if draw_commands[index].in_raster {
            // #2682 (PERF-D2-05) — `<[T]>::swap` lowers to `ptr::swap`, which
            // performs the full three-way ~480-byte copy regardless of index
            // equality. `raster_len == index` for the whole initial run of
            // consecutive `in_raster` commands (i.e. every frame where
            // nothing gets culled, or any run under `BYRO_NO_CULL=1`), so an
            // unconditional swap wastes up to `N × 2 × sizeof(DrawCommand)`
            // of self-copy traffic in the fully-visible case.
            if raster_len != index {
                draw_commands.swap(raster_len, index);
            }
            raster_len += 1;
        }
    }

    const DRAW_SORT_PARALLEL_THRESHOLD: usize = 3000;
    let raster_draws = &mut draw_commands[..raster_len];
    if raster_draws.len() >= DRAW_SORT_PARALLEL_THRESHOLD {
        raster_draws.par_sort_unstable_by_key(draw_sort_key);
    } else {
        raster_draws.sort_unstable_by_key(draw_sort_key);
    }

    raster_len
}

/// The exterior haze floor's extinction per metre (GPU units) for the current sun, from the
/// [`crate::fog::ExteriorHazeFloor`] resource (the engine default when none is installed) and the
/// live sun elevation. `0` without sky parameters. Shared by the frame builder and `env.health`, so
/// the value that is reported is the value that is applied (VLM-SH-010, VLM-SH-011).
pub(crate) fn exterior_haze_floor_now(world: &World) -> f32 {
    let floor = world
        .try_resource::<crate::fog::ExteriorHazeFloor>()
        .map_or(crate::fog::ExteriorHazeFloor::DEFAULT, |floor| *floor);
    world
        .try_resource::<crate::components::SkyParamsRes>()
        .map_or(0.0, |sky| floor.extinction_per_meter(sky.sun_direction[1]))
}

/// Per-frame view + lighting + sky payload returned by
/// [`build_render_data`]. The draw command list / GPU light list /
/// bone palette / skin offsets / material table are written into the
/// scratch buffers passed by the caller; everything that's a fresh
/// per-frame value lives here.
pub(crate) struct RenderFrameView {
    /// Number of commands in the sorted raster-visible prefix. This is the
    /// population that the parallel-sort gate actually measures; the full
    /// draw-command list also contains RT-only occluders.
    pub raster_draw_count: u32,
    pub view_proj: [f32; 16],
    pub camera_pos: [f32; 3],
    /// Cell-grid-snapped render origin — computed once in
    /// `camera::assemble_camera`, threaded to `FrameInputs` so
    /// `context::draw::draw_frame` doesn't independently recompute it
    /// from a separately-passed `camera_pos` (#2043 / PERF-D9-04).
    pub render_origin: [f32; 3],
    pub ambient: [f32; 3],
    pub fog_color: [f32; 3],
    pub fog_near: f32,
    pub fog_far: f32,
    /// Engine-native participating medium fitted at the cell/weather
    /// translation boundary. The renderer consumes this instead of deriving
    /// extinction from the legacy distance ramp.
    pub fog_medium: crate::fog::FogMedium,
    /// XCLL cubic-fog clip distance (FNV+). Retained for diagnostics and
    /// explicit legacy compatibility; the active volumetric path consumes
    /// `fog_medium`.
    pub fog_clip: f32,
    /// XCLL cubic-fog falloff exponent (FNV+). `0.0` = no curve. See
    /// `fog_clip` for the activation contract.
    pub fog_power: f32,
    /// World-space Y anchor for height-fog density (REN-D16-01 / #2225).
    /// See [`fog_height_reference`] for how this is derived.
    pub fog_height_reference: f32,
    pub sky: SkyParams,
    /// Camera right vector (world space, unit length). Used by the renderer
    /// to compute the per-frame aperture disk offset for depth of field.
    pub cam_right: [f32; 3],
    /// Camera up vector (world space, unit length).
    pub cam_up: [f32; 3],
    /// Camera forward vector (world space, unit length, into the scene).
    pub cam_forward: [f32; 3],
    /// Perspective projection matrix (column-major, Vulkan clip space).
    /// Stored separately so the renderer can apply a DOF-jittered view
    /// matrix and recompute view_proj without reassembling the camera.
    pub proj_mat: [f32; 16],
    /// Exact authored perspective parameters for temporal reconstruction.
    pub camera_near: f32,
    pub camera_far: f32,
    pub camera_fov_y: f32,
    /// Lens aperture half-radius (world units). `0.0` = pinhole / no DOF.
    pub aperture: f32,
    /// Focal distance (world units). Surfaces at this depth are sharp.
    pub focus_dist: f32,
    /// Scene-level soft-effect feature bit used by the renderer to gate the
    /// depth-history copy. This comes from all loaded mesh materials and
    /// particle emitters, not the frustum-filtered draw list.
    pub has_effect_soft_material: bool,
    /// #4053 — this frame's TLAS-membership verdicts, by reason. Reported in
    /// the bench summary as a `tlas-policy:` row; see
    /// [`static_meshes::TlasPolicyCounts`] for why the counts exist at all.
    pub tlas_policy: static_meshes::TlasPolicyCounts,
}

/// Presentation inputs that accompany the authoritative world snapshot.
#[derive(Clone, Copy)]
pub(crate) struct RenderScene<'a> {
    pub(crate) world: &'a World,
    pub(crate) camera_position: Option<Vec3>,
    pub(crate) actor_offsets: Option<&'a FxHashMap<EntityId, Vec3>>,
}

impl<'a> From<&'a World> for RenderScene<'a> {
    fn from(world: &'a World) -> Self {
        Self {
            world,
            camera_position: None,
            actor_offsets: None,
        }
    }
}

impl RenderScene<'_> {
    fn actor_offset(&self, entity: EntityId) -> Option<Vec3> {
        self.actor_offsets?.get(&entity).copied()
    }
}

/// Build the view-projection matrix and draw command list from ECS queries.
///
/// All scratch buffers — `draw_commands`, `gpu_lights`, `gpu_fog_volumes`,
/// `light_sort_scratch`, `bone_world`, `skin_offsets` — are owned by the
/// caller and cleared on entry (or, for `light_sort_scratch`, at its point
/// of use in `collect_lights`) so
/// their heap allocations persist across frames. See #253
/// (`skin_offsets`), #243 (`draw_commands` / `gpu_lights` /
/// `bone_world` scratch pattern), M29.5 (the bone_world / bind_inverses
/// GPU-compute split), M29.6 (`bind_inverses` promoted to a persistent
/// SSBO indexed by [`SkinSlotPool`] slot — written once per
/// skinned-mesh first-sight rather than per frame).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_render_data<'a>(
    scene: impl Into<RenderScene<'a>>,
    draw_commands: &mut Vec<DrawCommand>,
    // #4413 — the authored ground-cover templates' built draws, tagged with
    // their record, handed to the ground-cover model tier instead of drawn.
    cover_template_draws: &mut Vec<(u32, DrawCommand)>,
    water_commands: &mut Vec<WaterDrawCommand>,
    gpu_lights: &mut Vec<byroredux_renderer::GpuLight>,
    // #5055 — ReSTIR remap identities, one per light in `gpu_lights`
    // (cleared and refilled in lockstep with it by `collect_lights`).
    light_ids: &mut Vec<[u32; 4]>,
    gpu_fog_volumes: &mut Vec<byroredux_renderer::GpuFogVolume>,
    // Decorate-sort scratch for `collect_lights`' GI-priority ordering.
    // Caller-owned purely so its capacity survives the frame (#2172).
    light_sort_scratch: &mut Vec<(f32, byroredux_renderer::GpuLight, [u32; 4])>,
    bone_world: &mut Vec<[[f32; 4]; 4]>,
    skin_offsets: &mut FxHashMap<EntityId, u32>,
    skin_slot_pool: &mut SkinSlotPool,
    material_table: &mut MaterialTable,
    particle_quad_handle: Option<u32>,
) -> RenderFrameView {
    let scene = scene.into();
    let world = scene.world;
    let frame_count = FRAME_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let has_effect_soft_material = scene_has_effect_soft_material(world);

    draw_commands.clear();
    cover_template_draws.clear();
    water_commands.clear();
    gpu_lights.clear();
    light_ids.clear();
    gpu_fog_volumes.clear();
    skin_offsets.clear();
    // R1 Phase 2 — clear the material table so the per-frame dedup
    // starts from scratch. `intern` calls below populate it as the
    // mesh / particle paths emit DrawCommands.
    material_table.clear();
    // M29.6 — slot 0 of bone_world is identity. The persistent
    // `bind_inverses` SSBO holds whatever identity was written at
    // first-sight (the pool reserves slot 0; the renderer either
    // pre-seeds it at startup or leaves it zero — palette dispatch
    // overwrites `palette[0] = bone_world[0] × bind_inverses[0]`
    // every frame, so a non-identity bind_inverses[0] would only
    // matter if some draw with `bone_offset = 0` AND a non-trivial
    // bone weight existed, which doesn't happen by construction).
    const IDENTITY_4X4: [[f32; 4]; 4] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    // #1794 / PERF-D4-NEW-01 — `bone_world` deliberately does NOT
    // `.clear()` like the other scratch buffers above. It used to, then
    // got unconditionally re-grown from empty every frame in
    // `build_skinned_palettes`'s Pass 2, which wrote a full
    // MAX_BONES_PER_MESH-stride identity fill for every allocated slot
    // — including the portion each entity's Pass 3 write was about to
    // overwrite anyway, and the per-mesh padding tail beyond
    // `skin.bones.len()`, which nothing ever reads once the slot has
    // been filled once (a vertex's bone-weight index is bounded by its
    // OWN mesh's bone count at import time, so it structurally can't
    // reach a stale or reused slot's padding tail — same invariant
    // `upload_bone_worlds`'s doc comment already relies on for
    // never-referenced whole slots). Keeping the array's content
    // across frames and letting Pass 2's `resize` grow-or-shrink
    // in place means steady-state frames (same entities, same slots)
    // pay zero identity-fill cost — `resize` only touches genuinely
    // NEW tail elements when the pool's high-water mark grows, and
    // TRUNCATES (no fill at all) when it shrinks.
    if bone_world.is_empty() {
        bone_world.push(IDENTITY_4X4);
    } else {
        bone_world[0] = IDENTITY_4X4;
    }

    // `BYRO_PROFILE=1` breaks the per-frame render-data build into its
    // phases (skinned palettes / static-mesh main loop / particles / draw
    // sort / lights) so the dominant cost is localized without guessing.
    // PERF-D1-NEW-02 / #1802 — cached via `OnceLock` so the hot path
    // doesn't `getenv` per frame, mirroring `apply_fog_overrides`. Env
    // vars can't change mid-process, so caching is semantics-preserving.
    let profile = {
        use std::sync::OnceLock;
        static PROFILE: OnceLock<bool> = OnceLock::new();
        *PROFILE.get_or_init(|| std::env::var_os("BYRO_PROFILE").is_some())
    };
    let mark = |on: bool| on.then(std::time::Instant::now);
    let took =
        |s: Option<std::time::Instant>| s.map_or(0.0, |i| i.elapsed().as_secs_f32() * 1000.0);

    // Palette assembly and camera extraction are independent read snapshots:
    // palette assembly writes only caller-owned skin scratch, while camera
    // extraction reads camera/transform components. Join them before static
    // mesh extraction, which consumes both the camera view and skin offsets.
    // This keeps the dependency explicit and leaves Vulkan work on the render
    // thread.
    let (ms_skin, camera_view) = rayon::join(
        || {
            let start = mark(profile);
            skinned::build_skinned_palettes(
                scene,
                frame_count,
                bone_world,
                skin_offsets,
                skin_slot_pool,
            );
            took(start)
        },
        || camera::assemble_camera(world, scene.camera_position),
    );
    let camera::CameraView {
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
    } = camera_view;

    // Scene extraction is a read-only snapshot stage. Static meshes, lights,
    // and fog volumes query separate ECS component sets and write disjoint
    // frame buffers, so let the shared Rayon pool prepare them concurrently.
    // Keep the join here: every task reads the same immutable World snapshot,
    // and the render thread still owns the final frame assembly and Vulkan
    // submission. This is the first seam for the renderer-wide visibility
    // pipeline; no game-specific data or policy belongs in these tasks.
    let ((static_summary, ms_static), (ms_lights, ((), fog_height_ref))) = rayon::join(
        || {
            let start = mark(profile);
            let summary = static_meshes::collect_static_mesh_draws(
                scene,
                &frustum,
                vp_mat,
                cam_pos,
                skin_offsets,
                draw_commands,
                cover_template_draws,
                material_table,
            );
            (summary, took(start))
        },
        || {
            rayon::join(
                || {
                    let start = mark(profile);
                    lights::collect_lights(world, gpu_lights, light_ids, light_sort_scratch);
                    took(start)
                },
                || {
                    rayon::join(
                        || fog_volumes::collect_fog_volumes(world, &frustum, cam_pos, gpu_fog_volumes),
                        || fog_height_reference(world, cam_pos),
                    )
                },
            )
        },
    );
    let tlas_policy = static_summary.tlas_policy;
    // #7152 — TSD-4.1 terrain patches: copies of their base cells' draws,
    // appended before the sort.
    crate::terrain_patches::emit_patch_draws(world, cam_pos, vp_mat, camera_fov_y, draw_commands);

    let n_draws = draw_commands.len();
    // Particle billboards — see `render::particles::emit_particles`.
    let t_particles = mark(profile);
    particles::emit_particles(
        world,
        particle_quad_handle,
        cam_pos,
        vp_mat,
        &frustum,
        draw_commands,
        material_table,
    );

    // Sort: opaque → decal → alpha.
    //
    // Opaque: group by (pipeline_key, depth_state, mesh, texture) to
    // maximize instanced draw batching — consecutive draws sharing
    // mesh+pipeline+depth_state merge into a single cmd_draw_indexed
    // and pay zero state-change cost across the batch boundary. Depth
    // is a tie-breaker within each group (front-to-back for early-Z).
    // This trades some early-Z benefit for dramatically fewer draw
    // calls on scenes with many identical meshes (e.g. 400 rocks → 1
    // instanced draw instead of 400). #272 + #398.
    //
    // Alpha-blend: must remain back-to-front (depth-primary) for correct
    // transparency ordering — instancing is irrelevant here.
    //
    // #934 / PERF-DC-01, re-measured for #2173 — rayon's fork-join
    // overhead loses to serial `sort_unstable_by_key` below ~3K elements
    // on the closure-extracted key.
    //
    // Re-measured 2026-07-25 on a 7950X after `883f57cd` widened the sort
    // key from 10 to 11 tuples (the stable surface ID), which raised
    // per-comparison cost and moved the crossover UP. Run
    // `manual_bench_draw_sort_serial_vs_parallel` in
    // `byroredux/src/render/draw_sort_key_tests.rs` to reproduce:
    //
    //     N=  400: serial  24µs vs parallel  30µs (serial 19% faster)
    //     N=  800: serial  54µs vs parallel  71µs (serial 24% faster)
    //     N= 1500: serial 115µs vs parallel 144µs (serial 20% faster)
    //     N= 2000: serial 161µs vs parallel 198µs (serial 19% faster)
    //     N= 2250: serial 204µs vs parallel 222µs (serial  8% faster)
    //     N= 2750: serial 293µs vs parallel 300µs (≈ tied)
    //     N= 3000: serial 348µs vs parallel 362µs (≈ tied, run-to-run
    //              ratios straddled 1.0 across three runs)
    //     N= 5000: serial 596µs vs parallel 446µs (parallel 34% faster)
    //     N=  10K: serial 1429µs vs parallel 873µs (parallel 64% faster)
    //
    // The old table put N=2000 at "tied" and set the threshold there. With
    // the wider key serial is still ~19% ahead at 2000 and holds through
    // ~2750, so the old constant dispatched to rayon across a whole band
    // where serial wins. 3000 is the first size where the two are reliably
    // interchangeable and above which parallel pulls away.
    //
    // PERF-D2-03 / #2691 — the old prose here claimed "typical Bethesda cell
    // counts sit in 400–1500 … so serial remains the common path either way".
    // The gate is applied to the raster-visible prefix, not the complete
    // `bench_draws_cmds` stream: RT-only occluders remain in the latter but
    // never reach the raster sorter. The bench summary now records the exact
    // gated population as `bench_draws_raster_cmds`; use that column when
    // deciding which branch a runtime baseline takes. Read the TSVs directly
    // rather than transcribing counts here, per the audit's cite-don't-copy
    // rule — a number copied here is a number that rots.
    // The 2026-09-03 captures in those five TSVs are all below the gate,
    // including FO4: its large total command stream does not establish that
    // the parallel raster branch ran.
    //
    // The constant is unaffected: the crossover table above is what places it,
    // and it still holds. This note exists so the next person tuning it does
    // not reason from the stale band and lower the gate back into the
    // 2000–2750 range where that same table measures serial winning. The

    // threshold is applied to the raster-visible prefix, not the complete
    // instance/TLAS list: RT-only occluders never enter a raster batch and
    // do not benefit from pipeline/mesh/depth ordering. Large visible sets
    // still use `par_sort_unstable_by_key`; scenes whose total draw count is
    // large only because of off-frustum ray-query occluders avoid sorting
    // that tail entirely.
    let ms_particles = took(t_particles);
    let t_sort = mark(profile);
    let raster_draws = sort_draw_commands(draw_commands);
    let ms_sort = took(t_sort);
    // ⚠ No-resort contract (#1026 / F-WAT-05).
    //
    // The water-plane re-emit below records each WaterDrawCommand's
    // `instance_index` as the current position into `draw_commands`.
    // The renderer relies on that index pointing at the same draw
    // slot at GPU upload time (the SSBO is built by iterating
    // `draw_commands` in order — frustum-culled draws keep their
    // slot per #516, so the vec position is the slot). Any code
    // path that re-sorts `draw_commands` AFTER the water emit below
    // breaks this contract silently — the recorded `instance_index`
    // would now point at a different draw whose model matrix /
    // material is wrong for the water shader.
    //
    // The defensive gate is a `debug_assert!` in
    // `VulkanContext::draw_frame` (immediately before the
    // water-pipeline loop) using
    // `byroredux_renderer::vulkan::water::water_commands_match_draw_slots`
    // — see the function's doc-comment for the predicate.

    if profile {
        log::info!(
            "build_render_data: skinned={ms_skin:.2}ms static_loop={ms_static:.2}ms ({n_draws} draws, {raster_draws} raster) particles={ms_particles:.2}ms sort={ms_sort:.2}ms lights={ms_lights:.2}ms"
        );
    }

    // Camera position.
    let camera_pos = if let Some(active) = world.try_resource::<ActiveCamera>() {
        let cam_entity = active.0;
        drop(active);
        let tq = world.query::<Transform>();
        tq.and_then(|q| {
            q.get(cam_entity)
                .map(|t| [t.translation.x, t.translation.y, t.translation.z])
        })
        .unwrap_or([0.0; 3])
    } else {
        [0.0; 3]
    };

    let interior_show_sky = world
        .try_resource::<crate::components::InteriorSkyExposureRes>()
        .is_some_and(|exposure| exposure.0);
    // Read before the lighting guard: it takes `SkyParamsRes`, which is never taken while
    // `CellLightingRes` is held (#7473, `docs/engine/ecs.md`).
    let exterior_haze_floor = exterior_haze_floor_now(world);
    // Cell ambient color (or default).
    let cell_lit = world.try_resource::<CellLightingRes>();
    // XCLL ambient passed through as-is — except on interiors, where the
    // flat fill is scaled down (#5158): the authored 0-1 XCLL triple is a
    // Gamebryo-compatibility fill, and at pass-through strength it lifts
    // every unlit surface to the same level, which the auto-exposure meter
    // then normalizes into the bleached-room look (measured on the FNV
    // Prospector Saloon 2026-10-01: interior metered ~5× brighter than the
    // same pipeline's exterior operating point). Halving the fill keeps the
    // room's light balance on the key lights + path-traced GI instead, so
    // unlit corners go dark the way the authored space reads in-game.
    // Skyrim interiors bypass this term entirely (DALC cube, REND-#1452),
    // and exteriors keep the pass-through: their ambient comes from the
    // weather path with its own calibration.
    let ambient = cell_lit
        .as_ref()
        .map(|l| {
            if l.is_interior {
                let scale = interior_ambient_scale();
                l.ambient.map(|channel| channel * scale)
            } else {
                l.ambient
            }
        })
        .unwrap_or([0.08, 0.08, 0.08]);
    // Retain the authored fog color and legacy ramp for diagnostics and
    // compatibility UBOs. The active path consumes `fog_medium`; exterior
    // weather updates all of these values together in `weather_system`.
    // The renderer consumes the fog colour as in-scattered radiance; the
    // authored value is a display-space blend target, so decode it here — the
    // single place it becomes renderer input (`CellLightingRes` keeps the
    // authored value for `light.dump` / `env.health`). See
    // `fog::fog_colour_radiance`.
    let fog_color = crate::fog::fog_colour_radiance(
        cell_lit.as_ref().map(|l| l.fog_color).unwrap_or([0.0; 3]),
    );
    // CLMT-authored fog_near can be negative. Clamp only the retained legacy
    // value; the canonical medium was already fit from the original ramp at
    // translation time. This keeps the camera and composite UBOs aligned.
    let fog_near = cell_lit
        .as_ref()
        .map(|l| l.fog_near.max(0.0))
        .unwrap_or(0.0);
    let fog_far = cell_lit.as_ref().map(|l| l.fog_far).unwrap_or(0.0);
    let authored_fog_medium = cell_lit
        .as_ref()
        .map(|lighting| lighting.fog_medium)
        .unwrap_or_default();
    // `BYRO_FOG_NEAR` / `BYRO_FOG_FAR` overrides (Bethesda units) for
    // offline / diagnostic renders. The authored weather/XCLL ramp matches
    // the original game's ~tens-of-K-BU view distance; when inspecting the
    // distant-terrain LOD ring (`cell_loader::terrain_lod`, ~197K BU) those
    // values wash the far terrain to the fog colour, so this lever lets a
    // capture push fog out to match. Applied at this single consumption
    // point (downstream of `weather_system`'s per-frame fog write) so it is
    // authoritative every frame. Cached so the hot path doesn't `getenv`
    // per frame. No-op when unset. Mirrors the `BYRO_HOUR` convention.
    let (fog_near, fog_far, fog_overridden) = apply_fog_overrides(fog_near, fog_far);
    // VLM-INT-008 — decided once, so what is applied below is what `env.health` reports.
    let aperture_dust_floor = !fog_overridden
        && cell_lit.as_ref().is_some_and(|lighting| lighting.is_interior)
        && (interior_show_sky
            || gpu_fog_volumes.iter().any(|volume| {
                volume.profile_params[0]
                    == byroredux_renderer::vulkan::volumetrics::FOG_VOLUME_PROFILE_LIGHT_SHAFT
            })
            // #4799 — answered by the static walk that already read both
            // fields, not by rescanning the sorted list every frame.
            || static_summary.saw_architecture_glass
            || static_summary.saw_daylight_backdrop);
    // Diagnostic overrides deliberately bypass the load-time table. Keep the
    // normal hot path conversion-free; only an explicitly enabled override
    // pays the fit here.
    let fog_medium = if fog_overridden {
        crate::fog::FogMedium::from_legacy_ramp(fog_near, fog_far, None)
    } else {
        authored_fog_medium
    }
    // VLM-SH-010 — the exterior haze floor, the exterior counterpart of the interior dust floor below:
    // an engine-supplied minimum so sunlight shafts read on clear weather. Exterior only, and not when a
    // diagnostic fog override is steering the medium.
    .with_exterior_haze_floor(if !fog_overridden
        && cell_lit.as_ref().is_some_and(|lighting| !lighting.is_interior)
    {
        exterior_haze_floor
    } else {
        0.0
    })
    .with_sky_aperture_dust_floor(aperture_dust_floor);
    // Retain the authored XCLL cubic-fog curve for diagnostics and a future
    // explicit compatibility toggle. The physical path does not evaluate it.
    let fog_clip = cell_lit
        .as_ref()
        .and_then(|l| l.fog_clip)
        .unwrap_or(0.0)
        .max(0.0);
    let fog_power = cell_lit
        .as_ref()
        .and_then(|l| l.fog_power)
        .unwrap_or(0.0)
        .max(0.0);
    drop(cell_lit);
    // Recorded after the lighting guard is gone, so no two resource locks are held together.
    if let Some(mut applied) = world.try_resource_mut::<crate::fog::ApertureDustFloorApplied>() {
        applied.0 = Some(aperture_dust_floor);
    }

    // Sky params (TOD palette + cloud scroll + sun + DALC cube) — see
    // `render::sky::build_sky_params`.
    let mut sky = sky::build_sky_params(world);
    sky.interior_daylight_backdrop = static_summary.saw_daylight_backdrop;

    // Water-plane re-emit — see `render::water::reemit_water_planes`.
    // MUST run after the sort above and before the renderer consumes
    // draw_commands (no-resort contract, #1026 / F-WAT-05).
    water::reemit_water_planes(world, draw_commands, water_commands);

    RenderFrameView {
        raster_draw_count: raster_draws as u32,
        view_proj,
        camera_pos,
        render_origin: render_origin.to_array(),
        ambient,
        fog_color,
        fog_near,
        fog_far,
        fog_medium,
        fog_clip,
        fog_power,
        fog_height_reference: fog_height_ref,
        sky,
        cam_right: cam_right.to_array(),
        cam_up: cam_up.to_array(),
        cam_forward: cam_forward.to_array(),
        proj_mat: proj_mat.to_cols_array(),
        camera_near,
        camera_far,
        camera_fov_y,
        aperture,
        focus_dist,
        has_effect_soft_material,
        tlas_policy,
    }
}

/// #3231 — per-frame morph-weight GPU upload. Deliberately called
/// separately from `build_render_data` rather than folded into it:
/// `build_render_data` takes `world: &World` only (it's a pure
/// CPU-side collection pass with no live device access), while this
/// needs `&mut VulkanContext` to write `MorphSlot`'s host-visible
/// weight buffers. See `skinned::update_morph_weights`'s doc for the
/// full reasoning; call this once per frame, any time after
/// `build_render_data` (order between the two doesn't matter — the
/// weight write and the draw-command build are independent).
pub(crate) fn update_morph_weights(world: &World, ctx: &mut byroredux_renderer::VulkanContext) {
    skinned::update_morph_weights(world, ctx);
}

// Per-section sub-modules (TD9-001 sweep, #1115). Each sibling owns
// one of the 8 query families in `build_render_data`; the parent
// orchestrator above acquires the World queries once and threads
// references through.
mod camera;
pub(crate) use camera::px_per_unit_at_unit_depth;
mod fog_volumes;
// `pub(crate)` so the `light.atten` console command (REND-#1451) can
// read `LIGHT_RANGE_EXTENSION` to report the effective brightness at
// the authored radius.
pub(crate) mod groundcover;
mod hair_edges;
pub(crate) mod lights;
mod particles;
mod skinned;
// `pub(crate)` so the `sky.dump` console command reads the exact
// per-frame `SkyParams` the renderer receives.
pub(crate) mod sky;
pub(crate) mod static_meshes;
mod water;
mod visibility;
pub(crate) use water::WaterDrawIndexScratch;

#[cfg(test)]
mod bone_palette_overflow_tests;
#[cfg(test)]
mod directional_upload_tests;
#[cfg(test)]
pub(crate) mod draw_sort_key_tests;
#[cfg(test)]
mod env_var_cache_tests;
#[cfg(test)]
mod eye_pack_tests;
#[cfg(test)]
mod fog_curve_propagation_tests;
#[cfg(test)]
mod frustum_tests;
#[cfg(test)]
mod groundcover_hasher_tests;
#[cfg(test)]
mod parallax_alpha_gate_tests;
#[cfg(test)]
mod tint_alpha_gate_tests;
#[cfg(test)]
mod render_origin_shared_tests;
#[cfg(test)]
mod skin_offsets_hasher_tests;
#[cfg(test)]
mod sort_key_tests;
#[cfg(test)]
mod static_mesh_fx_skip_tests;
#[cfg(test)]
mod variant_pack_gating_tests;
#[cfg(test)]
mod water_wave_params_tests;
