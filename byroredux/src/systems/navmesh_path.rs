//! NAVM pathfinding — Phases 1, 2 and 3 of
//! `docs/engine/navmesh-pathfinding.md`'s rollout (EX-16 item 3, #2372).
//!
//! A\* over one [`NavmRecord`]'s triangle-adjacency graph
//! (`edge_neighbours`), plus a shared-edge-midpoint waypoint extraction
//! turning the resulting triangle corridor into an actual walkable
//! polyline. The core algorithm ([`find_path_within_tile`] and below) is
//! pure geometry over parsed NAVM data — no ECS/`World` dependency, fully
//! exercised by synthetic fixtures below; [`path_from_resident_tiles`] is
//! the thin ECS bridge Phase 3 needed to reach real streamed data. Phase 3
//! shipped 2026-08-23 and it is now consumed by all six locomotion
//! procedures — travel / wander / patrol / follow / escort / guard — through
//! `locomotion::step_along_waypoints_detailed`, not by `travel_system` alone.
//!
//! **Cross-tile (Phase 2, #3802)**: portals come from two sources.
//!
//! * The **authored** links. An `NVEX` row names the destination mesh and
//!   triangle but not the source; the source is the triangle whose flags
//!   mark one of its edges as linked (`EDGE_LINK_FLAGS`), and that edge's
//!   `edge_neighbours` entry indexes `external_connections`
//!   (`external_links`). These are added in both directions, because a
//!   neighbour need not split the shared border the same way.
//! * **Geometric** matches: two tiles' border edges that share exact vertex
//!   positions (within a 1e-2 world-unit bucket). On `FalloutNV.esm`, 67.1%
//!   of adjacent mesh pairs share at least one such vertex, which measures
//!   this source alone. Matching across small coordinate drift would need a
//!   tolerance sweep the design doc flags as unmeasured, and this module
//!   does not attempt it.
//!
//! [`path_from_resident_tiles`] tries the exact same-tile search first and
//! only reaches for the cross-tile graph when `current` and `goal` localize
//! onto different resident tiles.
//!
//! # Coordinate space
//! [`NavmRecord::vertices`] are raw `NVVX` floats in Bethesda **Z-up**
//! world units — `parse_navm` applies no coordinate conversion, unlike
//! REFR placement/NIF import. Every public function here takes and
//! returns **engine Y-up** [`Vec3`] (matching `step_toward` and every
//! other locomotion-facing API); vertices are converted via
//! [`byroredux_core::math::coord::zup_to_yup_pos`] the moment they're
//! read and never left in source space past this module's boundary. This
//! detail isn't called out in the design doc (an oversight there, not a
//! decision) — noted here since it's the one thing that would silently
//! produce a rotated/mirrored path if missed.
//!
//! # Funnel/string-pulling — deferred, not attempted
//! The design doc's §3 recommends a full funnel (string-pulling) pass
//! for the shortest in-corridor polyline. That needs each portal's two
//! vertices in a *consistent left/right orientation* along the corridor
//! — which in turn needs either a corpus-confirmed consistently-wound
//! `NavmTriangle::vertices` convention (not established anywhere in this
//! codebase; `parse_navm`'s own doc is silent on winding) or interactive
//! visual verification (not available in this environment). Rather than
//! guess an orientation and risk a silently-wrong (not panicking, not
//! failing any test, just *geometrically incorrect*) path — exactly the
//! failure mode this project's no-speculative-fixes convention warns
//! about — this module instead extracts waypoints as the **midpoint of
//! each shared edge** between consecutive corridor triangles
//! ([`shared_edge`]). This needs no orientation at all (it's derived from
//! plain vertex-index set intersection, provably correct for a watertight
//! mesh) and is guaranteed to stay inside the corridor, just not
//! shortest-path-optimal — a real, valid, and immediately useful
//! improvement over today's straight-line-through-walls locomotion,
//! honestly short of the doc's eventual funnel goal. Upgrading to a true
//! funnel pass is a well-scoped, isolated follow-up once winding is
//! confirmed against real data.

use super::astar::astar;
use byroredux_core::math::coord::zup_to_yup_pos;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;
use byroredux_core::math::{Quat, Vec3};
use byroredux_plugin::esm::records::{NavmRecord, NavmTriangle};
use std::collections::HashMap;

/// How far a query point's barycentric weights may fall outside `[0, 1]`
/// (i.e. outside the triangle) and still be accepted — absorbs float
/// error at a shared edge, where two adjacent triangles' tests would
/// otherwise both reject a point sitting exactly on the border.
const BARYCENTRIC_EPSILON: f32 = 1.0e-3;

/// The farthest a point may be above or below a triangle's surface and still
/// be on it. A navmesh is cut away round furniture, so a point there can lie
/// under a balcony's triangle only: without a limit an actor was routed
/// upstairs to stand over a chair on the ground floor (#7851). In FO3, FNV and
/// Skyrim SE, placed furniture is either within 64 units of a surface or well
/// past 160 from every one.
const MAX_SURFACE_GAP: f32 = 128.0;

/// The farthest an XZ point may be outside every triangle and still snap to
/// the nearest one. The mesh is cut away round furniture, so an actor pushed
/// to the edge of a cutout and a furniture reference at the cutout's centre
/// both lie off the mesh: Doc Mitchell's chair and the point he stalled at in
/// `GSDocMitchellHouse` were 33 and 32 units out, leaving his Travel package
/// with no navmesh route and a straight-line walk into the furniture (#7818).
/// In FalloutNV.esm 99% of placed furniture references are within 128 units
/// of a surface, so the cutout radius matches [`MAX_SURFACE_GAP`].
const MAX_SNAP_DISTANCE: f32 = 128.0;

fn vertex_yup(navm: &NavmRecord, idx: u16) -> Option<Vec3> {
    navm.vertices
        .get(idx as usize)
        .map(|v| Vec3::from_array(zup_to_yup_pos(*v)))
}

fn triangle_vertices(navm: &NavmRecord, tri_idx: usize) -> Option<[Vec3; 3]> {
    let tri = navm.triangles.get(tri_idx)?;
    Some([
        vertex_yup(navm, tri.vertices[0])?,
        vertex_yup(navm, tri.vertices[1])?,
        vertex_yup(navm, tri.vertices[2])?,
    ])
}

fn centroid(v: &[Vec3; 3]) -> Vec3 {
    (v[0] + v[1] + v[2]) / 3.0
}

/// Barycentric weights of `p`'s XZ projection against triangle
/// `(v0, v1, v2)`'s own XZ projection. `None` for a degenerate
/// (zero-XZ-area) triangle. Weights sum to `1.0`; all three `>= 0` means
/// `p` projects inside the triangle.
fn barycentric_xz(p: Vec3, v0: Vec3, v1: Vec3, v2: Vec3) -> Option<(f32, f32, f32)> {
    let denom = (v1.z - v2.z) * (v0.x - v2.x) + (v2.x - v1.x) * (v0.z - v2.z);
    if denom.abs() < f32::EPSILON {
        return None;
    }
    let u = ((v1.z - v2.z) * (p.x - v2.x) + (v2.x - v1.x) * (p.z - v2.z)) / denom;
    let v = ((v2.z - v0.z) * (p.x - v2.x) + (v0.x - v2.x) * (p.z - v2.z)) / denom;
    let w = 1.0 - u - v;
    Some((u, v, w))
}

/// The triangle whose XZ projection strictly contains `point`, per
/// design-doc §5. When more than one tile-triangle plausibly contains it
/// (multi-story interiors, a bridge over a lower navmesh), the one whose
/// interpolated surface height is closest to `point.y` wins. A surface more
/// than [`MAX_SURFACE_GAP`] away does not contain it.
fn containing_triangle(navm: &NavmRecord, point: Vec3) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for tri_idx in 0..navm.triangles.len() {
        let Some(v) = triangle_vertices(navm, tri_idx) else {
            continue;
        };
        let Some((u, vv, w)) = barycentric_xz(point, v[0], v[1], v[2]) else {
            continue;
        };
        if u < -BARYCENTRIC_EPSILON || vv < -BARYCENTRIC_EPSILON || w < -BARYCENTRIC_EPSILON {
            continue;
        }
        let height = u * v[0].y + vv * v[1].y + w * v[2].y;
        let diff = (height - point.y).abs();
        if diff > MAX_SURFACE_GAP {
            continue;
        }
        if best.is_none_or(|(_, best_diff)| diff < best_diff) {
            best = Some((tri_idx, diff));
        }
    }
    best.map(|(idx, _)| idx)
}

/// Closest point to `p`'s XZ projection on triangle `(v0, v1, v2)`'s own XZ
/// projection, as `(barycentric weights, squared XZ distance)`. The weights
/// interpolate the surface height at that closest point. `None` for a
/// degenerate (zero-XZ-area) triangle, same as [`barycentric_xz`].
fn closest_point_xz(
    p: Vec3,
    v0: Vec3,
    v1: Vec3,
    v2: Vec3,
) -> Option<((f32, f32, f32), f32)> {
    let barycentric = barycentric_xz(p, v0, v1, v2)?;
    if barycentric.0 >= -BARYCENTRIC_EPSILON
        && barycentric.1 >= -BARYCENTRIC_EPSILON
        && barycentric.2 >= -BARYCENTRIC_EPSILON
    {
        return Some((barycentric, 0.0));
    }
    let closest_on_edge = |a: Vec3, b: Vec3| -> (f32, f32) {
        let dx = b.x - a.x;
        let dz = b.z - a.z;
        let len_sq = dx * dx + dz * dz;
        let t = if len_sq <= f32::EPSILON {
            0.0
        } else {
            (((p.x - a.x) * dx + (p.z - a.z) * dz) / len_sq).clamp(0.0, 1.0)
        };
        let cx = a.x + t * dx;
        let cz = a.z + t * dz;
        (t, (p.x - cx) * (p.x - cx) + (p.z - cz) * (p.z - cz))
    };
    let (t_01, d_01) = closest_on_edge(v0, v1);
    let (t_12, d_12) = closest_on_edge(v1, v2);
    let (t_20, d_20) = closest_on_edge(v2, v0);
    if d_01 <= d_12 && d_01 <= d_20 {
        Some(((1.0 - t_01, t_01, 0.0), d_01))
    } else if d_12 <= d_20 {
        Some(((0.0, 1.0 - t_12, t_12), d_12))
    } else {
        Some(((t_20, 0.0, 1.0 - t_20), d_20))
    }
}

/// Nearest triangle whose surface height is within [`MAX_SURFACE_GAP`] of
/// `point` and whose XZ outline is within [`MAX_SNAP_DISTANCE`] of it, as
/// `(triangle, vertical gap, XZ distance)`. The vertically closest floor wins
/// first, so a point in a ground-floor cutout never snaps to the balcony above
/// it (#7851); within one floor the XZ-nearest triangle wins.
fn nearest_triangle(navm: &NavmRecord, point: Vec3) -> Option<(usize, f32, f32)> {
    // A furniture cutout is a hole inside the tile's own footprint. A point
    // outside the tile's XZ bounds is off the whole tile (another cell's floor,
    // or a goal whose cell unloaded), so it must not snap back to this tile's
    // border across the residency boundary.
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    for raw in &navm.vertices {
        let v = zup_to_yup_pos(*raw);
        min_x = min_x.min(v[0]);
        max_x = max_x.max(v[0]);
        min_z = min_z.min(v[2]);
        max_z = max_z.max(v[2]);
    }
    if point.x < min_x - BARYCENTRIC_EPSILON
        || point.x > max_x + BARYCENTRIC_EPSILON
        || point.z < min_z - BARYCENTRIC_EPSILON
        || point.z > max_z + BARYCENTRIC_EPSILON
    {
        return None;
    }
    let mut best: Option<(usize, f32, f32)> = None;
    for tri_idx in 0..navm.triangles.len() {
        let Some(v) = triangle_vertices(navm, tri_idx) else {
            continue;
        };
        let Some(((u, vv, w), dist_sq)) = closest_point_xz(point, v[0], v[1], v[2]) else {
            continue;
        };
        if dist_sq > MAX_SNAP_DISTANCE * MAX_SNAP_DISTANCE {
            continue;
        }
        let height = u * v[0].y + vv * v[1].y + w * v[2].y;
        let vertical = (height - point.y).abs();
        if vertical > MAX_SURFACE_GAP {
            continue;
        }
        let dist = dist_sq.sqrt();
        if best.is_none_or(|(_, best_vertical, best_dist)| {
            vertical < best_vertical || (vertical == best_vertical && dist < best_dist)
        }) {
            best = Some((tri_idx, vertical, dist));
        }
    }
    best
}

