use std::sync::Arc;

use byroredux_core::animation::{
    AnimationClip, AnimationClipRegistry, AnimationPlayer, CycleType, KeyType, TransformChannel, TranslationKey,
};
use byroredux_core::ecs::components::collision::{CollisionShape, RigidBodyData};
use byroredux_core::ecs::components::MotionType;
use byroredux_core::ecs::{GlobalTransform, SkinnedMesh, Transform, World};
use byroredux_core::math::{Mat4, Quat, Vec3};
use byroredux_core::string::StringPool;
use byroredux_nif::import::{ImportedBone, ImportedMorphTarget, ImportedSkin};

use super::super::spawn::mesh_instance::cell_geometry_shareable;
use super::super::spawn::spawn_packed_collision_proxy;
use super::*;

/// `PropRoot -> Arm -> Bone`, and `Lamp` beside them that nothing needs.
fn tree() -> GraphNodes {
    GraphNodes::for_test(
        vec![
            ("PropRoot", None, Vec3::ZERO, Quat::IDENTITY),
            ("Arm", Some(0), Vec3::new(1.0, 2.0, 3.0), Quat::from_rotation_z(0.4)),
            ("Bone", Some(1), Vec3::new(0.0, 5.0, 0.0), Quat::from_rotation_x(-0.7)),
            ("Lamp", Some(0), Vec3::new(9.0, 0.0, 0.0), Quat::IDENTITY),
        ],
        Vec::new(),
    )
}

/// The mesh's rigid transform in the model's frame.
fn rigid() -> Mat4 {
    Mat4::from_scale_rotation_translation(Vec3::ONE, Quat::from_rotation_y(0.3), Vec3::new(4.0, 0.0, -1.0))
}

fn bone_pose() -> Mat4 {
    Mat4::from_rotation_translation(Quat::from_rotation_z(0.4), Vec3::new(1.0, 2.0, 3.0))
        * Mat4::from_rotation_translation(Quat::from_rotation_x(-0.7), Vec3::new(0.0, 5.0, 0.0))
}

fn skinned_mesh(bone_names: &[&str], skeleton_root: Option<&str>) -> ImportedMesh {
    let positions = vec![[1.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 3.0]];
    let count = positions.len();
    let mut mesh = ImportedMesh::from_geometry(positions, Vec::new(), Vec::new(), Vec::new(), Vec::new(), vec![0, 1, 2]);
    // The bind pose that makes the node rest pose draw the mesh where its rigid transform does.
    let bind_inverse = (bone_pose().inverse() * rigid()).to_cols_array_2d();
    mesh.skin = Some(ImportedSkin {
        bones: bone_names
            .iter()
            .map(|name| ImportedBone { name: Arc::from(*name), bind_inverse, bounding_sphere: [0.0; 4] })
            .collect(),
        skeleton_root: skeleton_root.map(Arc::from),
        vertex_bone_indices: vec![[0; 4]; count],
        vertex_bone_weights: vec![[1.0, 0.0, 0.0, 0.0]; count],
        global_skin_transform: Mat4::IDENTITY.to_cols_array_2d(),
        body_part_flags: Vec::new(),
        triangle_body_parts: Vec::new(),
    });
    mesh
}

