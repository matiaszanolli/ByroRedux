//! What the physics world's collision shapes hold, for the memory report and
//! the collision census (Memory Residency PRD MRS-TEL-001, MRS-TEL-004).

use std::collections::BTreeSet;
use std::mem::size_of;

use rapier3d::parry::math::Vector;
use rapier3d::parry::shape::{Shape, TypedShape};
use rapier3d::prelude::RigidBodyHandle;
use rustc_hash::FxHashSet;

use super::PhysicsWorld;

/// The colliders and the distinct shapes behind them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShapeCensus {
    /// Colliders in the world.
    pub colliders: usize,
    /// Distinct shapes those colliders hold. Two colliders sharing one
    /// shape count it once (MRS-COL-001).
    pub shapes_held: usize,
    /// Placements registered over the session, and the shape sets built for
    /// them: the placements past the builds took a shape another body held.
    pub placements: u64,
    pub shape_builds: u64,
    /// The shape keys a body still holds shapes for, and the shapes those
    /// keys built: the shapes a world with one shape per key holds for
    /// placements (MRS-G-003).
    pub cached_keys: usize,
    pub cached_parts: usize,
    /// Host bytes of those shapes: vertices, indices, BVH nodes and the
    /// trimesh pseudo-normals and topology, by length. An estimate: a convex
    /// hull's edge and adjacency tables are not reachable and not counted.
    pub shape_bytes: usize,
    /// The build flags of every trimesh shape held, as parry reports them
    /// (MRS-COL-004): one entry per distinct flag set.
    pub trimesh_flags: BTreeSet<u16>,
}

impl PhysicsWorld {
    /// Distinct shapes held by the colliders of `bodies`: what the placements
    /// among them cost once equal shape keys are shared (MRS-G-003). The
    /// census above counts bodies that have no `CollisionShape` row too (a
    /// ragdoll's bones), which this leaves out when the caller does.
    pub fn shapes_held_by(&self, bodies: impl IntoIterator<Item = RigidBodyHandle>) -> usize {
        let mut seen = FxHashSet::default();
        for handle in bodies {
            let Some(body) = self.bodies.get(handle) else { continue };
            for collider in body.colliders().iter().filter_map(|&c| self.colliders.get(c)) {
                seen.insert(std::sync::Arc::as_ptr(&collider.shared_shape().0) as *const () as usize);
            }
        }
        seen.len()
    }

    /// Walk every collider's shape. For a report or a console command, not a
    /// frame.
    pub fn shape_census(&self) -> ShapeCensus {
        let (placements, shape_builds) = self.shape_cache.counters();
        let (cached_keys, cached_parts) = self.shape_cache.live();
        let mut census = ShapeCensus {
            colliders: self.colliders.len(),
            placements,
            shape_builds,
            cached_keys,
            cached_parts,
            ..Default::default()
        };
        let mut seen = FxHashSet::default();
        for (_, collider) in self.colliders.iter() {
            let shape = collider.shared_shape();
            if seen.insert(std::sync::Arc::as_ptr(&shape.0) as *const () as usize) {
                census.shapes_held += 1;
                census.shape_bytes += shape_bytes(&*shape.0, &mut seen, &mut census.trimesh_flags);
            }
        }
        census
    }
}

/// Bytes `shape` holds out of line. `seen` keeps a compound's shared children
/// from being counted twice.
fn shape_bytes(shape: &dyn Shape, seen: &mut FxHashSet<usize>, flags: &mut BTreeSet<u16>) -> usize {
    match shape.as_typed_shape() {
        TypedShape::TriMesh(mesh) => {
            flags.insert(mesh.flags().bits());
            let normals = mesh.pseudo_normals().map_or(0, |n| {
                n.vertices_pseudo_normal.len() * size_of::<Vector>()
                    + n.edges_pseudo_normal.len() * size_of::<[Vector; 3]>()
            });
            let topology = mesh.topology().map_or(0, |t| {
                size_of_val(t.vertices.as_slice())
                    + size_of_val(t.faces.as_slice())
                    + size_of_val(t.half_edges.as_slice())
            });
            size_of_val(mesh.vertices())
                + size_of_val(mesh.indices())
                + mesh.bvh().heap_memory_size()
                + normals
                + topology
        }
        TypedShape::ConvexPolyhedron(hull) => {
            size_of_val(hull.points()) + size_of_val(hull.vertices()) + size_of_val(hull.faces())
        }
        TypedShape::Compound(compound) => {
            let children = compound.shapes();
            let mut bytes = size_of_val(children) + compound.bvh().heap_memory_size();
            for (_, child) in children {
                if seen.insert(std::sync::Arc::as_ptr(&child.0) as *const () as usize) {
                    bytes += shape_bytes(&*child.0, seen, flags);
                }
            }
            bytes
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rapier3d::prelude::{ColliderBuilder, SharedShape};

    #[test]
    fn a_trimesh_counts_its_geometry_and_flags_and_a_ball_counts_nothing() {
        let mut world = PhysicsWorld::new();
        let vertices = vec![Vector::ZERO, Vector::X, Vector::Y];
        let flags = rapier3d::parry::shape::TriMeshFlags::FIX_INTERNAL_EDGES
            | rapier3d::parry::shape::TriMeshFlags::ORIENTED;
        let mesh = ColliderBuilder::trimesh_with_flags(vertices, vec![[0, 1, 2]], flags).expect("one triangle");
        world.colliders.insert(mesh.build());
        world.colliders.insert(ColliderBuilder::ball(1.0).build());
        let census = world.shape_census();
        assert_eq!((census.colliders, census.shapes_held), (2, 2));
        assert!(census.shape_bytes >= 3 * size_of::<Vector>() + 12, "{census:?}");
        assert_eq!(census.trimesh_flags.into_iter().collect::<Vec<_>>(), vec![flags.bits()]);
    }

    #[test]
    fn colliders_sharing_one_shape_count_it_once() {
        let mut world = PhysicsWorld::new();
        let shape = SharedShape::convex_hull(&[Vector::ZERO, Vector::X, Vector::Y, Vector::Z]).expect("hull");
        world.colliders.insert(ColliderBuilder::new(shape.clone()).build());
        world.colliders.insert(ColliderBuilder::new(shape).build());
        let census = world.shape_census();
        assert_eq!((census.colliders, census.shapes_held), (2, 1));
        assert!(census.shape_bytes > 0);
    }
}