/// Locate the triangle `point` is on: first one whose XZ projection contains
/// it, else the nearest triangle within the furniture-cutout snap radius
/// ([`MAX_SNAP_DISTANCE`], #7818). "Nearest" is decided by the rules above.
/// A surface more than [`MAX_SURFACE_GAP`] away vertically or
/// [`MAX_SNAP_DISTANCE`] horizontally is no match at all.
pub(crate) fn find_containing_triangle(navm: &NavmRecord, point: Vec3) -> Option<usize> {
    if let Some(tri_idx) = containing_triangle(navm, point) {
        return Some(tri_idx);
    }
    nearest_triangle(navm, point).map(|(tri_idx, _, _)| tri_idx)
}

/// The two vertex indices shared between `a` and `b` — the "portal" edge
/// a path crosses moving from one triangle to the other. Derived from
/// actual shared vertex *indices*, not an assumed
/// `edge_neighbours`-slot-to-vertex-pair convention (unverified against
/// real NAVM data anywhere in this codebase — see the module doc). A
/// watertight navmesh shares literal vertex indices at a border, so this
/// is exact, not an approximation; returns `None` only if `a`/`b` aren't
/// actually adjacent (fewer than 2 shared vertices).
fn shared_edge(a: &NavmTriangle, b: &NavmTriangle) -> Option<(u16, u16)> {
    let mut shared = a
        .vertices
        .iter()
        .copied()
        .filter(|v| b.vertices.contains(v));
    let first = shared.next()?;
    let second = shared.next()?;
    Some((first, second))
}

// ── Phase 2 — cross-tile geometric join (#3802) ─────────────────────────

/// A cross-tile graph node: `(mesh_form, triangle_index)`. Plain `usize`
/// (as [`astar_triangle_path`] uses) isn't enough once more than one
/// tile's triangles are in play — two different tiles' index spaces are
/// otherwise indistinguishable.
type CrossTileNode = (u32, usize);

/// World-space quantization bucket for geometric vertex matching — 1e-2
/// world units, matching the corpus-measured exact-match bound the design
/// doc's §9 Phase 2 entry establishes. Scaling and rounding to an integer
/// tuple (rather than comparing rounded floats directly) sidesteps float
/// equality entirely: two positions bucket together iff they round to the
/// same integer triple.
const VERTEX_QUANTIZE_SCALE: f32 = 100.0; // 1 / 1e-2

fn quantize(v: Vec3) -> (i64, i64, i64) {
    (
        (v.x * VERTEX_QUANTIZE_SCALE).round() as i64,
        (v.y * VERTEX_QUANTIZE_SCALE).round() as i64,
        (v.z * VERTEX_QUANTIZE_SCALE).round() as i64,
    )
}

type QuantizedEdgeKey = ((i64, i64, i64), (i64, i64, i64));

/// Order-independent key for the edge `(a, b)` — a portal's two tiles
/// don't necessarily list their shared vertices in the same order.
fn quantized_edge_key(a: Vec3, b: Vec3) -> QuantizedEdgeKey {
    let (qa, qb) = (quantize(a), quantize(b));
    if qa <= qb {
        (qa, qb)
    } else {
        (qb, qa)
    }
}

/// A triangle flag bit per edge — `Edge 0-1 Link`, `Edge 1-2 Link`,
/// `Edge 2-0 Link` (xEdit `wbNavmeshTriangleFlags`): set, that edge's
/// neighbour word is an index into the mesh's external links (`NVEX`), not a
/// triangle of this mesh (xEdit `wbNVTREdgeToStr`).
const EDGE_LINK_FLAGS: [u32; 3] = [1 << 0, 1 << 1, 1 << 2];

/// The triangles of this same mesh across `tri`'s edges: its edge
/// neighbours, without an edge whose word is an external link.
fn internal_neighbours(tri: &NavmTriangle) -> impl Iterator<Item = u16> + '_ {
    (0..3).filter_map(move |edge| {
        (tri.flags & EDGE_LINK_FLAGS[edge] == 0)
            .then_some(tri.edge_neighbours[edge])
            .flatten()
    })
}

/// The links from `navm`'s triangles into other meshes: `(triangle, edge
/// midpoint, (other mesh, other triangle))` for every edge flagged as an
/// external link, read through `NVEX`.
fn external_links(navm: &NavmRecord) -> Vec<(usize, Vec3, (u32, usize))> {
    let mut links = Vec::new();
    for (tri_idx, tri) in navm.triangles.iter().enumerate() {
        for (edge, (a, b)) in triangle_edge_index_pairs(tri).into_iter().enumerate() {
            if tri.flags & EDGE_LINK_FLAGS[edge] == 0 {
                continue;
            }
            let Some(link) = tri.edge_neighbours[edge].and_then(|index| navm.external_connections.get(index as usize)) else {
                continue;
            };
            let (Some(a), Some(b)) = (vertex_yup(navm, a), vertex_yup(navm, b)) else {
                continue;
            };
            links.push((tri_idx, (a + b) / 2.0, (link.mesh_form, link.triangle as usize)));
        }
    }
    links
}

/// The 3 unordered vertex-index pairs of a triangle — its 3 geometric
/// edges. Unlike the funnel algorithm's left/right question (module doc),
/// this needs no winding convention: a triangle has exactly 3 vertices, so
/// each pair of them is unambiguously one edge regardless of storage
/// order.
fn triangle_edge_index_pairs(tri: &NavmTriangle) -> [(u16, u16); 3] {
    let [a, b, c] = tri.vertices;
    [(a, b), (b, c), (c, a)]
}

fn ordered_index_pair(a: u16, b: u16) -> (u16, u16) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Border edges of `navm`: `(triangle_index, vertex_a, vertex_b)` for
/// every vertex-index pair that belongs to exactly one triangle in this
/// mesh. Derived independently of `edge_neighbours`'s slot ordering
/// (unconfirmed convention — see module doc) via the same vertex-index-set
/// approach [`shared_edge`] already uses, so this doesn't add a new
/// assumption to what's already trusted; it only adds a new use of it.
fn border_edges(navm: &NavmRecord) -> Vec<(usize, u16, u16)> {
    // `(triangle_index, vertex_a, vertex_b)`, same shape as this fn's own
    // return type — named here rather than inlined per clippy::type_complexity.
    type TriangleEdgeOwners = HashMap<(u16, u16), Vec<(usize, u16, u16)>>;
    let mut owners: TriangleEdgeOwners = HashMap::new();
    for (tri_idx, tri) in navm.triangles.iter().enumerate() {
        for (a, b) in triangle_edge_index_pairs(tri) {
            owners
                .entry(ordered_index_pair(a, b))
                .or_default()
                .push((tri_idx, a, b));
        }
    }
    owners
        .into_values()
        .filter(|owners| owners.len() == 1)
        .map(|mut owners| owners.remove(0))
        .collect()
}

/// The geometric cross-tile portal graph (design doc §9 Phase 2): for
/// every resident tile's border edge, an adjacency-list entry to every
/// *other* tile's border edge sharing the same quantized world-space
/// position, carrying the shared position's midpoint (needed later for
/// waypoint extraction — see [`cross_tile_corridor_to_waypoints`]).
///
/// O(total border edges) to build, O(total border edges) space. Built
/// fresh on every cross-tile search rather than cached — resident tile
/// sets only change on cell load/unload (an infrequent, already-cached-
/// around event via [`resolve_cached_waypoints`]'s residency generation),
/// and per-cell border-edge counts are small, so this hasn't shown up as
/// a cost worth caching around; revisit if telemetry says otherwise.
struct CrossTileGraph {
    edges: HashMap<CrossTileNode, Vec<(CrossTileNode, Vec3)>>,
}

impl CrossTileGraph {
    fn build<'a>(tiles: impl Iterator<Item = &'a NavmRecord>) -> Self {
        let mut by_key: HashMap<QuantizedEdgeKey, Vec<(CrossTileNode, Vec3, Vec3)>> =
            HashMap::new();
        let mut edges: HashMap<CrossTileNode, Vec<(CrossTileNode, Vec3)>> = HashMap::new();
        for navm in tiles {
            // The authored links (`NVEX`), both ways: a tile's border need
            // not be split the same way as its neighbour's, so the geometric
            // match below misses most of them.
            for (tri_idx, midpoint, other) in external_links(navm) {
                let node = (navm.form_id, tri_idx);
                edges.entry(node).or_default().push((other, midpoint));
                edges.entry(other).or_default().push((node, midpoint));
            }
            for (tri_idx, v_a, v_b) in border_edges(navm) {
                let (Some(a), Some(b)) = (vertex_yup(navm, v_a), vertex_yup(navm, v_b)) else {
                    continue;
                };
                by_key.entry(quantized_edge_key(a, b)).or_default().push((
                    (navm.form_id, tri_idx),
                    a,
                    b,
                ));
            }
        }
        for owners in by_key.values() {
            if owners.len() < 2 {
                continue; // no match on this edge — the common case
            }
            for &(node, a, b) in owners {
                let midpoint = (a + b) / 2.0;
                for &(other_node, ..) in owners {
                    // Different *mesh*, not just a different triangle — a
                    // border edge only ever belongs to one triangle within
                    // its own mesh (that's what makes it a border edge),
                    // so a same-mesh match here would mean two distinct
                    // border edges of the same tile happen to land in the
                    // same quantized bucket. Guarded rather than assumed
                    // impossible.
                    if other_node.0 == node.0 {
                        continue;
                    }
                    edges.entry(node).or_default().push((other_node, midpoint));
                }
            }
        }
        Self { edges }
    }

    fn neighbours(&self, node: CrossTileNode) -> &[(CrossTileNode, Vec3)] {
        self.edges.get(&node).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// Locate which resident tile's geometry contains `point`, returning its
/// `(mesh_form, triangle)`. Mirrors [`find_containing_triangle`] but
/// across every tile in `tiles` rather than one — the cross-tile
/// equivalent of Phase 1's single-tile localization. A tile that contains the
/// point exactly beats a tile only within the snap radius; between snap
/// candidates the same vertical-then-XZ rule picks one.
fn locate_across_tiles<'a>(
    tiles: impl Iterator<Item = &'a NavmRecord>,
    point: Vec3,
) -> Option<CrossTileNode> {
    let mut best_snap: Option<(CrossTileNode, f32, f32)> = None;
    for navm in tiles {
        if let Some(tri) = containing_triangle(navm, point) {
            return Some((navm.form_id, tri));
        }
        if let Some((tri, vertical, dist)) = nearest_triangle(navm, point)
            && best_snap.is_none_or(|(_, best_vertical, best_dist)| {
                vertical < best_vertical || (vertical == best_vertical && dist < best_dist)
            })
        {
            best_snap = Some(((navm.form_id, tri), vertical, dist));
        }
    }
    best_snap.map(|(node, _, _)| node)
}

