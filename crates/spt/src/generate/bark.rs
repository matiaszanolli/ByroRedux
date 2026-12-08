//! The bark mesh: each branch swept into a tube, with texture coordinates and
//! the trunk's flare (`docs/engine/exal-trees.md` §8.3 and §8.4). Tubes are
//! drawn as the file says and closed at both ends, unless the variant would
//! pass its budget. Every rule here is a **reading** or a **choice**.

use super::params::{self, BranchLevel, Flare};
use super::random::{Stream, Use};
use super::skeleton::{Branch, MIN_SEGMENTS, MIN_SIDES, Skeleton};
use super::{Fallback, Spend, TreeInputs};
use byroredux_core::math::Vec3;
use std::f32::consts::{PI, TAU};
use std::ops::Range;

/// More lobes than this is not a trunk (vanilla files hold a handful).
const MAX_FLARES: u32 = 32;
/// A flare may not pinch the trunk below this share of its radius.
const MIN_FLARE_FACTOR: f32 = 0.05;

/// Where one level's geometry sits in the mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelRange {
    pub vertices: Range<usize>,
    pub indices: Range<usize>,
}

/// The bark of a variant. A triangle's front faces along the cross product of
/// its first two edges, as the engine's meshes do.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarkMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// One range per level, trunk first, in that order in the buffers.
    pub levels: Vec<LevelRange>,
}

impl BarkMesh {
    fn push(&mut self, position: Vec3, normal: Vec3, uv: [f32; 2]) {
        self.positions.push(position.to_array());
        self.normals.push(normal.to_array());
        self.uvs.push(uv);
    }

    fn is_finite(&self) -> bool {
        let finite = |v: &[f32]| v.iter().all(|c| c.is_finite());
        self.positions.iter().all(|v| finite(v))
            && self.normals.iter().all(|v| finite(v))
            && self.uvs.iter().all(|v| finite(v))
    }
}

struct Lobe {
    centre: f32,
    half_width: f32,
    reach: f32,
    height: f32,
}

/// The trunk's flare: radial lobes that fade with angle and height.
struct Lobes {
    lobes: Vec<Lobe>,
    radial_exponent: f32,
    length_exponent: f32,
}

impl Lobes {
    fn new(flare: &Flare, stream: Stream) -> Result<Self, Fallback> {
        if flare.count > MAX_FLARES {
            return Err(Fallback::Value {
                tag: params::FLARE_COUNT.info.tag,
            });
        }
        let lobes = (0..flare.count)
            .map(|i| {
                // Balance 1 spaces the lobes evenly; less lets them drift.
                let drift =
                    (1.0 - flare.balance.clamp(0.0, 1.0)) * stream.signed(Use::FlareAngle, i) * 0.5;
                let vary =
                    |base: f32, spread: f32, what: Use| base + spread * stream.signed(what, i);
                Lobe {
                    centre: TAU * (i as f32 + drift) / flare.count as f32,
                    half_width: vary(
                        flare.influence,
                        flare.influence_variance,
                        Use::FlareInfluence,
                    )
                    .to_radians(),
                    reach: vary(flare.distance, flare.distance_variance, Use::FlareDistance),
                    height: vary(flare.length, flare.length_variance, Use::FlareLength),
                }
            })
            .collect();
        Ok(Self {
            lobes,
            radial_exponent: flare.radial_exponent.max(0.0),
            length_exponent: flare.length_exponent.max(0.0),
        })
    }

    /// The multiple of the trunk's radius at angle `theta` around it, `s`
    /// along it.
    fn factor(&self, theta: f32, s: f32) -> f32 {
        let mut factor = 1.0;
        for lobe in &self.lobes {
            let away = ((theta - lobe.centre + PI).rem_euclid(TAU) - PI).abs();
            if away < lobe.half_width && s < lobe.height {
                factor += lobe.reach
                    * (1.0 - away / lobe.half_width).powf(self.radial_exponent)
                    * (1.0 - s / lobe.height).powf(self.length_exponent);
            }
        }
        factor.max(MIN_FLARE_FACTOR)
    }
}

/// How one level's tubes are drawn.
#[derive(Debug, Clone, Copy)]
struct Detail {
    branches: u64,
    sides: usize,
    segments: usize,
    caps: bool,
}

impl Detail {
    /// Vertices and triangles of the level.
    fn cost(&self) -> (u64, u64) {
        let (sides, segments) = (self.sides as u64, self.segments as u64);
        let caps = u64::from(self.caps);
        let vertices = segments
            .saturating_add(1)
            .saturating_mul(sides + 1)
            .saturating_add(2 * caps);
        let triangles = segments
            .saturating_mul(sides)
            .saturating_add(sides * caps)
            .saturating_mul(2);
        (
            vertices.saturating_mul(self.branches),
            triangles.saturating_mul(self.branches),
        )
    }
}

fn fits(levels: &[Detail], spend: &Spend) -> Result<(), Fallback> {
    let (vertices, triangles) = levels.iter().map(Detail::cost).fold((0u64, 0u64), |a, b| {
        (a.0.saturating_add(b.0), a.1.saturating_add(b.1))
    });
    spend.room_for(vertices, triangles)
}