#[test]
fn a_bound_placement_draws_at_rest_where_the_rigid_spawn_does() {
    let meshes = [skinned_mesh(&["bone"], Some("PropRoot"))];
    let (graph, skin) = decide(&meshes, &[], Ok(Arc::new(tree())), false);
    assert_eq!(skin, CellSkin::Bound);
    let graph = graph.expect("a bound model keeps its tree");
    assert_eq!(graph.bone_hosts, vec![0, 2], "the bone (case aside) and the skeleton root");

    let mut world = World::new();
    world.insert_resource(StringPool::new());
    let root = world.spawn();
    let (ref_pos, ref_rot, ref_scale) = (Vec3::new(100.0, -40.0, 7.0), Quat::from_rotation_y(1.1), 2.0);
    let before = world.next_entity_id();
    let spawned = graph_nodes::spawn_nodes(&mut world, &graph, root, ref_pos, ref_rot, ref_scale);
    // CSS-NODE-001: the bone and its ancestor below the root, and nothing else.
    assert_eq!(world.next_entity_id() - before, 2);

    // CSS-NODE-004: each node stands at its NiNode pose under the placement.
    let placement = Mat4::from_scale_rotation_translation(Vec3::splat(ref_scale), ref_rot, ref_pos);
    let bone = spawned.node_entity(2).expect("the bone is an entity");
    let global = *world.get::<GlobalTransform>(bone).expect("seeded");
    assert!(global.to_matrix().abs_diff_eq(placement * bone_pose(), 1.0e-4));

    let map = spawned.by_name(&graph, root);
    assert_eq!(map.get("PropRoot"), Some(&root), "the root node is the placement root");
    let entity = world.spawn();
    assert!(crate::scene::attach_nif_skin_binding(&mut world, entity, &meshes[0], None, &map));
    // Cloned so the read lock is released before `GlobalTransform` is taken: the palette
    // build acquires the two in the other order.
    let binding = (*world.get::<SkinnedMesh>(entity).expect("CSS-BIND-002")).clone();
    assert_eq!(binding.bones, vec![Some(bone)]);
    assert_eq!(binding.skeleton_root, Some(root));

    // CSS-REST-001: palette * vertex equals the rigid spawn's world position.
    let mut palette = Vec::new();
    binding.compute_palette_into(&mut palette, |e| world.get::<GlobalTransform>(e).map(|g| g.to_matrix()));
    for position in &meshes[0].positions {
        let position = Vec3::from_array(*position);
        let skinned = palette[0].transform_point3(position);
        let flat = (placement * rigid()).transform_point3(position);
        assert!(skinned.distance(flat) < 1.0e-3, "{skinned} vs {flat}");
    }
}

#[test]
fn a_model_that_cannot_fully_bind_stays_rigid_with_its_reason() {
    let tree_of = || Ok(Arc::new(tree()));
    let rigid_with = |meshes: &[ImportedMesh], tree: Result<Arc<GraphNodes>, Decline>| {
        let (graph, skin) = decide(meshes, &[], tree, false);
        assert!(graph.is_none(), "a sequence-only fallback keeps the flat spawn");
        match skin {
            CellSkin::Fallback(fallback) => fallback.reason(),
            CellSkin::Bound => panic!("bound"),
        }
    };
    // One good mesh does not save the placement (Q3).
    let one_bad = [skinned_mesh(&["Bone"], None), skinned_mesh(&["Bone", "Missing"], None)];
    assert_eq!(rigid_with(&one_bad, tree_of()), "unresolved-bone Missing");
    let bad_root = [skinned_mesh(&["Bone"], Some("NoSuchRoot"))];
    assert_eq!(rigid_with(&bad_root, tree_of()), "unresolved-bone NoSuchRoot");
    let fine = [skinned_mesh(&["Bone"], None)];
    assert_eq!(rigid_with(&fine, Err(Decline::RootTransform)), "node-tree-declined root-transform");
    let names = vec!["Bone"; MAX_BONES_PER_MESH + 1];
    let over = [skinned_mesh(&names, None)];
    assert_eq!(rigid_with(&over, tree_of()), format!("bones-over-ceiling {}", MAX_BONES_PER_MESH + 1));

    // A graph-driven model that falls back renders as it did before: with its tree, without bones.
    let (graph, skin) = decide(&one_bad, &[], tree_of(), true);
    assert!(matches!(skin, CellSkin::Fallback(_)));
    assert!(graph.expect("the graph's own tree").bone_hosts.is_empty());
}

