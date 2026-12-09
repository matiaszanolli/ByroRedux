//! The collision census: colliders, shape keys, the shapes held and their
//! bytes (Memory Residency PRD MRS-TEL-004, and §3.1 row 9 of the `mem:` line).

use byroredux_core::ecs::components::{CollisionShape, SynthesizedCollider};
use byroredux_core::ecs::{GlobalTransform, World};

/// What collision holds, from the components and the physics world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CollisionCensus {
    /// `CollisionShape` rows: one per placed collider.
    pub(crate) component_rows: usize,
    /// Of those, the ones the engine synthesized (`SynthesizedCollider`): render-geometry ghosts and
    /// the actor stand-in capsule.
    pub(crate) synthesized: usize,
    /// Distinct shape keys (geometry, placement scale) over the rows.
    pub(crate) shape_keys: usize,
    /// Physics shapes the registered rows' distinct keys build, one per leaf
    /// of each key's shape: what the physics world holds for them once equal
    /// keys are shared (MRS-G-003). A compound key is several shapes.
    pub(crate) shapes_expected: usize,
    /// Distinct shapes the bodies of those rows actually hold; equal to
    /// `shapes_expected` when sharing is complete. The physics total also
    /// counts bodies with no row (a ragdoll's bones).
    pub(crate) row_shapes_held: usize,
    /// Bytes of the components' geometry that the model cache does not hold,
    /// each shared buffer once: the copy only a placement owns.
    pub(crate) component_bytes: usize,
    /// The physics world's colliders and shapes; absent without physics.
    pub(crate) physics: Option<byroredux_physics::ShapeCensus>,
}

impl CollisionCensus {
    /// Holds one component lock at a time, so the report cannot close a
    /// lock-order cycle with a frame system.
    pub(crate) fn take(world: &World) -> Self {
        use byroredux_physics::world::ShapeKey;
        use byroredux_physics::{ContactConfig, RapierHandles};

        let mut census = Self::default();
        // The byte total walks each row's buffers, a shared one counted once
        // (MRS-COL-002). The model cache's buffers are the ones placements
        // share, and its row counts them, so they are seen already: what is
        // left is geometry only a placement holds.
        let mut seen_buffers = std::collections::HashSet::new();
        if let Some(registry) = world.try_resource::<crate::cell_loader::NifImportRegistry>() {
            registry.visit_collision_heap(&mut |shared, _| {
                seen_buffers.extend(shared);
            });
        }
        // (entity, content key, leaf parts) per row.
        let rows: Vec<_> = world.query::<CollisionShape>().map_or_else(Vec::new, |q| {
            q.iter()
                .map(|(entity, shape)| {
                    shape.visit_heap(&mut |shared, bytes| {
                        if shared.is_none_or(|address| seen_buffers.insert(address)) {
                            census.component_bytes += bytes;
                        }
                    });
                    (entity, shape.content_key(), shape.leaf_count())
                })
                .collect()
        });
        census.component_rows = rows.len();
        if let Some(synthesized) = world.query::<SynthesizedCollider>() {
            census.synthesized = rows.iter().filter(|&&(entity, ..)| synthesized.get(entity).is_some()).count();
        }
        let scales: Vec<f32> = {
            let transforms = world.query::<GlobalTransform>();
            rows.iter().map(|&(entity, ..)| transforms.as_ref().and_then(|q| q.get(entity)).map_or(1.0, |t| t.scale)).collect()
        };
        let bodies: Vec<_> = {
            let handles = world.query::<RapierHandles>();
            rows.iter().map(|&(entity, ..)| handles.as_ref().and_then(|q| q.get(entity)).map(|h| h.body)).collect()
        };
        // The keys physics shares on: the same type, so this cannot drift
        // from what registration does (MRS-COL-001).
        let cfg = world.try_resource::<ContactConfig>().map(|c| *c).unwrap_or_default();
        let mut keys = std::collections::HashMap::new();
        let mut registered_keys = std::collections::HashMap::new();
        let mut registered_bodies = Vec::new();
        for (i, &(_, content, leaves)) in rows.iter().enumerate() {
            let key = ShapeKey::from_content(content, scales[i], &cfg);
            keys.insert(key, leaves);
            if let Some(body) = bodies[i] {
                registered_keys.insert(key, leaves);
                registered_bodies.push(body);
            }
        }
        census.shape_keys = keys.len();
        census.shapes_expected = registered_keys.values().sum();
        census.physics = world.try_resource::<byroredux_physics::PhysicsWorld>().map(|physics| {
            census.row_shapes_held = physics.shapes_held_by(registered_bodies.iter().copied());
            physics.shape_census()
        });
        census
    }

