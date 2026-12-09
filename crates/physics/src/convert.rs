//! `CollisionShape` → Rapier shape mapping.
//!
//! Engine code and Rapier share glam (0.33 — rapier speaks it through glamx
//! since 0.32), so `Vec3`/`Quat` cross the boundary unchanged and a body or
//! collider pose is a `Pose` built by [`pose_from_trs`]. The nalgebra adapter
//! this module used to hold went away with rapier 0.22.

use crate::config::ContactConfig;
use byroredux_core::ecs::components::collision::CollisionShape;
use byroredux_core::math::{Quat, Vec3};
use rapier3d::math::Pose;
use rapier3d::prelude::SharedShape;

/// Upper bound on a single shape-primitive extent/half-extent this crate
/// will hand to Rapier. Mirrors the magnitude of
/// `byroredux::cell_loader::references::RT_ABSOLUTE_PRECISION_CEILING`
/// (2^20, #1495) — this crate can't depend on the binary crate that
/// constant lives in, but the two exist for the same reason: a producer
/// upstream (NIF import, ESM-driven proxy synthesis) can hand this crate a
/// finite-but-corrupt magnitude, and nothing downstream should have to
/// trust it. #2543.
const MAX_SANE_SHAPE_EXTENT: f32 = 1_048_576.0;

/// Clamp one primitive dimension at the final Rapier boundary. Every
/// primitive uses the same floor for degenerate geometry and the same finite
/// ceiling for corrupt-but-representable authored values (#3238).
#[inline]
pub(crate) fn clamp_shape_extent(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(1e-3, MAX_SANE_SHAPE_EXTENT)
    } else {
        1e-3
    }
}

/// Sanitise a caller-supplied uniform scale (#2860).
///
/// Mirrors `RagdollJointSpec::scaled_pivots`' `factor` closure so both
/// scale-consuming boundaries in this crate reject the same inputs the same
/// way: a non-finite or non-positive scale is meaningless for a collider
/// (zero collapses the shape, negative mirrors it) and resolves to `1.0`
/// rather than propagating into Rapier.
#[inline]
pub(crate) fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

// ── Pose ────────────────────────────────────────────────────────────────

/// A Rapier pose from an engine translation + rotation. The rotation is
/// renormalized, as nalgebra's `UnitQuaternion::new_normalize` did on the
/// rapier 0.22 path: transforms composed through the ECS drift off unit
/// length, and rapier assumes a unit quaternion everywhere.
#[inline]
pub fn pose_from_trs(translation: Vec3, rotation: Quat) -> Pose {
    Pose::from_parts(translation, rotation.normalize())
}

/// The rotation vector (axis × angle) of `rotation`, with the angle in
/// `[0, π]` — the short way round, as nalgebra's `UnitQuaternion::scaled_axis`
/// gave it. glam's `Quat::to_scaled_axis` does not canonicalize the double
/// cover: for `w < 0` it returns the same rotation as an angle in `(π, 2π]`,
/// which is the wrong joint coordinate for a limited DOF.
#[inline]
pub fn rotation_scaled_axis(rotation: Quat) -> Vec3 {
    let short = if rotation.w < 0.0 { -rotation } else { rotation };
    short.to_scaled_axis()
}

// ── CollisionShape → Rapier ─────────────────────────────────────────────

/// Convert an engine `CollisionShape` into one or more Rapier shape
/// parts, each with its parent-space isometry.
///
/// The shape is flattened — any `CollisionShape::Compound` tree is
/// walked depth-first and its leaves are emitted as individual parts.
/// Each part is either a primitive (Ball, Cuboid, Capsule, Cylinder,
/// ConvexHull) or a composite mesh (TriMesh).
///
/// Parry / Rapier forbid **composite-inside-compound** (TriMesh /
/// HeightField / Polyline / Compound). Returning a `Vec<(Pose,
/// SharedShape, u32)>` (placement, shape, surface material) instead of a
/// single `SharedShape::compound` lets the
/// physics sync attach one `Collider` per part, which is the idiomatic
/// Rapier pattern and works for every valid mix of primitives and
/// meshes. See #373.
///
/// Mapping per variant:
/// - `Ball` / `Cuboid` / `Capsule` / `Cylinder` → 1 primitive part.
/// - `ConvexHull` → `SharedShape::convex_hull` (falls back to a tiny
///   ball if the hull is degenerate — Rapier rejects fewer than 4
///   non-coplanar points).
/// - `TriMesh` → `SharedShape::trimesh_with_flags` (falls back to a tiny
///   ball on an empty vertex/index buffer, a non-finite vertex, an index
///   buffer with no in-range triangle left after filtering, or a
///   construction error). The input checks stay ahead of the call (#2878):
///   under rapier 0.22 `TriMesh::with_flags` *panicked* on an empty index
///   buffer and indexed `vertices[idx]` unchecked. parry 0.31 returns a
///   `Result` instead, and its `Err` takes the same fallback.
/// - `Compound` → depth-first flatten, composing transforms.
///
/// An empty compound with no viable leaves emits a single tiny-ball
/// part so the caller can still register a collider.
///
/// `scale` is the uniform world scale the shape is placed at — a REFR's
/// `XSCL` composed with any node scale, i.e. `GlobalTransform::scale`
/// (#2860). Every emitted primitive dimension, vertex set **and** composed
/// child translation is multiplied by it, so a `2.0` placement produces a
/// collider twice the size *and* twice as far apart in its parts.
///
/// It is a required parameter rather than an `Option` or a field read
/// downstream precisely because it used to be dropped silently: Rapier's
/// body isometry carries translation and rotation only, so nothing after
/// this boundary can recover the scale, and a collider that is simply the
/// wrong size looks like correct code. Pass `1.0` when the shape is already
/// in world units. The engine's `Transform`/`GlobalTransform` scale is a
/// scalar `f32`, so the non-uniform case this guidance usually warns about
/// cannot arise here.
///
/// The contract is one-sided and applies to every producer without
/// exception: **producers keep the shape in local units; this function
/// applies `GlobalTransform::scale` exactly once.** Baking it on both
/// sides yields scale² geometry (`docs/engine/physal.md` §"Scale", and
/// #3959, which was exactly that). There is deliberately no per-producer
/// census here — a list of producers maintained on the consumer is the
/// thing that rots, and the previous one had both of its entries backwards.
///
/// `cfg` carries the engine-wide TriMesh flags. The default
/// (`ContactConfig::DEFAULT`) preserves the pre-unification behaviour
/// ([`crate::TriMeshFlagBits::DEFAULT`]); callers that need to override per-shape
/// can pass a `ContactConfig` with a different `trimesh_flags`.
pub fn collision_shape_to_parts(
    shape: &CollisionShape,
    scale: f32,
    cfg: &ContactConfig,
    default_surface_material: u32,
    leaf_surface_materials: &[u32],
) -> Vec<(Pose, SharedShape, u32)> {
    collision_shape_geometry(shape, scale, cfg)
        .with_materials(default_surface_material, leaf_surface_materials)
}

/// The shapes of one `CollisionShape` placed at one scale: everything
/// [`collision_shape_to_parts`] builds except the surface materials, which a
/// collider carries in its own user-data and not in its shape. Two placements
/// with the same shape, scale and trimesh flags build equal geometry, so
/// physics builds it once and hands each body a clone, which clones `Arc`s
/// and no vertices (Memory Residency PRD MRS-COL-001).
#[derive(Clone)]
pub struct ShapeGeometry {
    /// One entry per collider part, depth-first: the part's pose in the body
    /// and its shape. Never empty.
    parts: Vec<(Pose, SharedShape)>,
    /// The parts are the empty-compound fallback ball rather than the
    /// shape's leaves, so no per-leaf material applies to it.
    fallback: bool,
}