#[test]
fn a_skin_depends_on_its_bones_and_their_ancestors_below_the_root() {
    let node = |name: &str, parent_node: Option<usize>| ImportedNode {
        name: Some(name.into()),
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: 1.0,
        parent_node,
        collision: None,
        billboard_mode: None,
        tree_bones: None,
        range_kind: None,
        flags: 0,
        bs_value_node: None,
        bs_ordered_node: None,
        lod_group: None,
    };
    let nodes = [node("PropRoot", None), node("Arm", Some(0)), node("Bone", Some(1)), node("Lamp", Some(0))];
    let driven = driven_node_names(&[skinned_mesh(&["BONE"], None)], &nodes);
    assert_eq!(driven, ["bone", "arm"].map(str::to_owned).into_iter().collect());
}

fn collision(motion_type: MotionType) -> ImportedCollision {
    ImportedCollision {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: 1.0,
        shape: CollisionShape::Ball { radius: 1.0 },
        body: RigidBodyData { motion_type, ..RigidBodyData::static_body() },
    }
}

/// CSS-BIND-004: nothing drives an undriven or a physics-driven model's bones, so it gets no skin
/// decision, hence no node tree, no uploaded weights and no `SkinnedMesh`.
#[test]
fn an_undriven_or_physics_driven_model_is_left_to_the_rigid_spawn() {
    let scene = byroredux_nif::scene::NifScene::default();
    let meshes = [skinned_mesh(&["Bone"], None)];
    for collisions in [Vec::new(), vec![collision(MotionType::Dynamic)]] {
        let (graph, skin) = node_tree_for(&scene, &meshes, &collisions, &[], false);
        assert!(graph.is_none() && skin.is_none(), "{} bodies", collisions.len());
    }
    // What the spawn does with that answer, even for a mesh that has morph targets: no bone map, so
    // no `SkinnedMesh` and with it no skin slot, no morph slot, and the rigid mesh's static BLAS.
    let mut morphed = skinned_mesh(&["Bone"], None);
    morphed.morph_targets = Some(vec![morph_target()]);
    let mut world = World::new();
    world.insert_resource(StringPool::new());
    let root = world.spawn();
    let graph = tree();
    let spawned = graph_nodes::spawn_nodes(&mut world, &graph, root, Vec3::ZERO, Quat::IDENTITY, 1.0);
    // A tree alone binds nothing: a graph-driven fallback has one too.
    let fallback = CellSkin::Fallback(Fallback::UnresolvedBone("X".into()));
    let nodes = (&graph, spawned);
    for skin in [None, Some(&fallback)] {
        assert!(!binds(skin), "uploads without bone weights");
        let map = bone_map(Some(&nodes), skin, root);
        assert!(map.is_none());
        let mesh = world.spawn();
        let extras = bind_mesh(&mut world, mesh, &morphed, map.as_ref(), true);
        assert_eq!(extras, MeshExtras { morph_slot: false, static_blas: true });
        assert!(world.get::<SkinnedMesh>(mesh).is_none());
    }

    // The control: a sequence aimed at the bone puts the same model in scope.
    let channel = byroredux_nif::anim::TransformChannel {
        translation_keys: Vec::new(),
        translation_type: KeyType::Linear,
        rotation_keys: Vec::new(),
        rotation_type: KeyType::Linear,
        scale_keys: Vec::new(),
        scale_type: KeyType::Linear,
        priority: 0,
    };
    let sequence = byroredux_nif::anim::AnimationClip {
        name: "Idle".into(),
        duration: 1.0,
        cycle_type: byroredux_nif::anim::CycleType::Loop,
        frequency: 1.0,
        phase: 0.0,
        weight: 1.0,
        accum_root_name: None,
        channels: std::iter::once((Arc::from("bone"), channel)).collect(),
        float_channels: Vec::new(),
        color_channels: Vec::new(),
        bool_channels: Vec::new(),
        texture_flip_channels: Vec::new(),
        text_keys: Vec::new(),
    };
    assert!(node_tree_for(&scene, &meshes, &[], &[sequence], false).1.is_some());
}