    /// Row 9's bytes: the component copies plus the physics shapes.
    pub(crate) fn bytes(&self) -> usize {
        self.component_bytes + self.physics.as_ref().map_or(0, |p| p.shape_bytes)
    }

    /// The `phys.shapes` line.
    pub(crate) fn line(&self) -> String {
        const MIB: f64 = 1024.0 * 1024.0;
        let physics = self.physics.as_ref();
        let flags = physics.map_or_else(
            || "?".to_owned(),
            |p| {
                let sets: Vec<String> = p.trimesh_flags.iter().map(|bits| flag_names(*bits)).collect();
                if sets.is_empty() { "none".to_owned() } else { sets.join(",") }
            },
        );
        format!(
            "phys.shapes: colliders={} authored={} synthesized={} shape_keys={} shapes_expected={} \
             shapes_cached={} row_shapes_held={} shapes_held={} shape_builds={} placements={} engine_copy_mib={:.1} physics_shape_mib={} \
             trimesh_flags={flags}",
            physics.map_or_else(|| "?".to_owned(), |p| p.colliders.to_string()),
            self.component_rows - self.synthesized,
            self.synthesized,
            self.shape_keys,
            self.shapes_expected,
            physics.map_or_else(|| "?".to_owned(), |p| p.cached_parts.to_string()),
            physics.map_or_else(|| "?".to_owned(), |_| self.row_shapes_held.to_string()),
            physics.map_or_else(|| "?".to_owned(), |p| p.shapes_held.to_string()),
            physics.map_or_else(|| "?".to_owned(), |p| p.shape_builds.to_string()),
            physics.map_or_else(|| "?".to_owned(), |p| p.placements.to_string()),
            self.component_bytes as f64 / MIB,
            physics.map_or_else(|| "?".to_owned(), |p| format!("{:.1}", p.shape_bytes as f64 / MIB)),
        )
    }
}