/// A\* over the combined within-tile (`edge_neighbours`) and cross-tile
/// (geometric portal) adjacency graph. Same cost model as
/// [`astar_triangle_path`] (centroid-to-centroid distance, admissible
/// straight-line heuristic to the goal centroid) extended to
/// [`CrossTileNode`]s so a straight-line distance across tiles remains a
/// valid lower bound regardless of which tile a node belongs to.
fn astar_cross_tile_path(
    navm_by_form: &HashMap<u32, &NavmRecord>,
    graph: &CrossTileGraph,
    start: CrossTileNode,
    goal: CrossTileNode,
) -> Option<Vec<CrossTileNode>> {
    astar(
        start,
        goal,
        |(mesh, triangle)| Some(centroid(&triangle_vertices(navm_by_form.get(&mesh)?, triangle)?)),
        |node, neighbours| {
            if let Some(tri) = navm_by_form.get(&node.0).and_then(|navm| navm.triangles.get(node.1)) {
                neighbours.extend(internal_neighbours(tri).map(|n| (node.0, n as usize)));
            }
            neighbours.extend(graph.neighbours(node).iter().map(|&(n, _)| n));
        },
    )
}

/// Cross-tile equivalent of [`corridor_to_waypoints`]: `start`, then a
/// portal waypoint between every consecutive corridor node pair, then
/// `goal`. A within-tile step (same `mesh_form`) reuses
/// [`shared_edge`]'s exact-vertex-index-intersection midpoint, byte-for-
/// byte the same as Phase 1. A cross-tile step (different `mesh_form`)
/// uses the matched portal's midpoint the geometric join already computed
/// — geometrically the same world position from either tile's side, since
/// the join is an exact (quantized) vertex match.
fn cross_tile_corridor_to_waypoints(
    navm_by_form: &HashMap<u32, &NavmRecord>,
    graph: &CrossTileGraph,
    corridor: &[CrossTileNode],
    start: Vec3,
    goal: Vec3,
) -> Option<Vec<Vec3>> {
    let mut waypoints = vec![start];
    for pair in corridor.windows(2) {
        let &[a, b] = pair else { continue };
        if a.0 == b.0 {
            let navm = navm_by_form.get(&a.0)?;
            let tri_a = navm.triangles.get(a.1)?;
            let tri_b = navm.triangles.get(b.1)?;
            let (v0, v1) = shared_edge(tri_a, tri_b)?;
            waypoints.push((vertex_yup(navm, v0)? + vertex_yup(navm, v1)?) / 2.0);
        } else {
            let (_, midpoint) = graph.neighbours(a).iter().find(|(n, _)| *n == b)?;
            waypoints.push(*midpoint);
        }
    }
    waypoints.push(goal);
    Some(waypoints)
}

/// A\* over `navm`'s triangle-adjacency graph (`edge_neighbours` only —
/// no cross-tile `external_connections`, per this module's Phase-1
/// scope). Edge cost is centroid-to-centroid distance: the design doc
/// suggests edge-midpoint distance as a closer-to-optimal refinement, but
/// that needs the same unconfirmed edge/vertex convention [`shared_edge`]
/// exists to avoid — centroid distance needs no such assumption and is
/// still an admissible, consistent cost for A\*. Returns the triangle
/// index corridor, or `None` if `goal_tri` isn't reachable from
/// `start_tri` within this tile.
fn astar_triangle_path(navm: &NavmRecord, start_tri: usize, goal_tri: usize) -> Option<Vec<usize>> {
    astar(
        start_tri,
        goal_tri,
        |node| triangle_vertices(navm, node).map(|vertices| centroid(&vertices)),
        |node, neighbours| {
            if let Some(tri) = navm.triangles.get(node) {
                neighbours.extend(internal_neighbours(tri).map(|n| n as usize));
            }
        },
    )
}

/// Turn an A\* triangle corridor into an actual waypoint polyline: `start`,
/// then the midpoint of each shared edge between consecutive corridor
/// triangles ([`shared_edge`] — orientation-free, see the module doc for
/// why this isn't full funnel string-pulling yet), then `goal`.
fn corridor_to_waypoints(
    navm: &NavmRecord,
    corridor: &[usize],
    start: Vec3,
    goal: Vec3,
) -> Option<Vec<Vec3>> {
    let mut waypoints = vec![start];
    for pair in corridor.windows(2) {
        let &[a, b] = pair else { continue };
        let tri_a = navm.triangles.get(a)?;
        let tri_b = navm.triangles.get(b)?;
        let (v0, v1) = shared_edge(tri_a, tri_b)?;
        let midpoint = (vertex_yup(navm, v0)? + vertex_yup(navm, v1)?) / 2.0;
        waypoints.push(midpoint);
    }
    waypoints.push(goal);
    Some(waypoints)
}

/// Find a walkable waypoint path from `start` to `goal` within one
/// resident `NavmRecord`. `None` when either point doesn't localize onto
/// this tile, or when no triangle-adjacency path connects them within it
/// — callers are expected to fall back to today's straight-line
/// `step_toward` behavior in either case (design doc §4).
pub(crate) fn find_path_within_tile(
    navm: &NavmRecord,
    start: Vec3,
    goal: Vec3,
) -> Option<Vec<Vec3>> {
    let start_tri = find_containing_triangle(navm, start)?;
    let goal_tri = find_containing_triangle(navm, goal)?;
    let corridor = astar_triangle_path(navm, start_tri, goal_tri)?;
    corridor_to_waypoints(navm, &corridor, start, goal)
}

/// Phase 3 ECS bridge: search every currently-resident [`NavmeshTile`]
/// for one whose geometry localizes `current`, and return the remaining
/// waypoints from there to `goal` (never including `current` itself,
/// always ending with `goal` when a path was found). `None` when no
/// resident tile localizes `current`, or `goal` doesn't localize onto
/// *any* resident tile — callers fall back to walking straight at `goal`,
/// exactly today's pre-pathing behavior (design doc §4's
/// residency-boundary degrade, applied to "no tile at all" as well as
/// "goal outside every known corridor").
///
/// Localizes both points across every resident tile first; when both land on
/// one tile (exactly or by the furniture-cutout snap), it runs Phase 1's
/// same-tile search. Only when they land on different tiles (or the same-tile
/// corridor cannot reach) does this reach for Phase 2's cross-tile graph
/// (#3802).
pub(crate) fn path_from_resident_tiles(
    tiles: &byroredux_core::ecs::QueryRead<'_, crate::components::NavmeshTile>,
    current: Vec3,
    goal: Vec3,
) -> Option<Vec<Vec3>> {
    let navms: Vec<&NavmRecord> = tiles.iter().map(|(_, tile)| &tile.0).collect();
    // Localise across every tile before choosing the same-tile search: a goal
    // 2 units inside a neighbouring tile would otherwise snap onto the first
    // tile's edge and be routed there without crossing the portal (#7818).
    let start = locate_across_tiles(navms.iter().copied(), current)?;
    let goal_node = locate_across_tiles(navms.iter().copied(), goal)?;
    if start.0 == goal_node.0
        && let Some(navm) = navms.iter().find(|navm| navm.form_id == start.0)
        && let Some(path) = find_path_within_tile(navm, current, goal)
    {
        return Some(path.into_iter().skip(1).collect());
    }

    let navm_by_form: HashMap<u32, &NavmRecord> =
        navms.iter().map(|navm| (navm.form_id, *navm)).collect();
    let graph = CrossTileGraph::build(navms.iter().copied());

    let corridor = astar_cross_tile_path(&navm_by_form, &graph, start, goal_node)?;
    let waypoints =
        cross_tile_corridor_to_waypoints(&navm_by_form, &graph, &corridor, current, goal)?;
    Some(waypoints.into_iter().skip(1).collect())
}

/// The walk graphs resident now, as one thing to path over: the NAVM tiles every
/// game but Oblivion ships, and the `PGRD` pathgrids Oblivion ships instead
/// ([`super::pathgrid_path`]). The locomotion systems query it once per tick and
/// hand it to [`resolve_cached_waypoints`].
pub(crate) struct NavGraphs<'a> {
    tiles: Option<byroredux_core::ecs::QueryRead<'a, crate::components::NavmeshTile>>,
    grids: Option<byroredux_core::ecs::QueryRead<'a, crate::components::PathGridTile>>,
}

impl<'a> NavGraphs<'a> {
    /// `None` when neither storage exists (a world no cell was ever loaded into).
    pub(crate) fn of(world: &'a World) -> Option<Self> {
        let tiles = world.query::<crate::components::NavmeshTile>();
        let grids = world.query::<crate::components::PathGridTile>();
        if tiles.is_none() && grids.is_none() {
            return None;
        }
        Some(Self { tiles, grids })
    }

    /// The remaining waypoints from `current` to `goal` (never including `current`,
    /// always ending with `goal`): over the NAVM tiles when they route it, else, for a
    /// walk that has switched to the grid (`use_grids`, [`crate::components::GridWalk`]),
    /// over the first pathgrid both points snap onto. `None` means walk straight.
    pub(crate) fn path(&self, current: Vec3, goal: Vec3, use_grids: bool) -> Option<Vec<Vec3>> {
        self.tiles
            .as_ref()
            .and_then(|tiles| path_from_resident_tiles(tiles, current, goal))
            .or_else(|| {
                if !use_grids {
                    return None;
                }
                self.grids.as_ref()?.iter().find_map(|(_, grid)| {
                    super::pathgrid_path::find_path_over_grid(&grid.0, current, goal)
                })
            })
    }
}

/// What [`path_from_resident_tiles`] sees for one pair of points: the tile and
/// triangle each lands on, how many tiles are resident, and the path's
/// waypoint count. Diagnostic (`nav.path`).
#[derive(Debug)]
pub(crate) struct PathProbe {
    pub(crate) start: Option<(u32, usize)>,
    pub(crate) goal: Option<(u32, usize)>,
    pub(crate) resident_tiles: usize,
    pub(crate) waypoints: Option<usize>,
}

pub(crate) fn probe_path(
    tiles: &byroredux_core::ecs::QueryRead<'_, crate::components::NavmeshTile>,
    from: Vec3,
    to: Vec3,
) -> PathProbe {
    let navms: Vec<&NavmRecord> = tiles.iter().map(|(_, tile)| &tile.0).collect();
    PathProbe {
        start: locate_across_tiles(navms.iter().copied(), from),
        goal: locate_across_tiles(navms.iter().copied(), to),
        resident_tiles: navms.len(),
        waypoints: path_from_resident_tiles(tiles, from, to).map(|path| path.len()),
    }
}

