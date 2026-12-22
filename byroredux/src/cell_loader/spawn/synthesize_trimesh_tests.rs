//! Collision-proxy synthesis + trimesh-ghost spawn tests.
//!
//! Extracted from `spawn.rs`'s inline test module (#2410 / TD1-007).

use super::{
    missing_collision_fallback, render_geometry_can_collide, spawn_packed_collision_proxy, spawn_trimesh_collider_ghost,
    synthesize_packed_collision_proxy, synthesize_static_trimesh, transformed_mesh_aabb,
    MissingCollisionFallback, ProxyMeshGeometry,
};
use byroredux_core::{
    ecs::{
        components::{
            CollisionShape, MeshHandle, MotionType, PhysicsSourceForm, RenderLayer, RigidBodyData,
        },
        World,
    },
    form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId},
    math::{Quat, Vec3},
};
use byroredux_nif::import::collision::CollisionAuthoringSummary;
use byroredux_nif::import::{BsEffectShaderData, ImportedMaterial};
use byroredux_physics::{physics_sync_system, PhysicsWorld, RapierHandles};

/// A single unit triangle synthesizes into a 1-triangle TriMesh
/// with a Static body. Baseline that the geometry round-trips.
#[test]
fn single_triangle_round_trips() {
    let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let indices = [0u32, 1, 2];
    let (shape, body) = synthesize_static_trimesh(&positions, &indices).expect("one triangle");
    match shape {
        CollisionShape::TriMesh { vertices, indices } => {
            assert_eq!(vertices.len(), 3);
            assert_eq!(&*indices, &[[0, 1, 2]]);
        }
        other => panic!("expected TriMesh, got {other:?}"),
    }
    assert_eq!(body.motion_type, MotionType::Static);
}

/// LAND terrain and NIF architecture both call this helper for missing
/// authored collision. Pin the shared floor contract: one static physics
/// proxy, with no render mesh/BLAS payload of its own.
#[test]
fn floor_collider_ghost_is_static_and_renderer_free() {
    let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let indices = [0u32, 1, 2];
    let mut world = World::new();

    assert!(spawn_trimesh_collider_ghost(
        &mut world,
        &positions,
        &indices,
        byroredux_core::ecs::components::Transform::IDENTITY,
        None,
        None,
    ));

    let shape_q = world
        .query::<CollisionShape>()
        .expect("ghost must carry CollisionShape");
    let (entity, _) = shape_q.iter().next().expect("one collider ghost");
    assert_eq!(shape_q.iter().count(), 1);

    let body_q = world
        .query::<RigidBodyData>()
        .expect("ghost must carry RigidBodyData");
    assert_eq!(
        body_q
            .get(entity)
            .expect("same ghost owns the body")
            .motion_type,
        MotionType::Static
    );

    let mesh_q = world.query::<MeshHandle>();
    assert!(
        mesh_q.as_ref().is_none_or(|q| !q.contains(entity)),
        "physics floor proxy must not create an extra raster/TLAS instance"
    );
}

#[test]
fn placement_trimesh_ghost_keeps_reference_ownership_backlink() {
    let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let indices = [0u32, 1, 2];
    let mut world = World::new();
    let mut pool = FormIdPool::new();
    let source_form = pool.intern(FormIdPair {
        plugin: PluginId::from_filename("Skyrim.esm"),
        local: LocalFormId(0x1234),
    });

    assert!(spawn_trimesh_collider_ghost(
        &mut world,
        &positions,
        &indices,
        byroredux_core::ecs::components::Transform::IDENTITY,
        Some(source_form),
        None,
    ));

    let backlink = world
        .query::<PhysicsSourceForm>()
        .and_then(|query| query.iter().next().map(|(_, source)| *source));
    assert_eq!(backlink, Some(PhysicsSourceForm(source_form)));
}

/// Regression for #3064: the synthesized shape stays in canonical local
/// space and the shared PHYSAL converter applies the ghost's placement
/// scale once. A 2× placement must therefore produce a 2× collider, not
/// the broken 4× result from baking scale at both sites.
#[test]
fn placement_scale_is_applied_once_by_the_shared_converter() {
    let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let indices = [0u32, 1, 2];
    let mut world = World::new();
    world.register::<RapierHandles>();
    world.insert_resource(PhysicsWorld::new());

    assert!(spawn_trimesh_collider_ghost(
        &mut world,
        &positions,
        &indices,
        byroredux_core::ecs::components::Transform::new(Vec3::ZERO, Quat::IDENTITY, 2.0),
        None,
        None,
    ));
    physics_sync_system(&world, 0.0);

    let physics = world.resource::<PhysicsWorld>();
    let nearby = physics.colliders_near_xz(0.5, 0.0, 0.0, 4.0);
    assert_eq!(nearby.len(), 1, "the ghost must register one collider");
    let aabb = &nearby[0];
    assert!((aabb.aabb_max[0] - 2.0).abs() < 1e-4, "{aabb:?}");
    assert!((aabb.aabb_max[1] - 2.0).abs() < 1e-4, "{aabb:?}");
}