impl ShapeGeometry {
    /// Wrap parts that were built elsewhere (the cache rebuilding an entry).
    pub(crate) fn from_parts(parts: Vec<(Pose, SharedShape)>, fallback: bool) -> Self {
        debug_assert!(!parts.is_empty(), "a shape always has at least one part");
        Self { parts, fallback }
    }

    pub(crate) fn parts(&self) -> &[(Pose, SharedShape)] {
        &self.parts
    }

    pub(crate) fn is_fallback(&self) -> bool {
        self.fallback
    }

    /// The parts with their surface materials: leaf `i` takes
    /// `leaf_surface_materials[i]` when the producer authored one and the
    /// body-level `default_surface_material` otherwise, which is also what the
    /// fallback ball takes.
    pub fn with_materials(
        &self,
        default_surface_material: u32,
        leaf_surface_materials: &[u32],
    ) -> Vec<(Pose, SharedShape, u32)> {
        self.parts
            .iter()
            .enumerate()
            .map(|(leaf, (pose, shape))| {
                let material = if self.fallback {
                    default_surface_material
                } else {
                    leaf_surface_materials.get(leaf).copied().unwrap_or(default_surface_material)
                };
                (*pose, shape.clone(), material)
            })
            .collect()
    }
}

/// Build the shapes of `shape` at `scale`: the geometry half of
/// [`collision_shape_to_parts`], whose docs describe the mapping.
pub fn collision_shape_geometry(shape: &CollisionShape, scale: f32, cfg: &ContactConfig) -> ShapeGeometry {
    let mut parts: Vec<(Pose, SharedShape)> = Vec::new();
    flatten_to_parts(shape, Pose::IDENTITY, sanitize_scale(scale), cfg, &mut parts);
    let fallback = parts.is_empty();
    if fallback {
        parts.push((Pose::IDENTITY, SharedShape::ball(1e-3)));
    }
    ShapeGeometry { parts, fallback }
}

/// The #2862 release-profile backstop for a `Compound` child transform:
/// non-finite translation or rotation lanes are neutralised to identity
/// (the child shape still comes through). Factored out of
/// `flatten_to_parts` so the backstop is unit-testable in every profile —
/// the `debug_assert!` beside it is compiled out of release builds, and no
/// CI lane runs this crate's tests in release (#5551).
fn sanitize_child_pose(translation: Vec3, rotation: Quat) -> (Vec3, Quat) {
    (
        if translation.is_finite() { translation } else { Vec3::ZERO },
        if rotation.is_finite() { rotation } else { Quat::IDENTITY },
    )
}

/// Recursively walk a `CollisionShape` tree, composing transforms as
/// we descend. Non-compound variants are emitted as a single part at
/// `parent_iso`; compounds recurse without emitting anything
/// themselves.
///
/// `scale` is already sanitised by [`collision_shape_to_parts`] and applies
/// uniformly at every depth. Scaling each child's *local* translation on the
/// way down is equivalent to scaling the fully-composed offset, because the
/// rotations in between are unchanged: `s·t₁ + R₁·(s·t₂) = s·(t₁ + R₁·t₂)`.
/// Doing it per-level keeps the leaf arms free of any depth bookkeeping.
///
/// Pre-#2860 the compound arm scaled *neither* — but `GlobalTransform::
/// compose_trs` on the producer side did scale each part's placement, so a
/// multi-part assembly on a scaled REFR had its parts spread apart while each
/// kept its authored size, opening literal gaps between adjacent colliders.
fn flatten_to_parts(
    shape: &CollisionShape,
    parent_iso: Pose,
    scale: f32,
    cfg: &ContactConfig,
    out: &mut Vec<(Pose, SharedShape)>,
) {
    match shape {
        CollisionShape::Compound { children } => {
            for (t, r, child) in children {
                debug_assert!(
                    t.is_finite() && r.is_finite(),
                    "canonical Compound child transform must be finite, got t={t:?} r={r:?}"
                );
                // #2862 — release-profile backstop: the debug_assert!
                // above is compiled out of release builds, so it can't
                // be the only guard. Every current producer of a
                // Compound child transform already rejects a non-finite
                // (t, r) at its own construction site (BhkTransformShape
                // — #2862), but this is the single choke point every
                // producer's output passes through before reaching
                // Rapier, so it holds even for a future producer that
                // forgets to. NaN/±Inf here would poison the composed
                // isometry and give Rapier's broadphase a NaN AABB for
                // the whole island. Neutralize to identity rather than
                // drop the child outright — same "clamp to a safe value,
                // don't discard the shape" posture as the Cuboid extent
                // clamp above (#2543).
                let (safe_t, safe_r) = sanitize_child_pose(*t, *r);
                let composed = parent_iso * pose_from_trs(safe_t * scale, safe_r);
                flatten_to_parts(child, composed, scale, cfg, out);
            }
        }
        CollisionShape::Ball { radius } => {
            out.push((
                parent_iso,
                SharedShape::ball(clamp_shape_extent(*radius * scale))
            ));
        }
        CollisionShape::Cuboid { half_extents } => {
            debug_assert!(
                half_extents.is_finite()
                    && half_extents.x >= 0.0
                    && half_extents.y >= 0.0
                    && half_extents.z >= 0.0,
                "canonical Cuboid half-extents must be finite non-negative magnitudes, got \
                 {half_extents:?}"
            );
            // #2543 — the debug_assert! above is compiled out of release
            // builds, so it can't be the only guard: a producer that
            // slips a non-finite or astronomically large half-extent
            // through (e.g. an unclamped REFR scale feeding
            // `synthesize_packed_collision_proxy`) would otherwise hand
            // Rapier's broad-phase an effectively-infinite AABB that
            // overlaps the entire scene. Replace non-finite lanes with
            // the same degenerate-avoidance floor the other arms already
            // use, and clamp the ceiling to Rapier's own extent limit so
            // a corrupt-but-finite input can't do the same thing.
            // Scale BEFORE the clamp so the #2543 sanity ceiling bounds the
            // value Rapier actually receives, not the pre-scale authored one.
            out.push((
                parent_iso,
                SharedShape::cuboid(
                    clamp_shape_extent(half_extents.x * scale),
                    clamp_shape_extent(half_extents.y * scale),
                    clamp_shape_extent(half_extents.z * scale),
                )
            ));
        }
        CollisionShape::Capsule {
            half_height,
            radius,
        } => {
            out.push((
                parent_iso,
                SharedShape::capsule_y(
                    clamp_shape_extent(*half_height * scale),
                    clamp_shape_extent(*radius * scale),
                )
            ));
        }
        CollisionShape::Cylinder {
            half_height,
            radius,
        } => {
            out.push((
                parent_iso,
                SharedShape::cylinder(
                    clamp_shape_extent(*half_height * scale),
                    clamp_shape_extent(*radius * scale),
                )
            ));
        }
        CollisionShape::ConvexHull { vertices } => {
            let pts: Vec<Vec3> =
                vertices.iter().map(|v| *v * scale).collect();
            // #3066 / #2551 — classify the point set BEFORE parry sees it.
            // Two failure modes of `convex_hull` on untrusted NIF data differ
            // in what the caller can recover: a merely collinear set yields
            // `None` (the old answer, a millimetre ball, silently dropped an
            // authored solid), and a set with no extent at all is an
            // `Err(MissingSupportPoint)` that parry 0.31 also turns into
            // `None`. (parry 0.17 *panicked* on the latter; that is why the
            // classifier was written, and it stays for the collinear →
            // capsule recovery and as a guard against the `assert!`s that
            // remain inside parry's hull builder, e.g. triangle_facet.rs.)
            // Coplanar sets are not a failure mode at all — parry builds a
            // flat polyhedron from them.
            let shape = match hull_degeneracy(&pts) {
                HullDegeneracy::Pointlike => {
                    log::warn!(
                        "convex hull with {} pts has no extent; falling back to ball",
                        pts.len()
                    );
                    SharedShape::ball(1e-3)
                }
                HullDegeneracy::Collinear { start, end } => {
                    // The authored extent is real even though the volume
                    // isn't: span it instead of collapsing to a millimetre
                    // ball the player walks straight through (#2551).
                    log::debug!(
                        "convex hull with {} pts is collinear; falling back to a \
                         capsule spanning its authored extent",
                        pts.len()
                    );
                    SharedShape::capsule(start, end, DEGENERATE_HULL_RADIUS)
                }
                HullDegeneracy::Buildable => SharedShape::convex_hull(&pts).unwrap_or_else(|| {
                    log::warn!(
                        "convex hull with {} pts rejected by Rapier; falling back to ball",
                        pts.len()
                    );
                    SharedShape::ball(1e-3)
                }),
            };
            out.push((
                parent_iso,
                shape
            ));
        }
        CollisionShape::TriMesh { vertices, indices } => {
            // #1779 — reject empty *or* non-finite meshes at the single choke
            // point every TriMesh source passes through (incl. the synth
            // fallback). A NaN/±Inf vertex makes `trimesh_with_flags` build a
            // Qbvh with NaN AABB bounds, corrupting the broadphase; fall back
            // to a tiny ball instead.
            if vertices.is_empty() || indices.is_empty() || vertices.iter().any(|v| !v.is_finite())
            {
                out.push((
                    parent_iso,
                    SharedShape::ball(1e-3)
                ));
                return;
            }
            let pts: Vec<Vec3> =
                vertices.iter().map(|v| *v * scale).collect();
            // #2878 — the index-range guard belongs HERE, at the choke point
            // the comment above claims, not only in each producer. Both of
            // today's producers carry their own copy (`finish_trimesh`,
            // `synthesize_static_trimesh`), so this is defense-in-depth for
            // them — but a future producer that skips it would otherwise
            // panic *inside* `TriMesh::with_flags`' unchecked
            // `self.vertices[idx as usize]`, mid-frame in
            // `physics_sync_system`. `spawn_collision_shapes`' `catch_unwind`
            // does not cover that: it wraps only the shape `Clone`, and the
            // conversion happens later in the sync system.
            let vertex_count = pts.len() as u32;
            let idx: Vec<[u32; 3]> = indices
                .iter()
                .copied()
                .filter(|[a, b, c]| *a < vertex_count && *b < vertex_count && *c < vertex_count)
                .collect();
            // Filtering can empty a non-empty buffer — that reaches the same
            // `assert!` as an originally-empty one, so it takes the same
            // degrade-to-a-ball exit rather than the panic.
            if idx.is_empty() {
                out.push((
                    parent_iso,
                    SharedShape::ball(1e-3)
                ));
                return;
            }
            // M28.5 follow-up — TriMesh contact-normal treatment is
            // owned by `ContactConfig::trimesh_flags`. The default
            // (`FIX_INTERNAL_EDGES | ORIENTED`, with the
            // `MERGE_DUPLICATE_VERTICES` that `FIX_INTERNAL_EDGES` implies)
            // fixes per-edge normal flips at shared triangle seams —
            // without it a kinematic capsule sliding across a closed
            // interior shell can pick up a normal pointing the wrong way at
            // the seam and get pushed *through* the wall instead of along
            // it. See parry3d 0.31 `TriMeshFlags` and the pin tests in
            // `crate::config`.
            use rapier3d::parry::shape::TriMeshFlags;
            let flags = TriMeshFlags::from_bits_truncate(cfg.trimesh_flags.0);
            match SharedShape::trimesh_with_flags(pts, idx, flags) {
                Ok(mesh) => out.push((
                    parent_iso,
                    mesh
               )),
                // Every input parry rejects outright is filtered above
                // (`with_flags` errs only on empty indices, and `set_flags`'
                // `TopologyError` is discarded inside it), so under parry 0.31
                // this arm is a defensive fallback for a future parry that
                // rejects more — it is not reachable after the checks above.
                Err(err) => {
                    log::warn!("collision: TriMesh rejected by parry ({err:?}); using the tiny-ball fallback");
                    out.push((
                        parent_iso,
                        SharedShape::ball(1e-3)
                    ));
                }
            }
        }
    }
}

