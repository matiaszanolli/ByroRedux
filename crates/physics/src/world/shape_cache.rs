//! The shapes physics has built, by what they were built from (Memory
//! Residency PRD MRS-COL-001, MRS-COL-003).
//!
//! A cell places one mesh many times, and every placement used to build its
//! own parry shape: the vertices, the BVH and, for a trimesh with the engine's
//! flags, the edge topology. Two placements of equal geometry at one scale
//! and one set of flags build the same shape, so the first builds it and the
//! rest take a handle to it.
//!
//! The cache holds its shapes weakly. The bodies are what keep a shape
//! alive, and the last body to go takes it: the cache never holds geometry a
//! cell unload meant to release.

use std::sync::{Arc, Weak};

use byroredux_core::ecs::components::collision::CollisionShape;
use rapier3d::math::Pose;
use rapier3d::parry::shape::Shape;
use rapier3d::prelude::SharedShape;
use rustc_hash::FxHashMap;

use crate::config::ContactConfig;
use crate::convert::{sanitize_scale, ShapeGeometry};

/// What a [`ShapeGeometry`] is built from: the engine shape's geometry, the
/// scale it is placed at and the trimesh flags it is built with. Surface
/// materials are not part of it; they ride each collider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShapeKey {
    content: u128,
    scale_bits: u32,
    trimesh_flags: u16,
}

impl ShapeKey {
    /// Walks every vertex of `shape`: call it where conversion already
    /// runs, not on a frame path.
    pub fn of(shape: &CollisionShape, scale: f32, cfg: &ContactConfig) -> Self {
        Self::from_content(shape.content_key(), scale, cfg)
    }

    /// The key of a shape whose [`CollisionShape::content_key`] is known.
    pub fn from_content(content: u128, scale: f32, cfg: &ContactConfig) -> Self {
        Self {
            content,
            // The scale the build uses, so `-1.0` and `0.0` (both read as 1.0)
            // key with `1.0`.
            scale_bits: sanitize_scale(scale).to_bits(),
            trimesh_flags: cfg.trimesh_flags.0,
        }
    }
}

struct Entry {
    parts: Vec<(Pose, Weak<dyn Shape>)>,
    fallback: bool,
}

/// The built shapes of live bodies, by [`ShapeKey`].
#[derive(Default)]
pub(crate) struct ShapeCache {
    entries: FxHashMap<ShapeKey, Entry>,
    /// Placements registered, and shape sets built for them: the difference
    /// is the placements that took a shape another body already held.
    placements: u64,
    builds: u64,
}

impl ShapeCache {
    /// The geometry for `key` if every one of its shapes is still held by a
    /// body.
    pub(crate) fn get(&mut self, key: &ShapeKey) -> Option<ShapeGeometry> {
        let entry = self.entries.get(key)?;
        let parts: Option<Vec<(Pose, SharedShape)>> = entry
            .parts
            .iter()
            .map(|(pose, weak)| weak.upgrade().map(|shape| (*pose, SharedShape(shape))))
            .collect();
        match parts {
            Some(parts) => {
                Some(ShapeGeometry::from_parts(parts, entry.fallback))
            }
            None => {
                self.entries.remove(key);
                None
            }
        }
    }

    /// Remember `geometry` under `key`. A compound's parts are all or none:
    /// they are attached to one body and go with it.
    pub(crate) fn insert(&mut self, key: ShapeKey, geometry: &ShapeGeometry) {
        self.builds += 1;
        let parts = geometry.parts().iter().map(|(pose, shape)| (*pose, Arc::downgrade(&shape.0))).collect();
        self.entries.insert(key, Entry { parts, fallback: geometry.is_fallback() });
    }

    /// Forget entries whose shapes were released with their last body. A dead
    /// entry holds only an allocation header, but nothing else would ever
    /// look it up again.
    pub(crate) fn sweep(&mut self) {
        self.entries.retain(|_, entry| entry.parts.iter().all(|(_, weak)| weak.strong_count() > 0));
    }