/// Fewer than 3 indices → no triangle → `None`.
#[test]
fn degenerate_index_count_returns_none() {
    let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
    assert!(synthesize_static_trimesh(&positions, &[0, 1]).is_none());
    assert!(synthesize_static_trimesh(&positions, &[]).is_none());
}

/// Triangles that reference out-of-range vertices are dropped (a
/// corrupt index buffer must not reach parry3d's trimesh builder,
/// which would panic). When every triangle is out of range the
/// result is `None`.
#[test]
fn out_of_range_indices_are_dropped() {
    let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    // Second triangle references vertex 9 (out of range, only 3
    // verts). First triangle is valid.
    let indices = [0u32, 1, 2, 0, 1, 9];
    let (shape, _) = synthesize_static_trimesh(&positions, &indices).expect("one valid triangle");
    match shape {
        CollisionShape::TriMesh { indices, .. } => {
            assert_eq!(&*indices, &[[0, 1, 2]], "out-of-range triangle dropped");
        }
        other => panic!("expected TriMesh, got {other:?}"),
    }
    // All-out-of-range → None.
    let all_bad = [9u32, 10, 11];
    assert!(synthesize_static_trimesh(&positions, &all_bad).is_none());
}

#[test]
fn collision_authoring_selects_packed_proxy_only_for_safe_layers() {
    let packed = CollisionAuthoringSummary {
        new_physics: 1,
        ..Default::default()
    };
    assert_eq!(
        missing_collision_fallback(true, packed, RenderLayer::Clutter),
        MissingCollisionFallback::PackedAabbProxy,
    );
    assert_eq!(
        missing_collision_fallback(true, packed, RenderLayer::Actor),
        MissingCollisionFallback::PackedAabbProxy,
    );
    assert_eq!(
        missing_collision_fallback(true, packed, RenderLayer::Architecture),
        MissingCollisionFallback::ArchitectureTriMesh,
    );
    assert_eq!(
        missing_collision_fallback(true, packed, RenderLayer::Decal),
        MissingCollisionFallback::None,
    );
    assert_eq!(
        missing_collision_fallback(
            true,
            CollisionAuthoringSummary::default(),
            RenderLayer::Clutter,
        ),
        MissingCollisionFallback::None,
        "clutter with no authored packed collision must remain non-colliding",
    );
    assert_eq!(
        missing_collision_fallback(false, packed, RenderLayer::Clutter),
        MissingCollisionFallback::None,
        "decoded collision always wins over a compatibility proxy",
    );
}

