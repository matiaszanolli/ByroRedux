//! How far each water layer has drifted (#7563).
//!
//! [`WaterMaterial::wave_scrolls`] gives a layer's velocity *now*. That
//! velocity follows the live wind, which gusts every few seconds and changes
//! with the weather, so `velocity × session time` is not a position: its rate
//! of change is `velocity + t · d(velocity)/dt`, and the second term grows
//! with uptime until the pattern slews back and forth far faster than any
//! wind. Where the pattern *is* has to be the integral of the velocity.
//!
//! The wind-dependent part of every layer's velocity is a linear combination
//! of four wind quantities, so the host integrates those four
//! ([`WaterDriftClock`]) and each plane combines the totals with its own
//! authored scroll, UV scale and layer weights
//! ([`WaterMaterial::wave_offsets`]). The totals are shared, not kept per
//! plane: two planes of one water type, including one streamed in later, get
//! the same offset, so the pattern stays continuous across their border.
//!
//! The vertex ripple's *phase* is not integrable this way (its rate is a
//! clamped vector length), so its rate comes from the plane's own motion with
//! no wind ([`WaterMaterial::ripple_scroll_speeds`]). Wind still drives the
//! ripple and swell heights and the pattern drift.

use super::{
    weather_wind, WaterKind, WaterMaterial, WATER_CALM_DRIFT_MAX_BU_PER_S,
    WATER_CALM_DRIFT_MIN_BU_PER_S, WATER_CALM_DRIFT_WEIGHT_B, WATER_CALM_DRIFT_WEIGHT_C,
    WATER_FLOWMAP_SCALE_MAX, WATER_FLOWMAP_SCALE_MIN, WATER_SCROLL_ANGULAR_RATE_MAX,
    WATER_WAVE_FALLBACK_DIR_A, WATER_WAVE_FALLBACK_DIR_B, WATER_WEATHER_SCROLL_WEIGHT_B,
    WATER_WEATHER_SCROLL_WEIGHT_C,
};
use crate::ecs::resource::Resource;

/// What the wind has done to one damping class since the clock started.
/// "Strength" is the 0..1 share of `MAX_WIND_SPEED` that
/// [`WaterMaterial::wave_scrolls`] decodes from a weather scroll.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WaterWindTravel {
    /// ∫ strength dt, seconds.
    strength: f64,
    /// ∫ strength · heading dt.
    along: [f64; 2],
    /// ∫ heading dt over the time the wind had a heading.
    heading: [f64; 2],
    /// Seconds with no heading (dead calm).
    calm: f64,
}

impl WaterWindTravel {
    fn add(&mut self, weather_scroll: [f32; 2], dt: f64) {
        let (wind, heading) = weather_wind(weather_scroll);
        let wind = f64::from(wind);
        self.strength += wind * dt;
        match heading {
            Some(heading) => {
                for axis in 0..2 {
                    self.along[axis] += wind * f64::from(heading[axis]) * dt;
                    self.heading[axis] += f64::from(heading[axis]) * dt;
                }
            }
            None => self.calm += dt,
        }
    }
}

/// The host-side integral of the weather wind's effect on water. Advanced once
/// a frame by the water upload, from the same weather scroll it hands
/// [`WaterMaterial::wave_scrolls`].
///
/// Session presentation state, like the cloud deck's drift: not saved.
#[derive(Debug, Clone, Copy, Default)]
pub struct WaterDriftClock {
    last_secs: Option<f32>,
    calm_kinds: WaterWindTravel,
    flowing_kinds: WaterWindTravel,
}

impl Resource for WaterDriftClock {}

impl WaterDriftClock {
    /// Accumulate from the previous call to `time_secs` under
    /// `weather_scroll`, the **undamped** scroll in force now (each kind's
    /// damping is applied here). The first call only records the time, and
    /// time that has not advanced adds nothing.
    pub fn advance_to(&mut self, time_secs: f32, weather_scroll: [f32; 2]) {
        if !time_secs.is_finite() {
            return;
        }
        if let Some(last) = self.last_secs {
            let dt = f64::from(time_secs) - f64::from(last);
            if dt <= 0.0 {
                return;
            }
            self.calm_kinds
                .add(WaterKind::Calm.weather_scroll_for(weather_scroll), dt);
            self.flowing_kinds
                .add(WaterKind::River.weather_scroll_for(weather_scroll), dt);
        }
        self.last_secs = Some(time_secs);
    }