/// Phase 4 ECS bridge: resolve the waypoint queue a locomotion system
/// should walk this tick — reusing `cached` when it's still close enough
/// to `goal`, recomputing via [`path_from_resident_tiles`] otherwise.
///
/// One function serves both cost postures the design doc's §6/§7
/// describe, distinguished only by `repath_threshold`:
/// - **Frozen-goal callers** (Travel, Guard, Escort's lead phase) pass
///   `0.0` — `goal` is set once and never changes for the rest of the
///   walk, so this only ever recomputes on the very first tick a given
///   goal is seen (bit-identical `Vec3::distance` is exactly `0.0` for
///   an unchanged, uncomputed-on value — no epsilon needed to catch the
///   "same goal" case).
/// - **Live-goal callers** (Follow, Escort's collect phase) pass a
///   real repath-threshold constant — `goal` moves every tick (a live
///   target's position), and repathing on every single-unit jitter would
///   be needlessly expensive for a target that's barely moved; only
///   recompute once it's moved far enough from the endpoint of the
///   currently-cached path to matter.
///
/// The recomputed (or reused) result is cached **including an empty
/// "no resident-tile path found" result** — see `travel_system`'s Pass 1a
/// for why that negative result matters: without caching it, an
/// off-navmesh actor would retry `path_from_resident_tiles` every single
/// tick instead of once per goal, defeating the whole point of caching.
/// Callers still own writing the returned queue back into their own
/// `NavPath` cache — paired with the returned `effective_goal`, **not**
/// this call's raw `goal` argument. On a cache hit those two differ on
/// purpose: `effective_goal` is the *cached* path's original goal, held
/// steady so a live-goal caller's per-tick jitter doesn't creep the
/// stored goal toward the target's current position every tick (which
/// would silently widen the effective repath tolerance to infinity —
/// caught by `follow_system`'s own regression test for this). Only a
/// genuine recompute (cache miss) advances `effective_goal` to this
/// call's `goal`.
///
/// The third element is the walk's [`crate::components::GridWalk`], to be advanced
/// with [`GridWalk::stepped`] once the step is taken and stored back on the new
/// `NavPath`. A walk that has switched to the pathgrid keeps its switch across a
/// recompute for a goal that has not moved far (a live target's jitter, a residency
/// change) and starts straight again for a new destination, more than
/// [`SAME_WALK_GOAL_DRIFT`] away. A cache hit under `repath` (the switch has just
/// happened) is a miss: its waypoints were routed without the grid.
pub(crate) fn resolve_cached_waypoints(
    cached: Option<&crate::components::NavPath>,
    graphs: Option<&NavGraphs<'_>>,
    current: Vec3,
    goal: Vec3,
    repath_threshold: f32,
    residency_generation: u64,
) -> (Vec3, std::collections::VecDeque<Vec3>, crate::components::GridWalk) {
    match cached {
        // #3256 — the generation check is what makes the *negative* cache
        // (a deliberately-stored empty path) recoverable. Goal distance
        // alone cannot express "the set of resident tiles changed", so with
        // a frozen goal and a `0.0` threshold the empty result matched
        // bit-identically forever and `path_from_resident_tiles` was never
        // retried, even once the relevant tile streamed in.
        Some(path)
            if path.residency_generation == residency_generation
                && path.goal.distance(goal) <= repath_threshold
                && !path.grid.repath =>
        {
            (path.goal, path.waypoints.clone(), path.grid)
        }
        _ => {
            let grid = cached
                .filter(|path| path.goal.distance(goal) <= SAME_WALK_GOAL_DRIFT)
                .map(|path| path.grid)
                .unwrap_or_default();
            let waypoints = graphs
                .and_then(|graphs| graphs.path(current, goal, grid.on_grid))
                .map(std::collections::VecDeque::from)
                .unwrap_or_default();
            (goal, waypoints, crate::components::GridWalk { repath: false, ..grid })
        }
    }
}

/// How far a walk's goal may move and still be the same walk, for the pathgrid
/// switch: two snap radii, so a live target's drift keeps it and a new
/// destination does not.
const SAME_WALK_GOAL_DRIFT: f32 = 2.0 * super::pathgrid_path::PATHGRID_SNAP_RADIUS;

/// Result of [`cached_walk_step`]; the caller applies it to the actor.
pub(crate) struct CachedWalkStep {
    pub(crate) position: Vec3,
    pub(crate) rotation: Option<Quat>,
    /// The walk is held ([`crate::components::Headway::held`]): this step gained less than
    /// [`super::locomotion::LOCOMOTION_BLOCKED_FRACTION`] of the requested move, or the
    /// walk has stalled.
    pub(crate) blocked: bool,
}

/// One walk step of a single-actor mover (force-greet, Eat/Sleep) toward
/// `goal`, routed through the actor's cached resident-tile [`NavPath`]
/// exactly as Travel/Follow do (#5452): resolve-or-reuse the cache, step
/// toward the next waypoint (straight at `goal` when no path exists), and
/// write the advanced queue back. The caller applies `position` /
/// `rotation` to the actor's `Transform` itself.
///
/// Lock discipline: the `NavmeshTile` / `NavPath` read guards drop before
/// the `PhysicsWorld` guard is taken, which drops before the `NavPath`
/// write — `PhysicsWorld` stays a lock-order sink (docs/engine/ecs.md).
/// `goal.y` need not equal `current.y`: the waypoint step re-derives Y from
/// the ground.
#[allow(clippy::too_many_arguments)] // the parameters mirror the walk-step inputs one-to-one; a bundling struct would only be assembled here
pub(crate) fn cached_walk_step(
    world: &World,
    npc: EntityId,
    current: Vec3,
    rotation: Quat,
    goal: Vec3,
    repath_threshold: f32,
    dt: f32,
    speed: f32,
) -> CachedWalkStep {
    use crate::components::{navmesh_residency_generation, NavPath};
    let residency_generation = navmesh_residency_generation(world);
    let (effective_goal, waypoints, grid) = {
        let graphs = NavGraphs::of(world);
        let cached_q = world.query::<NavPath>();
        let cached = cached_q.as_ref().and_then(|q| q.get(npc));
        resolve_cached_waypoints(
            cached,
            graphs.as_ref(),
            current,
            goal,
            repath_threshold,
            residency_generation,
        )
    };
    let (position, rotation, waypoints, blocked) = {
        let physics = world.try_resource::<byroredux_physics::PhysicsWorld>();
        super::locomotion::step_along_waypoints_detailed(
            current,
            rotation,
            waypoints,
            goal,
            dt,
            speed,
            physics.as_deref(),
        )
    };
    // A walker standing on its goal has nowhere to get to, so staying there is no stall.
    let to_go = Vec3::new(goal.x - position.x, 0.0, goal.z - position.z).length();
    let (grid, blocked) = if to_go > super::locomotion::LOCOMOTION_ARRIVAL_EPSILON {
        grid.walked(blocked, position, speed, dt)
    } else {
        let arrived = crate::components::GridWalk { headway: Default::default(), ..grid };
        (arrived.stepped(blocked, dt), blocked)
    };
    // Cached even when empty: "no resident-tile path for this goal" is a
    // meaningful negative result (see `resolve_cached_waypoints`).
    if let Some(mut nav_paths) = world.query_mut::<NavPath>() {
        nav_paths.insert(
            npc,
            NavPath {
                goal: effective_goal,
                residency_generation,
                waypoints,
                grid,
            },
        );
    }
    CachedWalkStep {
        position,
        rotation,
        blocked,
    }
}

/// One walk-to-point system's per-actor Pass-1 result, as the shared Pass-2
/// write-back reads it (#5580). Wander, Patrol, Travel, Follow, Guard and
/// Escort each keep their own decision struct for the state they alone
/// persist (and write it themselves); this is the part every one of them
/// writes identically.
pub(crate) trait WalkDecision {
    fn entity(&self) -> EntityId;
    /// The tick's move: the new translation plus the facing (`None` when the
    /// step was too short to define one). `None` leaves `Transform`
    /// untouched — Follow, inside its stand-off or with no target.
    fn movement(&self) -> Option<(Vec3, Option<Quat>)>;
    /// The `NavPath` cache to persist (`Some`, including a deliberately empty
    /// "no resident-tile path" result) or to drop (`None`).
    fn take_nav_path(&mut self) -> Option<crate::components::NavPath>;
}

/// Write one tick's walk steps into `Transform`: the translation, and the
/// facing when the step was long enough to define one. One scoped
/// single-type lock, taken after the caller's Pass-1 guards have dropped.
///
/// The `Transform` half of [`write_back_walk`], for the movers that do not
/// carry a `NavPath` cache (flee, the flee/find packages, eat/sleep) (#6364).
pub(crate) fn apply_walk_step(
    world: &World,
    moves: impl IntoIterator<Item = (EntityId, Vec3, Option<Quat>)>,
) {
    use byroredux_core::ecs::components::Transform;
    if let Some(mut transforms) = world.query_mut::<Transform>() {
        for (entity, translation, rotation) in moves {
            if let Some(transform) = transforms.get_mut(entity) {
                transform.translation = translation;
                if let Some(rotation) = rotation {
                    transform.rotation = rotation;
                }
            }
        }
    }
}

/// The Pass-2 tail shared by the six walk-to-point systems (#5580): the
/// `Transform` write, then the `NavPath` cache insert/remove. Six verbatim
/// copies of this used to carry the #4189 take-not-clone fix applied by
/// hand, and #5452 showed the family drifting. Each write is a scoped
/// single-type lock taken after every Pass-1 guard has dropped, so a caller
/// runs its own state writes before or after this with no lock-order edge.
pub(crate) fn write_back_walk<D: WalkDecision>(world: &World, decisions: &mut [D]) {
    apply_walk_step(
        world,
        decisions
            .iter()
            .filter_map(|d| d.movement().map(|(translation, rotation)| (d.entity(), translation, rotation))),
    );
    if let Some(mut nq) = world.query_mut::<crate::components::NavPath>() {
        // #4189 — take the path instead of cloning it: the decisions are
        // rebuilt from scratch next frame and nothing reads the path after
        // this loop, so a clone would be a per-entity-per-tick heap
        // allocation for a value about to be dropped.
        for d in decisions.iter_mut() {
            match d.take_nav_path() {
                Some(path) => {
                    nq.insert(d.entity(), path);
                }
                None => {
                    nq.remove(d.entity());
                }
            }
        }
    }
}

/// Drop the actor's cached path once its walk is over, so a stale queue
/// never outlives the procedure that owned it.
pub(crate) fn clear_cached_path(world: &World, npc: EntityId) {
    if let Some(mut nav_paths) = world.query_mut::<crate::components::NavPath>() {
        nav_paths.remove(npc);
    }
}

/// Shared NAVM tile fixtures.
///
/// Lives outside `mod tests` because the EX-16 boundary/soak harness
/// (`cell_loader::navm_boundary_soak_tests`, #3806) drives the very same
/// two-tile geometry through a real cell load/unload cycle. The exact
/// shared-vertex property `adjacent_quad` documents below is what makes a
/// cross-tile portal exist at all, so a second hand-written copy that
/// drifted by one unit would leave that harness silently exercising two
/// unconnected tiles instead of a boundary crossing.
#[cfg(test)]
pub(crate) mod test_tiles {
    /// Ticks `walker` for six seconds, putting it back where it started after every tick, so each
    /// step is clear and carries it nowhere. Only a stall (#7464) can hold such a walk, so it takes
    /// the pathgrid once it has stalled and then stayed held: a system that ignores headway never
    /// does. The world needs no `PhysicsWorld`.
    pub(crate) fn assert_a_walk_going_nowhere_takes_the_grid(
        world: &byroredux_core::ecs::World,
        walker: byroredux_core::ecs::EntityId,
        tick: &mut dyn FnMut(&byroredux_core::ecs::World, f32),
    ) {
        use byroredux_core::ecs::components::Transform;
        let start = world.get::<Transform>(walker).expect("a walker").translation;
        let expected = crate::components::Headway::STALL_SECS + crate::components::GridWalk::AFTER_BLOCKED_SECS;
        for n in 1..=60 {
            tick(world, 0.1);
            let t = n as f32 * 0.1;
            {
                let mut transforms = world.query_mut::<Transform>().expect("Transform");
                let at = &mut transforms.get_mut(walker).expect("a walker").translation;
                assert!(n > 1 || *at != start, "the walker must be walking for this to test anything");
                *at = start;
            }
            if world.get::<crate::components::NavPath>(walker).is_some_and(|path| path.grid.on_grid) {
                assert!((expected..expected + 0.35).contains(&t), "took the grid at {t}s, expected about {expected}s");
                return;
            }
        }
        panic!("a walk that gets nowhere must count as held and take the pathgrid");
    }

