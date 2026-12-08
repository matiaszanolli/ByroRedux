//! What the generator takes the settings to mean, and the constants it needs
//! that no file holds.
//!
//! Everything here is a **reading** or a **choice**
//! (`docs/engine/exal-trees.md` §8), not a verified fact. They are kept in one
//! place, each rival beside the reading in use, so that one can be run
//! against another (`recon/fit.rs`, #7460).

use super::skeleton::{Branch, apportion};
use crate::curve::Curve;
use byroredux_core::math::Vec2;

/// Steps per Bézier segment when reading a curve at a position.
const BEZIER_STEPS: u32 = 32;

/// The curve's shape at `x`: points are position and value, each joined to
/// the next by a cubic Bézier whose handles run along the stored direction for
/// the stored length (**reading**). Held flat outside the first and last
/// point; 0 for a curve without points.
pub(super) fn curve_shape(curve: &Curve, x: f32) -> f32 {
    let (Some(first), Some(last)) = (curve.points.first(), curve.points.last()) else {
        return 0.0;
    };
    if x <= first.x {
        return first.y;
    }
    for pair in curve.points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if x > b.x {
            continue;
        }
        let p0 = [a.x, a.y];
        let p1 = [
            a.x + a.direction[0] * a.length,
            a.y + a.direction[1] * a.length,
        ];
        let p2 = [
            b.x - b.direction[0] * b.length,
            b.y - b.direction[1] * b.length,
        ];
        let p3 = [b.x, b.y];
        // A long handle can bend x backwards, so walk the segment and take the
        // first stretch that covers `x`.
        let mut from = p0;
        for step in 1..=BEZIER_STEPS {
            let t = step as f32 / BEZIER_STEPS as f32;
            let s = 1.0 - t;
            let weights = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            let at = |axis: usize| {
                weights[0] * p0[axis]
                    + weights[1] * p1[axis]
                    + weights[2] * p2[axis]
                    + weights[3] * p3[axis]
            };
            let to = [at(0), at(1)];
            if (from[0]..=to[0]).contains(&x) || (to[0]..=from[0]).contains(&x) {
                let span = to[0] - from[0];
                let along = if span == 0.0 {
                    1.0
                } else {
                    (x - from[0]) / span
                };
                return from[1] + (to[1] - from[1]) * along;
            }
            from = to;
        }
        return b.y;
    }
    last.y
}

/// The rival to [`curve_shape`]: points are position and value, joined by
/// straight lines.
fn linear_shape(curve: &Curve, x: f32) -> f32 {
    let (Some(first), Some(last)) = (curve.points.first(), curve.points.last()) else {
        return 0.0;
    };
    if x <= first.x {
        return first.y;
    }
    curve
        .points
        .windows(2)
        .find(|pair| x <= pair[1].x)
        .map_or(last.y, |pair| {
            let (a, b) = (pair[0], pair[1]);
            let span = b.x - a.x;
            if span > 0.0 {
                a.y + (b.y - a.y) * ((x - a.x) / span)
            } else {
                b.y
            }
        })
}

/// What a curve's header `a b c` means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Header {
    /// `a` is the value where the shape is 0 and `b` where it is 1.
    Range,
    /// `a` is a base and `b` a scale on the shape.
    BaseAndScale,
}

/// What the header's `c` means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spread {
    Added,
    /// A share of the value.
    Share,
}

/// How a curve runs between its points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Points {
    Bezier,
    Linear,
}

/// Where a child's curves are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    /// Its place within the parent's generation range, from 0 to 1.
    InRange,
    /// Its place along the whole parent.
    OnParent,
}

/// What tag 6012 counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    /// A level's total, shared among the parents by length.
    LevelTotal,
    /// The children of each parent.
    PerParent,
    /// Children per parent length, the length taken as a share of the size.
    PerParentLength,
}

/// Which way a positive gravity value turns a branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pull {
    Up,
    Down,
}

/// What the placement distance in the leaf block (6004) does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeafOffset {
    /// It moves a card out from its branch.
    Outward,
    /// It is not applied: cards sit on their branch.
    None,
}

