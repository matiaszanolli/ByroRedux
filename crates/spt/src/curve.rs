//! Curve text: `BezierSpline a b c { n  <n points of five values> }`
//! (TREE-DEC-004).
//!
//! Every curve in the 159 vanilla files parses, with point `x` running from 0
//! to 1 without decreasing. What the three header numbers mean, and that the
//! last three point values are a direction and a handle length, are readings
//! no check settles (#7460).

/// The tags whose strings are curves.
pub const CURVE_TAGS: [u32; 10] = [6000, 6001, 6002, 6003, 6004, 6005, 6006, 6007, 6017, 13005];

/// One control point. The last three values read as a direction and a handle
/// length because the first two of them form a unit vector across the corpus.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurvePoint {
    pub x: f32,
    pub y: f32,
    pub direction: [f32; 2],
    pub length: f32,
}

/// A parsed curve string.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    /// The three header numbers, meaning unverified.
    pub header: [f32; 3],
    pub points: Vec<CurvePoint>,
}

/// Parse a curve string, rejecting anything outside the grammar and any
/// number that is not finite.
pub fn parse_curve(text: &str) -> Option<Curve> {
    let mut tokens = text.split_ascii_whitespace();
    if tokens.next()? != "BezierSpline" {
        return None;
    }
    let number = |t: Option<&str>| t?.parse::<f32>().ok().filter(|v| v.is_finite());
    let header = [
        number(tokens.next())?,
        number(tokens.next())?,
        number(tokens.next())?,
    ];
    if tokens.next()? != "{" {
        return None;
    }
    let count: usize = tokens.next()?.parse().ok()?;
    // Not preallocated: `count` is untrusted, and the loop ends at the first
    // missing number.
    let mut points = Vec::new();
    for _ in 0..count {
        let mut v = [0.0f32; 5];
        for slot in &mut v {
            *slot = number(tokens.next())?;
        }
        points.push(CurvePoint {
            x: v[0],
            y: v[1],
            direction: [v[2], v[3]],
            length: v[4],
        });
    }
    (tokens.next()? == "}" && tokens.next().is_none()).then_some(Curve { header, points })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_grammar_is_strict() {
        let text = "BezierSpline 0.5\t0.5\t0.15\n{\n\n\t2\n\t0 1 1 0 0.1\n\t1 0 0 -1 0.2\n\n}\n";
        let curve = parse_curve(text).expect("parses");
        assert_eq!(curve.header, [0.5, 0.5, 0.15]);
        assert_eq!(curve.points.len(), 2);
        assert_eq!(curve.points[1].direction, [0.0, -1.0]);
        for bad in [
            "BezierSpline 0 1 0 { 2 0 1 1 0 0.1 }",
            "BezierSpline 0 1 0 { 1 0 1 1 0 0.1 } extra",
            "BezierSpline 0 1 NaN { 0 }",
            "BezierSpline 0 1 0 { 18446744073709551615 }",
            "Spline 0 1 0 { 0 }",
        ] {
            assert_eq!(parse_curve(bad), None, "{bad}");
        }
    }
}