#[test]
fn a_sequence_only_tree_leaves_dynamic_bodies_detached() {
    let collisions = [collision(MotionType::Static), collision(MotionType::Dynamic)];
    let with_bodies = || {
        let mut graph = tree();
        graph.collision_nodes = vec![Some(1), Some(2)];
        Ok(Arc::new(graph))
    };
    let meshes = [skinned_mesh(&["Bone"], None)];
    let (sequence_only, _) = decide(&meshes, &collisions, with_bodies(), false);
    assert_eq!(sequence_only.unwrap().collision_nodes, vec![Some(1), None]);
    let (graph_driven, _) = decide(&meshes, &collisions, with_bodies(), true);
    assert_eq!(graph_driven.unwrap().collision_nodes, vec![Some(1), Some(2)], "unchanged for a graph");
}

#[test]
fn placements_are_counted_by_what_their_skin_got() {
    let mut world = World::new();
    let place = |world: &mut World, skin: Option<CellSkin>| {
        let root = world.spawn();
        note_placement(world, root, Some("a.nif"), skin.as_ref());
    };
    place(&mut world, None);
    place(&mut world, Some(CellSkin::Bound));
    place(&mut world, Some(CellSkin::Bound));
    place(&mut world, Some(CellSkin::Fallback(Fallback::UnresolvedBone("X".into()))));
    place(&mut world, Some(CellSkin::Fallback(Fallback::NodeTreeDeclined(Decline::NoRoot))));
    let [bound, rigid, _] = coverage_lines(&world);
    assert!(bound.contains("cell_bound_placements  = 2 "), "{bound}");
    assert!(rigid.contains("= 2  (unresolved-bone 1, node-tree-declined 1, bones-over-ceiling 0)"), "{rigid}");
}

/// CSS-FALL-002: once per model and reason, until the registry is cleared for another load order.
#[test]
fn a_rigid_fallback_is_reported_once_per_model_and_reason() {
    let mut registry = NifImportRegistry::default();
    assert!(registry.note_skin_fallback("a.nif", "unresolved-bone X"));
    assert!(!registry.note_skin_fallback("a.nif", "unresolved-bone X"));
    assert!(registry.note_skin_fallback("a.nif", "unresolved-bone Y"));
    assert!(registry.note_skin_fallback("b.nif", "unresolved-bone X"));
    let _ = registry.clear();
    assert!(registry.note_skin_fallback("a.nif", "unresolved-bone X"));
}

/// A placed accumulation rig (the FNV flags): nothing moved the root's transform to `NonAccum`,
/// so playback must not zero it unless the clip writes `NonAccum` itself.
#[test]
fn a_placed_accumulation_root_keeps_its_pose_under_a_clip_that_leaves_its_child_alone() {
    let offset = Vec3::new(-170.0, 4.0, -63.0);
    for (keyed_bone, expected) in [("TTail1", offset), ("Bip01 Root NonAccum", Vec3::ZERO)] {
        let mut graph = GraphNodes::for_test(
            vec![
                ("Scene Root", None, Vec3::ZERO, Quat::IDENTITY),
                ("Bip01 Root", Some(0), offset, Quat::IDENTITY),
                ("Bip01 Root NonAccum", Some(1), Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY),
                ("TTail1", Some(2), Vec3::new(0.0, 70.0, 0.0), Quat::IDENTITY),
            ],
            Vec::new(),
        );
        graph.bone_hosts = vec![3];
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.insert_resource(StringPool::new());
        world.insert_resource(crate::components::NameIndex::new());
        world.insert_resource(crate::components::SubtreeCache::new());
        world.insert_resource(AnimationClipRegistry::new());
        let placement = world.spawn();
        world.insert(placement, Transform::IDENTITY);
        let spawned = graph_nodes::spawn_nodes(&mut world, &graph, placement, Vec3::ZERO, Quat::IDENTITY, 1.0);

        let (accum, keyed) = {
            let mut pool = world.resource_mut::<StringPool>();
            (pool.intern("Bip01 Root"), pool.intern(keyed_bone))
        };
        let key = TranslationKey {
            time: 0.0,
            value: Vec3::new(0.0, 1.0, 0.0),
            forward: Vec3::ZERO,
            backward: Vec3::ZERO,
            tbc: None,
        };
        let channel = TransformChannel {
            translation_keys: vec![key],
            translation_type: KeyType::Linear,
            rotation_keys: Vec::new(),
            rotation_type: KeyType::Linear,
            scale_keys: Vec::new(),
            scale_type: KeyType::Linear,
            priority: 0,
        };
        let handle = world.resource_mut::<AnimationClipRegistry>().add(AnimationClip {
            name: "Idle".into(),
            duration: 1.0,
            cycle_type: CycleType::Loop,
            frequency: 1.0,
            phase: 0.0,
            weight: 1.0,
            accum_root_name: Some(accum),
            channels: std::iter::once((keyed, channel)).collect(),
            float_channels: Vec::new(),
            color_channels: Vec::new(),
            bool_channels: Vec::new(),
            texture_flip_channels: Vec::new(),
            text_keys: Vec::new(),
            root_yaw: Vec::new(),
            derived_motion: None,
        });
        let player = world.spawn();
        world.insert(player, AnimationPlayer::new(handle).with_root(placement));

        crate::systems::animation_system(&world, 0.5);

        let root = spawned.node_entity(1).expect("the accumulation root is spawned");
        assert_eq!(world.get::<Transform>(root).unwrap().translation, expected, "clip keys {keyed_bone}");
    }
}