    /// A floor topped at y=0 and a wall across x=0 that spans z in [-300, 300]: a straight walk
    /// from x<0 to x>0 along z=0 hits it, and one that goes round by z=400 does not.
    pub(crate) fn walled_physics() -> byroredux_physics::PhysicsWorld {
        let mut pw = byroredux_physics::PhysicsWorld::new();
        pw.spawn_fixed_cuboid(byroredux_core::math::Vec3::new(2000.0, 20.0, 2000.0), byroredux_core::math::Vec3::new(0.0, -20.0, 0.0));
        pw.spawn_fixed_cuboid(byroredux_core::math::Vec3::new(10.0, 300.0, 300.0), byroredux_core::math::Vec3::new(0.0, 300.0, 0.0));
        pw
    }

    /// The grid round the wall: (-150,0,0) → (-150,0,400) → (150,0,400) → (150,0,0), in the
    /// file's Z-up `(x, -z, y)`. Its end points lie within the snap radius of where a traveler
    /// held at the wall stands and of the goal.
    pub(crate) fn grid_round_the_wall() -> byroredux_plugin::esm::records::PathGridRecord {
        use byroredux_plugin::esm::records::{PathGridPoint, PathGridRecord};
        let ends = [[-150.0, 0.0, 0.0], [-150.0, 0.0, 400.0], [150.0, 0.0, 400.0], [150.0, 0.0, 0.0]];
        let links: [&[u16]; 4] = [&[1], &[0, 2], &[1, 3], &[2]];
        PathGridRecord {
            declared_point_count: 4,
            points: ends
                .iter()
                .zip(links)
                .map(|(p, l)| PathGridPoint { position: [p[0], -p[2], p[1]], connection_count: l.len() as u8 })
                .collect(),
            edges: links.iter().map(|l| l.iter().map(|&i| Some(i)).collect()).collect(),
            ..Default::default()
        }
    }

    use byroredux_plugin::esm::records::{NavmRecord, NavmTriangle};

    use byroredux_core::math::coord::yup_to_zup_pos;

    /// A 2-triangle quad on the XZ plane spanning `[0,size] x [0,size]`
    /// (Y-up), split along the diagonal: `(0,0)-(s,0)-(s,s)` and
    /// `(0,0)-(s,s)-(0,s)`, sharing the `(0,0)-(s,s)` diagonal edge
    /// (vertex indices 0 and 2). Vertices are stored pre-converted from
    /// the Z-up authoring space this fixture stands in for, so
    /// `vertex_yup`'s conversion round-trips back to these Y-up
    /// coordinates exactly — built via core's `yup_to_zup_pos` so the
    /// fixture doesn't have to hardcode the conversion. The one home for
    /// the quad every behavior module's tests walk (#5597).
    pub(crate) fn two_triangle_quad_scaled(size: f32) -> NavmRecord {
        let yup_verts = [
            [0.0, 0.0, 0.0],
            [size, 0.0, 0.0],
            [size, 0.0, size],
            [0.0, 0.0, size],
        ];
        NavmRecord {
            vertices: yup_verts.iter().map(|v| yup_to_zup_pos(*v)).collect(),
            triangles: vec![
                NavmTriangle {
                    vertices: [0, 1, 2],
                    edge_neighbours: [None, Some(1), None],
                    flags: 0,
                },
                NavmTriangle {
                    vertices: [0, 2, 3],
                    edge_neighbours: [Some(0), None, None],
                    flags: 0,
                },
            ],
            ..NavmRecord::default()
        }
    }

    /// The 10-unit quad: `[0,10] x [0,10]`.
    pub(crate) fn two_triangle_quad() -> NavmRecord {
        two_triangle_quad_scaled(10.0)
    }

    /// Same shape as [`two_triangle_quad`], offset `x_offset` world units
    /// along X and tagged with `form_id` — a second navmesh tile for
    /// cross-tile (Phase 2, #3802) tests. `x_offset = 10.0` makes this
    /// tile's `[10,20] x [0,10]` footprint share its entire `x = 10` edge
    /// with `two_triangle_quad`'s `[0,10] x [0,10]` footprint exactly (no
    /// quantization tolerance needed), giving triangle 0's `(10,0,0)-
    /// (10,0,10)` border edge a real geometric portal to match.
    pub(crate) fn adjacent_quad(form_id: u32, x_offset: f32) -> NavmRecord {
        let yup_verts = [
            [x_offset, 0.0, 0.0],
            [x_offset + 10.0, 0.0, 0.0],
            [x_offset + 10.0, 0.0, 10.0],
            [x_offset, 0.0, 10.0],
        ];
        NavmRecord {
            form_id,
            vertices: yup_verts.iter().map(|v| yup_to_zup_pos(*v)).collect(),
            triangles: vec![
                NavmTriangle {
                    vertices: [0, 1, 2],
                    edge_neighbours: [None, Some(1), None],
                    flags: 0,
                },
                NavmTriangle {
                    vertices: [0, 2, 3],
                    edge_neighbours: [Some(0), None, None],
                    flags: 0,
                },
            ],
            ..NavmRecord::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_tiles::{adjacent_quad, two_triangle_quad};
    use byroredux_core::math::coord::yup_to_zup_pos;
    use super::*;
    use byroredux_plugin::esm::records::NavmTriangle;

    /// #3269 — every NAVM-pathed procedure used to clone its waypoint list a
    /// second time on the way into `step_along_waypoints_detailed`, purely because the
    /// per-tick scratch was iterated by reference while the callee takes the
    /// `VecDeque` by value. Three of the four now drain their `pending`
    /// buffer; `follow_system` cannot (Pass 2 still needs its decisions) and
    /// takes the field instead. Both shapes are load-bearing and neither is
    /// visible to a behavioural test, so pin them at the source: the clone
    /// this issue removed must not come back, in any of the four.
    #[test]
    fn no_navmesh_procedure_clones_its_waypoints_into_the_stepper() {
        for (label, src) in [
            ("travel.rs", include_str!("travel.rs")),
            ("guard.rs", include_str!("guard.rs")),
            ("escort.rs", include_str!("escort.rs")),
            ("follow.rs", include_str!("follow.rs")),
        ] {
            assert!(
                !src.contains(".waypoints.clone()"),
                "{label} re-introduced the per-tick waypoint clone (#3269)"
            );
        }
        for (label, src) in [
            ("travel.rs", include_str!("travel.rs")),
            ("guard.rs", include_str!("guard.rs")),
            ("escort.rs", include_str!("escort.rs")),
        ] {
            assert!(
                src.contains("for p in scratch.pending.drain(..)"),
                "{label} must consume its pending scratch by value"
            );
        }
        assert!(
            include_str!("follow.rs").contains("std::mem::take(&mut d.waypoints)"),
            "follow.rs must hand its waypoints to the stepper, not clone them"
        );
    }

    /// #5580 — the six walk-to-point systems share one Pass-2 tail
    /// ([`write_back_walk`]) and Wander/Patrol share one system body. Before,
    /// each carried a verbatim Transform + `NavPath` write-back (the #4189
    /// take-not-clone fix was applied by hand to all six) and `patrol.rs`
    /// was a ~130-line copy of `wander.rs`'s gather / cache / write-back.
    /// Neither shape is visible to a behavioural test, so pin it at the
    /// source.
    #[test]
    fn walk_movers_share_one_pass_two_write_back() {
        let production = byroredux_core::source_scan::production_text_or_whole;
        for (label, src) in [
            ("wander.rs", include_str!("wander.rs")),
            ("travel.rs", include_str!("travel.rs")),
            ("guard.rs", include_str!("guard.rs")),
            ("escort.rs", include_str!("escort.rs")),
            ("follow.rs", include_str!("follow.rs")),
            ("patrol.rs", include_str!("patrol.rs")),
        ] {
            let src = production(src);
            assert!(
                !src.contains("query_mut::<NavPath>()") && !src.contains("match d.nav_path.take()"),
                "{label} writes its own NavPath cache again instead of `write_back_walk`"
            );
            assert!(
                !src.contains("query_mut::<Transform>()"),
                "{label} writes its own Transform loop again instead of `write_back_walk`"
            );
            if label != "patrol.rs" {
                assert!(
                    src.contains("write_back_walk(world, &mut scratch.decisions)"),
                    "{label} must apply its move through the shared `write_back_walk`"
                );
            }
        }
        let patrol = production(include_str!("patrol.rs"));
        assert!(
            patrol.contains("oscillating_walk_system_inner::<PatrolBehavior>")
                && !patrol.contains("step_oscillating_wander(")
                && !patrol.contains("resolve_cached_waypoints("),
            "patrol.rs must run the shared oscillating-walk system, not a copy of its body"
        );
    }

    /// #6364 — the movers without a `NavPath` cache (flee, the flee and find
    /// packages, eat/sleep) apply their step through [`apply_walk_step`], and
    /// the two ambient packages share one busy gate. The #5580 test above
    /// passed these four while each re-spelled the Transform loop.
    #[test]
    fn cacheless_walk_movers_share_apply_walk_step() {
        let production = byroredux_core::source_scan::production_text_or_whole;
        for (label, src) in [
            ("flee.rs", include_str!("flee.rs")),
            ("flee_package.rs", include_str!("flee_package.rs")),
            ("find_package.rs", include_str!("find_package.rs")),
            ("eat_sleep.rs", include_str!("eat_sleep.rs")),
        ] {
            let src = production(src);
            assert!(
                !src.contains("query_mut::<Transform>()"),
                "{label} writes its own Transform loop again instead of `apply_walk_step`"
            );
            assert!(src.contains("apply_walk_step("), "{label} must apply its step through `apply_walk_step`");
        }
        for (label, src) in [
            ("flee_package.rs", include_str!("flee_package.rs")),
            ("find_package.rs", include_str!("find_package.rs")),
        ] {
            let src = production(src);
            assert!(
                src.contains("ambient_package_may_run(") && !src.contains("has::<AiSuspended>"),
                "{label} must gate on the shared `flee::ambient_package_may_run`"
            );
        }
    }

    /// #7701 — the two single-actor movers that do use the `NavPath` cache through `cached_walk_step` (the
    /// force-greet approach and the random-conversation walk) apply their step through [`apply_walk_step`] too:
    /// neither is in the two lists above, and each had re-spelled the translation + facing write. The
    /// conversation hold's partner-turn is a rotation-only write of a different actor, so the scan names the
    /// walk write itself rather than every `Transform` loop.
    #[test]
    fn cached_single_actor_movers_share_apply_walk_step() {
        let production = byroredux_core::source_scan::production_text_or_whole;
        for (label, src) in [
            ("forcegreet.rs", include_str!("forcegreet.rs")),
            ("random_conversation.rs", include_str!("random_conversation.rs")),
        ] {
            let src = production(src);
            assert!(
                !src.contains("t.translation = *new_pos"),
                "{label} writes its own walk-step Transform loop again instead of `apply_walk_step`"
            );
            assert!(src.contains("apply_walk_step("), "{label} must apply its step through `apply_walk_step`");
        }
    }

    // ── Phase 2 — cross-tile geometric join (#3802) ───────────────────

    #[test]
    fn border_edges_are_the_quads_perimeter_not_the_internal_diagonal() {
        let navm = two_triangle_quad();
        let mut edges: Vec<(u16, u16)> = border_edges(&navm)
            .into_iter()
            .map(|(_, a, b)| ordered_index_pair(a, b))
            .collect();
        edges.sort();
        // Perimeter: (0,1) bottom, (1,2) right, (2,3) top, (0,3) left.
        // The internal diagonal (0,2) — shared by both triangles — must
        // NOT appear; it's the one pair `border_edges` should exclude.
        assert_eq!(edges, vec![(0, 1), (0, 3), (1, 2), (2, 3)]);
    }

    #[test]
    fn cross_tile_graph_finds_the_shared_border_between_adjacent_tiles() {
        let tile_a = adjacent_quad(1, 0.0);
        let tile_b = adjacent_quad(2, 10.0);
        let graph = CrossTileGraph::build([&tile_a, &tile_b].into_iter());

        // Tile A's triangle 0 owns the shared `x=10` edge; tile B's
        // triangle 1 owns the matching edge from its own side (derived by
        // hand in this fn's caller-facing doc comment).
        let neighbours = graph.neighbours((1, 0));
        assert_eq!(
            neighbours.len(),
            1,
            "exactly one portal, to tile B's triangle 1"
        );
        let (node, midpoint) = neighbours[0];
        assert_eq!(node, (2, 1));
        assert_eq!(midpoint, Vec3::new(10.0, 0.0, 5.0));

        // Symmetric from the other side.
        let back = graph.neighbours((2, 1));
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].0, (1, 0));

        // No other triangle in either tile borders anything cross-tile.
        assert!(graph.neighbours((1, 1)).is_empty());
        assert!(graph.neighbours((2, 0)).is_empty());
    }

