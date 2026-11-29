//! What the generator takes the curves to mean, and the constants it needs
//! that no file holds.
//!
//! Everything here is a **reading** or a **choice**
//! (`docs/engine/exal-trees.md` §8), not a verified fact. #7460 settles the
//! readings by the TREE-VER-010 fit test; until then they are kept in one
//! place so a rival can be run against them.

use crate::curve::Curve;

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

/// The value of a curve at `x`: `a + (b − a)·shape(x) + c·spread`, for header
/// `a b c` and a `spread` in −1 to 1 (**reading**).
pub(super) fn curve_value(curve: &Curve, x: f32, spread: f32) -> f32 {
    let [a, b, c] = curve.header;
    a + (b - a) * curve_shape(curve, x) + c * spread
}

/// The generator's own constants. Each is a **choice**: no file holds it. None
/// was tuned, and no reference image was read to pick one (TREE-GEN-022).
/// Tuning them on the tuning set is later work, listed here with how each was
/// then chosen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choices {
    /// World units per unit of the definition's size. Chosen as 1 pending the
    /// world-height question (#7459).
    pub world_scale: f32,
    /// Degrees a branch turns over its whole length for a gravity value of 1.
    /// Chosen as a quarter turn: level to upright.
    pub gravity_degrees: f32,
    /// Degrees of random turn per unit of the disturbance value, for a branch
    /// of one turn; shared as 1/√turns. Chosen as 1: the value read as
    /// degrees.
    pub disturbance_degrees: f32,
    /// Largest random shift of a child's direction around its parent, either
    /// way, on top of the golden-angle sequence.
    pub azimuth_jitter_degrees: f32,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            world_scale: 1.0,
            gravity_degrees: 90.0,
            disturbance_degrees: 1.0,
            azimuth_jitter_degrees: 20.0,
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
        }
        assert_eq!(curve_shape(&line, -1.0), 0.0);
        assert_eq!(curve_shape(&line, 2.0), 1.0);
    }

    #[test]
    fn the_header_scales_the_shape_and_adds_the_spread() {
        let falling = curve("BezierSpline 10 30 4 { 2 0 1 1 0 0.1 1 0 1 0 0.1 }");
        assert_eq!(curve_value(&falling, 0.0, 0.0), 30.0);
        assert_eq!(curve_value(&falling, 1.0, 0.0), 10.0);
        assert_eq!(curve_value(&falling, 1.0, -1.0), 6.0);
        assert_eq!(curve_value(&falling, 1.0, 0.5), 12.0);
    }

    #[test]
    fn handles_that_turn_x_backwards_still_give_a_finite_value() {
        let looping = curve("BezierSpline 0 1 0 { 2 0 0 1 0 3 1 1 1 0 3 }");
        for i in 0..=50 {
            assert!(curve_shape(&looping, i as f32 / 50.0).is_finite());
        }
    }
}