/// Radius given to a collision shape that has extent but no volume.
///
/// Matches the `ball(1e-3)` convention the no-volume fallbacks in this file
/// already use — a degenerate hull recovers its authored *extent*, which is
/// real data, and inherits its thickness from that existing convention
/// rather than from an invented number.
const DEGENERATE_HULL_RADIUS: f32 = 1e-3;

/// How degenerate a `ConvexHull` point set is, as far as `parry` cares.
enum HullDegeneracy {
    /// No extent — every point is (near) coincident. parry 0.17 *panicked*
    /// on these (`convex_hull` unwrapped a `MissingSupportPoint`); 0.31
    /// returns `None`. Still classified here so the fallback is a ball by
    /// decision rather than by whatever parry does next.
    Pointlike,
    /// Extent along one axis only. `parry` returns `None` for these.
    Collinear {
        start: Vec3,
        end: Vec3,
    },
    /// Anything `convex_hull` can actually work with — including coplanar
    /// sets, which build a flat `ConvexPolyhedron` without complaint.
    Buildable,
}

/// Classify a `ConvexHull` point set ahead of `parry::convex_hull` (#2551).
///
/// Bethesda content authors `bhkConvexVerticesShape` blocks that collapse to
/// a line or a point (17 across the FO3 base+DLC corpus). Handing those to
/// `convex_hull` either panicked the engine mid-frame (parry 0.17) or yields
/// `None`, and the old answer for the `None` case — `SharedShape::ball(1e-3)` — is a
/// millimetre ball at the shape origin, so an authored solid silently stopped
/// colliding anywhere near where it was placed.
///
/// Note this is *not* the "fewer than four non-coplanar points" precondition
/// parry documents: measured against parry 0.17.6, coplanar triangles, quads
/// and n-gons all build fine. Only extent is decisive.
fn hull_degeneracy(pts: &[Vec3]) -> HullDegeneracy {
    let Some(origin) = pts.first().copied() else {
        return HullDegeneracy::Pointlike;
    };
    // Longest chord from `origin` fixes both the extent test and the axis the
    // collinearity test measures against. Taking the farthest point rather
    // than `pts[1]` keeps that axis well-conditioned when the first two
    // vertices happen to be near-coincident.
    let (mut far, mut span) = (origin, 0.0f32);
    for p in pts {
        let len = (p - origin).length();
        if len > span {
            (far, span) = (*p, len);
        }
    }
    if span <= f32::EPSILON {
        return HullDegeneracy::Pointlike;
    }
    let axis = (far - origin) / span;
    // `|axis × d|` is the perpendicular distance from the chord. Scaling the
    // floor to the chord keeps the test size-independent: a 1 mm bow in a
    // 10 m shape is collinear, the same 1 mm in a 5 mm shape is not.
    let off_axis = pts
        .iter()
        .map(|p| axis.cross(p - origin).length())
        .fold(0.0f32, f32::max);
    if off_axis > span * 1e-4 {
        return HullDegeneracy::Buildable;
    }
    // Collinear: the segment runs between the two extremes along `axis`,
    // which `origin` and `far` are by construction only if `origin` is an
    // endpoint — it need not be, so take the real projection range.
    let (mut lo, mut hi) = (0.0f32, 0.0f32);
    for p in pts {
        let t = (p - origin).dot(axis);
        lo = lo.min(t);
        hi = hi.max(t);
    }
    HullDegeneracy::Collinear {
        start: origin + axis * lo,
        end: origin + axis * hi,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rapier3d::prelude::ShapeType;

    /// Test helper — call `collision_shape_to_parts` with the default
    /// `ContactConfig` so existing assertions stay shape-agnostic.
    fn parts(shape: &CollisionShape) -> Vec<(Pose, SharedShape, u32)> {
        collision_shape_to_parts(shape, 1.0, &ContactConfig::DEFAULT, 0, &[])
    }

    /// `pose_from_trs` renormalizes like nalgebra's `new_normalize` did on
    /// the rapier 0.22 path: a drifted ECS rotation must reach rapier as a
    /// unit quaternion.
    #[test]
    fn pose_from_trs_renormalizes_the_rotation() {
        let drifted = Quat::from_xyzw(0.0, 0.8, 0.0, 0.7); // |q| ≈ 1.063
        let pose = pose_from_trs(Vec3::new(1.0, -2.5, 3.25), drifted);
        assert_eq!(pose.translation, Vec3::new(1.0, -2.5, 3.25));
        assert!((pose.rotation.length() - 1.0).abs() < 1e-6);
        assert!((pose.rotation - drifted.normalize()).length() < 1e-6);
    }

    /// `rotation_scaled_axis` takes the short way round, as nalgebra's
    /// `scaled_axis` did: the `w < 0` cover of a 30° turn is 30° about the
    /// same axis, never 330° about the opposite one — the ragdoll joint seed
    /// feeds this straight into a limited DOF.
    #[test]
    fn rotation_scaled_axis_takes_the_short_way_round() {
        let q = Quat::from_rotation_y(30f32.to_radians());
        let expected = Vec3::Y * 30f32.to_radians();
        assert!((rotation_scaled_axis(q) - expected).length() < 1e-5);
        assert!(
            (rotation_scaled_axis(-q) - expected).length() < 1e-5,
            "the negated cover must canonicalize to the same rotation vector"
        );
        assert!(
            ((-q).to_scaled_axis() - expected).length() > 1.0,
            "glam's own to_scaled_axis must still take the long way for w < 0, \
             or this test no longer guards anything"
        );
    }

    fn shape_type_of(parts: &[(Pose, SharedShape, u32)], i: usize) -> ShapeType {
        parts[i].1.shape_type()
    }

    #[test]
    fn ball_maps_to_one_rapier_ball() {
        let parts = parts(&CollisionShape::Ball { radius: 2.0 });
        assert_eq!(parts.len(), 1);
        assert_eq!(shape_type_of(&parts, 0), ShapeType::Ball);
        assert_eq!(parts[0].1.as_ball().unwrap().radius, 2.0);
        assert_eq!(parts[0].0.translation, Vec3::ZERO);
    }

    #[test]
    fn cuboid_maps_to_one_rapier_cuboid() {
        let parts = parts(&CollisionShape::Cuboid {
            half_extents: Vec3::new(1.0, 2.0, 3.0),
        });
        assert_eq!(parts.len(), 1);
        let he = parts[0].1.as_cuboid().unwrap().half_extents;
        assert_eq!((he.x, he.y, he.z), (1.0, 2.0, 3.0));
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "canonical Cuboid half-extents")]
    fn negative_cuboid_extent_trips_canonical_boundary_assertion() {
        let _ = parts(&CollisionShape::Cuboid {
            half_extents: Vec3::new(1.0, 2.0, -3.0),
        });
    }

    /// Regression for #2543: an astronomically large but finite
    /// half-extent (e.g. from an unclamped upstream scale) must clamp to
    /// `MAX_SANE_SHAPE_EXTENT` rather than reaching Rapier unbounded.
    /// Non-negative and finite, so it passes the `debug_assert!` above and
    /// exercises the same clamp path in every build profile.
    #[test]
    fn huge_finite_cuboid_extent_clamps_to_sane_ceiling() {
        let parts = parts(&CollisionShape::Cuboid {
            half_extents: Vec3::splat(1.0e30),
        });
        let he = parts[0].1.as_cuboid().unwrap().half_extents;
        assert_eq!(
            (he.x, he.y, he.z),
            (
                MAX_SANE_SHAPE_EXTENT,
                MAX_SANE_SHAPE_EXTENT,
                MAX_SANE_SHAPE_EXTENT,
            )
        );
    }

    /// Regression for #2543 at its new home. Since #3959 no producer
    /// pre-bakes the placement scale, so an unclamped REFR `XSCL` reaches
    /// Rapier only through this multiply — the ceiling has to bound the
    /// *product*, not just an already-huge authored extent.
    #[test]
    fn huge_placement_scale_clamps_to_sane_ceiling() {
        let parts = collision_shape_to_parts(
            &CollisionShape::Cuboid {
                half_extents: Vec3::splat(1.0),
            },
            1.0e30,
            &ContactConfig::DEFAULT,
            0,
            &[],
        );
        let he = parts[0].1.as_cuboid().unwrap().half_extents;
        assert_eq!(
            (he.x, he.y, he.z),
            (
                MAX_SANE_SHAPE_EXTENT,
                MAX_SANE_SHAPE_EXTENT,
                MAX_SANE_SHAPE_EXTENT,
            )
        );
    }

    #[test]
    fn huge_finite_ball_radius_clamps_to_sane_ceiling() {
        let parts = parts(&CollisionShape::Ball { radius: 1.0e30 });
        assert_eq!(parts[0].1.as_ball().unwrap().radius, MAX_SANE_SHAPE_EXTENT);
    }

    #[test]
    fn huge_finite_capsule_dimensions_clamp_to_sane_ceiling() {
        let parts = parts(&CollisionShape::Capsule {
            half_height: 1.0e30,
            radius: 1.0e30,
        });
        let capsule = parts[0].1.as_capsule().unwrap();
        assert_eq!(capsule.half_height(), MAX_SANE_SHAPE_EXTENT);
        assert_eq!(capsule.radius, MAX_SANE_SHAPE_EXTENT);
    }

    #[test]
    fn huge_finite_cylinder_dimensions_clamp_to_sane_ceiling() {
        let parts = parts(&CollisionShape::Cylinder {
            half_height: 1.0e30,
            radius: 1.0e30,
        });
        let cylinder = parts[0].1.as_cylinder().unwrap();
        assert_eq!(cylinder.half_height, MAX_SANE_SHAPE_EXTENT);
        assert_eq!(cylinder.radius, MAX_SANE_SHAPE_EXTENT);
    }

    /// Regression for #2543: the release-build backstop. With
    /// `debug_assert!` compiled out, non-finite half-extents (`Infinity`/
    /// `NaN`) must still be replaced with the degenerate-avoidance floor
    /// instead of reaching Rapier's `cuboid` constructor as-is — this is
    /// the exact scenario the bare `debug_assert!` alone couldn't guard in
    /// release.
    #[cfg(not(debug_assertions))]
    #[test]
    fn non_finite_cuboid_extent_clamps_instead_of_reaching_rapier() {
        let parts = parts(&CollisionShape::Cuboid {
            half_extents: Vec3::new(f32::INFINITY, f32::NAN, f32::NEG_INFINITY),
        });
        let he = parts[0].1.as_cuboid().unwrap().half_extents;
        assert!(
            he.x.is_finite() && he.y.is_finite() && he.z.is_finite(),
            "non-finite half-extents must not reach Rapier: {he:?}"
        );
    }

    /// #4686 (PHYS-D1-2026-09-21-01) — the #2543 clamp was pinned only by
    /// the release-only test above, which no CI lane compiles. This
    /// debug-lane twin unit-tests `clamp_shape_extent` directly (the
    /// clamp is the only non-finite backstop and every primitive arm
    /// routes through it) and drives NaN/±Inf through the Ball, Capsule
    /// and Cylinder constructors, so a NaN-transparent "simplification"
    /// (the `value.clamp(…)` shape — `f32::clamp` does not reliably
    /// clamp NaN) fails the default-profile CI instead of shipping green.
    #[test]
    fn non_finite_extents_clamp_in_the_debug_lane_too() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(clamp_shape_extent(bad), 1e-3, "clamp_shape_extent({bad})");
        }
        assert_eq!(clamp_shape_extent(5.0), 5.0);

        let ball = parts(&CollisionShape::Ball {
            radius: f32::NAN,
        });
        assert!(ball[0].1.as_ball().unwrap().radius.is_finite());

        let capsule = parts(&CollisionShape::Capsule {
            half_height: f32::INFINITY,
            radius: f32::NAN,
        });
        let capsule = capsule[0].1.as_capsule().unwrap();
        assert!(capsule.half_height().is_finite() && capsule.radius.is_finite());

        let cylinder = parts(&CollisionShape::Cylinder {
            half_height: f32::NEG_INFINITY,
            radius: f32::NAN,
        });
        let cylinder = cylinder[0].1.as_cylinder().unwrap();
        assert!(cylinder.half_height.is_finite() && cylinder.radius.is_finite());
    }

    #[test]
    fn capsule_maps_to_one_rapier_capsule() {
        let parts = parts(&CollisionShape::Capsule {
            half_height: 5.0,
            radius: 1.5,
        });
        assert_eq!(parts.len(), 1);
        let c = parts[0].1.as_capsule().unwrap();
        assert_eq!(c.radius, 1.5);
        assert_eq!(c.half_height(), 5.0);
    }

    /// Regression for #2862: `flatten_to_parts`'s `Compound` arm is the
    /// single choke point every collision producer's child transform
    /// passes through before reaching Rapier. In debug builds a
    /// non-finite (t, r) must trip the canonical-boundary assertion —
    /// same posture as the Cuboid extent guard above.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "canonical Compound child transform")]
    fn non_finite_compound_child_transform_trips_canonical_boundary_assertion() {
        let shape = CollisionShape::Compound {
            children: vec![(
                Vec3::new(f32::NAN, 0.0, 0.0),
                Quat::IDENTITY,
                Box::new(CollisionShape::Ball { radius: 0.5 }),
            )],
        };
        let _ = parts(&shape);
    }

    /// Regression for #2862: the release-build backstop. With
    /// `debug_assert!` compiled out, a non-finite Compound child
    /// translation/rotation (e.g. from `BhkTransformShape`'s corrupt-4x4
    /// case, or any future Compound producer) must be neutralized to
    /// identity rather than reaching Rapier's isometry composition —
    /// the exact scenario the bare `debug_assert!` alone couldn't guard
    /// in release. The child shape itself must still come through
    /// (neutralize the offset, don't drop the shape).
    #[cfg(not(debug_assertions))]
    #[test]
    fn non_finite_compound_child_transform_neutralizes_instead_of_reaching_rapier() {
        let shape = CollisionShape::Compound {
            children: vec![(
                Vec3::new(f32::NAN, f32::INFINITY, 0.0),
                Quat::from_xyzw(f32::NAN, 0.0, 0.0, f32::NAN),
                Box::new(CollisionShape::Ball { radius: 0.5 }),
            )],
        };
        let parts = parts(&shape);
        assert_eq!(parts.len(), 1, "the child ball must still come through");
        let iso = parts[0].0;
        assert!(
            iso.translation.x.is_finite()
                && iso.translation.y.is_finite()
                && iso.translation.z.is_finite(),
            "non-finite compound child translation must not reach Rapier: {:?}",
            iso.translation
        );
        assert!(
            iso.rotation.is_finite(),
            "non-finite compound child rotation must not reach Rapier: {:?}",
            iso.rotation
        );
    }

    /// #5551 — the default-lane twin of the release-only test above: the
    /// #2862 backstop is a pure function, so it is covered without
    /// depending on the release profile (same shape as #4686's
    /// `clamp_shape_extent` twin).
    #[test]
    fn sanitize_child_pose_neutralizes_non_finite_lanes_and_keeps_finite_ones() {
        let (t, r) = sanitize_child_pose(
            Vec3::new(f32::NAN, f32::INFINITY, 0.0),
            Quat::from_xyzw(f32::NAN, 0.0, 0.0, f32::NAN),
        );
        assert_eq!(t, Vec3::ZERO);
        assert_eq!(r, Quat::IDENTITY);
        // Each half is judged independently: a bad rotation does not
        // discard a good translation, and vice versa.
        let good_t = Vec3::new(1.0, -2.0, 3.0);
        let good_r = Quat::from_rotation_y(0.5);
        let (t, r) = sanitize_child_pose(good_t, Quat::from_xyzw(f32::INFINITY, 0.0, 0.0, 1.0));
        assert_eq!((t, r), (good_t, Quat::IDENTITY));
        let (t, r) = sanitize_child_pose(Vec3::new(0.0, f32::NEG_INFINITY, 0.0), good_r);
        assert_eq!((t, r), (Vec3::ZERO, good_r));
        assert_eq!(sanitize_child_pose(good_t, good_r), (good_t, good_r));
    }

    #[test]
    fn nested_compound_flattens_to_part_list() {
        // Oblivion bhkListShape chains commonly produce nested
        // CollisionShape::Compound. Parry panics
        // ("Nested composite shapes are not allowed") if we hand it a
        // Compound containing any CompositeShape — verify the new API
        // returns a flat Vec<(Iso, SharedShape)> with no nesting and
        // the expected composed isometries. See #373.
        let inner = CollisionShape::Compound {
            children: vec![
                (
                    Vec3::new(1.0, 0.0, 0.0),
                    Quat::IDENTITY,
                    Box::new(CollisionShape::Ball { radius: 0.5 }),
                ),
                (
                    Vec3::new(-1.0, 0.0, 0.0),
                    Quat::IDENTITY,
                    Box::new(CollisionShape::Ball { radius: 0.5 }),
                ),
            ],
        };
        let outer = CollisionShape::Compound {
            children: vec![(Vec3::new(0.0, 2.0, 0.0), Quat::IDENTITY, Box::new(inner))],
        };

        let parts = parts(&outer);
        assert_eq!(parts.len(), 2, "both inner balls should survive");
        for (_, s, _) in &parts {
            assert_ne!(
                s.shape_type(),
                ShapeType::Compound,
                "flatten_to_parts left a nested compound in place"
            );
        }
        let translations: Vec<_> = parts
            .iter()
            .map(|(iso, _, _)| (iso.translation.x, iso.translation.y, iso.translation.z))
            .collect();
        assert!(translations.contains(&(1.0, 2.0, 0.0)));
        assert!(translations.contains(&(-1.0, 2.0, 0.0)));
    }

    #[test]
    fn deeply_nested_compound_composes_transforms() {
        // 3 levels deep: Compound → Compound → Compound → Ball.
        // Each level adds +1 Y. Final translation must be +3.
        let level3 = CollisionShape::Compound {
            children: vec![(
                Vec3::new(0.0, 1.0, 0.0),
                Quat::IDENTITY,
                Box::new(CollisionShape::Ball { radius: 1.0 }),
            )],
        };
        let level2 = CollisionShape::Compound {
            children: vec![(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Box::new(level3))],
        };
        let level1 = CollisionShape::Compound {
            children: vec![(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Box::new(level2))],
        };
        let parts = parts(&level1);
        assert_eq!(parts.len(), 1);
        assert_eq!(shape_type_of(&parts, 0), ShapeType::Ball);
        assert!((parts[0].0.translation.y - 3.0).abs() < 1e-6);
    }

    /// Regression for #2877. The two tests above build every level with
    /// `Quat::IDENTITY`, and composition of pure translations **commutes** —
    /// so `child * parent` produces byte-identical results and both pass
    /// under a reversed/transposed compose. That is the exact failure this
    /// area is most exposed to ("collider in the wrong place, visually
    /// invisible, physically fatal"), and nothing in the crate exercised a
    /// non-identity rotation through a nested compound.
    ///
    /// A 90° parent yaw with an off-axis child offset makes the two orders
    /// disagree: the correct `parent * child` puts the child at
    /// `parent_rot * child_t + parent_t`, while `child * parent` would put it
    /// at `child_rot * parent_t + child_t` — a different point.
    #[test]
    fn rotated_compound_composes_parent_then_child() {
        use std::f32::consts::FRAC_PI_2;

        let parent_t = Vec3::new(0.0, 5.0, 0.0);
        let parent_r = Quat::from_rotation_y(FRAC_PI_2);
        let child_t = Vec3::new(4.0, 0.0, 0.0);

        let inner = CollisionShape::Compound {
            children: vec![(
                child_t,
                Quat::IDENTITY,
                Box::new(CollisionShape::Ball { radius: 1.0 }),
            )],
        };
        let outer = CollisionShape::Compound {
            children: vec![(parent_t, parent_r, Box::new(inner))],
        };

        let parts = parts(&outer);
        assert_eq!(parts.len(), 1);
        let actual = parts[0].0.translation;

        // parent-then-child: a +90° yaw maps +X to −Z, so (4,0,0) lands at
        // (0,5,−4).
        let expected = parent_r * child_t + parent_t;
        assert!(
            (actual.x - expected.x).abs() < 1e-5
                && (actual.y - expected.y).abs() < 1e-5
                && (actual.z - expected.z).abs() < 1e-5,
            "compose must be parent_iso * child; expected {expected:?}, got {actual:?}"
        );

        // And it must NOT be the reversed product — pinned explicitly so the
        // assertion above can't be satisfied by an accidental symmetry.
        let reversed = Quat::IDENTITY * parent_t + child_t;
        let delta = Vec3::new(actual.x, actual.y, actual.z) - reversed;
        assert!(
            delta.length() > 1.0,
            "composed translation coincides with the reversed product \
             ({reversed:?}) — this test no longer distinguishes compose order"
        );

        // The child's own orientation is the parent's, since the child
        // authored identity: a reversed compose would leave it identity.
        let rot = parts[0].0.rotation;
        let expected_rot = parent_r.normalize();
        assert!(
            (rot.x - expected_rot.x).abs() < 1e-5
                && (rot.y - expected_rot.y).abs() < 1e-5
                && (rot.z - expected_rot.z).abs() < 1e-5
                && (rot.w - expected_rot.w).abs() < 1e-5,
            "composed rotation must carry the parent yaw; got {rot:?}"
        );
    }

    /// Regression for #2878. The `#1779` comment calls the `TriMesh` arm
    /// "the single choke point every TriMesh source passes through", but the
    /// index-range guard lived only in each producer — so a shape reaching
    /// here with an out-of-range index panicked inside
    /// `TriMesh::with_flags`' unchecked `self.vertices[idx as usize]`,
    /// mid-frame in `physics_sync_system`. Out-of-range triangles are now
    /// filtered here; a mesh with nothing left degrades to the same tiny
    /// ball an originally-empty one gets.
    #[test]
    fn out_of_range_trimesh_indices_are_filtered_at_the_choke_point() {
        // Three vertices, two triangles: one valid, one referencing index 9.
        let mesh = CollisionShape::TriMesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ].into(),
            indices: vec![[0, 1, 2], [0, 1, 9]].into(),
        };
        let parts = parts(&mesh);
        assert_eq!(parts.len(), 1);
        assert_eq!(
            shape_type_of(&parts, 0),
            ShapeType::TriMesh,
            "the valid triangle must survive as a real TriMesh"
        );
        assert_eq!(
            parts[0].1.as_trimesh().unwrap().indices().len(),
            1,
            "only the in-range triangle may reach Rapier"
        );
    }

    /// Companion: when *every* triangle is out of range the filtered index
    /// buffer is empty, which is precisely the input `TriMesh::with_flags`
    /// asserts on. It must take the tiny-ball exit, not panic.
    #[test]
    fn all_out_of_range_trimesh_degrades_to_a_ball_instead_of_panicking() {
        let mesh = CollisionShape::TriMesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ].into(),
            indices: vec![[7, 8, 9]].into(),
        };
        let parts = parts(&mesh);
        assert_eq!(parts.len(), 1);
        assert_eq!(shape_type_of(&parts, 0), ShapeType::Ball);
    }

    // ── #2860 — uniform placement scale must reach the collider ──────

    /// The headline regression: a `ref_scale = 2.0` cuboid must emit doubled
    /// half-extents. Pre-fix `GlobalTransform::scale` was read by nobody in
    /// this crate, so a 2× rock got a collider sized for the 1× mesh.
    #[test]
    fn scale_multiplies_cuboid_half_extents() {
        let shape = CollisionShape::Cuboid {
            half_extents: Vec3::new(1.0, 2.0, 3.0),
        };
        let scaled = collision_shape_to_parts(&shape, 2.0, &ContactConfig::DEFAULT, 0, &[]);
        let he = scaled[0].1.as_cuboid().unwrap().half_extents;
        assert_eq!((he.x, he.y, he.z), (2.0, 4.0, 6.0));
    }

    /// Every primitive arm scales, not just the cuboid the issue named.
    #[test]
    fn scale_multiplies_every_primitive_dimension() {
        let cfg = &ContactConfig::DEFAULT;

        let ball = collision_shape_to_parts(&CollisionShape::Ball { radius: 2.0 }, 3.0, cfg, 0, &[]);
        assert_eq!(ball[0].1.as_ball().unwrap().radius, 6.0);

        let capsule = collision_shape_to_parts(
            &CollisionShape::Capsule {
                half_height: 10.0,
                radius: 4.0,
            },
            0.5,
            cfg,
            0,
            &[],
        );
        let c = capsule[0].1.as_capsule().unwrap();
        assert_eq!(c.radius, 2.0);
        assert!((c.half_height() - 5.0).abs() < 1e-6);

        let cylinder = collision_shape_to_parts(
            &CollisionShape::Cylinder {
                half_height: 10.0,
                radius: 4.0,
            },
            0.25,
            cfg,
            0,
            &[],
        );
        let cy = cylinder[0].1.as_cylinder().unwrap();
        assert_eq!(cy.radius, 1.0);
        assert_eq!(cy.half_height, 2.5);
    }

    /// Vertex-set shapes scale too — a convex hull or trimesh collider on a
    /// scaled REFR must bound the scaled geometry, not the authored mesh.
    #[test]
    fn scale_multiplies_vertex_sets() {
        let cfg = &ContactConfig::DEFAULT;
        let hull = CollisionShape::ConvexHull {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(0.0, 10.0, 0.0),
                Vec3::new(0.0, 0.0, 10.0),
            ].into(),
        };
        let parts = collision_shape_to_parts(&hull, 2.0, cfg, 0, &[]);
        let aabb = parts[0].1.compute_local_aabb();
        assert!(
            (aabb.maxs.x - 20.0).abs() < 1e-4,
            "hull must span the scaled extent, got {:?}",
            aabb.maxs
        );

        let mesh = CollisionShape::TriMesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 10.0),
            ].into(),
            indices: vec![[0, 1, 2]].into(),
        };
        let parts = collision_shape_to_parts(&mesh, 3.0, cfg, 0, &[]);
        let aabb = parts[0].1.compute_local_aabb();
        assert!(
            (aabb.maxs.x - 30.0).abs() < 1e-4,
            "trimesh must span the scaled extent, got {:?}",
            aabb.maxs
        );
    }

    /// Regression for #3066, corrected under #2551: parry panics when asked
    /// for a hull it cannot find a support point for. The PHYSAL boundary
    /// must reject that before entering the library — but "fewer than three
    /// points" was never the real precondition (a two-point set has an
    /// authored extent), so the guard is on extent, not count.
    #[test]
    fn extentless_convex_hulls_fall_back_to_a_ball_without_panicking() {
        for vertices in [
            vec![],
            vec![Vec3::ZERO],
            vec![Vec3::ZERO; 4],
            // Distinct floats, but closer together than parry can find a
            // support point across — the case that actually panicked.
            vec![Vec3::ZERO, Vec3::splat(f32::EPSILON * 0.5)],
        ] {
            let count = vertices.len();
            let shape = CollisionShape::ConvexHull { vertices: vertices.into() };
            let parts = parts(&shape);
            assert_eq!(parts.len(), 1);
            assert_eq!(
                shape_type_of(&parts, 0),
                ShapeType::Ball,
                "{count}-point extentless hull must use the safe fallback"
            );
        }
    }

    /// Regression for #2551: a collinear convex vertex set still carries an
    /// authored *extent*. `convex_hull` returns `None` for these, and the old
    /// answer — `ball(1e-3)` at the shape origin — is a millimetre ball the
    /// player walks straight through, so 17 FO3 `bhkConvexVerticesShape`
    /// blocks silently stopped colliding. Span the extent instead.
    #[test]
    fn collinear_convex_hull_spans_its_authored_extent() {
        let shape = CollisionShape::ConvexHull {
            vertices: (0..5)
                .map(|x| Vec3::new(x as f32 * 5.0, 0.0, 0.0))
                .collect(),
        };
        let parts = parts(&shape);
        assert_eq!(parts.len(), 1);
        assert_eq!(
            shape_type_of(&parts, 0),
            ShapeType::Capsule,
            "a collinear hull must span its extent, not collapse to a ball"
        );
        let aabb = parts[0].1.compute_local_aabb();
        assert!(
            (aabb.maxs.x - aabb.mins.x - 20.0).abs() < 1e-2,
            "the fallback must span the authored 20-unit segment, got {aabb:?}"
        );
    }

    /// The segment must take the same uniform scale every other shape gets —
    /// the classifier runs on already-scaled points, so this pins that it
    /// does not silently reconstruct at authored size.
    #[test]
    fn collinear_hull_fallback_respects_scale() {
        let shape = CollisionShape::ConvexHull {
            vertices: (0..5)
                .map(|x| Vec3::new(x as f32 * 5.0, 0.0, 0.0))
                .collect(),
        };
        let parts = collision_shape_to_parts(&shape, 3.0, &ContactConfig::DEFAULT, 0, &[]);
        let aabb = parts[0].1.compute_local_aabb();
        assert!(
            (aabb.maxs.x - aabb.mins.x - 60.0).abs() < 1e-2,
            "scaled segment must span the scaled extent, got {aabb:?}"
        );
    }

    /// The collinearity floor scales with the shape: a bow that is negligible
    /// on a 10-unit shape is a real hull on a millimetre one. Pins that the
    /// classifier is size-independent rather than using a bare epsilon.
    #[test]
    fn collinearity_floor_is_relative_to_shape_extent() {
        // 1e-4 of bow across a 10-unit span — an order of magnitude inside
        // the 1e-3 floor, so still a line.
        let flat = CollisionShape::ConvexHull {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(5.0, 1e-4, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
            ].into(),
        };
        assert_eq!(shape_type_of(&parts(&flat), 0), ShapeType::Capsule);

        // The same absolute bow across a 0.01-unit span is 1% of the shape —
        // a hundred times the floor there, so a real (if thin) hull.
        let bowed = CollisionShape::ConvexHull {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.005, 1e-4, 0.0),
                Vec3::new(0.01, 0.0, 0.0),
            ].into(),
        };
        assert_eq!(
            shape_type_of(&parts(&bowed), 0),
            ShapeType::ConvexPolyhedron
        );
    }

    /// Coplanar sets are NOT a parry failure mode — measured against parry
    /// 0.17.6, a flat quad builds a `ConvexPolyhedron` without complaint. The
    /// classifier must not divert them into a fallback (the premise #2551 was
    /// filed on; kept as a pin so a future parry bump that changes it fails
    /// here rather than silently degrading
    /// every flat plate in the corpus).
    #[test]
    fn coplanar_hulls_still_build_a_real_polyhedron() {
        let plate = CollisionShape::ConvexHull {
            vertices: vec![
                Vec3::new(-10.0, 0.0, -10.0),
                Vec3::new(10.0, 0.0, -10.0),
                Vec3::new(10.0, 0.0, 10.0),
                Vec3::new(-10.0, 0.0, 10.0),
            ].into(),
        };
        assert_eq!(
            shape_type_of(&parts(&plate), 0),
            ShapeType::ConvexPolyhedron,
            "coplanar input is buildable; diverting it would lose the real hull"
        );
    }

    /// A well-formed hull must still take the real `convex_hull` path — the
    /// fallbacks are only reachable through degeneracy.
    #[test]
    fn non_degenerate_hulls_still_build_a_convex_polyhedron() {
        let tetra = CollisionShape::ConvexHull {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(0.0, 10.0, 0.0),
                Vec3::new(0.0, 0.0, 10.0),
            ].into(),
        };
        assert_eq!(
            shape_type_of(&parts(&tetra), 0),
            ShapeType::ConvexPolyhedron
        );
    }

    /// The multi-part case the issue calls out as worse than the sizing bug:
    /// `compose_trs` already scaled each part's *placement* on the producer
    /// side, so leaving the shapes unscaled spread a scaled assembly apart
    /// while each part kept its authored size — opening gaps a KCC falls
    /// through. Size and separation must scale together.
    #[test]
    fn scale_moves_and_resizes_compound_parts_together() {
        let compound = CollisionShape::Compound {
            children: vec![
                (
                    Vec3::new(0.0, 0.0, 0.0),
                    Quat::IDENTITY,
                    Box::new(CollisionShape::Cuboid {
                        half_extents: Vec3::splat(10.0),
                    }),
                ),
                (
                    // Placed exactly touching the first box.
                    Vec3::new(20.0, 0.0, 0.0),
                    Quat::IDENTITY,
                    Box::new(CollisionShape::Cuboid {
                        half_extents: Vec3::splat(10.0),
                    }),
                ),
            ],
        };
        let parts = collision_shape_to_parts(&compound, 2.0, &ContactConfig::DEFAULT, 0, &[]);
        assert_eq!(parts.len(), 2);

        let half = parts[0].1.as_cuboid().unwrap().half_extents.x;
        assert_eq!(half, 20.0, "part half-extent must scale");
        let separation = parts[1].0.translation.x - parts[0].0.translation.x;
        assert_eq!(separation, 40.0, "part separation must scale");
        assert_eq!(
            separation,
            2.0 * half,
            "the two boxes must still touch after scaling — any mismatch is \
             the gap dynamic bodies fall through"
        );
    }

    /// Depth doesn't compound the scale: applying it per level is equivalent
    /// to scaling the fully-composed offset, so a 3-deep chain of +1 Y at
    /// scale 2 lands at +6, not +8.
    #[test]
    fn scale_applies_once_across_nesting_depth() {
        let level3 = CollisionShape::Compound {
            children: vec![(
                Vec3::new(0.0, 1.0, 0.0),
                Quat::IDENTITY,
                Box::new(CollisionShape::Ball { radius: 1.0 }),
            )],
        };
        let level2 = CollisionShape::Compound {
            children: vec![(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Box::new(level3))],
        };
        let level1 = CollisionShape::Compound {
            children: vec![(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Box::new(level2))],
        };
        let parts = collision_shape_to_parts(&level1, 2.0, &ContactConfig::DEFAULT, 0, &[]);
        assert!((parts[0].0.translation.y - 6.0).abs() < 1e-6);
    }

    /// A rotated child proves the per-level scaling is a true uniform scale
    /// and not a translation hack: `s·t₁ + R₁·(s·t₂) == s·(t₁ + R₁·t₂)`.
    #[test]
    fn scale_commutes_with_rotation_in_a_compound() {
        // Inner ball offset +10 X, rotated a quarter turn about Y at the
        // outer level so that offset becomes -10 Z (or +10 Z, sign per
        // convention) — either way the magnitude must be 10 × scale.
        let inner = CollisionShape::Compound {
            children: vec![(
                Vec3::new(10.0, 0.0, 0.0),
                Quat::IDENTITY,
                Box::new(CollisionShape::Ball { radius: 1.0 }),
            )],
        };
        let outer = CollisionShape::Compound {
            children: vec![(
                Vec3::ZERO,
                Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                Box::new(inner),
            )],
        };
        let parts = collision_shape_to_parts(&outer, 3.0, &ContactConfig::DEFAULT, 0, &[]);
        let t = parts[0].0.translation;
        assert!(
            (t.length() - 30.0).abs() < 1e-4,
            "rotated child must sit at 10 × 3 from the origin, got {t:?}"
        );
    }

    /// A meaningless scale must not reach Rapier: zero would collapse the
    /// shape, negative would mirror it, NaN would poison the broad-phase.
    #[test]
    fn degenerate_scales_fall_back_to_unity() {
        let shape = CollisionShape::Cuboid {
            half_extents: Vec3::splat(5.0),
        };
        for bad in [0.0_f32, -2.0, f32::NAN, f32::INFINITY] {
            let parts = collision_shape_to_parts(&shape, bad, &ContactConfig::DEFAULT, 0, &[]);
            let he = parts[0].1.as_cuboid().unwrap().half_extents;
            assert_eq!(
                (he.x, he.y, he.z),
                (5.0, 5.0, 5.0),
                "scale {bad} must resolve to 1.0, not reach Rapier"
            );
        }
    }

    /// #2543's sanity ceiling must bound the value Rapier receives, so a
    /// corrupt scale on a large authored extent cannot slip past it.
    #[test]
    fn scale_is_applied_before_the_sanity_ceiling() {
        let shape = CollisionShape::Cuboid {
            half_extents: Vec3::splat(MAX_SANE_SHAPE_EXTENT * 0.75),
        };
        let parts = collision_shape_to_parts(&shape, 1000.0, &ContactConfig::DEFAULT, 0, &[]);
        let he = parts[0].1.as_cuboid().unwrap().half_extents;
        assert_eq!(he.x, MAX_SANE_SHAPE_EXTENT);
    }

    /// Unit scale must be byte-identical to the pre-#2860 output, so the
    /// overwhelmingly common unscaled placement is provably untouched.
    #[test]
    fn unit_scale_is_a_no_op() {
        let shape = CollisionShape::Compound {
            children: vec![(
                Vec3::new(1.0, 2.0, 3.0),
                Quat::from_rotation_z(0.5),
                Box::new(CollisionShape::Capsule {
                    half_height: 7.0,
                    radius: 2.0,
                }),
            )],
        };
        let parts = collision_shape_to_parts(&shape, 1.0, &ContactConfig::DEFAULT, 0, &[]);
        let c = parts[0].1.as_capsule().unwrap();
        assert_eq!(c.radius, 2.0);
        assert!((c.half_height() - 7.0).abs() < 1e-6);
        assert_eq!(parts[0].0.translation, Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn empty_nested_compound_falls_back_to_ball_part() {
        // A compound whose only child is an empty compound has no
        // viable leaves — the API emits a tiny-ball placeholder so the
        // caller can still register a collider rather than skipping.
        let inner = CollisionShape::Compound { children: vec![] };
        let outer = CollisionShape::Compound {
            children: vec![(Vec3::ZERO, Quat::IDENTITY, Box::new(inner))],
        };
        let parts = parts(&outer);
        assert_eq!(parts.len(), 1);
        assert_eq!(shape_type_of(&parts, 0), ShapeType::Ball);
    }

    #[test]
    fn compound_mixing_trimesh_and_primitive_produces_two_parts() {
        // This is the case that tripped parry's Compound::new panic.
        // TriMesh is a CompositeShape; placing it inside a
        // SharedShape::compound used to fire
        // "Nested composite shapes are not allowed."
        // The new API returns a flat Vec — the caller (physics sync)
        // builds one collider per part, which Rapier permits.
        let mesh = CollisionShape::TriMesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ].into(),
            indices: vec![[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]].into(),
        };
        let ball = CollisionShape::Ball { radius: 0.5 };
        let compound = CollisionShape::Compound {
            children: vec![
                (Vec3::ZERO, Quat::IDENTITY, Box::new(mesh)),
                (Vec3::new(5.0, 0.0, 0.0), Quat::IDENTITY, Box::new(ball)),
            ],
        };
        let parts = parts(&compound);
        assert_eq!(parts.len(), 2);
        let types: Vec<ShapeType> = parts.iter().map(|(_, s, _)| s.shape_type()).collect();
        assert!(types.contains(&ShapeType::TriMesh));
        assert!(types.contains(&ShapeType::Ball));
    }

    #[test]
    fn trimesh_preserves_vertex_count() {
        let verts = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        let idx = vec![[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]];
        let parts = parts(&CollisionShape::TriMesh {
            vertices: verts.into(),
            indices: idx.into(),
        });
        assert_eq!(parts.len(), 1);
        let tm = parts[0].1.as_trimesh().unwrap();
        assert_eq!(tm.vertices().len(), 4);
        assert_eq!(tm.indices().len(), 4);
    }

    #[test]
    fn empty_trimesh_falls_back_to_ball_part() {
        let parts = parts(&CollisionShape::TriMesh {
            vertices: vec![].into(),
            indices: vec![].into(),
        });
        assert_eq!(parts.len(), 1);
        assert_eq!(shape_type_of(&parts, 0), ShapeType::Ball);
    }

    #[test]
    fn nonfinite_trimesh_falls_back_to_ball_part() {
        // #1779 — a non-finite vertex must not reach `trimesh_with_flags`
        // (it would build a Qbvh with NaN AABB bounds); the choke point
        // drops it to a tiny ball, same as the empty case.
        let parts = parts(&CollisionShape::TriMesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(f32::NAN, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ].into(),
            indices: vec![[0, 1, 2]].into(),
        });
        assert_eq!(parts.len(), 1);
        assert_eq!(shape_type_of(&parts, 0), ShapeType::Ball);
    }

    /// Wave 4 per-part surface materials: each part carries the
    /// leaf-aligned entry from the NIF-derived sequence, and a part past
    /// the end of a short sequence falls back to the body-level default.
    /// This is what puts a compound body's per-child materials into each
    /// collider's user-data at registration.
    #[test]
    fn parts_carry_their_leaf_surface_materials() {
        // Three leaves: Sphere(mat 7), Box (unauthored → 0 in the slice),
        // Capsule(mat 9) — the slice is what `resolve_shape_with_materials`
        // produces for that tree.
        let shape = CollisionShape::Compound {
            children: vec![
                (
                    Vec3::new(10.0, 0.0, 0.0),
                    Quat::IDENTITY,
                    Box::new(CollisionShape::Ball { radius: 1.0 }),
                ),
                (
                    Vec3::new(0.0, 10.0, 0.0),
                    Quat::IDENTITY,
                    Box::new(CollisionShape::Cuboid {
                        half_extents: Vec3::splat(1.0),
                    }),
                ),
                (
                    Vec3::new(0.0, 0.0, 10.0),
                    Quat::IDENTITY,
                    Box::new(CollisionShape::Capsule {
                        half_height: 2.0,
                        radius: 1.0,
                    }),
                ),
            ],
        };
        let parts = collision_shape_to_parts(&shape, 1.0, &ContactConfig::DEFAULT, 5, &[7, 0, 9]);
        assert_eq!(parts.len(), 3);
        assert_eq!(
            parts.iter().map(|(_, _, m)| *m).collect::<Vec<_>>(),
            vec![7, 0, 9],
            "each part carries its own leaf's material"
        );

        // A short sequence falls back to the body-level default per part.
        let parts = collision_shape_to_parts(&shape, 1.0, &ContactConfig::DEFAULT, 5, &[7]);
        assert_eq!(
            parts.iter().map(|(_, _, m)| *m).collect::<Vec<_>>(),
            vec![7, 5, 5],
            "parts past the sequence take the body-level default"
        );

        // An empty sequence (non-NIF body) gives every part the default.
        let parts = collision_shape_to_parts(&shape, 1.0, &ContactConfig::DEFAULT, 5, &[]);
        assert!(parts.iter().all(|(_, _, m)| *m == 5));
    }
}