    #[test]
    fn cross_tile_graph_does_not_connect_tiles_that_do_not_touch() {
        let tile_a = adjacent_quad(1, 0.0);
        let tile_b = adjacent_quad(2, 1000.0); // far away, no shared vertices
        let graph = CrossTileGraph::build([&tile_a, &tile_b].into_iter());
        assert!(graph.neighbours((1, 0)).is_empty());
        assert!(graph.neighbours((1, 1)).is_empty());
    }

    #[test]
    fn astar_cross_tile_path_crosses_the_shared_portal() {
        let tile_a = adjacent_quad(1, 0.0);
        let tile_b = adjacent_quad(2, 10.0);
        let navm_by_form: HashMap<u32, &NavmRecord> =
            [(1, &tile_a), (2, &tile_b)].into_iter().collect();
        let graph = CrossTileGraph::build([&tile_a, &tile_b].into_iter());

        let corridor = astar_cross_tile_path(&navm_by_form, &graph, (1, 0), (2, 1))
            .expect("tile 0's triangle 0 reaches tile B's triangle 1 via the portal");
        assert_eq!(corridor, vec![(1, 0), (2, 1)]);
    }

    #[test]
    fn path_from_resident_tiles_crosses_a_tile_boundary() {
        let mut world = byroredux_core::ecs::World::new();
        world.register::<crate::components::NavmeshTile>();
        let a = world.spawn();
        world.insert(a, crate::components::NavmeshTile(adjacent_quad(1, 0.0)));
        let b = world.spawn();
        world.insert(b, crate::components::NavmeshTile(adjacent_quad(2, 10.0)));
        let tiles = world
            .query::<crate::components::NavmeshTile>()
            .expect("NavmeshTile registered");

        let start = Vec3::new(8.0, 0.0, 2.0); // tile A, triangle 0
        let goal = Vec3::new(12.0, 0.0, 8.0); // tile B, triangle 1

        let path = path_from_resident_tiles(&tiles, start, goal)
            .expect("A's triangle 0 and B's triangle 1 are joined by the geometric portal");
        // `path_from_resident_tiles` never re-includes `current`: just the
        // portal midpoint, then the goal.
        assert_eq!(path, vec![Vec3::new(10.0, 0.0, 5.0), goal]);
    }

