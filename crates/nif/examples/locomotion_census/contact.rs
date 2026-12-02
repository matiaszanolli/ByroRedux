//! When a leg is planted, from where its bones are over a clip.
//!
//! This is the census's own rule, for settling what the authored labels mean. It shares nothing
//! with any runtime record (MOT-DATA-007 asks the same independence of the reference windows).

/// A leg counts as low when one of its contact bones is within this share of the leg's lift range
/// above that bone's lowest point in the clip.
pub const LOW_SHARE: f32 = 0.2;
/// A low contact bone is still when its ground speed is below this share of the gait speed.
pub const STILL_SHARE: f32 = 0.35;
/// A plant, and the swing before it, must each last this many samples.
pub const MIN_RUN: usize = 3;

/// One contact bone's trace, sampled evenly.
#[derive(Debug, Clone)]
pub struct Trace {
    pub height: Vec<f32>,
    /// Ground speed in the world, in game units a second; `None` when the clip has no
    /// displacement source, so a planted foot cannot be told apart by standing still.
    pub speed: Option<Vec<f32>>,
}

/// How far a bone's height swings over the clip.
fn range(values: &[f32]) -> f32 {
    let low = values.iter().copied().fold(f32::INFINITY, f32::min);
    let high = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    (high - low).max(0.0)
}

/// Whether the leg is planted at each sample: low, and still too when `gait_speed` is known.
pub fn planted(leg: &[Trace], gait_speed: Option<f32>) -> Option<Vec<bool>> {
    let widest = leg.iter().map(|t| range(&t.height)).fold(0.0, f32::max);
    let samples = leg.first()?.height.len();
    if widest <= 0.5 || samples == 0 {
        return None;
    }
    let floors: Vec<f32> = leg
        .iter()
        .map(|t| t.height.iter().copied().fold(f32::INFINITY, f32::min))
        .collect();
    Some(
        (0..samples)
            .map(|i| {
                leg.iter().zip(&floors).any(|(trace, floor)| {
                    let low = trace.height[i] - floor <= LOW_SHARE * widest;
                    let still = match (gait_speed, &trace.speed) {
                        (Some(gait), Some(speed)) => speed[i] <= STILL_SHARE * gait,
                        _ => true,
                    };
                    low && still
                })
            })
            .collect(),
    )
}

/// Flip runs shorter than `MIN_RUN` in a looping signal, so a one-sample flicker is no step.
fn smooth(signal: &[bool]) -> Vec<bool> {
    let n = signal.len();
    let mut out = signal.to_vec();
    // First fill short swings, then drop short plants.
    for value in [false, true] {
        let Some(start) = (0..n).find(|&i| out[i] != value) else {
            continue;
        };
        let mut i = 0;
        while i < n {
            let at = (start + i) % n;
            if out[at] != value {
                i += 1;
                continue;
            }
            let mut length = 1;
            while i + length < n && out[(start + i + length) % n] == value {
                length += 1;
            }
            if length < MIN_RUN {
                for k in 0..length {
                    out[(start + i + k) % n] = !value;
                }
            }
            i += length;
        }
    }
    out
}

/// The samples at which a looping leg goes from swinging to planted.
pub fn touchdowns(signal: &[bool]) -> Vec<usize> {
    let signal = smooth(signal);
    touchdown_samples(&signal).collect()
}

fn touchdown_samples(signal: &[bool]) -> impl Iterator<Item = usize> {
    let n = signal.len();
    (0..n).filter(move |&i| signal[i] && !signal[(i + n - 1) % n])
}

/// Half-open plant windows in a looping clip. When lift-off precedes touchdown, the
/// window crosses the loop seam. A signal without a touchdown has no measured window.
pub fn plant_windows(signal: &[bool]) -> Vec<(usize, usize)> {
    let signal = smooth(signal);
    let n = signal.len();
    touchdown_samples(&signal)
        .filter_map(|start| {
            (1..n)
                .map(|distance| (start + distance) % n)
                .find(|&at| !signal[at])
                .map(|end| (start, end))
        })
        .collect()
}

/// `label - touchdown` for the touchdown nearest a labelled time in a loop of `duration`
/// seconds: positive when the label comes after the foot is down.
pub fn nearest_offset(label: f32, touchdowns: &[f32], duration: f32) -> Option<f32> {
    touchdowns
        .iter()
        .map(|&down| {
            let mut offset = (label - down) % duration;
            if offset > duration * 0.5 {
                offset -= duration;
            } else if offset < -duration * 0.5 {
                offset += duration;
            }
            offset
        })
        .min_by(|a, b| a.abs().total_cmp(&b.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic ankle over 20 samples: down for samples 5..=12, otherwise lifted 10 units.
    fn ankle(speed: Option<Vec<f32>>) -> Trace {
        let height = (0..20)
            .map(|i| if (5..=12).contains(&i) { 7.0 } else { 17.0 })
            .collect();
        Trace { height, speed }
    }

    #[test]
    fn a_leg_touches_down_where_the_trace_does() {
        let down = planted(&[ankle(None)], None).unwrap();
        assert_eq!(touchdowns(&down), [5]);
        assert_eq!(plant_windows(&down), [(5, 13)]);
    }

    #[test]
    fn a_low_but_moving_toe_is_not_a_plant_when_the_speed_is_known() {
        // The ankle is up throughout the swing; the toe skims the ground at sample 17, moving.
        let mut toe = ankle(None);
        toe.height[16..19].fill(7.0);
        let mut speed = vec![200.0; 20];
        speed[5..=12].fill(0.0);
        toe.speed = Some(speed);
        assert_eq!(
            touchdowns(&planted(&[toe.clone()], Some(100.0)).unwrap()),
            [5]
        );
        assert_eq!(touchdowns(&planted(&[toe], None).unwrap()), [5, 16]);
    }

    #[test]
    fn short_flickers_are_not_steps_and_a_still_leg_has_none() {
        let mut signal = vec![false; 20];
        signal[2] = true;
        signal[8..16].fill(true);
        signal[11] = false;
        assert_eq!(touchdowns(&signal), [8]);
        let still = Trace {
            height: vec![7.0; 20],
            speed: None,
        };
        assert!(planted(&[still], None).is_none());
    }

    #[test]
    fn a_plant_across_the_loop_seam_touches_down_once() {
        let mut signal = vec![false; 20];
        signal[17..20].fill(true);
        signal[0..4].fill(true);
        assert_eq!(touchdowns(&signal), [17]);
        assert_eq!(plant_windows(&signal), [(17, 4)]);
    }

    #[test]
    fn a_plant_window_needs_a_touchdown_and_a_lift_off() {
        assert!(plant_windows(&[]).is_empty());
        assert!(plant_windows(&[false; 20]).is_empty());
        assert!(plant_windows(&[true; 20]).is_empty());
    }

    #[test]
    fn offsets_wrap_round_the_loop() {
        let offset = nearest_offset(0.05, &[0.95], 1.0).unwrap();
        assert!((offset - 0.1).abs() < 1e-6, "{offset}");
        assert!(nearest_offset(0.5, &[], 1.0).is_none());
    }
}