/// CSS-ANIM-001 / -002: the placement's player finds the bone entity the spawn made, the skinned
/// vertices move with it, and a channel that finds nothing is counted by name.
#[test]
fn a_placement_player_moves_the_skinned_vertices_and_counts_what_it_cannot_find() {
    let meshes = [skinned_mesh(&["Bone"], None)];
    let (graph, _) = decide(&meshes, &[], Ok(Arc::new(tree())), false);
    let graph = graph.expect("bound");

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(StringPool::new());
    world.insert_resource(crate::components::NameIndex::new());
    world.insert_resource(crate::components::SubtreeCache::new());
    world.insert_resource(AnimationClipRegistry::new());
    let root = world.spawn();
    world.insert(root, Transform::IDENTITY);
    world.insert(root, GlobalTransform::IDENTITY);
    let spawned = graph_nodes::spawn_nodes(&mut world, &graph, root, Vec3::ZERO, Quat::IDENTITY, 1.0);
    note_placement(&mut world, root, Some("a.nif"), Some(&CellSkin::Bound));
    let mesh = world.spawn();
    assert!(crate::scene::attach_nif_skin_binding(&mut world, mesh, &meshes[0], None, &spawned.by_name(&graph, root)));
    let binding = (*world.get::<SkinnedMesh>(mesh).expect("bound")).clone();
    let vertex = |world: &World| {
        let mut palette = Vec::new();
        binding.compute_palette_into(&mut palette, |e| world.get::<GlobalTransform>(e).map(|g| g.to_matrix()));
        palette[0].transform_point3(Vec3::from_array(meshes[0].positions[0]))
    };
    let at_rest = vertex(&world);

    let slide = |time: f32, x: f32| TranslationKey {
        time,
        value: Vec3::new(x, 5.0, 0.0),
        forward: Vec3::ZERO,
        backward: Vec3::ZERO,
        tbc: None,
    };
    let channel = || TransformChannel {
        translation_keys: vec![slide(0.0, 0.0), slide(1.0, 10.0)],
        translation_type: KeyType::Linear,
        rotation_keys: Vec::new(),
        rotation_type: KeyType::Linear,
        scale_keys: Vec::new(),
        scale_type: KeyType::Linear,
        priority: 0,
    };
    let (bone, gone) = {
        let mut pool = world.resource_mut::<StringPool>();
        (pool.intern("Bone"), pool.intern("Gone"))
    };
    let handle = world.resource_mut::<AnimationClipRegistry>().add(AnimationClip {
        name: "Idle".into(),
        duration: 1.0,
        cycle_type: CycleType::Loop,
        frequency: 1.0,
        phase: 0.0,
        weight: 1.0,
        accum_root_name: None,
        channels: [(bone, channel()), (gone, channel())].into_iter().collect(),
        float_channels: Vec::new(),
        color_channels: Vec::new(),
        bool_channels: Vec::new(),
        texture_flip_channels: Vec::new(),
        text_keys: Vec::new(),
        root_yaw: Vec::new(),
        derived_motion: None,
    });
    super::super::spawn::spawn_placement_player(&mut world, root, handle);

    crate::systems::animation_system(&world, 0.5);
    byroredux_core::ecs::systems::make_transform_propagation_system()(&world, 0.5);
    assert!(vertex(&world).distance(at_rest) > 1.0, "{} stayed at {at_rest}", vertex(&world));

    let [_, _, targets] = coverage_lines(&world);
    assert!(targets.contains("= 2  ") && targets.contains("unresolved 1: gone)"), "{targets}");
    // The same count for the one placement, found from a bone below its root.
    let line = placement_line(&world, spawned.node_entity(2).expect("the bone")).expect("in a bound placement");
    assert!(line.contains("2 transform channels playing, unresolved 1: gone"), "{line}");
    assert!(placement_line(&world, mesh).is_none(), "an entity outside the placement");
}