    /// The totals a surface of `kind` drifts by.
    pub fn travel(&self, kind: WaterKind) -> &WaterWindTravel {
        if kind.is_flowing() {
            &self.flowing_kinds
        } else {
            &self.calm_kinds
        }
    }
}

/// Where the three normal layers have drifted to, in each layer's UV units.
/// `water.frag` samples a layer at `uv - offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterWaveOffsets {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub c: [f32; 2],
}

/// `∫₀ᵗ R(rate·s) · v ds`: a constant vector turning at `rate` rad/s.
fn rotating_integral(v: [f64; 2], rate: f64, t: f64) -> [f64; 2] {
    if rate.abs() < 1.0e-6 {
        return [v[0] * t, v[1] * t];
    }
    let (sin, cos) = (rate * t).sin_cos();
    [
        (v[0] * sin + v[1] * (cos - 1.0)) / rate,
        (v[1] * sin - v[0] * (cos - 1.0)) / rate,
    ]
}

fn unit(v: [f32; 2]) -> Option<[f64; 2]> {
    let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
    (len.is_finite() && len > 1.0e-6).then(|| [f64::from(v[0] / len), f64::from(v[1] / len)])
}

impl WaterMaterial {
    /// The integral of [`Self::wave_scrolls`] from the start of the session to
    /// `time_secs`: where each layer's pattern is. `clock` holds what the wind
    /// has done over that time; `kind` picks its damping class.
    ///
    /// Waterfall sheets run straight down (+V) at the plane's own wind-free
    /// speed: their UV has no horizontal axis the wind could push along.
    ///
    /// One approximation, for NAM1 angular velocity on wind-driven water with
    /// an authored heading (zero on every vanilla record): the dead-calm drift
    /// turns with the heading, the wind's extra drift does not. Turning an
    /// accumulated distance would bring the growing-with-uptime slew back.
    pub fn wave_offsets(
        &self,
        kind: WaterKind,
        clock: &WaterDriftClock,
        time_secs: f32,
    ) -> WaterWaveOffsets {
        let t = if time_secs.is_finite() {
            f64::from(time_secs)
        } else {
            0.0
        };
        if kind == WaterKind::Waterfall {
            let own = self.wave_scrolls([0.0, 0.0], 0.0);
            let down = |v: [f32; 2]| [0.0, (f64::from(v[0].hypot(v[1])) * t) as f32];
            return WaterWaveOffsets {
                a: down(own.a),
                b: down(own.b),
                c: down(own.c),
            };
        }
        let travel = clock.travel(kind);
        let angular_rate = if self.angular_velocity.is_finite() {
            f64::from(self.angular_velocity.clamp(
                -WATER_SCROLL_ANGULAR_RATE_MAX,
                WATER_SCROLL_ANGULAR_RATE_MAX,
            ))
        } else {
            0.0
        };
        let min = f64::from(WATER_CALM_DRIFT_MIN_BU_PER_S);
        let span = f64::from(WATER_CALM_DRIFT_MAX_BU_PER_S) - min;
        let finish = |v: [f64; 2]| [v[0] as f32, v[1] as f32];

        if self.wind_driven {
            let layer = |scroll: [f32; 2], uv_scale: f32, weight: f32, fallback: [f32; 2]| {
                let uv_per_bu = f64::from(weight) * f64::from(uv_scale.abs());
                let distance = match unit(scroll) {
                    Some(own) => {
                        let calm = rotating_integral(own, angular_rate, t);
                        [
                            calm[0] * min + own[0] * span * travel.strength,
                            calm[1] * min + own[1] * span * travel.strength,
                        ]
                    }
                    None => {
                        let still = unit(fallback).unwrap_or([1.0, 0.0]);
                        [0, 1].map(|axis| {
                            min * (travel.heading[axis] + still[axis] * travel.calm)
                                + span * travel.along[axis]
                        })
                    }
                };
                finish([distance[0] * uv_per_bu, distance[1] * uv_per_bu])
            };
            return WaterWaveOffsets {
                a: layer(self.scroll_a, self.uv_scale_a, 1.0, WATER_WAVE_FALLBACK_DIR_A),
                b: layer(
                    self.scroll_b,
                    self.uv_scale_b,
                    WATER_CALM_DRIFT_WEIGHT_B,
                    WATER_WAVE_FALLBACK_DIR_B,
                ),
                c: layer(
                    self.scroll_c,
                    self.uv_scale_c,
                    WATER_CALM_DRIFT_WEIGHT_C,
                    WATER_WAVE_FALLBACK_DIR_A,
                ),
            };
        }

        let flowmap_scale = if self.flowmap_scale.is_finite() && self.flowmap_scale > 0.0 {
            self.flowmap_scale
                .clamp(WATER_FLOWMAP_SCALE_MIN, WATER_FLOWMAP_SCALE_MAX)
        } else {
            1.0
        };
        let layer = |scroll: [f32; 2], uv_scale: f32, weather_weight: f32| {
            let own = rotating_integral(
                [
                    f64::from(scroll[0] * flowmap_scale),
                    f64::from(scroll[1] * flowmap_scale),
                ],
                angular_rate,
                t,
            );
            let pushed = span * f64::from(weather_weight) * f64::from(uv_scale.abs());
            finish([0, 1].map(|axis| own[axis] + pushed * travel.along[axis]))
        };
        WaterWaveOffsets {
            a: layer(self.scroll_a, self.uv_scale_a, 1.0),
            b: layer(self.scroll_b, self.uv_scale_b, WATER_WEATHER_SCROLL_WEIGHT_B),
            c: layer(self.scroll_c, self.uv_scale_c, WATER_WEATHER_SCROLL_WEIGHT_C),
        }
    }

