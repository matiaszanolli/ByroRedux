//! Growth of the trunk and branches (`docs/engine/exal-trees.md` §8.4, steps
//! 1, 2 and 5). Every rule here is a **reading** or a **choice**.

use super::params::{self, BranchLevel};
use super::random::{Stream, Use};
use super::readings::{Choices, curve_value};
use super::{Budget, Fallback, Limits, TreeInputs};
use byroredux_core::math::{Quat, Vec3};
use std::f32::consts::TAU;

/// The golden angle: successive children turn by it around their parent
/// (**choice**).
const GOLDEN_ANGLE: f32 = 2.399_963_1;
/// A tube needs three sides and one segment, whatever the file says.
const MIN_SIDES: u64 = 3;
const MIN_SEGMENTS: u64 = 1;

/// One branch: a spine of equal segments with a radius at each joint.
#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    /// 0 for the trunk.
    pub level: usize,
    /// Index of the parent branch; `None` for the trunk.
    pub parent: Option<usize>,
    /// Where it leaves its parent, 0 to 1 along it; 0 for the trunk.
    pub attach: f32,
    pub length: f32,
    /// Sides of each ring of its tube.
    pub sides: usize,
    /// `segments + 1` joints, the base first.
    pub spine: Vec<Vec3>,
    /// The radius at each joint, before any flare.
    pub radii: Vec<f32>,
    /// One unit vector across each segment, carried along the spine without
    /// spinning about it.
    pub(super) across: Vec<Vec3>,
    pub(super) stream: Stream,
}

impl Branch {
    pub fn segments(&self) -> usize {
        self.spine.len() - 1
    }

    /// The direction of segment `i`.
    pub fn direction(&self, i: usize) -> Vec3 {
        (self.spine[i + 1] - self.spine[i]).normalize_or(Vec3::Y)
    }

    /// The segment holding the point `s` along the branch (0 to 1), and how
    /// far through that segment it is.
    pub fn segment_at(&self, s: f32) -> (usize, f32) {
        let along = s.clamp(0.0, 1.0) * self.segments() as f32;
        let i = (along as usize).min(self.segments() - 1);
        (i, along - i as f32)
    }

    fn is_finite(&self) -> bool {
        self.length.is_finite()
            && self.spine.iter().all(|p| p.is_finite())
            && self.across.iter().all(|v| v.is_finite())
            && self.radii.iter().all(|r| r.is_finite())
    }
}

/// The branches of a variant, and its world units per unit of size.
pub(super) struct Skeleton {
    pub(super) branches: Vec<Branch>,
    pub(super) unit: f32,
}

/// Ring sides and segments of a level's tubes.
fn resolution(level: &BranchLevel) -> (u64, u64) {
    (
        u64::from(level.ring_sides).max(MIN_SIDES),
        u64::from(level.segments).max(MIN_SEGMENTS),
    )
}

/// The vertex and triangle budget, spent before a branch is allocated.
struct Spend {
    limits: Limits,
    vertices: u64,
    triangles: u64,
}

impl Spend {
    /// Reserve one tube with both ends capped.
    fn tube(&mut self, sides: u64, segments: u64) -> Result<(), Fallback> {
        let vertices = (segments + 1).saturating_mul(sides + 1).saturating_add(2);
        let triangles = segments
            .saturating_mul(sides)
            .saturating_add(sides)
            .saturating_mul(2);
        self.vertices = self.vertices.saturating_add(vertices);
        self.triangles = self.triangles.saturating_add(triangles);
        let over = |budget, spent, limit: usize| {
            (spent > limit as u64).then_some(Fallback::Budget {
                budget,
                limit: limit as u64,
            })
        };
        match over(Budget::Vertices, self.vertices, self.limits.vertices)
            .or_else(|| over(Budget::Triangles, self.triangles, self.limits.triangles))
        {
            Some(fallback) => Err(fallback),
            None => Ok(()),
        }
    }
}

/// How a branch starts.
struct Start {
    level: usize,
    parent: Option<usize>,
    attach: f32,
    /// The position its curves are read at.
    x: f32,
    origin: Vec3,
    direction: Vec3,
    across: Vec3,
    length: f32,
    radius: f32,
    stream: Stream,
}