/// Which branches the leaf count is shared among.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carriers {
    /// Those of the last branch level.
    LastLevel,
    /// Every branch above the trunk with no branch of its own.
    Childless,
    /// Every branch above the trunk.
    EveryBranch,
}

/// The readings in use and the generator's own constants: everything about a
/// tree that no file settles. Each constant is a **choice**. How each default
/// was chosen is in `docs/readings.md`; apart from that, the generator reads
/// nothing from a reference image (TREE-GEN-022).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choices {
    pub header: Header,
    pub spread: Spread,
    pub points: Points,
    pub position: Position,
    pub count: Count,
    pub gravity: Pull,
    pub leaf_offset: LeafOffset,
    pub carriers: Carriers,
    /// World units per unit of the definition's size (#7459).
    pub world_scale: f32,
    /// Degrees a branch turns over its whole length for a gravity value of 1.
    pub gravity_degrees: f32,
    /// Degrees of random turn per unit of the disturbance value, for a branch
    /// of one turn; shared as 1/√turns.
    pub disturbance_degrees: f32,
    /// Largest random shift of a child's direction around its parent, either
    /// way, on top of the golden-angle sequence.
    pub azimuth_jitter_degrees: f32,
}

impl Choices {
    /// The values the generator was first built with, before any was compared
    /// with a reference image: where the search of `recon/fit.rs` starts.
    pub const FIRST_BUILT: Self = Self {
        header: Header::Range,
        spread: Spread::Added,
        points: Points::Bezier,
        position: Position::InRange,
        count: Count::LevelTotal,
        gravity: Pull::Up,
        leaf_offset: LeafOffset::Outward,
        carriers: Carriers::LastLevel,
        world_scale: 1.0,
        gravity_degrees: 90.0,
        disturbance_degrees: 1.0,
        azimuth_jitter_degrees: 20.0,
    };

    /// [`Choices::FIRST_BUILT`] with what the owner chose in place of the
    /// first value: where the search of `recon/fit.rs` starts. The search
    /// moves neither of these, nor the disturbance turn.
    pub const SEARCH_START: Self = Self {
        // Chosen by eye 2026-12-07 from the white pine, white oak and shrub
        // sheets, all tuning-set: with leaves on the last level only, the
        // pine's crown was bare down one side. The search's measure does not
        // prefer this rule.
        carriers: Carriers::Childless,
        // Half the first value, which the search had adopted. Once twigs
        // were shared differently it ended at 90° with a 2° disturbance turn
        // instead, barely closer and with fewer seeds within the ground
        // limit of that day, and the owner kept this and the 1° (2026-12-07).
        gravity_degrees: 45.0,
        ..Self::FIRST_BUILT
    };
}

/// The defaults that moved from [`Choices::FIRST_BUILT`], all chosen on the
/// tuning set: two by the owner ([`Choices::SEARCH_START`]) and the world
/// scale by the search of `recon/fit.rs`; its report, with every rival tried,
/// is `docs/readings.md`.
impl Default for Choices {
    fn default() -> Self {
        Self {
            // The fitted scale, 9.97, to the nearest whole number.
            world_scale: 10.0,
            ..Self::SEARCH_START
        }
    }
}

impl Choices {
    /// The value of a curve at `x`, with a `spread` in −1 to 1. With the
    /// default readings and header `a b c`, it is
    /// `a + (b − a)·shape(x) + c·spread`.
    pub(super) fn value(&self, curve: &Curve, x: f32, spread: f32) -> f32 {
        let [a, b, c] = curve.header;
        let shape = match self.points {
            Points::Bezier => curve_shape(curve, x),
            Points::Linear => linear_shape(curve, x),
        };
        let mean = match self.header {
            Header::Range => a + (b - a) * shape,
            Header::BaseAndScale => a + b * shape,
        };
        match self.spread {
            Spread::Added => mean + c * spread,
            Spread::Share => mean * (1.0 + c * spread),
        }
    }