#[test]
fn packed_proxy_aabb_unions_mesh_local_transforms() {
    let a = [[-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]];
    let b = [[0.0, 0.0, 0.0], [2.0, 4.0, 6.0]];
    let (min, max) = transformed_mesh_aabb([
        ProxyMeshGeometry {
            positions: &a,
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: 1.0,
        },
        ProxyMeshGeometry {
            positions: &b,
            translation: Vec3::new(10.0, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: 0.5,
        },
    ])
    .expect("finite mesh geometry must produce an AABB");

    assert_eq!(min, Vec3::new(-1.0, -2.0, -3.0));
    assert_eq!(max, Vec3::new(11.0, 2.0, 3.0));
}

/// The proxy stays in placement-local units: `ref_scale` gates finiteness
/// but never multiplies the half-extents. The shared converter owns scale
/// application (#3959) — see
/// `packed_proxy_placement_scale_is_applied_once_end_to_end` for the
/// composed result.
#[test]
fn packed_proxy_keeps_half_extents_in_placement_local_units() {
    let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
        vec![[-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    mesh.translation = [4.0, 5.0, 6.0];

    let (center, shape) = synthesize_packed_collision_proxy(&[mesh], 2.0)
        .expect("finite render geometry must produce a packed-Havok proxy");
    assert_eq!(center, Vec3::new(4.0, 5.0, 6.0));
    match shape {
        CollisionShape::Cuboid { half_extents } => {
            // Authored local half-extents, NOT `× ref_scale`. The old
            // behaviour asserted `(2, 4, 6)` here and certified the very
            // double-application #3959 was filed for.
            assert_eq!(half_extents, Vec3::new(1.0, 2.0, 3.0));
        }
        other => panic!("expected Cuboid, got {other:?}"),
    }
}

/// Regression for #3959, the end-to-end form of
/// `placement_scale_is_applied_once_by_the_shared_converter` (#3064's
/// trimesh sibling). Spawn the ghost under a scaled placement root, run
/// transform propagation, then `physics_sync_system`, and assert the
/// collider Rapier actually holds is `ref_scale¹` — not `ref_scale²`.
///
/// The producer-isolation test above cannot see this: it stops before
/// propagation composes `ref_scale` onto the ghost's `GlobalTransform`
/// and before `collision_shape_to_parts` multiplies by it.
#[test]
fn packed_proxy_placement_scale_is_applied_once_end_to_end() {
    use crate::cell_loader::nif_import_registry::CachedNifImport;
    use byroredux_core::ecs::{GlobalTransform, Transform};

    // A unit cube: authored half-extents (1,1,1), centered on the origin
    // so the ghost's local center is zero and the composed world center
    // lands on the placement root.
    let mesh = byroredux_nif::import::ImportedMesh::from_geometry(
        vec![[-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    let cached = CachedNifImport {
        meshes: vec![mesh],
        beam_volumes: Default::default(),
        synthesized_collision: Default::default(),
        alpha_test_surface: Default::default(),
        geometry_dedup: Vec::new(),
        collisions: Vec::new(),
        collision_authoring: CollisionAuthoringSummary {
            new_physics: 1,
            ..Default::default()
        },
        lights: Vec::new(),
        particle_emitters: Vec::new(),
        embedded_clip: None,
        graph_sequences: Vec::new(),
        object_sequences: Vec::new(),
        placement_root_billboard: None,
        speedtree_wind: None,
        bsx_flags: 0,
        generated_tree: false,
        behavior_graph_file: None,
        graph_nodes: None,
        cell_skin: None,
        phantom_bounds: None,
        root_flags: 0,
        attach_light_offset: None,
        projectile_offset: None,
        attach_points: None,
        child_attach_connections: None,
        furniture: None,
        pre_merge_materials: Vec::new(),
    };

    let mut world = World::new();
    world.register::<RapierHandles>();
    world.insert_resource(PhysicsWorld::new());

    // The placement root exactly as `spawn_placement_root` builds it.
    let root = world.spawn();
    world.insert(root, Transform::new(Vec3::ZERO, Quat::IDENTITY, 2.0));
    world.insert(root, GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 2.0));

    assert!(spawn_packed_collision_proxy(
        &mut world,
        &cached,
        root,
        byroredux_core::ecs::components::Transform::new(Vec3::ZERO, Quat::IDENTITY, 2.0),
        None,
        RenderLayer::Clutter,
    ));

    // PostUpdate propagation overwrites the ghost's seeded scale of 1.0
    // with `parent_scale × local_scale` = 2.0 before Physics runs.
    let mut propagate = byroredux_core::ecs::systems::make_transform_propagation_system();
    propagate(&world, 0.0);
    physics_sync_system(&world, 0.0);

    let physics = world.resource::<PhysicsWorld>();
    let nearby = physics.colliders_near_xz(0.5, 0.0, 0.0, 16.0);
    assert_eq!(nearby.len(), 1, "the proxy must register one collider");
    let aabb = &nearby[0];
    // 1.0 authored × 2.0 placement = 2.0. The pre-fix code produced 4.0.
    assert!(
        (aabb.aabb_max[0] - 2.0).abs() < 1e-4,
        "half-extent must be ref_scale^1, got {aabb:?}"
    );
    assert!(
        (aabb.aabb_max[1] - 2.0).abs() < 1e-4,
        "half-extent must be ref_scale^1, got {aabb:?}"
    );
}

/// Regression for #2543: an extreme-but-finite authored extent must not
/// hand back a `Cuboid` whose half-extents dwarf the world — it must
/// clamp to `RT_ABSOLUTE_PRECISION_CEILING`.
///
/// Driven by corrupt *geometry* since #3959: `ref_scale` no longer enters
/// this product at all. The scale half of #2543's guarantee now lives at
/// `clamp_shape_extent` (`crates/physics/src/convert.rs`), which re-applies
/// the same ceiling after multiplying by `GlobalTransform::scale` — pinned
/// there by `huge_placement_scale_clamps_to_sane_ceiling`.
#[test]
fn packed_proxy_clamps_extreme_finite_extent() {
    let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
        vec![[-1.0e30, -2.0e30, -3.0e30], [1.0e30, 2.0e30, 3.0e30]],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    mesh.translation = [4.0, 5.0, 6.0];

    // Large enough to blow well past `RT_ABSOLUTE_PRECISION_CEILING`
    // (~1e6) but nowhere near `f32::MAX` (~3.4e38), so the extent stays
    // finite — this is the "corrupt-but-finite" case the debug assert
    // alone can't catch in release builds.
    let (_, shape) = synthesize_packed_collision_proxy(&[mesh], 1.0)
        .expect("a finite (if extreme) extent must still produce a clamped proxy");
    match shape {
        CollisionShape::Cuboid { half_extents } => {
            assert!(
                half_extents.is_finite(),
                "clamped half_extents must stay finite: {half_extents:?}"
            );
            assert!(
                half_extents.x <= super::super::references::RT_ABSOLUTE_PRECISION_CEILING
                    && half_extents.y <= super::super::references::RT_ABSOLUTE_PRECISION_CEILING
                    && half_extents.z <= super::super::references::RT_ABSOLUTE_PRECISION_CEILING,
                "half_extents {half_extents:?} must be clamped to the sane-magnitude ceiling"
            );
        }
        other => panic!("expected Cuboid, got {other:?}"),
    }
}

/// Regression for #2543: a non-finite product (an `f32` overflow while
/// differencing the union bounds) must reject the proxy outright rather
/// than propagate `Infinity`/`NaN` half-extents into the ECS.
///
/// Both extremes are individually finite and survive the per-point
/// `is_finite` filter; it is `max - min` = 6.0e38 that overflows. Since
/// #3959 this is the only route to a non-finite product here — the
/// former one (`ref_scale = f32::MAX`) no longer multiplies anything.
#[test]
fn packed_proxy_rejects_non_finite_half_extents() {
    let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
        vec![[-3.0e38, -3.0e38, -3.0e38], [3.0e38, 3.0e38, 3.0e38]],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    mesh.translation = [4.0, 5.0, 6.0];

    assert!(
        synthesize_packed_collision_proxy(&[mesh], 1.0).is_none(),
        "an overflowing (non-finite) half-extents product must reject the proxy"
    );
}

/// Regression for #2531 / NIFAL-D6-NEW-01: a skinned mesh's bind-pose
/// `positions` (splayed T-pose-wide) must NOT be unioned directly into
/// the proxy AABB — the mesh's own pose-independent `local_bound_*`
/// (deliberately tight here) must be used instead. Proves the fix by
/// using positions wide enough that, if they leaked through unfiltered,
/// the resulting cuboid would be far larger than the tight bound allows.
#[test]
fn packed_proxy_uses_local_bound_not_bind_pose_positions_for_skinned_mesh() {
    let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
        // T-pose-wide bind-pose positions — splayed limbs, ±50 units.
        vec![[-50.0, 0.0, 0.0], [50.0, 0.0, 0.0]],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    mesh.skin = Some(byroredux_nif::import::ImportedSkin::default());
    // Tight, pose-independent local bound — what the fix must use instead.
    mesh.local_bound_center = [0.0, 0.0, 0.0];
    mesh.local_bound_radius = 2.0;

    let (center, shape) = synthesize_packed_collision_proxy(&[mesh], 1.0)
        .expect("a skinned-only mesh set must still produce a proxy (not #2355's regression)");
    assert_eq!(center, Vec3::ZERO);
    match shape {
        CollisionShape::Cuboid { half_extents } => {
            assert!(
                half_extents.x <= 2.0 && half_extents.y <= 2.0 && half_extents.z <= 2.0,
                "half_extents {half_extents:?} must come from the tight local_bound_radius \
                 (2.0), not the ±50 bind-pose positions — a T-pose leaking through would \
                 produce half_extents around 50.0"
            );
        }
        other => panic!("expected Cuboid, got {other:?}"),
    }
}

/// Companion: a rigid (non-skinned) mesh and a skinned mesh together
/// must union BOTH contributions — the rigid mesh's real positions and
/// the skinned mesh's local bound sphere — into one proxy, proving the
/// skin filter doesn't silently drop the rigid geometry it sits
/// alongside (e.g. a creature's non-skinned prop/weapon submesh).
#[test]
fn packed_proxy_unions_rigid_positions_and_skinned_local_bound() {
    let rigid = byroredux_nif::import::ImportedMesh::from_geometry(
        vec![[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    let mut skinned = byroredux_nif::import::ImportedMesh::from_geometry(
        vec![[-50.0, -50.0, -50.0], [50.0, 50.0, 50.0]],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    skinned.skin = Some(byroredux_nif::import::ImportedSkin::default());
    skinned.translation = [10.0, 0.0, 0.0];
    skinned.local_bound_center = [0.0, 0.0, 0.0];
    skinned.local_bound_radius = 1.0;

    let (_, shape) = synthesize_packed_collision_proxy(&[rigid, skinned], 1.0)
        .expect("mixed rigid + skinned mesh set must produce a proxy");
    match shape {
        CollisionShape::Cuboid { half_extents } => {
            // Rigid mesh spans x in [0, 1]; skinned sphere (radius 1,
            // translated +10) spans x in [9, 11] — union half-extent
            // on X must reach at least (11 - 0) / 2 = 5.5, and must NOT
            // reach anywhere near the skinned mesh's raw ±50 extent
            // (which would push it to ~30).
            assert!(
                half_extents.x >= 5.0,
                "union must include both meshes' contributions: {half_extents:?}"
            );
            assert!(
                half_extents.x < 15.0,
                "the skinned mesh's raw ±50 bind-pose positions must not leak into \
                 the union: {half_extents:?}"
            );
        }
        other => panic!("expected Cuboid, got {other:?}"),
    }
}

#[test]
fn packed_proxy_is_keyframed_and_parented_to_visual_placement() {
    use crate::cell_loader::nif_import_registry::CachedNifImport;
    use byroredux_core::ecs::{GlobalTransform, Parent, Transform};

    let mesh = byroredux_nif::import::ImportedMesh::from_geometry(
        vec![[-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    let cached = CachedNifImport {
        meshes: vec![mesh],
        beam_volumes: Default::default(),
        synthesized_collision: Default::default(),
        alpha_test_surface: Default::default(),
        geometry_dedup: Vec::new(),
        collisions: Vec::new(),
        collision_authoring: CollisionAuthoringSummary {
            new_physics: 1,
            ..Default::default()
        },
        lights: Vec::new(),
        particle_emitters: Vec::new(),
        embedded_clip: None,
        graph_sequences: Vec::new(),
        object_sequences: Vec::new(),
        placement_root_billboard: None,
        speedtree_wind: None,
        bsx_flags: 0,
        generated_tree: false,
        behavior_graph_file: None,
        graph_nodes: None,
        cell_skin: None,
        phantom_bounds: None,
        root_flags: 0,
        attach_light_offset: None,
        projectile_offset: None,
        attach_points: None,
        child_attach_connections: None,
        furniture: None,
        pre_merge_materials: Vec::new(),
    };
    let mut world = World::new();
    let root = world.spawn();
    world.insert(root, Transform::default());
    world.insert(root, GlobalTransform::default());

    assert!(spawn_packed_collision_proxy(
        &mut world,
        &cached,
        root,
        byroredux_core::ecs::components::Transform::new(Vec3::new(10.0, 20.0, 30.0), Quat::IDENTITY, 1.0),
        None,
        RenderLayer::Clutter,
    ));

    let bodies = world
        .query::<RigidBodyData>()
        .expect("proxy must carry a rigid body");
    let (proxy, body) = bodies.iter().next().expect("one proxy body");
    assert_eq!(body.motion_type, MotionType::Keyframed);
    let parents = world.query::<Parent>().expect("proxy must be parented");
    assert_eq!(parents.get(proxy).map(|p| p.0), Some(root));
    let meshes = world.query::<MeshHandle>();
    assert!(meshes.as_ref().is_none_or(|q| !q.contains(proxy)));
}

/// VFX sheets must never become solid colliders. Skyrim's `FXrapidsBig01`
/// (two alpha-blended `BSEffectShaderProperty` quads, no bhk) was spawning a
/// 2.6k-unit zero-thickness `Fixed TriMesh` across Riverwood's riverbank and
/// wedged the character capsule against it.
#[test]
fn effect_shader_sheets_do_not_synthesize_collision() {
    let none = CollisionAuthoringSummary::default();
    let solid = ImportedMaterial::default();
    assert!(render_geometry_can_collide(&solid, none, || false));

    let effect = ImportedMaterial {
        effect_shader: Some(BsEffectShaderData::default()),
        ..Default::default()
    };
    assert!(!render_geometry_can_collide(&effect, PACKED, || false));

    // #6519 — a Starfield material-reference stub never fills `effect_shader`;
    // the kind tag the stub arm still sets is what marks it.
    let stub = ImportedMaterial {
        effect_shader: None,
        material_kind: byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER,
        ..Default::default()
    };
    assert!(!render_geometry_can_collide(&stub, PACKED, || false));
    assert!(!render_geometry_can_collide(&stub, none, || false));

    let decal = ImportedMaterial { is_decal: true, ..Default::default() };
    assert!(!render_geometry_can_collide(&decal, PACKED, || false));

    let tested = ImportedMaterial { alpha_test: true, ..Default::default() };
    assert!(!render_geometry_can_collide(&tested, PACKED, || false));
}

/// The closure [`render_geometry_can_collide`] asks, counting its calls.
fn asked(calls: &std::cell::Cell<u32>, answer: bool) -> impl FnOnce() -> bool + '_ {
    move || {
        calls.set(calls.get() + 1);
        answer
    }
}

/// Refs #6677 — an alpha-tested mesh is a cutout, unless its NIF authored collision the importer
/// cannot read AND its own alpha test discards (almost) none of the surface it draws: the Med-Tek
/// floor plates are alpha-tested bodies, and a corpse on one fell through the tile without this.
#[test]
fn alpha_tested_meshes_collide_only_where_authored_and_measured_opaque() {
    let tested = ImportedMaterial { alpha_test: true, ..Default::default() };
    let nothing = CollisionAuthoringSummary::default();
    let precombine = CollisionAuthoringSummary { external: 1, ..Default::default() };

    assert!(render_geometry_can_collide(&tested, PACKED, || true), "packed + opaque in practice: a body");
    assert!(!render_geometry_can_collide(&tested, PACKED, || false), "packed + a real cutout: still a cutout");
    assert!(render_geometry_can_collide(&tested, precombine, || true), "a precombine's bodies are its _physics.nif");
    assert!(!render_geometry_can_collide(&tested, nothing, || true), "no collision authored: nothing says it is a body");

    // The texture is read only for a mesh nothing else has decided: not for an opaque mesh, a
    // decal, an effect sheet, or a cutout whose NIF authored no body.
    let calls = std::cell::Cell::new(0);
    assert!(render_geometry_can_collide(&ImportedMaterial::default(), PACKED, asked(&calls, true)));
    let decal = ImportedMaterial { alpha_test: true, is_decal: true, ..Default::default() };
    assert!(!render_geometry_can_collide(&decal, PACKED, asked(&calls, true)), "a decal stays an overlay");
    let effect = ImportedMaterial {
        alpha_test: true,
        effect_shader: Some(BsEffectShaderData::default()),
        ..Default::default()
    };
    assert!(!render_geometry_can_collide(&effect, PACKED, asked(&calls, true)), "an effect sheet stays a sheet");
    assert!(!render_geometry_can_collide(&tested, nothing, asked(&calls, true)));
    assert_eq!(calls.get(), 0);
    assert!(render_geometry_can_collide(&tested, PACKED, asked(&calls, true)));
    assert_eq!(calls.get(), 1, "asked once for the one mesh that needed it");
}

/// A NIF that authored FO4+ packed Havok the importer cannot read yet: its render geometry is the
/// stand-in body.
const PACKED: CollisionAuthoringSummary = CollisionAuthoringSummary {
    classic: 0,
    new_physics: 1,
    phantom: 0,
    plane_shapes: 0,
    external: 0,
    classic_dialect: false,
};

/// #6459 — FO3 / FNV light beams, light rays and glow fills are `BSShaderNoLightingProperty` +
/// a blended `NiAlphaProperty`: no effect shader and no alpha test. The unlit + blended pair is
/// the canonical "light made visible" signal; an unlit opaque mesh (a sign) is still a body.
#[test]
fn unlit_blended_sheets_do_not_synthesize_collision() {
    let beam = ImportedMaterial {
        material_kind: byroredux_renderer::MATERIAL_KIND_NO_LIGHTING,
        has_alpha: true,
        ..Default::default()
    };
    assert!(!render_geometry_can_collide(&beam, PACKED, || false));

    let unlit_sign = ImportedMaterial {
        material_kind: byroredux_renderer::MATERIAL_KIND_NO_LIGHTING,
        ..Default::default()
    };
    assert!(render_geometry_can_collide(&unlit_sign, CollisionAuthoringSummary::default(), || false));

    let blended_lit = ImportedMaterial { has_alpha: true, ..Default::default() };
    assert!(
        render_geometry_can_collide(&blended_lit, PACKED, || false),
        "alpha blending alone (glass, foliage cards) is not VFX where collision was authored"
    );
}

/// #6555 — a blended surface is an overlay when its NIF authored no collision body (Oblivion's
/// cobwebs and FX sheets are plain lit `NiAlphaProperty` meshes, `material_kind == 0`), and a
/// stand-in body when collision was authored where the importer cannot read it: FO4+ packed Havok
/// in the NIF, or a precombine's sibling `_physics.nif`. Opaque surfaces keep the fallback.
#[test]
fn blended_surfaces_collide_only_where_collision_was_authored() {
    let blended = ImportedMaterial { has_alpha: true, ..Default::default() };
    let nothing = CollisionAuthoringSummary::default();
    assert!(!render_geometry_can_collide(&blended, nothing, || false), "a cobweb is not a body");
    let trigger_only = CollisionAuthoringSummary { phantom: 1, ..Default::default() };
    assert!(!render_geometry_can_collide(&blended, trigger_only, || false), "a phantom is a trigger, not a body");
    assert!(render_geometry_can_collide(&blended, PACKED, || false));
    let precombine = CollisionAuthoringSummary { external: 1, ..Default::default() };
    assert!(render_geometry_can_collide(&blended, precombine, || false), "a precombine's bodies are its _physics.nif");
    let classic = CollisionAuthoringSummary { classic: 1, ..Default::default() };
    assert!(render_geometry_can_collide(&blended, classic, || false), "authored but declined shapes keep the stand-in");
    assert!(render_geometry_can_collide(&ImportedMaterial::default(), nothing, || false), "opaque keeps the fallback");
    // The precombine cache entry carries the marker.
    let cached = crate::cell_loader::precombined::geometry_only_cached(Vec::new(), Vec::new());
    assert!(!cached.collision_authoring.authors_no_body());
    assert!(!cached.collision_authoring.needs_packed_collision_fallback(), "telemetry counts stay as they were");
}

/// #6549 — a classic-dialect NIF (Oblivion, FO3, FNV, Skyrim) that authored no collision body gets
/// no render-geometry stand-in at all, opaque or not: the original engine gives it no body. The
/// stand-in stays where a body was authored and the importer declined it, and where the dialect
/// is FO4+ or unknown (a default summary).
#[test]
fn classic_dialect_models_that_author_no_body_get_no_stand_in() {
    let classic_nothing = CollisionAuthoringSummary { classic_dialect: true, ..Default::default() };
    assert!(classic_nothing.walk_through_by_authoring());
    assert_eq!(
        missing_collision_fallback(true, classic_nothing, RenderLayer::Architecture),
        MissingCollisionFallback::None,
        "a sky plane, a fungus stalk, a rug: no body in the original engine",
    );
    let classic_trigger = CollisionAuthoringSummary { classic_dialect: true, phantom: 1, ..Default::default() };
    assert_eq!(
        missing_collision_fallback(true, classic_trigger, RenderLayer::Architecture),
        MissingCollisionFallback::None,
        "a phantom is a trigger, not a body",
    );
    let classic_declined = CollisionAuthoringSummary { classic_dialect: true, classic: 1, ..Default::default() };
    assert_eq!(
        missing_collision_fallback(true, classic_declined, RenderLayer::Architecture),
        MissingCollisionFallback::ArchitectureTriMesh,
        "authored but declined shapes keep the stand-in",
    );
    assert_eq!(
        missing_collision_fallback(true, CollisionAuthoringSummary::default(), RenderLayer::Architecture),
        MissingCollisionFallback::ArchitectureTriMesh,
        "an FO4+ or unknown-dialect model with nothing readable keeps the stand-in",
    );
    assert_eq!(
        missing_collision_fallback(true, PACKED, RenderLayer::Architecture),
        MissingCollisionFallback::ArchitectureTriMesh,
    );
}

/// #6549 — the dialect comes from the scene's `BSVER`: FO3/FNV (34) and Skyrim SE (100) are
/// classic, FO4 (130) and Starfield (172) are not.
#[test]
fn collision_dialect_is_read_from_the_scene_bsver() {
    let summary = |bsver| {
        byroredux_nif::import::collision::summarize_collision_authoring(&byroredux_nif::scene::NifScene {
            bsver,
            ..Default::default()
        })
    };
    assert!(summary(34).classic_dialect);
    assert!(summary(100).classic_dialect);
    assert!(!summary(130).classic_dialect);
    assert!(!summary(172).classic_dialect);
}

/// #6549 — against the shipped data: FNV's sky backdrops (`WastelandSkyPlane` and its overhead
/// variants, `FakeSkyDome01`), the lit `NVWaterfall` sheet and the cave fungus stalks (3,600
/// placements) author no collision, and the missing-collision fallback builds them no body.
///
///   cargo test -p byroredux --bin byroredux fnv_backdrops -- --ignored
#[test]
#[ignore = "needs Fallout New Vegas game data on disk"]
fn fnv_backdrops_and_collisionless_statics_synthesize_no_collider() {
    let meshes = byroredux_plugin::esm::test_paths::fnv_data_dir().join("Fallout - Meshes.bsa");
    if !meshes.is_file() {
        byroredux_plugin::esm::test_paths::require_or_skip(&format!("{meshes:?}"));
        return;
    }
    let archive = byroredux_bsa::BsaArchive::open(&meshes).unwrap();
    let wanted = ["\\wastelandskyplane", "\\fakeskydome01.nif", "\\nv_waterfall.nif", "\\nvfungusstalk0"];
    let mut checked = 0usize;
    for path in archive.list_files() {
        let lower = path.to_ascii_lowercase();
        if !lower.ends_with(".nif") || !wanted.iter().any(|w| lower.contains(w)) {
            continue;
        }
        let scene = byroredux_nif::parse_nif(&archive.extract(path).unwrap()).unwrap();
        let authoring = byroredux_nif::import::collision::summarize_collision_authoring(&scene);
        assert!(authoring.classic_dialect, "{path}: an FNV NIF must read as the classic dialect");
        assert!(authoring.authors_no_body(), "{path}: authors collision ({authoring:?})");
        assert_eq!(
            missing_collision_fallback(true, authoring, RenderLayer::Architecture),
            MissingCollisionFallback::None,
            "{path}: would synthesize a solid collider the original engine never had"
        );
        checked += 1;
    }
    assert!(checked >= 11, "only {checked} census NIFs found — the probe read nothing");
}

/// #6459 — against the shipped data: FNV's census bases (the largest by placement count) are
/// unlit blended VFX sheets and synthesize no collider. Every mesh of every NIF below must fail
/// `render_geometry_can_collide`.
///
///   cargo test -p byroredux --bin byroredux fnv_light_vfx -- --ignored
#[test]
#[ignore = "needs Fallout New Vegas game data on disk"]
fn fnv_light_vfx_sheets_synthesize_no_collider() {
    assert_census_vfx_sheets_synthesize_no_collider(
        byroredux_plugin::esm::test_paths::fnv_data_dir(),
        &["fxlightbeam", "fxglowsimp", "fxbrightspot", "indfxlightrays"],
    );
}

/// #6560 — the FO3 leg of #6459. FO3 has the most placements of these sheets (151 STAT bases, ~19,089
/// REFRs in the 2026-10-27 census, about 2.8x FNV's), and a change to how `BSShaderNoLightingProperty`
/// + `NiAlphaProperty` canonicalise on BSVER 34 would put solid light shafts back at all of them.
///
///   cargo test -p byroredux --bin byroredux fo3_light_vfx -- --ignored
#[test]
#[ignore = "needs Fallout 3 game data on disk"]
fn fo3_light_vfx_sheets_synthesize_no_collider() {
    assert_census_vfx_sheets_synthesize_no_collider(
        byroredux_plugin::esm::test_paths::fo3_data_dir(),
        &["fxlightbeam", "fxglowsimp", "fxbrightspot"],
    );
}

/// Every mesh of every `meshes\effects\` NIF in the game's `Fallout - Meshes.bsa` whose path contains
/// one of `wanted` is an unlit blended sheet, and so fails `render_geometry_can_collide`. The kind and
/// alpha are checked as well: #6555's `blended_overlay` also rejects these collision-less NIFs, so the
/// predicate alone would stay green if the canonical `NO_LIGHTING` kind regressed.
fn assert_census_vfx_sheets_synthesize_no_collider(data_dir: std::path::PathBuf, wanted: &[&str]) {
    let meshes = data_dir.join("Fallout - Meshes.bsa");
    if !meshes.is_file() {
        byroredux_plugin::esm::test_paths::require_or_skip(&format!("{meshes:?}"));
        return;
    }
    let archive = byroredux_bsa::BsaArchive::open(&meshes).unwrap();
    let mut checked = 0usize;
    for path in archive.list_files() {
        let lower = path.to_ascii_lowercase();
        if !lower.starts_with("meshes\\effects\\") || !lower.ends_with(".nif") || !wanted.iter().any(|w| lower.contains(w)) {
            continue;
        }
        let scene = byroredux_nif::parse_nif(&archive.extract(path).unwrap()).unwrap();
        let authoring = byroredux_nif::import::collision::summarize_collision_authoring(&scene);
        let mut pool = byroredux_core::string::StringPool::new();
        let imported = byroredux_nif::import::import_nif_scene(&scene, &mut pool);
        for mesh in &imported.meshes {
            assert_eq!(
                (mesh.material.material_kind, mesh.material.has_alpha),
                (byroredux_renderer::MATERIAL_KIND_NO_LIGHTING, true),
                "{path}: no longer canonicalises as an unlit blended sheet"
            );
            assert!(
                !render_geometry_can_collide(&mesh.material, authoring, || false),
                "{path}: an unlit blended VFX sheet would synthesize a solid collider"
            );
            checked += 1;
        }
    }
    assert!(checked >= 20, "only {checked} census meshes found — the probe read nothing");
}

/// #6555 — against the shipped data: Oblivion's cobwebs, hanging crud and FX sheets (the audit
/// census's STAT bases, 8,949 placements) author no collision and are blended, so none of their
/// meshes synthesizes a collider. (Since #6549 an Oblivion NIF with no authored body gets no stand-in
/// at all; this pins the material predicate on its own.)
///
///   cargo test -p byroredux --bin byroredux oblivion_cobwebs -- --ignored
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn oblivion_cobwebs_and_fx_sheets_synthesize_no_collider() {
    let meshes = byroredux_plugin::esm::test_paths::oblivion_data_dir().join("Oblivion - Meshes.bsa");
    if !meshes.is_file() {
        byroredux_plugin::esm::test_paths::require_or_skip(&format!("{meshes:?}"));
        return;
    }
    let archive = byroredux_bsa::BsaArchive::open(&meshes).unwrap();
    let census = [
        "meshes\\dungeons\\misc\\cobweb01.nif",
        "meshes\\dungeons\\misc\\cobweb02.nif",
        "meshes\\dungeons\\misc\\cobweb03.nif",
        "meshes\\dungeons\\misc\\cobweb04.nif",
        "meshes\\dungeons\\misc\\cobweb05.nif",
        "meshes\\dungeons\\misc\\cobweb06.nif",
        "meshes\\dungeons\\misc\\cobweb07.nif",
        "meshes\\dungeons\\misc\\hangcrud01.nif",
        "meshes\\dungeons\\misc\\fx\\fxlightbeamlong01.nif",
        "meshes\\dungeons\\misc\\fx\\fxlightbeam01.nif",
        "meshes\\dungeons\\misc\\fx\\fxcloudsmall01.nif",
        "meshes\\dungeons\\misc\\fx\\fxmistgroundeffect01.nif",
    ];
    let mut checked = 0usize;
    for path in census {
        let Ok(bytes) = archive.extract(path) else {
            panic!("{path} missing from Oblivion - Meshes.bsa");
        };
        let scene = byroredux_nif::parse_nif(&bytes).unwrap();
        let authoring = byroredux_nif::import::collision::summarize_collision_authoring(&scene);
        assert!(authoring.authors_no_body(), "{path}: authors collision ({authoring:?})");
        let mut pool = byroredux_core::string::StringPool::new();
        let imported = byroredux_nif::import::import_nif_scene(&scene, &mut pool);
        for mesh in &imported.meshes {
            assert!(
                !render_geometry_can_collide(&mesh.material, authoring, || false),
                "{path}: a blended overlay would synthesize a solid collider"
            );
            checked += 1;
        }
    }
    assert!(checked >= census.len(), "only {checked} meshes imported from {} census NIFs", census.len());
}