    /// The UV/s speeds of layers A and B with no wind: what the vertex
    /// ripple's rate is taken from, by `water.vert` and the CPU crest sampler
    /// alike. Constant for a material, because the ripple phase is that rate
    /// times the session time.
    pub fn ripple_scroll_speeds(&self) -> [f32; 2] {
        let own = self.wave_scrolls([0.0, 0.0], 0.0);
        [own.a[0].hypot(own.a[1]), own.b[0].hypot(own.b[1])]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecs::components::groundcover::MAX_WIND_SPEED;
    use crate::ecs::components::water::WEATHER_SCROLL_PER_BU_PER_S;

    /// A gusting wind as `weather_wave_adjustment` builds it: byte-25-sized
    /// mean, ±30 %, 0.19 Hz.
    fn gusting(time: f32) -> [f32; 2] {
        let speed = 0.098 * MAX_WIND_SPEED
            * (1.0 + 0.3 * (time * 0.19 * std::f32::consts::TAU).sin());
        [0.6 * speed * WEATHER_SCROLL_PER_BU_PER_S, 0.8 * speed * WEATHER_SCROLL_PER_BU_PER_S]
    }

    /// The materials covering every arm: wind-driven with and without an
    /// authored heading, authored water, and NAM1 turning on authored water.
    fn materials() -> Vec<(&'static str, WaterKind, WaterMaterial)> {
        let scale = 1.0 / 256.0;
        let base = WaterMaterial {
            scroll_a: [0.03, 0.01],
            scroll_b: [-0.01, 0.02],
            scroll_c: [0.0, 0.015],
            uv_scale_a: scale,
            uv_scale_b: scale,
            uv_scale_c: scale,
            ..WaterMaterial::default()
        };
        vec![
            ("lake", WaterKind::Calm, WaterMaterial { wind_driven: true, ..base }),
            (
                "lake with no authored heading",
                WaterKind::Calm,
                WaterMaterial {
                    wind_driven: true,
                    scroll_a: [0.0; 2],
                    scroll_b: [0.0; 2],
                    scroll_c: [0.0; 2],
                    ..base
                },
            ),
            ("river", WaterKind::River, WaterMaterial { wind_driven: false, ..base }),
            (
                "turning pool",
                WaterKind::Calm,
                WaterMaterial { wind_driven: false, angular_velocity: 0.2, ..base },
            ),
        ]
    }

    /// Late in a session, under a gusting wind, each layer moves at the
    /// velocity in force, however long the session has run. `velocity ×
    /// time` fails this by about `time · d(velocity)/dt`.
    #[test]
    fn a_layer_moves_at_the_current_velocity_however_long_the_session_runs() {
        const STEP: f32 = 1.0 / 64.0;
        for start in [0.0_f32, 600.0, 3600.0] {
            for (name, kind, material) in materials() {
                let mut clock = WaterDriftClock::default();
                clock.advance_to(0.0, gusting(0.0));
                clock.advance_to(start, gusting(start));
                let mut time = start;
                // Offsets are large by now; difference them over 16 frames so
                // f32 rounding does not swamp one frame's travel.
                for _ in 0..4 {
                    let before = material.wave_offsets(kind, &clock, time);
                    let mut expected = [[0.0_f64; 2]; 3];
                    for _ in 0..16 {
                        time += STEP;
                        let scroll = gusting(time);
                        clock.advance_to(time, scroll);
                        let velocity = material.wave_scrolls(kind.weather_scroll_for(scroll), time);
                        for (sum, v) in expected.iter_mut().zip([velocity.a, velocity.b, velocity.c]) {
                            sum[0] += f64::from(v[0]) * f64::from(STEP);
                            sum[1] += f64::from(v[1]) * f64::from(STEP);
                        }
                    }
                    let after = material.wave_offsets(kind, &clock, time);
                    let moved = [(before.a, after.a), (before.b, after.b), (before.c, after.c)];
                    for (layer, ((from, to), want)) in moved.into_iter().zip(expected).enumerate() {
                        // Judged against the layer's whole movement: an axis
                        // crossing zero under rotation carries the same
                        // sampling error as the other one.
                        let travelled = want[0].hypot(want[1]);
                        for axis in 0..2 {
                            let got = f64::from(to[axis] - from[axis]);
                            // f32 offsets quantise to about 1e-7 of their size.
                            let rounding = 4.0e-7 * f64::from(to[axis].abs()) + 2.0e-6;
                            assert!(
                                (got - want[axis]).abs() <= rounding + 0.04 * travelled,
                                "{name} at {start} s, layer {layer} axis {axis}: moved {got}, velocity says {}",
                                want[axis]
                            );
                        }
                    }
                }
            }
        }
    }

    /// A change of wind late in a session moves nothing by itself: it only
    /// changes the speed from then on.
    #[test]
    fn a_wind_change_does_not_jump_the_pattern() {
        let (_, kind, material) = materials().remove(0);
        let calm = [0.01, 0.0];
        let gale = [0.3, 0.0];
        let mut clock = WaterDriftClock::default();
        clock.advance_to(0.0, calm);
        clock.advance_to(3600.0, calm);
        let before = material.wave_offsets(kind, &clock, 3600.0);
        // One 1/64 s frame later.
        let later = 3600.0_f32 + 1.0 / 64.0;
        clock.advance_to(later, gale);
        let after = material.wave_offsets(kind, &clock, later);
        let velocity = material.wave_scrolls(gale, 0.0);
        let step = (after.a[0] - before.a[0]).hypot(after.a[1] - before.a[1]);
        assert!(step <= 2.0 * velocity.a[0].hypot(velocity.a[1]) / 64.0 + 1.0e-5, "{step}");
    }

    #[test]
    fn the_clock_records_its_first_time_and_ignores_a_stalled_one() {
        let mut clock = WaterDriftClock::default();
        clock.advance_to(100.0, [0.3, 0.0]);
        assert_eq!(*clock.travel(WaterKind::Calm), WaterWindTravel::default());
        clock.advance_to(100.0, [0.3, 0.0]);
        clock.advance_to(99.0, [0.3, 0.0]);
        clock.advance_to(f32::NAN, [0.3, 0.0]);
        assert_eq!(*clock.travel(WaterKind::Calm), WaterWindTravel::default());
        clock.advance_to(102.0, [0.3, 0.0]);
        // Flowing kinds take the damped wind.
        let calm = clock.travel(WaterKind::Calm).strength;
        let river = clock.travel(WaterKind::River).strength;
        let damping = f64::from(WaterKind::FLOWING_WATER_WEATHER_TRANSPORT);
        assert!(calm > 0.0 && (river - calm * damping).abs() < 1.0e-6, "{river} vs {calm}");
    }

    #[test]
    fn a_waterfall_sheet_runs_straight_down_at_its_own_speed_whatever_the_wind_does() {
        let (_, _, material) = materials().remove(2);
        let mut clock = WaterDriftClock::default();
        clock.advance_to(0.0, [0.0; 2]);
        clock.advance_to(50.0, [0.3, 0.3]);
        let offsets = material.wave_offsets(WaterKind::Waterfall, &clock, 50.0);
        let own = material.wave_scrolls([0.0; 2], 0.0);
        for (offset, v) in [(offsets.a, own.a), (offsets.b, own.b), (offsets.c, own.c)] {
            assert_eq!(offset[0], 0.0);
            assert!((offset[1] - v[0].hypot(v[1]) * 50.0).abs() < 1.0e-4);
        }
    }

    #[test]
    fn the_ripple_speed_is_the_wind_free_one() {
        for (name, _, material) in materials() {
            let own = material.wave_scrolls([0.0; 2], 0.0);
            assert_eq!(
                material.ripple_scroll_speeds(),
                [own.a[0].hypot(own.a[1]), own.b[0].hypot(own.b[1])],
                "{name}"
            );
        }
    }
}