fn sweep(settings: &BranchLevel, start: Start, choices: &Choices) -> Branch {
    let (sides, segments) = resolution(settings);
    let (sides, segments) = (sides as usize, segments as usize);
    let stream = start.stream;
    let gravity = curve_value(&settings.gravity, start.x, stream.signed(Use::Gravity, 0));
    // The first segment keeps the start direction; the turns come after it.
    let turns = (segments - 1).max(1) as f32;
    let step = start.length / segments as f32;
    let mut heading = start.direction;
    let mut across = start.across;
    let mut spine = vec![start.origin];
    let mut frames = Vec::with_capacity(segments);
    for i in 0..segments {
        if i > 0 {
            let s = i as f32 / segments as f32;
            // Gravity turns toward world up when positive, and not past it.
            let lift = gravity * curve_value(&settings.gravity_profile, s, 0.0);
            let angle = lift * choices.gravity_degrees.to_radians() / turns;
            let target = if angle >= 0.0 { Vec3::Y } else { -Vec3::Y };
            let room = heading.angle_between(target);
            if angle != 0.0 && room > 1e-6 {
                let axis = heading.cross(target).normalize_or(across);
                let turn = Quat::from_axis_angle(axis, angle.abs().min(room));
                heading = turn * heading;
                across = turn * across;
            }
            // Disturbance turns by its value toward a random side.
            let spread = stream.signed(Use::DisturbanceSize, i as u32);
            let size = curve_value(&settings.disturbance, start.x, spread).abs();
            let angle = size * choices.disturbance_degrees.to_radians() / turns.sqrt();
            if angle != 0.0 {
                let side = stream.unit(Use::DisturbanceDirection, i as u32) * TAU;
                let axis = across * side.cos() + heading.cross(across) * side.sin();
                let turn = Quat::from_axis_angle(axis.normalize_or(across), angle);
                heading = turn * heading;
                across = turn * across;
            }
            heading = heading.normalize_or(start.direction);
            across = (across - heading * across.dot(heading))
                .normalize_or(heading.any_orthonormal_vector());
        }
        frames.push(across);
        spine.push(spine[i] + heading * step);
    }
    let radii = (0..=segments)
        .map(|i| {
            let s = i as f32 / segments as f32;
            start.radius * curve_value(&settings.radius_profile, s, 0.0).max(0.0)
        })
        .collect();
    Branch {
        level: start.level,
        parent: start.parent,
        attach: start.attach,
        length: start.length,
        sides,
        spine,
        radii,
        across: frames,
        stream,
    }
}

/// Split `total` children among parents in proportion to `lengths`: whole
/// shares first, then one each to the largest remainders, earlier parents
/// first among equals.
fn apportion(total: usize, lengths: &[f32]) -> Vec<usize> {
    let sum: f64 = lengths.iter().map(|&l| f64::from(l)).sum();
    if !(sum > 0.0 && sum.is_finite()) {
        return vec![0; lengths.len()];
    }
    let quotas: Vec<f64> = lengths
        .iter()
        .map(|&l| total as f64 * f64::from(l) / sum)
        .collect();
    let mut shares: Vec<usize> = quotas.iter().map(|q| q.floor() as usize).collect();
    let mut order: Vec<usize> = (0..lengths.len()).collect();
    order.sort_by(|&a, &b| {
        (quotas[b].fract())
            .total_cmp(&quotas[a].fract())
            .then(a.cmp(&b))
    });
    let left = total.saturating_sub(shares.iter().sum());
    for &i in order.iter().take(left) {
        shares[i] += 1;
    }
    shares
}