fn morph_target() -> ImportedMorphTarget {
    ImportedMorphTarget { original_index: 0, name: None, deltas: vec![[0.0, 1.0, 0.0]; 3] }
}

/// CSS-BIND-003 / -005: in a bound placement only a bound mesh with morph targets takes a morph slot,
/// no bound mesh queues a static BLAS or shares geometry, and a rigid mesh beside them is unchanged.
#[test]
fn a_bound_mesh_takes_no_static_blas_and_a_morph_slot_only_for_its_own_targets() {
    let skinned = skinned_mesh(&["Bone"], None);
    let mut skinned_morphed = skinned.clone();
    skinned_morphed.morph_targets = Some(vec![morph_target()]);
    let mut no_targets = skinned.clone();
    no_targets.morph_targets = Some(Vec::new());
    let mut rigid = skinned.clone();
    rigid.skin = None;
    let mut rigid_morphed = rigid.clone();
    rigid_morphed.morph_targets = Some(vec![morph_target()]);

    let (graph, skin) = decide(std::slice::from_ref(&skinned), &[], Ok(Arc::new(tree())), false);
    let graph = graph.expect("bound");
    let mut world = World::new();
    world.insert_resource(StringPool::new());
    let root = world.spawn();
    let spawned = graph_nodes::spawn_nodes(&mut world, &graph, root, Vec3::ZERO, Quat::IDENTITY, 1.0);
    assert!(binds(Some(&skin)), "uploads with bone weights");
    let map = bone_map(Some(&(&*graph, spawned)), Some(&skin), root).expect("a bound placement binds");

    // (mesh, bound, morph slot, shares geometry)
    for (mesh, bound, morph_slot, shareable) in [
        (&skinned, true, false, false),
        (&skinned_morphed, true, true, false),
        (&no_targets, true, false, false),
        (&rigid, false, false, true),
        (&rigid_morphed, false, false, false),
    ] {
        for fresh_for_rt in [true, false] {
            let entity = world.spawn();
            let extras = bind_mesh(&mut world, entity, mesh, Some(&map), fresh_for_rt);
            assert_eq!(extras, MeshExtras { morph_slot, static_blas: fresh_for_rt && !bound });
            assert_eq!(world.get::<SkinnedMesh>(entity).is_some(), bound);
        }
        assert_eq!(cell_geometry_shareable(mesh), shareable);
    }
}