/// The detail each level is drawn with: the file's, with both ends closed,
/// where that fits what `spend` leaves. Otherwise detail goes one step at a
/// time until it does (**choice**): first the end caps of every level above
/// the trunk, then ring sides (halved) and segments (one fewer) of the deepest
/// level down to the least a tube needs, then the next level toward the trunk,
/// and the trunk last. The trunk keeps its caps. Only the mesh changes: the
/// branches, and so the leaves, stay where they grew. The error is the budget
/// the leanest mesh still passes.
fn plan(skeleton: &Skeleton, levels: usize, spend: &Spend) -> Result<Vec<Detail>, Fallback> {
    let mut details = vec![
        Detail {
            branches: 0,
            sides: MIN_SIDES as usize,
            segments: MIN_SEGMENTS as usize,
            caps: true,
        };
        levels
    ];
    for branch in &skeleton.branches {
        let detail = &mut details[branch.level];
        detail.branches += 1;
        detail.sides = branch.sides;
        detail.segments = branch.segments();
    }
    for level in (1..levels).rev() {
        if fits(&details, spend).is_ok() {
            return Ok(details);
        }
        details[level].caps = false;
    }
    for level in (0..levels).rev() {
        while fits(&details, spend).is_err() {
            let detail = &mut details[level];
            if detail.sides > MIN_SIDES as usize {
                detail.sides = (detail.sides / 2).max(MIN_SIDES as usize);
            } else if detail.segments > MIN_SEGMENTS as usize {
                detail.segments -= 1;
            } else {
                break;
            }
        }
    }
    fits(&details, spend).map(|()| details)
}

/// Sweep one branch into rings and, where `detail` says, close both ends.
fn tube(
    mesh: &mut BarkMesh,
    branch: &Branch,
    settings: &BranchLevel,
    unit: f32,
    flare: Option<&Lobes>,
    detail: &Detail,
) {
    let (sides, segments) = (detail.sides, detail.segments);
    let joints = branch.segments();
    // Absolute tiling counts repeats over the whole branch; otherwise the
    // value is repeats per unit of size, around and along (**reading**).
    let tiles = |tiling: f32, absolute: bool, span: f32| {
        if absolute {
            tiling
        } else {
            tiling * span / unit
        }
    };
    let around = tiles(
        settings.bark_u_tiling,
        settings.bark_u_absolute,
        TAU * branch.radii[0],
    );
    let along = tiles(
        settings.bark_v_tiling,
        settings.bark_v_absolute,
        branch.length,
    );
    let offset = if settings.bark_v_random {
        branch.stream.unit(Use::BarkOffset, 0)
    } else {
        0.0
    };

    let base = mesh.positions.len() as u32;
    let mut ends = [(Vec3::Y, [0.0; 2]); 2];
    for ring in 0..=segments {
        // The joint this ring sits on: every one, or with fewer segments than
        // the spine has, the nearest to an even spacing.
        let joint = (ring * joints + segments / 2) / segments;
        let s = joint as f32 / joints as f32;
        let before = branch.direction(joint.saturating_sub(1));
        let after = branch.direction(joint.min(joints - 1));
        let tangent = (before + after).normalize_or(after);
        let across = branch.across[joint.min(joints - 1)];
        let across =
            (across - tangent * across.dot(tangent)).normalize_or(tangent.any_orthonormal_vector());
        let side = tangent.cross(across);
        let v = s * along + offset;
        for j in 0..=sides {
            let theta = TAU * j as f32 / sides as f32;
            let outward = across * theta.cos() + side * theta.sin();
            let radius = branch.radii[joint] * flare.map_or(1.0, |f| f.factor(theta, s));
            let u = j as f32 / sides as f32 * around + settings.bark_twist * s;
            mesh.push(branch.spine[joint] + outward * radius, outward, [u, v]);
        }
        if ring == 0 {
            ends[0] = (-tangent, [0.0, v]);
        }
        if ring == segments {
            ends[1] = (tangent, [0.0, v]);
        }
    }
    let at = |ring: usize, j: usize| base + (ring * (sides + 1) + j) as u32;
    for ring in 0..segments {
        for j in 0..sides {
            mesh.indices
                .extend([at(ring, j), at(ring, j + 1), at(ring + 1, j)]);
            mesh.indices
                .extend([at(ring, j + 1), at(ring + 1, j + 1), at(ring + 1, j)]);
        }
    }
    if !detail.caps {
        return;
    }
    let cap = mesh.positions.len() as u32;
    mesh.push(branch.spine[0], ends[0].0, ends[0].1);
    mesh.push(branch.spine[joints], ends[1].0, ends[1].1);
    for j in 0..sides {
        mesh.indices.extend([at(0, j + 1), at(0, j), cap]);
        mesh.indices
            .extend([at(segments, j), at(segments, j + 1), cap + 1]);
    }
}

pub(super) fn build(
    inputs: &TreeInputs<'_>,
    skeleton: &Skeleton,
    spend: &Spend,
) -> Result<BarkMesh, Fallback> {
    let definition = inputs.definition;
    let details = plan(skeleton, definition.levels.len(), spend)?;
    // Child 0 of the variant is the trunk; the flare draws from its own.
    let flare_stream = Stream::variant(inputs.seed)
        .child(1)
        .child(definition.flare.seed);
    let lobes = Lobes::new(&definition.flare, flare_stream)?;

    let mut mesh = BarkMesh::default();
    let mut branches = skeleton.branches.iter().peekable();
    for (level, settings) in definition.levels.iter().enumerate() {
        let (vertex, index) = (mesh.positions.len(), mesh.indices.len());
        while let Some(branch) = branches.next_if(|b| b.level == level) {
            let flare = (level == 0).then_some(&lobes);
            tube(
                &mut mesh,
                branch,
                settings,
                skeleton.unit,
                flare,
                &details[level],
            );
        }
        mesh.levels.push(LevelRange {
            vertices: vertex..mesh.positions.len(),
            indices: index..mesh.indices.len(),
        });
    }
    if !mesh.is_finite() {
        return Err(Fallback::NotFinite);
    }
    Ok(mesh)
}