pub(super) fn grow(
    inputs: &TreeInputs<'_>,
    choices: &Choices,
    limits: &Limits,
) -> Result<Skeleton, Fallback> {
    let definition = inputs.definition;
    // The definition may have been decoded under a looser limit.
    if definition.levels.len() >= limits.levels {
        return Err(Fallback::Budget {
            budget: Budget::Levels,
            limit: limits.levels as u64,
        });
    }
    let variant = Stream::variant(inputs.seed);
    let size = definition.size + definition.size_variance * variant.signed(Use::Size, 0);
    let unit = size * choices.world_scale;
    if !(unit.is_finite() && unit > 0.0) {
        return Err(Fallback::Value {
            tag: params::SIZE.info.tag,
        });
    }
    let trunk = definition.levels.first().ok_or(Fallback::Levels)?;
    let mut spend = Spend {
        limits: *limits,
        vertices: 0,
        triangles: 0,
    };
    let mut branches: Vec<Branch> = Vec::new();

    // The trunk has no parent: its curves are read at 0 (**choice**).
    let stream = variant.child(0);
    let (sides, segments) = resolution(trunk);
    spend.tube(sides, segments)?;
    let length = curve_value(&trunk.length, 0.0, stream.signed(Use::Length, 0)).max(0.0) * unit;
    if length <= 0.0 {
        return Err(Fallback::Value {
            tag: params::LENGTH.info.tag,
        });
    }
    let radius = curve_value(&trunk.radius, 0.0, stream.signed(Use::Radius, 0)).max(0.0) * unit;
    let start = Start {
        level: 0,
        parent: None,
        attach: 0.0,
        x: 0.0,
        origin: Vec3::ZERO,
        direction: Vec3::Y,
        across: Vec3::X,
        length,
        radius,
        stream,
    };
    branches.push(sweep(trunk, start, choices));

    let mut parents = 0..1;
    for (level, settings) in definition.levels.iter().enumerate().skip(1) {
        let children = settings.children.ok_or(Fallback::Levels)?;
        // The count is read as the whole level's, shared among the parents by
        // their length (**reading**, #7460).
        let total = f64::from(children.count.max(0.0).round());
        if total + branches.len() as f64 > limits.branches as f64 {
            return Err(Fallback::Budget {
                budget: Budget::Branches,
                limit: limits.branches as u64,
            });
        }
        let lengths: Vec<f32> = branches[parents.clone()].iter().map(|b| b.length).collect();
        let first = children.first.clamp(0.0, 1.0);
        let last = children.last.clamp(first, 1.0);
        let level_start = branches.len();
        let (sides, segments) = resolution(settings);
        for (parent, share) in parents.clone().zip(apportion(total as usize, &lengths)) {
            let parent_stream = branches[parent].stream;
            let turn = parent_stream.unit(Use::AzimuthOffset, 0) * TAU;
            for j in 0..share {
                let stream = parent_stream.child(j as u32);
                // One child in each equal part of the range (**choice**); its
                // curves are read at its place within the range (**reading**).
                let x = (j as f32 + stream.unit(Use::Attach, 0)) / share as f32;
                let attach = first + (last - first) * x;
                let length =
                    curve_value(&settings.length, x, stream.signed(Use::Length, 0)).max(0.0) * unit;
                if length <= 0.0 {
                    continue;
                }
                spend.tube(sides, segments)?;

                let from = &branches[parent];
                let (i, through) = from.segment_at(attach);
                let origin = from.spine[i].lerp(from.spine[i + 1], through);
                let along = from.direction(i);
                let radius_there = from.radii[i] + (from.radii[i + 1] - from.radii[i]) * through;
                let jitter = stream.signed(Use::Azimuth, 0) * choices.azimuth_jitter_degrees;
                let azimuth = turn + j as f32 * GOLDEN_ANGLE + jitter.to_radians();
                let outward = Quat::from_axis_angle(along, azimuth) * from.across[i];
                let angle =
                    curve_value(&settings.start_angle, x, stream.signed(Use::StartAngle, 0))
                        .clamp(-180.0, 180.0)
                        .to_radians();
                let radius = curve_value(&settings.radius, x, stream.signed(Use::Radius, 0)) * unit;
                let start = Start {
                    level,
                    parent: Some(parent),
                    attach,
                    x,
                    origin,
                    direction: (along * angle.cos() + outward * angle.sin()).normalize_or(along),
                    across: (outward * angle.cos() - along * angle.sin())
                        .normalize_or(from.across[i]),
                    length,
                    // No thicker than the parent where it leaves it
                    // (**choice**).
                    radius: radius.max(0.0).min(radius_there),
                    stream,
                };
                let branch = sweep(settings, start, choices);
                if !branch.is_finite() {
                    return Err(Fallback::NotFinite);
                }
                branches.push(branch);
            }
        }
        parents = level_start..branches.len();
    }
    if !branches.iter().all(Branch::is_finite) {
        return Err(Fallback::NotFinite);
    }
    Ok(Skeleton { branches, unit })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn children_are_shared_by_length_and_all_are_placed() {
        assert_eq!(apportion(8, &[1.0, 1.0, 2.0]), [2, 2, 4]);
        assert_eq!(apportion(2, &[1.0, 1.0, 1.0]), [1, 1, 0]);
        assert_eq!(apportion(10, &[3.0, 0.0, 1.0]).iter().sum::<usize>(), 10);
        assert_eq!(apportion(5, &[0.0, 0.0]), [0, 0]);
        assert_eq!(apportion(5, &[]), Vec::<usize>::new());
    }
}