    /// The keys whose shapes a body still holds, and how many shapes those
    /// are. A key is built once, so every shape a placement holds through the
    /// cache is one of these (MRS-G-003): the census compares them with what
    /// the bodies hold.
    pub(crate) fn live(&self) -> (usize, usize) {
        self.entries
            .values()
            .filter(|entry| entry.parts.iter().all(|(_, weak)| weak.strong_count() > 0))
            .fold((0, 0), |(keys, parts), entry| (keys + 1, parts + entry.parts.len()))
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn note_placements(&mut self, placements: usize) {
        self.placements += placements as u64;
    }

    /// `(placements, builds)` over the session.
    pub(crate) fn counters(&self) -> (u64, u64) {
        (self.placements, self.builds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::math::Vec3;

    fn cuboid(half: f32) -> CollisionShape {
        CollisionShape::Cuboid { half_extents: Vec3::splat(half) }
    }

    #[test]
    fn equal_shapes_at_one_scale_and_flags_share_a_key() {
        let cfg = ContactConfig::DEFAULT;
        assert_eq!(ShapeKey::of(&cuboid(1.0), 2.0, &cfg), ShapeKey::of(&cuboid(1.0), 2.0, &cfg));
        assert_ne!(ShapeKey::of(&cuboid(1.0), 2.0, &cfg), ShapeKey::of(&cuboid(1.0), 3.0, &cfg), "scale");
        assert_ne!(ShapeKey::of(&cuboid(1.0), 2.0, &cfg), ShapeKey::of(&cuboid(1.5), 2.0, &cfg), "geometry");
        let mut other = cfg;
        other.trimesh_flags = crate::TriMeshFlagBits(0);
        assert_ne!(ShapeKey::of(&cuboid(1.0), 2.0, &cfg), ShapeKey::of(&cuboid(1.0), 2.0, &other), "flags");
        // A scale the build reads as 1.0 keys as 1.0.
        assert_eq!(ShapeKey::of(&cuboid(1.0), -1.0, &cfg), ShapeKey::of(&cuboid(1.0), 1.0, &cfg));
        assert_eq!(ShapeKey::of(&cuboid(1.0), f32::NAN, &cfg), ShapeKey::of(&cuboid(1.0), 1.0, &cfg));
    }

    #[test]
    fn a_cached_shape_lives_only_as_long_as_a_body_holds_it() {
        let cfg = ContactConfig::DEFAULT;
        let shape = cuboid(1.0);
        let key = ShapeKey::of(&shape, 1.0, &cfg);
        let mut cache = ShapeCache::default();
        assert!(cache.get(&key).is_none());

        let built = crate::convert::collision_shape_geometry(&shape, 1.0, &cfg);
        cache.insert(key, &built);
        let held = cache.get(&key).expect("a body holds it (here, `built`)");
        assert!(Arc::ptr_eq(&held.parts()[0].1 .0, &built.parts()[0].1 .0));

        drop(built);
        assert!(cache.get(&key).is_some(), "`held` still holds it");
        drop(held);
        assert!(cache.get(&key).is_none(), "the last holder is gone, and so is the shape");
        assert_eq!(cache.len(), 0, "the failed lookup dropped the entry");
    }

    #[test]
    fn a_sweep_drops_released_shapes_and_keeps_held_ones() {
        let cfg = ContactConfig::DEFAULT;
        let mut cache = ShapeCache::default();
        let (kept, gone) = (cuboid(1.0), cuboid(2.0));
        let kept_geometry = crate::convert::collision_shape_geometry(&kept, 1.0, &cfg);
        cache.insert(ShapeKey::of(&kept, 1.0, &cfg), &kept_geometry);
        cache.insert(ShapeKey::of(&gone, 1.0, &cfg), &crate::convert::collision_shape_geometry(&gone, 1.0, &cfg));
        assert_eq!(cache.len(), 2);
        cache.sweep();
        assert_eq!(cache.len(), 1);
        assert!(cache.get(&ShapeKey::of(&kept, 1.0, &cfg)).is_some());
    }
}