/// A trimesh flag set as `A|B|…` names (MRS-COL-004).
fn flag_names(bits: u16) -> String {
    use byroredux_physics::TriMeshFlagBits as F;
    // FIX_INTERNAL_EDGES's own bit, without the MERGE bit its constant implies.
    let fix_internal_edges = F::FIX_INTERNAL_EDGES & !F::MERGE_DUPLICATE_VERTICES;
    let names: Vec<&str> = [
        (fix_internal_edges, "FIX_INTERNAL_EDGES"),
        (F::ORIENTED, "ORIENTED"),
        (F::MERGE_DUPLICATE_VERTICES, "MERGE_DUPLICATE_VERTICES"),
    ]
    .into_iter()
    .filter(|(bit, _)| bits & bit != 0)
    .map(|(_, name)| name)
    .collect();
    let known = fix_internal_edges | F::ORIENTED | F::MERGE_DUPLICATE_VERTICES;
    let mut text = names.join("|");
    if bits & !known != 0 {
        text.push_str(&format!("|0x{:x}", bits & !known));
    }
    if text.is_empty() { "0".to_owned() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::math::Vec3;

    /// MRS-G-003 end to end: placements of one mesh register through the
    /// production path, and the census finds one shape for them, the bodies
    /// holding exactly the shapes the keys call for, and the model cache's
    /// buffers not counted as the placements' own.
    #[test]
    fn registered_placements_of_one_mesh_hold_one_shape() {
        use byroredux_core::ecs::components::{CollisionShape, RigidBodyData};
        use byroredux_core::ecs::Transform;
        use byroredux_physics::{PhysicsWorld, RapierHandles};

        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<CollisionShape>();
        world.register::<RigidBodyData>();
        world.register::<RapierHandles>();
        world.register::<SynthesizedCollider>();
        world.insert_resource(PhysicsWorld::new());
        let mesh = CollisionShape::TriMesh {
            vertices: vec![Vec3::ZERO, Vec3::X * 10.0, Vec3::Z * 10.0, Vec3::new(10.0, 0.0, 10.0)].into(),
            indices: vec![[0, 1, 2], [1, 3, 2]].into(),
        };
        for x in [0.0, 50.0, 100.0] {
            let e = world.spawn();
            let at = Vec3::new(x, 0.0, 0.0);
            world.insert(e, Transform::new(at, Default::default(), 1.0));
            world.insert(e, GlobalTransform::new(at, Default::default(), 1.0));
            world.insert(e, mesh.clone());
            world.insert(e, RigidBodyData::static_body());
        }
        // A row nobody registered a body for is counted by key, not by shape.
        let unregistered = world.spawn();
        world.insert(unregistered, GlobalTransform::new(Vec3::ZERO, Default::default(), 3.0));
        world.insert(unregistered, mesh.clone());
        assert_eq!(byroredux_physics::register_newcomers_and_refresh_queries(&world), 3);

        let census = CollisionCensus::take(&world);
        assert_eq!((census.component_rows, census.shape_keys), (4, 2), "scale 3 is a second key");
        assert_eq!((census.shapes_expected, census.row_shapes_held), (1, 1));
        let cached = census.physics.as_ref().map(|p| (p.cached_keys, p.cached_parts));
        assert_eq!(cached, Some((1, census.row_shapes_held)), "the bodies hold exactly what the cache built");
        let physics = census.physics.as_ref().expect("a physics world");
        assert_eq!((physics.colliders, physics.shapes_held), (3, 1));
        assert_eq!((physics.placements, physics.shape_builds), (3, 1));
        assert_eq!(census.component_bytes, mesh.heap_bytes(), "the four rows clone one pair of buffers");
        assert!(census.line().contains(" shapes_expected=1 shapes_cached=1 row_shapes_held=1 shapes_held=1 shape_builds=1 placements=3 "));
    }

    #[test]
    fn the_default_flags_print_by_name() {
        assert_eq!(
            flag_names(byroredux_physics::TriMeshFlagBits::DEFAULT.0),
            "FIX_INTERNAL_EDGES|ORIENTED|MERGE_DUPLICATE_VERTICES"
        );
        assert_eq!(flag_names(0), "0");
    }

    #[test]
    fn equal_geometry_at_one_scale_is_one_key_and_a_shared_buffer_counts_once() {
        let mut world = World::new();
        world.register::<CollisionShape>();
        world.register::<GlobalTransform>();
        world.register::<SynthesizedCollider>();
        let mesh =
            CollisionShape::TriMesh { vertices: vec![Vec3::ZERO, Vec3::X, Vec3::Y].into(), indices: vec![[0, 1, 2]].into() };
        let at = |world: &mut World, scale: f32, synthesized: bool| {
            let e = world.spawn();
            world.insert(e, mesh.clone());
            world.insert(e, GlobalTransform::new(Vec3::ZERO, Default::default(), scale));
            if synthesized {
                world.insert(e, SynthesizedCollider);
            }
        };
        at(&mut world, 1.0, false);
        at(&mut world, 1.0, true);
        at(&mut world, 2.0, false);
        let census = CollisionCensus::take(&world);
        assert_eq!((census.component_rows, census.synthesized, census.shape_keys), (3, 1, 2));
        assert_eq!(census.shapes_expected, 0, "no row has a body yet");
        // The three rows clone one mesh, so they hold one pair of buffers.
        assert_eq!(census.component_bytes, mesh.heap_bytes());
        assert!(census.physics.is_none(), "no physics world registered");
        assert!(census.line().contains(" authored=2 synthesized=1 shape_keys=2 shapes_expected=0 shapes_cached=? row_shapes_held=? shapes_held=? "), "{}", census.line());
    }
}