    /// How many children each of `parents` gets for a stored count. `unit` is
    /// the tree's size in world units.
    pub(super) fn shares<'a>(
        &self,
        count: f32,
        parents: impl Iterator<Item = &'a Branch>,
        unit: f32,
    ) -> Vec<usize> {
        let (lengths, headings): (Vec<f32>, Vec<Vec2>) =
            parents.map(|b| (b.length, b.heading())).unzip();
        self.shares_of(count, &lengths, &headings, unit)
    }

    /// [`Choices::shares`] from the parents' lengths and headings.
    fn shares_of(&self, count: f32, lengths: &[f32], headings: &[Vec2], unit: f32) -> Vec<usize> {
        let whole = |value: f32| value.max(0.0).round() as usize;
        match self.count {
            Count::LevelTotal => apportion(whole(count), lengths, headings),
            Count::PerParent => vec![whole(count); lengths.len()],
            Count::PerParentLength => lengths
                .iter()
                .map(|length| whole(count * length / unit))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curve::parse_curve;

    fn curve(text: &str) -> Curve {
        parse_curve(text).expect("curve")
    }

    #[test]
    fn a_straight_curve_reads_linearly_and_holds_flat_outside() {
        // Handles along the chord make the Bézier a straight line.
        let line =
            curve("BezierSpline 0 1 0 { 2 0 0 0.707107 0.707107 0.2 1 1 0.707107 0.707107 0.2 }");
        for x in [0.0, 0.25, 0.5, 0.75, 1.0] {
            assert!((curve_shape(&line, x) - x).abs() < 1e-3, "{x}");
            assert!((linear_shape(&line, x) - x).abs() < 1e-6, "{x}");
        }
        assert_eq!(curve_shape(&line, -1.0), 0.0);
        assert_eq!(curve_shape(&line, 2.0), 1.0);
    }

    #[test]
    fn the_header_scales_the_shape_and_adds_the_spread() {
        let falling = curve("BezierSpline 10 30 4 { 2 0 1 1 0 0.1 1 0 1 0 0.1 }");
        let read = Choices::default();
        assert_eq!(read.value(&falling, 0.0, 0.0), 30.0);
        assert_eq!(read.value(&falling, 1.0, 0.0), 10.0);
        assert_eq!(read.value(&falling, 1.0, -1.0), 6.0);
        assert_eq!(read.value(&falling, 1.0, 0.5), 12.0);
    }

    #[test]
    fn each_rival_reading_gives_its_own_value() {
        // Header 10 30 0.5, from shape 1 down to 0 with long flat handles.
        let falling = curve("BezierSpline 10 30 0.5 { 2 0 1 1 0 0.4 1 0 1 0 0.4 }");
        let read = Choices::default();
        let scaled = Choices {
            header: Header::BaseAndScale,
            ..read
        };
        assert_eq!(scaled.value(&falling, 0.0, 0.0), 40.0);
        assert_eq!(scaled.value(&falling, 1.0, 0.0), 10.0);
        let share = Choices {
            spread: Spread::Share,
            ..read
        };
        assert_eq!(share.value(&falling, 1.0, 1.0), 15.0);
        assert_eq!(share.value(&falling, 0.0, -1.0), 15.0);
        let linear = Choices {
            points: Points::Linear,
            ..read
        };
        assert_eq!(linear.value(&falling, 0.25, 0.0), 25.0);
        assert!(read.value(&falling, 0.25, 0.0) > 26.0);
    }

    #[test]
    fn each_count_reading_shares_children_its_own_way() {
        let read = |count| Choices {
            count,
            ..Choices::default()
        };
        let shares =
            |count, total| read(count).shares_of(total, &[10.0, 30.0], &[Vec2::X, Vec2::Y], 20.0);
        assert_eq!(shares(Count::LevelTotal, 8.0), [2, 6]);
        assert_eq!(shares(Count::PerParent, 8.0), [8, 8]);
        assert_eq!(shares(Count::PerParentLength, 8.0), [4, 12]);
        assert_eq!(shares(Count::PerParent, -3.0), [0, 0]);
    }

    #[test]
    fn handles_that_turn_x_backwards_still_give_a_finite_value() {
        let looping = curve("BezierSpline 0 1 0 { 2 0 0 1 0 3 1 1 1 0 3 }");
        for i in 0..=50 {
            assert!(curve_shape(&looping, i as f32 / 50.0).is_finite());
        }
    }
}