/// CSS-REST-002: the proxy a bound placement gets is the one its rigid spawn gets.
#[test]
fn a_bound_placement_keeps_the_rigid_spawns_proxy_bounds() {
    let mut mesh = skinned_mesh(&["Bone"], None);
    mesh.translation = [3.0, -2.0, 1.0];
    mesh.local_bound_center = [0.5, 1.0, 1.5];
    mesh.local_bound_radius = 4.0;
    let proxy = |skin: Option<CellSkin>| {
        let mut cached = crate::cell_loader::precombined::geometry_only_cached(vec![mesh.clone()], vec![0]);
        cached.cell_skin = skin;
        let mut world = World::new();
        let root = world.spawn();
        let ghost = world.next_entity_id();
        let placement = Transform::new(Vec3::new(10.0, 20.0, 30.0), Quat::from_rotation_y(0.5), 2.0);
        let layer = byroredux_core::ecs::components::RenderLayer::Architecture;
        assert!(spawn_packed_collision_proxy(&mut world, &cached, root, placement, None, layer));
        let shape = format!("{:?}", *world.get::<CollisionShape>(ghost).expect("a proxy"));
        let local = format!("{:?}", *world.get::<Transform>(ghost).expect("placed"));
        (shape, local)
    };
    let bound = proxy(Some(CellSkin::Bound));
    assert_eq!(bound, proxy(None));
    assert!(bound.0.contains("Cuboid") && bound.0.contains("4.0"), "the bind sphere: {}", bound.0);
}

/// CSS-NODE-003: the cell's eviction takes every node entity of a bound placement, and the mesh that
/// holds its skin and morph slots.
#[test]
fn a_cell_unload_evicts_every_node_of_a_bound_placement() {
    let meshes = [skinned_mesh(&["Bone"], Some("PropRoot"))];
    let (graph, skin) = decide(&meshes, &[], Ok(Arc::new(tree())), false);
    let graph = graph.expect("bound");
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(StringPool::new());
    world.insert_resource(crate::components::CellRootIndex::new());
    let cell_root = world.spawn();
    let first = world.next_entity_id();
    let root = world.spawn();
    let spawned = graph_nodes::spawn_nodes(&mut world, &graph, root, Vec3::ZERO, Quat::IDENTITY, 1.0);
    let nodes: Vec<_> = (0..4).filter_map(|index| spawned.node_entity(index)).collect();
    assert_eq!(nodes.len(), 2, "Arm and Bone");
    let map = bone_map(Some(&(&*graph, spawned)), Some(&skin), root).expect("bound");
    let mesh = world.spawn();
    bind_mesh(&mut world, mesh, &meshes[0], Some(&map), true);
    let last = world.next_entity_id();
    crate::cell_loader::load::stamp_cell_root(&mut world, cell_root, first, last);

    let none = std::collections::HashSet::new();
    let victims = crate::cell_loader::unload::prepare_cell_eviction(
        &mut world,
        cell_root,
        &none,
        &none,
        &mut Default::default(),
    );
    for entity in nodes.iter().copied().chain([root, mesh]) {
        assert!(victims.contains(&entity), "entity {entity} outlives its cell");
    }
    let (mut pending, mut failed) = (Vec::new(), Default::default());
    crate::cell_loader::unload::queue_skin_unload_victims(&victims, |e| e == mesh, &mut pending, &mut failed);
    assert_eq!(pending, vec![mesh], "the bound mesh's slot is queued for release");
    world.despawn_batch(victims);
    assert!(nodes.iter().all(|&node| world.get::<GlobalTransform>(node).is_none()));
}

#[test]
fn only_the_skinned_vertex_builder_writes_bone_weights() {
    let mut mesh = skinned_mesh(&["Bone"], None);
    // A skin upload shorter than the positions binds the tail to bone 0 at full weight (#2467).
    mesh.skin.as_mut().unwrap().vertex_bone_weights.truncate(2);
    mesh.skin.as_mut().unwrap().vertex_bone_indices = vec![[3, 0, 0, 0]; 2];
    let weight_sums = |vertices: Vec<byroredux_renderer::Vertex>| {
        vertices.iter().map(|v| v.bone_weights.iter().sum::<f32>() > 0.0).collect::<Vec<_>>()
    };
    assert_eq!(weight_sums(crate::cell_loader::imported_mesh_to_skinned_vertices(&mesh)), vec![true; 3]);
    assert_eq!(
        weight_sums(crate::cell_loader::lod_support::imported_mesh_to_vertices(&mesh)),
        vec![false; 3]
    );
}