    /// Two tiles whose borders do not coincide (a half-unit gap, so no
    /// geometric portal matches) are joined by their authored `NVEX` links: an
    /// edge flagged `Edge N Link` carries an index into the external links,
    /// not a triangle of its own mesh (xEdit `wbNVTREdgeToStr`). The path
    /// crosses at the linked edge, and the flagged edge never stands for a
    /// same-mesh neighbour.
    #[test]
    fn path_from_resident_tiles_follows_authored_external_links() {
        use byroredux_plugin::esm::records::{NavmExternalConnection, NavmTriangle};
        let tile = |form_id: u32, verts: [[f32; 3]; 4], triangles: Vec<NavmTriangle>, link_to: (u32, u16)| NavmRecord {
            form_id,
            vertices: verts.iter().map(|v| yup_to_zup_pos(*v)).collect(),
            triangles,
            external_connections: vec![NavmExternalConnection { unknown: 0, mesh_form: link_to.0, triangle: link_to.1 }],
            ..NavmRecord::default()
        };
        // Tile A: x 0..10. Triangle 0's edge 1-2 (x = 10) is the external link.
        let a = tile(
            1,
            [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 0.0, 10.0], [0.0, 0.0, 10.0]],
            vec![
                NavmTriangle { vertices: [0, 1, 2], edge_neighbours: [None, Some(0), Some(1)], flags: 1 << 1 },
                NavmTriangle { vertices: [0, 2, 3], edge_neighbours: [Some(0), None, None], flags: 0 },
            ],
            (2, 0),
        );
        // Tile B: x 10.5..20.5. Triangle 0's edge 0-1 (x = 10.5) links back.
        let b = tile(
            2,
            [[10.5, 0.0, 0.0], [20.5, 0.0, 0.0], [20.5, 0.0, 10.0], [10.5, 0.0, 10.0]],
            vec![
                NavmTriangle { vertices: [3, 0, 2], edge_neighbours: [Some(0), Some(1), None], flags: 1 << 0 },
                NavmTriangle { vertices: [0, 1, 2], edge_neighbours: [None, None, Some(0)], flags: 0 },
            ],
            (1, 0),
        );
        assert_eq!(super::internal_neighbours(&a.triangles[0]).collect::<Vec<_>>(), vec![1], "the linked edge is no same-mesh neighbour");
        let mut world = byroredux_core::ecs::World::new();
        world.register::<crate::components::NavmeshTile>();
        for navm in [a, b] {
            let entity = world.spawn();
            world.insert(entity, crate::components::NavmeshTile(navm));
        }
        let tiles = world.query::<crate::components::NavmeshTile>().expect("NavmeshTile registered");
        let start = Vec3::new(2.0, 0.0, 8.0); // tile A, triangle 1
        let goal = Vec3::new(19.0, 0.0, 2.0); // tile B, triangle 1
        let path = path_from_resident_tiles(&tiles, start, goal).expect("the NVEX link joins the tiles");
        assert_eq!(path.last(), Some(&goal));
        assert!(path.contains(&Vec3::new(10.0, 0.0, 5.0)), "the path crosses at the linked edge: {path:?}");
    }

    #[test]
    fn path_from_resident_tiles_still_prefers_the_same_tile_when_both_points_are_on_it() {
        // Regression: Phase 2's fallback must not change Phase 1's
        // behavior for the common case — a second, unrelated resident
        // tile in the query must not perturb a same-tile result.
        let mut world = byroredux_core::ecs::World::new();
        world.register::<crate::components::NavmeshTile>();
        let a = world.spawn();
        world.insert(a, crate::components::NavmeshTile(adjacent_quad(1, 0.0)));
        let b = world.spawn();
        world.insert(b, crate::components::NavmeshTile(adjacent_quad(2, 10.0)));
        let tiles = world
            .query::<crate::components::NavmeshTile>()
            .expect("NavmeshTile registered");

        let start = Vec3::new(8.0, 0.0, 2.0); // tile A, triangle 0
        let goal = Vec3::new(2.0, 0.0, 8.0); // tile A, triangle 1 — same tile as start

        let path = path_from_resident_tiles(&tiles, start, goal).expect("same-tile path exists");
        // Exactly Phase 1's single-tile result: one portal midpoint (the
        // shared diagonal), then goal — no cross-tile hop involved.
        assert_eq!(path, vec![Vec3::new(5.0, 0.0, 5.0), goal]);
    }

    /// A 4-triangle strip forming a `[0,40] x [0,10]` hallway (Y-up),
    /// four quads in a row, each split into 2 triangles, chained
    /// `0-1-2-3-4-5-6-7` via `edge_neighbours` so a path from one end to
    /// the other must cross every triangle.
    fn hallway_strip() -> NavmRecord {
        let mut yup_verts = Vec::new();
        for i in 0..5u32 {
            let x = i as f32 * 10.0;
            yup_verts.push([x, 0.0, 0.0]); // vertex 2*i   (near/z=0 side)
            yup_verts.push([x, 0.0, 10.0]); // vertex 2*i+1 (far/z=10 side)
        }
        let mut triangles = Vec::new();
        for i in 0..4u16 {
            // Vertex indices for this quad's four corners.
            let v_near_low = 2 * i;
            let v_far_low = 2 * i + 1;
            let v_near_high = 2 * i + 2;
            let v_far_high = 2 * i + 3;
            // Triangle indices: two triangles pushed per quad, so quad i's
            // pair sits at 2*i (first half) and 2*i+1 (second half).
            let tri_first_half = 2 * i;
            let tri_second_half = 2 * i + 1;
            let next_quad_first_half = 2 * i + 2;
            triangles.push(NavmTriangle {
                vertices: [v_near_low, v_far_low, v_near_high],
                edge_neighbours: [None, Some(tri_second_half), None],
                flags: 0,
            });
            triangles.push(NavmTriangle {
                vertices: [v_far_low, v_far_high, v_near_high],
                edge_neighbours: [
                    None,
                    (i < 3).then_some(next_quad_first_half),
                    Some(tri_first_half),
                ],
                flags: 0,
            });
        }
        NavmRecord {
            vertices: yup_verts.iter().map(|v| yup_to_zup_pos(*v)).collect(),
            triangles,
            ..NavmRecord::default()
        }
    }

    #[test]
    fn zup_yup_round_trip_matches_the_real_conversion() {
        let yup = [1.0, 2.0, 3.0];
        let zup = yup_to_zup_pos(yup);
        assert_eq!(zup_to_yup_pos(zup), yup);
    }

    #[test]
    fn locates_the_containing_triangle_on_each_side_of_the_diagonal() {
        let navm = two_triangle_quad();
        assert_eq!(
            find_containing_triangle(&navm, Vec3::new(8.0, 0.0, 2.0)),
            Some(0)
        );
        assert_eq!(
            find_containing_triangle(&navm, Vec3::new(2.0, 0.0, 8.0)),
            Some(1)
        );
    }

    /// #7851 -- a point the mesh is cut away from, with a balcony above it, is on
    /// no triangle; it must not be routed to the floor overhead.
    #[test]
    fn a_surface_on_another_floor_does_not_contain_the_point() {
        let navm = two_triangle_quad();
        let at = |y| find_containing_triangle(&navm, Vec3::new(8.0, y, 2.0));
        for near in [-60.0, 25.0, MAX_SURFACE_GAP] {
            assert_eq!(at(near), Some(0), "{near} from the surface is on it");
        }
        for floor_away in [-320.0, -MAX_SURFACE_GAP - 1.0, 295.0] {
            assert_eq!(at(floor_away), None, "{floor_away} from the surface is not");
        }
        assert_eq!(find_path_within_tile(&navm, Vec3::new(2.0, 0.0, 8.0), Vec3::new(8.0, -295.0, 2.0)), None);
    }

    #[test]
    fn returns_none_for_a_point_outside_every_triangle() {
        let navm = two_triangle_quad();
        assert_eq!(
            find_containing_triangle(&navm, Vec3::new(200.0, 0.0, 200.0)),
            None
        );
    }

    /// #7818 -- the navmesh is cut away round furniture, so Doc Mitchell's
    /// chair (33 units outside the mesh) and the point he stalled at (32 units
    /// outside) must still localize onto the floor under them; a point beyond
    /// the cutout radius stays off-mesh (straight-line fallback).
    #[test]
    fn snaps_a_point_in_a_furniture_cutout_to_the_nearest_triangle() {
        // A square floor 0..500 with a 50..450 hole cut out around furniture.
        let outer = [[0.0f32, 0.0, 0.0], [500.0, 0.0, 0.0], [500.0, 0.0, 500.0], [0.0, 0.0, 500.0]];
        let inner = [[50.0f32, 0.0, 50.0], [450.0, 0.0, 50.0], [450.0, 0.0, 450.0], [50.0, 0.0, 450.0]];
        let vertices: Vec<[f32; 3]> = outer
            .iter()
            .chain(inner.iter())
            .map(|v| yup_to_zup_pos(*v))
            .collect();
        let mut triangles = Vec::new();
        for side in 0..4u16 {
            let next = (side + 1) % 4;
            let a = side; // outer corner
            let b = next; // next outer corner
            let c = 4 + next; // next inner corner
            let d = 4 + side; // inner corner
            triangles.push(NavmTriangle { vertices: [a, b, c], edge_neighbours: [None; 3], flags: 0 });
            triangles.push(NavmTriangle { vertices: [a, c, d], edge_neighbours: [None; 3], flags: 0 });
        }
        let navm = NavmRecord { vertices, triangles, ..NavmRecord::default() };

        // 5 units into the hole and 38 above the floor: inside the tile's
        // footprint, off every triangle, just like Doc's chair reference.
        let near = Vec3::new(250.0, 38.0, 55.0);
        assert!(containing_triangle(&navm, near).is_none(), "the point is in the cutout");
        assert!(find_containing_triangle(&navm, near).is_some());

        let start = Vec3::new(250.0, 0.0, 45.0);
        let path = find_path_within_tile(&navm, start, near)
            .expect("an off-mesh goal inside the cutout routes onto the floor");
        assert_eq!(path.first().copied(), Some(start));
        assert_eq!(path.last().copied(), Some(near));

        // Past the cutout radius, or outside the tile's own footprint (the
        // unloaded-neighbour case), no snap.
        assert_eq!(
            find_containing_triangle(&navm, Vec3::new(250.0, 0.0, 250.0)),
            None,
            "200 units from the cutout edge is beyond MAX_SNAP_DISTANCE"
        );
        assert_eq!(
            find_containing_triangle(&navm, Vec3::new(600.0, 0.0, 50.0)),
            None,
            "outside the tile's own footprint never snaps back across the residency boundary"
        );
    }

    /// #7818 -- snapping must not undo #7851: on a spot cut away from the
    /// ground floor with a balcony triangle nearby, a ground-floor point snaps
    /// to the floor it is near vertically, not the closer balcony overhead.
    #[test]
    fn snapping_prefers_the_floor_closest_vertically() {
        let mut navm = two_triangle_quad();
        // A balcony above and slightly outside the ground quad's +x edge.
        for v in [[20.0f32, 100.0, 0.0], [20.0, 100.0, 10.0], [10.0, 100.0, 10.0]] {
            navm.vertices.push(yup_to_zup_pos(v));
        }
        navm.triangles.push(NavmTriangle {
            vertices: [4, 5, 6],
            edge_neighbours: [None, None, None],
            flags: 0,
        });
        let ground = Vec3::new(12.0, 20.0, 5.0); // near the ground quad, below the balcony
        assert_eq!(find_containing_triangle(&navm, ground), Some(0));
        let balcony = Vec3::new(12.0, 90.0, 5.0);
        assert_eq!(find_containing_triangle(&navm, balcony), Some(2));
    }

    #[test]
    fn same_triangle_start_and_goal_is_a_trivial_direct_path() {
        let navm = two_triangle_quad();
        let path = find_path_within_tile(&navm, Vec3::new(1.0, 0.0, 1.0), Vec3::new(2.0, 0.0, 2.0))
            .expect("both points are on triangle 0");
        assert_eq!(
            path,
            vec![Vec3::new(1.0, 0.0, 1.0), Vec3::new(2.0, 0.0, 2.0)]
        );
    }

    #[test]
    fn crosses_the_shared_diagonal_when_start_and_goal_are_on_different_triangles() {
        let navm = two_triangle_quad();
        let start = Vec3::new(8.0, 0.0, 2.0); // triangle 0
        let goal = Vec3::new(2.0, 0.0, 8.0); // triangle 1
        let path = find_path_within_tile(&navm, start, goal).expect("adjacent via the diagonal");
        // start, one portal midpoint (the shared 0-2 diagonal's midpoint), goal.
        assert_eq!(path.len(), 3);
        assert_eq!(path[0], start);
        assert_eq!(path[2], goal);
        assert_eq!(path[1], Vec3::new(5.0, 0.0, 5.0)); // midpoint of (0,0)-(10,10)
    }

    #[test]
    fn walks_a_multi_triangle_corridor_end_to_end() {
        let navm = hallway_strip();
        let start = Vec3::new(1.0, 0.0, 1.0); // triangle 0, far end
        let goal = Vec3::new(39.0, 0.0, 9.0); // last triangle, other far end
        let path = find_path_within_tile(&navm, start, goal).expect("hallway is fully connected");
        assert_eq!(path.first().copied(), Some(start));
        assert_eq!(path.last().copied(), Some(goal));
        // Must cross through every intermediate portal, not teleport.
        assert!(
            path.len() > 2,
            "a 4-triangle corridor needs intermediate waypoints, got {path:?}"
        );
        // Every intermediate waypoint should be a monotonically increasing
        // step down the hallway's X axis -- not strictly required for
        // correctness, but a good smoke check that the corridor wasn't
        // reversed or looped.
        for pair in path.windows(2) {
            assert!(
                pair[1].x >= pair[0].x - 1e-4,
                "waypoints should progress down the hallway, got {path:?}"
            );
        }
    }

    #[test]
    fn returns_none_when_goal_does_not_localize_onto_the_tile() {
        let navm = two_triangle_quad();
        assert_eq!(
            find_path_within_tile(
                &navm,
                Vec3::new(1.0, 0.0, 1.0),
                Vec3::new(500.0, 0.0, 500.0)
            ),
            None
        );
    }

    #[test]
    fn shared_edge_is_derived_from_vertex_index_intersection() {
        let a = NavmTriangle {
            vertices: [0, 1, 2],
            edge_neighbours: [None, None, None],
            flags: 0,
        };
        let b = NavmTriangle {
            vertices: [1, 2, 3],
            edge_neighbours: [None, None, None],
            flags: 0,
        };
        let edge = shared_edge(&a, &b).expect("triangles share vertices 1 and 2");
        assert!(edge == (1, 2) || edge == (2, 1));
    }

    #[test]
    fn shared_edge_is_none_for_non_adjacent_triangles() {
        let a = NavmTriangle {
            vertices: [0, 1, 2],
            edge_neighbours: [None, None, None],
            flags: 0,
        };
        let b = NavmTriangle {
            vertices: [3, 4, 5],
            edge_neighbours: [None, None, None],
            flags: 0,
        };
        assert_eq!(shared_edge(&a, &b), None);
    }

    // ── resolve_cached_waypoints: hit/miss + effective-goal contract ──

    use crate::components::NavPath;
    use std::collections::VecDeque;

    #[test]
    fn resolve_cached_waypoints_reuses_within_threshold_and_keeps_the_original_goal() {
        let original_goal = Vec3::new(100.0, 0.0, 100.0);
        let cached = NavPath {
            goal: original_goal,
            residency_generation: 0,
            waypoints: VecDeque::from(vec![Vec3::new(50.0, 0.0, 50.0), original_goal]),
            grid: Default::default(),
        };
        // New goal is close (within threshold) but NOT identical — this is
        // exactly follow_system's per-tick live-target-jitter case.
        let new_goal = Vec3::new(105.0, 0.0, 100.0);

        let (effective_goal, waypoints, _) =
            resolve_cached_waypoints(Some(&cached), None, Vec3::ZERO, new_goal, 10.0, 0);

        assert_eq!(
            effective_goal, original_goal,
            "a cache hit must keep the ORIGINAL goal, not drift toward the new one \
             (regression: this exact bug shipped once and was caught by \
             follow_system's own test)"
        );
        assert_eq!(waypoints, cached.waypoints);
    }

    #[test]
    fn resolve_cached_waypoints_recomputes_beyond_threshold_and_advances_the_goal() {
        let cached = NavPath {
            goal: Vec3::new(100.0, 0.0, 100.0),
            residency_generation: 0,
            waypoints: VecDeque::from(vec![Vec3::new(100.0, 0.0, 100.0)]),
            grid: Default::default(),
        };
        let new_goal = Vec3::new(500.0, 0.0, 500.0); // far beyond any reasonable threshold

        // No tiles (`None`) — recompute finds nothing, so this also pins
        // the "cache the negative result" contract: effective_goal still
        // advances to the new goal even though waypoints comes back empty.
        let (effective_goal, waypoints, _) =
            resolve_cached_waypoints(Some(&cached), None, Vec3::ZERO, new_goal, 10.0, 0);

        assert_eq!(effective_goal, new_goal);
        assert!(waypoints.is_empty());
    }

    /// The L-shaped grid the pathgrid tests route over: engine points
    /// (0,0,0) → (0,0,200) → (200,0,200) → (200,0,0), file Z-up (x, -z, y).
    fn l_shaped_pathgrid() -> byroredux_plugin::esm::records::PathGridRecord {
        use byroredux_plugin::esm::records::{PathGridPoint, PathGridRecord};
        let ends = [[0.0, 0.0, 0.0], [0.0, 0.0, 200.0], [200.0, 0.0, 200.0], [200.0, 0.0, 0.0]];
        let links: [&[u16]; 4] = [&[1], &[0, 2], &[1, 3], &[2]];
        PathGridRecord {
            declared_point_count: 4,
            points: ends
                .iter()
                .zip(links)
                .map(|(p, l)| PathGridPoint { position: [p[0], -p[2], p[1]], connection_count: l.len() as u8 })
                .collect(),
            edges: links.iter().map(|l| l.iter().map(|&i| Some(i)).collect()).collect(),
            ..Default::default()
        }
    }

    fn walk_on_grid(on_grid: bool, repath: bool) -> NavPath {
        NavPath {
            goal: Vec3::new(190.0, 0.0, 0.0),
            residency_generation: 1,
            waypoints: Default::default(),
            grid: crate::components::GridWalk { on_grid, repath, ..Default::default() },
        }
    }

    /// Oblivion ships no NAVM, only `PGRD`: with a resident pathgrid and no tile a walk that
    /// has switched to the grid is routed along its edges, round the gap between its two arms.
    #[test]
    fn a_resident_pathgrid_routes_an_actor_when_no_navmesh_tile_exists() {
        let grid = l_shaped_pathgrid();
        let mut world = byroredux_core::ecs::World::new();
        crate::components::spawn_pathgrid_tiles(&mut world, [&grid]);

        let graphs = NavGraphs::of(&world).expect("a pathgrid is resident");
        let goal = Vec3::new(190.0, 0.0, 0.0);
        let start = Vec3::new(0.0, 0.0, 50.0);
        let (_, off, _) = resolve_cached_waypoints(None, Some(&graphs), start, goal, 0.0, 1);
        assert!(off.is_empty(), "a walk starts straight: the grid is not asked for until the controller blocks it");

        let cached = walk_on_grid(true, false);
        let (effective_goal, waypoints, grid) =
            resolve_cached_waypoints(Some(&cached), Some(&graphs), start, goal, 0.0, 2);

        assert_eq!(effective_goal, goal);
        assert!(grid.on_grid, "the switch survives a recompute for the same destination");
        assert_eq!(
            waypoints.iter().copied().collect::<Vec<_>>(),
            vec![Vec3::new(0.0, 0.0, 200.0), Vec3::new(200.0, 0.0, 200.0), Vec3::new(200.0, 0.0, 0.0), goal],
            "round the L over the grid, not straight through the gap"
        );
    }

    /// AIP-WALK-003 — a straight walk takes the grid only after the controller has held it for
    /// `GridWalk::AFTER_BLOCKED_SECS` without a break, and keeps it.
    #[test]
    fn a_walk_switches_to_the_grid_after_being_blocked_long_enough_and_stays() {
        use crate::components::GridWalk;
        let mut walk = GridWalk::default();
        let tick = 0.25;
        for _ in 0..5 {
            walk = walk.stepped(true, tick);
            assert!(!walk.on_grid, "1.25 s blocked is not enough: {walk:?}");
        }
        walk = walk.stepped(false, tick);
        assert_eq!(walk, GridWalk::default(), "an unblocked step clears the clock: one clipped corner is not a wall");
        for _ in 0..5 {
            walk = walk.stepped(true, tick);
        }
        assert!(!walk.on_grid);
        walk = walk.stepped(true, tick);
        assert!(walk.on_grid && walk.repath, "1.5 s blocked switches and asks for a new route: {walk:?}");
        walk = walk.stepped(true, tick);
        assert!(walk.on_grid && !walk.repath, "the request is made once");
        walk = walk.stepped(false, tick);
        assert!(walk.on_grid, "an unblocked step does not undo the switch");
    }

    /// The switch is why the cached (straight, empty) path is stale: a cache hit under `repath`
    /// is a miss, so the next tick routes over the grid it just switched to.
    #[test]
    fn a_switch_to_the_grid_drops_the_cached_straight_path() {
        let grid = l_shaped_pathgrid();
        let mut world = byroredux_core::ecs::World::new();
        crate::components::spawn_pathgrid_tiles(&mut world, [&grid]);
        let graphs = NavGraphs::of(&world).unwrap();
        let goal = Vec3::new(190.0, 0.0, 0.0);
        let start = Vec3::new(0.0, 0.0, 50.0);

        let straight = walk_on_grid(false, false);
        let (_, hit, _) = resolve_cached_waypoints(Some(&straight), Some(&graphs), start, goal, 0.0, 1);
        assert!(hit.is_empty(), "the cached straight path is reused until the walk switches");

        let switched = walk_on_grid(true, true);
        let (_, routed, now) = resolve_cached_waypoints(Some(&switched), Some(&graphs), start, goal, 0.0, 1);
        assert_eq!(routed.len(), 4, "the switch recomputes over the grid");
        assert!(now.on_grid && !now.repath);
    }

    /// A new destination starts straight: the switch belongs to the walk it was made on, and
    /// only a goal that has hardly moved (a live target's drift) is the same walk.
    #[test]
    fn a_new_destination_does_not_inherit_the_previous_walks_grid_switch() {
        let grid = l_shaped_pathgrid();
        let mut world = byroredux_core::ecs::World::new();
        crate::components::spawn_pathgrid_tiles(&mut world, [&grid]);
        let graphs = NavGraphs::of(&world).unwrap();
        let start = Vec3::new(0.0, 0.0, 50.0);
        let cached = walk_on_grid(true, false);

        let near = Vec3::new(150.0, 0.0, 0.0);
        let (_, _, same) = resolve_cached_waypoints(Some(&cached), Some(&graphs), start, near, 0.0, 1);
        assert!(same.on_grid, "a goal 40 units away is the same walk");

        let far = Vec3::new(190.0, 0.0, 4000.0);
        let (_, waypoints, fresh) = resolve_cached_waypoints(Some(&cached), Some(&graphs), start, far, 0.0, 1);
        assert!(!fresh.on_grid && waypoints.is_empty(), "a goal thousands of units away is a new walk");
    }

    /// The single-actor movers (Eat, Sleep, Find, force-greet, random conversation) walk through
    /// `cached_walk_step`: held against a wall they take the grid too, and get round it.
    #[test]
    fn a_cached_walk_step_blocked_by_a_wall_takes_the_pathgrid() {
        use test_tiles::{grid_round_the_wall, walled_physics};
        let mut world = byroredux_core::ecs::World::new();
        world.register::<NavPath>();
        world.insert_resource(walled_physics());
        crate::components::spawn_pathgrid_tiles(&mut world, [&grid_round_the_wall()]);
        let npc = world.spawn();
        let goal = Vec3::new(400.0, 0.0, 0.0);
        let mut at = Vec3::new(-400.0, 0.0, 0.0);
        let mut rotation = Quat::IDENTITY;
        let mut switched = false;
        for _ in 0..400 {
            let step = cached_walk_step(&world, npc, at, rotation, goal, 0.0, 0.1, 100.0);
            at = step.position;
            rotation = step.rotation.unwrap_or(rotation);
            switched |= world.get::<NavPath>(npc).is_some_and(|p| p.grid.on_grid);
            if (at - goal).length() <= 20.0 {
                assert!(switched, "it cannot have got round the wall on the straight walk");
                return;
            }
        }
        panic!("a walk held against a wall must take the pathgrid, ended at {at:?}");
    }

    /// #7464 — the single-actor movers read a stall as `blocked`, which is what their give-up
    /// clocks count, and a walker standing on its goal is not stalled.
    #[test]
    fn a_cached_walk_step_that_gets_nowhere_reads_as_blocked_but_standing_on_the_goal_does_not() {
        let mut world = byroredux_core::ecs::World::new();
        world.register::<NavPath>();
        let npc = world.spawn();
        let goal = Vec3::new(400.0, 0.0, 0.0);
        // Every call starts from one spot, so each step is clear and none of them adds up.
        let walk_from = |at: Vec3| {
            (1..=60).find_map(|n| {
                let step = cached_walk_step(&world, npc, at, Quat::IDENTITY, goal, 0.0, 0.1, 100.0);
                step.blocked.then_some(n as f32 * 0.1)
            })
        };
        let first_blocked = walk_from(Vec3::ZERO).expect("a walk that gets nowhere must read as blocked");
        let stall = crate::components::Headway::STALL_SECS;
        assert!((stall..stall + 0.25).contains(&first_blocked), "read as blocked at {first_blocked}s");
        assert!(world.get::<NavPath>(npc).is_some_and(|path| path.grid.blocked_secs > 0.0 || path.grid.on_grid));
        assert_eq!(walk_from(goal), None, "a walker standing on its goal is not stalled");
    }

    /// #3256 (ECS-2026-08-24-08) regression — the negative cache must be
    /// recoverable when navmesh residency changes.
    ///
    /// The failure this pins: a frozen-goal actor (travel/guard use a `0.0`
    /// repath threshold) resolves its destination on a tick where no tile
    /// localizes it. The deliberately-cached empty result then matches the
    /// frozen goal *bit-identically* forever, so `path_from_resident_tiles`
    /// is never retried for the rest of that leash — even after the relevant
    /// tile streams in. Goal distance alone cannot express "the resident set
    /// changed"; the residency generation can.
    #[test]
    fn resolve_cached_waypoints_retries_a_negative_result_after_residency_changes() {
        // The cached negative result below is "already tried this goal, no
        // resident-tile path found", stamped with the generation it was
        // computed under.
        //
        // The tile that "streams in": a quad the goal actually lies on, so a
        // retry produces a real path and the two arms are distinguishable.
        // Without a resident tile both arms return empty and the test could
        // not fail, which is the trap the first draft of this test fell into.
        let mut world = byroredux_core::ecs::World::new();
        world.register::<crate::components::NavmeshTile>();
        let tile_entity = world.spawn();
        world.insert(
            tile_entity,
            crate::components::NavmeshTile(two_triangle_quad()),
        );
        let tiles = NavGraphs::of(&world).expect("NavmeshTile registered");
        let inside_goal = Vec3::new(9.0, 0.0, 9.0);
        let start = Vec3::new(1.0, 0.0, 1.0);
        let cached = NavPath {
            goal: inside_goal,
            residency_generation: 7,
            waypoints: VecDeque::new(),
            grid: Default::default(),
        };

        // Same generation, frozen goal (`0.0` threshold): still a hit, so the
        // negative cache keeps doing its job and an off-navmesh actor does not
        // re-run the search every tick — even though a tile is now resident
        // and a search WOULD succeed.
        let (effective_goal, waypoints, _) =
            resolve_cached_waypoints(Some(&cached), Some(&tiles), start, inside_goal, 0.0, 7);
        assert_eq!(effective_goal, inside_goal);
        assert!(
            waypoints.is_empty(),
            "unchanged residency must still hit the negative cache — that is \
             the whole point of caching it (travel_system Pass 1a)"
        );

        // The tile streamed in: same goal, bit-identical, but the generation
        // moved, so the cache must MISS and the search must actually re-run.
        let (effective_goal, waypoints, _) =
            resolve_cached_waypoints(Some(&cached), Some(&tiles), start, inside_goal, 0.0, 8);
        assert_eq!(
            effective_goal, inside_goal,
            "a miss still advances the effective goal to the requested one"
        );
        assert!(
            !waypoints.is_empty(),
            "#3256: the whole defect — a frozen goal plus a cached empty path \
             matched bit-identically forever, so path_from_resident_tiles was \
             never retried once the tile became resident"
        );
        assert_eq!(
            waypoints.back().copied(),
            Some(inside_goal),
            "a recomputed path must end at the requested goal"
        );
    }

    /// #3256 sibling — a *positive* cached path is invalidated by a residency
    /// change too, not just the empty one. A path computed across tiles that
    /// have since been torn down is worse than no path: it walks the actor
    /// along waypoints derived from geometry that is no longer resident.
    #[test]
    fn resolve_cached_waypoints_invalidates_a_positive_path_after_residency_changes() {
        let goal = Vec3::new(100.0, 0.0, 100.0);
        let cached = NavPath {
            goal,
            residency_generation: 3,
            waypoints: VecDeque::from(vec![Vec3::new(50.0, 0.0, 50.0), goal]),
            grid: Default::default(),
        };

        let (_, reused, _) = resolve_cached_waypoints(Some(&cached), None, Vec3::ZERO, goal, 10.0, 3);
        assert_eq!(reused, cached.waypoints, "same generation → reuse");

        let (_, recomputed, _) =
            resolve_cached_waypoints(Some(&cached), None, Vec3::ZERO, goal, 10.0, 4);
        assert!(
            recomputed.is_empty(),
            "#3256: a residency change must discard the stale waypoints rather \
             than walk the actor along tiles that may no longer be resident"
        );
    }

    #[test]
    fn resolve_cached_waypoints_with_no_cache_at_all_recomputes() {
        let (effective_goal, waypoints, _) =
            resolve_cached_waypoints(None, None, Vec3::ZERO, Vec3::new(1.0, 0.0, 1.0), 10.0, 0);
        assert_eq!(effective_goal, Vec3::new(1.0, 0.0, 1.0));
        assert!(waypoints.is_empty());
    }
}
