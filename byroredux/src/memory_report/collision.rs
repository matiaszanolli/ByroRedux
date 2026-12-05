//! The collision census: colliders, shape keys, the shapes held and their
//! bytes (Memory Residency PRD MRS-TEL-004, and §3.1 row 9 of the `mem:` line).

use byroredux_core::ecs::components::{CollisionShape, SynthesizedCollider};
use byroredux_core::ecs::{GlobalTransform, World};

/// What collision holds, from the components and the physics world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CollisionCensus {
    /// `CollisionShape` rows: one per placed collider.
    pub(crate) component_rows: usize,
    /// Of those, the ones the engine synthesized from render geometry.
    pub(crate) synthesized: usize,
    /// Distinct shape keys (geometry, placement scale) over the rows.
    pub(crate) shape_keys: usize,
    /// Bytes of the components' own geometry copies.
    pub(crate) component_bytes: usize,
    /// The physics world's colliders and shapes; absent without physics.
    pub(crate) physics: Option<byroredux_physics::ShapeCensus>,
}

impl CollisionCensus {
    /// Holds one component lock at a time, so the report cannot close a
    /// lock-order cycle with a frame system.
    pub(crate) fn take(world: &World) -> Self {
        let mut census = Self::default();
        let shapes: Vec<_> = world.query::<CollisionShape>().map_or_else(Vec::new, |q| {
            q.iter().map(|(entity, shape)| (entity, shape.content_hash(), shape.heap_bytes())).collect()
        });
        census.component_rows = shapes.len();
        census.component_bytes = shapes.iter().map(|&(_, _, bytes)| bytes).sum();
        if let Some(synthesized) = world.query::<SynthesizedCollider>() {
            census.synthesized = shapes.iter().filter(|&&(entity, ..)| synthesized.get(entity).is_some()).count();
        }
        let transforms = world.query::<GlobalTransform>();
        let keys: std::collections::HashSet<_> = shapes
            .iter()
            .map(|&(entity, hash, _)| {
                let scale = transforms.as_ref().and_then(|q| q.get(entity)).map_or(1.0, |t| t.scale);
                (hash, scale.to_bits())
            })
            .collect();
        drop(transforms);
        census.shape_keys = keys.len();
        census.physics = world
            .try_resource::<byroredux_physics::PhysicsWorld>()
            .map(|physics| physics.shape_census());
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
            "phys.shapes: colliders={} authored={} synthesized={} shape_keys={} shapes_held={} \
             engine_copy_mib={:.1} physics_shape_mib={} trimesh_flags={flags}",
            physics.map_or_else(|| "?".to_owned(), |p| p.colliders.to_string()),
            self.component_rows - self.synthesized,
            self.synthesized,
            self.shape_keys,
            physics.map_or_else(|| "?".to_owned(), |p| p.shapes_held.to_string()),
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

    #[test]
    fn the_default_flags_print_by_name() {
        assert_eq!(
            flag_names(byroredux_physics::TriMeshFlagBits::DEFAULT.0),
            "FIX_INTERNAL_EDGES|ORIENTED|MERGE_DUPLICATE_VERTICES"
        );
        assert_eq!(flag_names(0), "0");
    }

    #[test]
    fn equal_geometry_at_one_scale_is_one_key_and_bytes_count_per_copy() {
        let mut world = World::new();
        world.register::<CollisionShape>();
        world.register::<GlobalTransform>();
        world.register::<SynthesizedCollider>();
        let mesh = CollisionShape::TriMesh { vertices: vec![Vec3::ZERO, Vec3::X, Vec3::Y], indices: vec![[0, 1, 2]] };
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
        assert_eq!(census.component_bytes, 3 * mesh.heap_bytes());
        assert!(census.physics.is_none(), "no physics world registered");
        assert!(census.line().contains(" authored=2 synthesized=1 shape_keys=2 shapes_held=? "), "{}", census.line());
    }
}
