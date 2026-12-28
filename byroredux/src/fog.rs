//! Legacy fog authoring → engine-native participating-medium conversion.
//!
//! Gamebryo and Creation records author a visibility ramp with near/far
//! distances. The volumetric renderer must never reinterpret that ramp per
//! pixel: conversion happens once when cell/weather data enters the ECS, and
//! runtime code consumes only [`FogMedium`].

use byroredux_core::combustion::CombustionRegime;
use byroredux_core::ecs::{
    CombustionState, EmitterShape, FogBounds, FogProfile, FogShape, FogSource, FogVolume,
    ParticleEmitter,
};
use byroredux_core::math::{Quat, Vec3};
use byroredux_nif::import::{ImportedMaterial, ImportedMesh};
use byroredux_renderer::shader_constants::WINDOW_CARD_PANE_DEPTH_BU;

use crate::helpers::lerp_f32;

/// Bethesda world units per metre. Positions remain in Bethesda units in the
/// renderer and TLAS; physical medium coefficients are stored per metre.
pub(crate) const WORLD_UNITS_PER_METER: f32 = byroredux_core::lighting::BETHESDA_UNITS_PER_METER;

const FIT_SAMPLES: usize = 256;
const FIT_ITERATIONS: usize = 80;
const MIN_SIGMA_PER_METER: f32 = 1.0e-8;
const MAX_SIGMA_PER_METER: f32 = 10.0;

const LOCAL_VOLUME_ALBEDO_PEAK: f32 = 0.9;
const LOCAL_VOLUME_EDGE_SOFTNESS: f32 = 0.45;
const LOCAL_VOLUME_ALPHA_FALLBACK: f32 = 0.35;
const SMOKE_FALLBACK_ALBEDO: [f32; 3] = [0.72, 0.67, 0.61];

/// Global base-fog strength applied to every fitted/transmitted medium's
/// extinction at the frame boundary (the one `fog_extinction_per_meter`
/// producer in `app_frame.rs`). The legacy-ramp fit and the authored FO4/FO76
/// height profiles both translate faithfully, but the translated result reads
/// denser than the vanilla look the user expects — direction from the
/// 2026-09-28 presentation pass: "go just a bit lower regarding base fog".
/// 0.8 ≈ −0.32 stops: visibly thinner haze, same colour and falloff shape.
/// Albedo, coverage and scale height are untouched, so fog hue and altitude
/// behaviour are exactly the authored ones.
pub(crate) const BASE_FOG_STRENGTH: f32 = 0.8;

/// #6726 / VLM-SH-010 — the exterior haze floor: a minimum outdoor extinction the engine supplies
/// so that sunlight shafts are visible on clear weather. This is an ENGINE CHOICE (the owner decided
/// the PRD's Q7 for it, VLM-HF-008), not an authored value: FNV's clear-weather medium is
/// 0.000349 / m, about 4.5 % optical depth over the 128 m froxel range, too thin for a shaft to read.
///
/// The extinction it asks for, in the GPU's units (after [`BASE_FOG_STRENGTH`]), is
/// `base × (1 + gain × (1 − sin e)³) × fade(sin e)` for the sun elevation `e`:
/// the cubed term thickens the haze smoothly toward the horizon, where the slanted path through air and
/// dust is longer and a low sun's shafts are the long, visible ones; the fade takes it to zero over the
/// last few degrees around the horizon, so night has none. It only ever RAISES the medium
/// ([`FogMedium::with_exterior_haze_floor`] takes a maximum), so an authored haze thicker than the floor
/// keeps its own value, and interiors never see it. The defaults are chosen from captures (VLM-SH-011).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ExteriorHazeFloor {
    /// Extinction per metre with the sun high; `0` turns the floor off.
    pub(crate) base_per_meter: f32,
    /// Extra multiple of `base_per_meter` gained as the sun reaches the horizon.
    pub(crate) horizon_gain: f32,
}

impl byroredux_core::ecs::resource::Resource for ExteriorHazeFloor {}

/// The interior aperture dust floor (VLM-INT-008), extinction per metre of the stored medium, so the
/// GPU integrates [`BASE_FOG_STRENGTH`] times it.
pub(crate) const SKY_APERTURE_DUST_FLOOR_PER_METER: f32 = 0.005;

/// Whether `BYRO_FOG_POWER=off` drops the authored fog power from every translation, so a capture
/// pair can show what the power term does (#6776). Boot-time only, like `BYRO_HAZE_FLOOR`.
fn fog_power_disabled() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| match std::env::var("BYRO_FOG_POWER") {
        Ok(value) if value.trim().eq_ignore_ascii_case("off") => {
            log::warn!("BYRO_FOG_POWER=off: the authored fog power is ignored (linear ramp)");
            true
        }
        Ok(value) => {
            log::warn!("BYRO_FOG_POWER={value:?} is not `off`; the authored power applies");
            false
        }
        Err(_) => false,
    })
}

/// The power the fit receives: the authored one, or none (the linear ramp) when disabled.
fn authored_fog_power(authored: Option<f32>, disabled: bool) -> Option<f32> {
    authored.filter(|_| !disabled)
}

/// Whether the last built frame applied the interior aperture dust floor; `None` before the first
/// frame. The frame builder writes it, because only it sees the uploaded fog volumes and the static
/// walk's architectural-glass answer, and `env.health` reads it, so the report is the decision that
/// was applied (VLM-INT-008, VLM-HF-008). `NOT_SAVED_BY_DESIGN`: rewritten every frame.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ApertureDustFloorApplied(pub(crate) Option<bool>);

impl byroredux_core::ecs::resource::Resource for ApertureDustFloorApplied {}

impl ExteriorHazeFloor {
    pub(crate) const DEFAULT: Self = Self { base_per_meter: 0.0006, horizon_gain: 6.0 };
    pub(crate) const OFF: Self = Self { base_per_meter: 0.0, horizon_gain: 0.0 };

    /// A diagnostic override from `BYRO_HAZE_FLOOR`: `off`, or `<base_per_m>[,<horizon_gain>]` (same
    /// ranges as `fog.haze`). Anything else is ignored with a warning and the engine default stands.
    /// Boot-time only, like the `BYRO_FOG_*` overrides: it lets a capture script launch each variant as
    /// a fresh, deterministic process without a console session.
    pub(crate) fn from_env_value(value: &str) -> Option<Self> {
        let value = value.trim();
        if value.eq_ignore_ascii_case("off") {
            return Some(Self::OFF);
        }
        let mut parts = value.split(',');
        let base: f32 = parts.next()?.trim().parse().ok().filter(|v| (0.0..=0.05).contains(v))?;
        let gain = match parts.next() {
            None => Self::DEFAULT.horizon_gain,
            Some(gain) => gain.trim().parse().ok().filter(|v| (0.0..=20.0).contains(v))?,
        };
        parts.next().is_none().then_some(Self { base_per_meter: base, horizon_gain: gain })
    }

    /// The floor's extinction per metre (GPU units) for a sun whose elevation has sine `sun_sin`
    /// (`sun_direction.y`, the direction TO the sun). Non-finite input gives no floor.
    pub(crate) fn extinction_per_meter(&self, sun_sin: f32) -> f32 {
        if !sun_sin.is_finite() || !self.base_per_meter.is_finite() || self.base_per_meter <= 0.0 {
            return 0.0;
        }
        let sin = sun_sin.clamp(-1.0, 1.0);
        // Zero at and below -0.05 (about three degrees under the horizon), full at 0.10 (about six
        // degrees above it), smooth between, so dawn and dusk ramp the haze instead of switching it.
        let t = ((sin + 0.05) / 0.15).clamp(0.0, 1.0);
        let fade = t * t * (3.0 - 2.0 * t);
        let low = (1.0 - sin.max(0.0)).powi(3);
        self.base_per_meter * (1.0 + self.horizon_gain.max(0.0) * low) * fade
    }
}

/// Authored fog colour → the radiance the medium in-scatters.
///
/// The legacy fog stage blended the finished pixel toward the fog colour in
/// display space: a 0.16 grey (FNV `FreesideAtomicWrangler`'s XCLL fog) reached
/// the screen as ~41/255. The volumetric pipeline treats the fog colour as the
/// medium's equilibrium radiance and integrates `L_fog · (1 - T)` in linear
/// HDR, which the output then sRGB-encodes — so the raw value read as ~112/255,
/// a ~2.7× brighter veil over every interior while the fitted density matched
/// the legacy ramp. Decoding the authored value with the sRGB EOTF makes the
/// encoded output land back on the legacy display value.
///
/// This is deliberately limited to fog. Light, ambient and material colours
/// stay raw (`imported_light_from_base`'s "raw floats in monitor space"): those
/// MULTIPLY an sRGB-decoded texture, whereas fog is an ADDITIVE display-space
/// target with no texture to carry the transfer function.
pub(crate) fn fog_colour_radiance(authored: [f32; 3]) -> [f32; 3] {
    authored.map(|c| {
        let c = if c.is_finite() { c.max(0.0) } else { 0.0 };
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// Canonical, game-independent fog parameters stored on cell/weather runtime
/// resources. No legacy near/far distances participate in volumetric shading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FogMedium {
    /// Extinction coefficient σ_t in inverse metres.
    pub(crate) extinction_per_meter: f32,
    /// Single-scatter albedo ρ = σ_s / σ_t.
    pub(crate) single_scatter_albedo: f32,
    /// Nubis-style procedural occupancy control.
    pub(crate) coverage: f32,
    /// Exponential scale height H in metres, for `sigma_t(y) = sigma0 *
    /// exp(-(y - y0)/H)` — the model `composite.frag`'s
    /// `heightFogOpticalDepth` integrates and the froxel grid's
    /// `medium_params[3]` uses.
    ///
    /// #3956 — FO4 and FO76 author this per weather (WTHR `FNAM`'s 72-byte
    /// tail, decoded into `WeatherHeightFog` since the parser landed) and
    /// every consumer dropped it, so both sinks ran on the engine's constant
    /// for every weather in every worldspace. Census over vanilla masters:
    /// 121/121 FO76 weathers and 96/104 FO4 weathers (89% of `Fallout4.esm`,
    /// 100% of Far Harbor and Nuka-World) ship the authored tail, with a
    /// median `height_range` of 10000 units = 143 m against the 30 m default
    /// — so the shipped profile was roughly 4.8x too thin wherever it was
    /// authored.
    ///
    /// Carries the engine default rather than an `Option` so the fallback is
    /// resolved once at the EXAL boundary and the renderer never branches on
    /// "was this authored" at draw time.
    pub(crate) scale_height_meters: f32,
}

impl FogMedium {
    /// Engine default scale height, in metres.
    ///
    /// Mirrors `byroredux_renderer`'s `DEFAULT_SCALE_HEIGHT_METERS`, which is
    /// the value both sinks used unconditionally before #3956. Asserted equal
    /// to it by `the_default_scale_height_matches_the_renderer_constant` so
    /// the two cannot drift.
    pub(crate) const DEFAULT_SCALE_HEIGHT_METERS: f32 = 30.0;

    pub(crate) const DISABLED: Self = Self {
        extinction_per_meter: 0.0,
        single_scatter_albedo: 0.95,
        coverage: 0.55,
        scale_height_meters: Self::DEFAULT_SCALE_HEIGHT_METERS,
    };

    /// Convert an authored visibility ramp into a homogeneous physical medium.
    ///
    /// The target transmittance is the legacy linear visibility curve over
    /// `[near, far]`, optionally capped by Skyrim's authored maximum opacity:
    ///
    /// `T_target(d) = 1 - max_opacity * (1 - (far-d)/(far-near))`
    ///
    /// We fit `exp(-σ_t d)` by weighted least squares with `1/d²` weights so
    /// near-field appearance dominates. A deterministic log-space golden
    /// search makes this conversion stable across platforms and cheap enough
    /// for load-time use.
    pub(crate) fn from_legacy_ramp(
        near_world: f32,
        far_world: f32,
        max_opacity: Option<f32>,
    ) -> Self {
        Self::from_legacy_ramp_with_power(near_world, far_world, max_opacity, None)
    }

    /// [`Self::from_legacy_ramp`] with the authored fog power curve (VLM-HF-001).
    ///
    /// The GECK *Weather* page documents the power's direction (1 is linear, below 1 pushes the
    /// curve toward the near value, above 1 toward the far value) but not the curve's form. The
    /// engine's choice is the fog factor `saturate((d - near) / (far - near)) ^ power` (PRD
    /// VLM-HF-001, §10 Q19), so the target transmittance becomes `1 - max_opacity * u^power` with
    /// `u = (d - near) / (far - near)`. A power of 1 (or `None`) is the linear ramp exactly, so
    /// every Oblivion record and every power-1 record fits as before (VLM-HF-002).
    ///
    /// `d` is the view-space distance here, also an engine choice. Both are recorded under
    /// VLM-HF-008 (EXAL §3.3, `docs/engine/exal.md`), and `env.health` prints them as
    /// `fog_curve=ramp-pow fog_distance=view-space`.
    pub(crate) fn from_legacy_ramp_with_power(
        near_world: f32,
        far_world: f32,
        max_opacity: Option<f32>,
        power: Option<f32>,
    ) -> Self {
        let extinction_per_meter =
            fit_legacy_fog_extinction_with_power(near_world, far_world, max_opacity, power);
        Self {
            extinction_per_meter,
            ..Self::DISABLED
        }
    }

    /// The one translation of an authored fog set into a medium (VLM-HF-005): the distance ramp
    /// with its maximum opacity and power ([`Self::from_legacy_ramp_with_power`]), and the authored
    /// near height range when the record carries one ([`Self::with_authored_height_range`]). The
    /// weather path (`WTHR` `FNAM`) and the cell path (`XCLL` / `LGTM`: the FO4 / FO76 tail and
    /// Starfield's) both come through here, so a height profile reaches the medium the same way
    /// wherever it was authored.
    pub(crate) fn from_authored_fog(
        near_world: f32,
        far_world: f32,
        max_opacity: Option<f32>,
        power: Option<f32>,
        near_height_range_world: Option<f32>,
    ) -> Self {
        let power = authored_fog_power(power, fog_power_disabled());
        let medium = Self::from_legacy_ramp_with_power(near_world, far_world, max_opacity, power);
        match near_height_range_world {
            Some(range) => medium.with_authored_height_range(range),
            None => medium,
        }
    }

    /// A clear room can still contain enough dust to reveal a genuine shaft.
    /// Only interiors with an authored shaft or architectural glass use this floor; an
    /// existing stronger XCLL/WTHR medium keeps its translated coefficient.
    /// 0.005 / m is 0.05 optical depth over ten metres, so the room remains
    /// nearly clear while a sunlit path has something physical to scatter.
    pub(crate) fn with_sky_aperture_dust_floor(mut self, enabled: bool) -> Self {
        if enabled {
            self.extinction_per_meter =
                self.extinction_per_meter.max(SKY_APERTURE_DUST_FLOOR_PER_METER);
        }
        self
    }

    /// Raise the medium so the GPU integrates at least `floor_per_meter` (the exterior haze floor,
    /// VLM-SH-010). `floor_per_meter` is in the GPU's units, i.e. AFTER [`BASE_FOG_STRENGTH`] scales
    /// the medium at the frame boundary, so it is divided back out here. Only raises: a thicker
    /// authored medium keeps its own coefficient, and a zero or non-finite floor changes nothing.
    pub(crate) fn with_exterior_haze_floor(mut self, floor_per_meter: f32) -> Self {
        if floor_per_meter.is_finite() && floor_per_meter > 0.0 {
            self.extinction_per_meter =
                self.extinction_per_meter.max(floor_per_meter / BASE_FOG_STRENGTH);
        }
        self
    }

    /// Adopt an authored FO4/FO76 height profile (#3956).
    ///
    /// `height_range` is the authored height extent in world units; the shader
    /// wants an e-folding scale height in metres, so this is the unit
    /// conversion and nothing more. The two quantities are taken as the same
    /// physical parameter: no reference available to this project —
    /// Gamebryo 2.3 predates the field, and nifxml/OpenMW do not cover WTHR —
    /// documents whether Bethesda's `range` is an e-folding height, a
    /// full-width-to-zero, or something else, and inventing a factor to
    /// convert between those readings would be a guess dressed as physics.
    /// The identity is the conservative choice, and it is isolated here so a
    /// future reference changes exactly one expression.
    ///
    /// `height_mid` is deliberately NOT consumed: it is the altitude the
    /// profile is anchored at (median 64 units ~ 0.9 m, i.e. ground level),
    /// and the shader already anchors to the measured ground near the camera
    /// via `camera_pos.w` (#2225 / REN-D16-01), which is strictly better than
    /// a per-weather authored constant.
    ///
    /// Non-finite or non-positive input is ignored rather than propagated:
    /// `heightFogOpticalDepth` clamps `scaleHeight` to 1e-4, so a zero would
    /// silently become a 0.1 mm atmosphere.
    pub(crate) fn with_authored_height_range(mut self, height_range_world: f32) -> Self {
        if height_range_world.is_finite() && height_range_world > 0.0 {
            self.scale_height_meters =
                height_range_world / byroredux_core::lighting::BETHESDA_UNITS_PER_METER;
        }
        self
    }

    /// Blend canonical weather media directly. This intentionally does not
    /// reconstruct or interpolate legacy near/far ramps at runtime.
    pub(crate) fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            extinction_per_meter: lerp_f32(self.extinction_per_meter, other.extinction_per_meter, t),
            single_scatter_albedo: lerp_f32(self.single_scatter_albedo, other.single_scatter_albedo, t),
            coverage: lerp_f32(self.coverage, other.coverage, t),
            // #3956 — day/night height profiles interpolate with everything
            // else, so the TOD blend `weather_system` already runs over
            // `fog_media[0]`/`[1]` carries the authored altitude too, with no
            // second interpolator to keep in step.
            scale_height_meters: lerp_f32(self.scale_height_meters, other.scale_height_meters, t),
        }
    }
}

impl Default for FogMedium {
    fn default() -> Self {
        Self::DISABLED
    }
}

/// Select the legacy particle preset from both host and texture semantics.
///
/// Bethesda commonly names a particle host generically (`SuperSpray01-
/// Emitter`) while the sprite carries the only useful semantic
/// (`fxsmokewispsthin01.dds`). Texture intent therefore participates before
/// authored emitter overlays are applied. Smoke wins over a containing fire
/// node because the texture describes the actual emitted domain.
pub(crate) fn particle_preset(host_name: &str, texture_path: Option<&str>) -> ParticleEmitter {
    let host_name = host_name.to_ascii_lowercase();
    let texture_path = texture_path.unwrap_or("").to_ascii_lowercase();
    let contains_any = |tokens: &[&str]| {
        tokens
            .iter()
            .any(|token| host_name.contains(token) || texture_path.contains(token))
    };
    let has_component_prefix = |prefix: &str| {
        [&host_name, &texture_path].iter().any(|value| {
            value
                .split(|character: char| !character.is_ascii_alphanumeric())
                .any(|component| {
                    component.starts_with(prefix)
                        || component
                            .strip_prefix("fx")
                            .is_some_and(|suffix| suffix.starts_with(prefix))
                })
        })
    };

    if has_fog_token(&host_name) || has_fog_token(&texture_path) || has_component_prefix("ash") {
        ParticleEmitter::smoke()
    } else if contains_any(&[
        "explosion",
        "explode",
        "detonate",
        "fireball",
        "shockwave",
        "blast",
    ]) {
        ParticleEmitter::explosion()
    } else if contains_any(&["spark", "ember", "cinder"]) {
        ParticleEmitter::embers()
    } else if contains_any(&["torch", "fire", "flame", "brazier", "candle"]) {
        ParticleEmitter::torch_flame()
    } else if contains_any(&["magic", "enchant", "sparkle", "glow"]) {
        ParticleEmitter::magic_sparkles()
    } else {
        ParticleEmitter::torch_flame()
    }
}

/// Fit `exp(-σ_t d)` to a legacy linear fog ramp. Returns inverse metres.
#[cfg(test)]
pub(crate) fn fit_legacy_fog_extinction(
    near_world: f32,
    far_world: f32,
    max_opacity: Option<f32>,
) -> f32 {
    fit_legacy_fog_extinction_with_power(near_world, far_world, max_opacity, None)
}

/// [`fit_legacy_fog_extinction`] against the powered ramp `1 - max_opacity * u^power`. A missing,
/// non-finite or non-positive power is the linear ramp (power 1).
pub(crate) fn fit_legacy_fog_extinction_with_power(
    near_world: f32,
    far_world: f32,
    max_opacity: Option<f32>,
    power: Option<f32>,
) -> f32 {
    let power = power.filter(|p| p.is_finite() && *p > 0.0).unwrap_or(1.0);
    if !near_world.is_finite() || !far_world.is_finite() {
        return 0.0;
    }
    let near_m = near_world.max(0.0) / WORLD_UNITS_PER_METER;
    let far_m = far_world / WORLD_UNITS_PER_METER;
    if !far_m.is_finite() || far_m <= near_m + 1.0e-5 {
        return 0.0;
    }

    let max_opacity = max_opacity
        .filter(|value| value.is_finite())
        .unwrap_or(1.0)
        .clamp(0.0, 1.0);
    if max_opacity <= 0.0 {
        return 0.0;
    }

    // Search in log σ because shipped fog spans small interiors through
    // kilometre-scale exteriors. The objective is smooth and unimodal over
    // this physical range; golden-section search avoids derivative edge cases
    // near σ=0 and underflow at the far endpoint.
    let mut lo = MIN_SIGMA_PER_METER.ln();
    let mut hi = MAX_SIGMA_PER_METER.ln();
    let golden = (5.0_f32.sqrt() - 1.0) * 0.5;
    let mut x1 = hi - golden * (hi - lo);
    let mut x2 = lo + golden * (hi - lo);
    let mut f1 = weighted_fit_error(x1.exp(), near_m, far_m, max_opacity, power);
    let mut f2 = weighted_fit_error(x2.exp(), near_m, far_m, max_opacity, power);

    for _ in 0..FIT_ITERATIONS {
        if f1 > f2 {
            lo = x1;
            x1 = x2;
            f1 = f2;
            x2 = lo + golden * (hi - lo);
            f2 = weighted_fit_error(x2.exp(), near_m, far_m, max_opacity, power);
        } else {
            hi = x2;
            x2 = x1;
            f2 = f1;
            x1 = hi - golden * (hi - lo);
            f1 = weighted_fit_error(x1.exp(), near_m, far_m, max_opacity, power);
        }
    }

    let fitted = ((lo + hi) * 0.5).exp();
    let fitted_error = weighted_fit_error(fitted, near_m, far_m, max_opacity, power);
    let clear_error = weighted_fit_error(0.0, near_m, far_m, max_opacity, power);
    if fitted_error < clear_error && fitted.is_finite() {
        fitted
    } else {
        0.0
    }
}

fn weighted_fit_error(sigma: f32, near_m: f32, far_m: f32, max_opacity: f32, power: f32) -> f32 {
    let span = far_m - near_m;
    let mut weighted_squared_error = 0.0;
    let mut weight_sum = 0.0;
    for sample in 0..FIT_SAMPLES {
        let u = (sample as f32 + 0.5) / FIT_SAMPLES as f32;
        let distance = near_m + span * u;
        // Power 1 keeps the pre-power expression, `1 - (1 - u)`, so the linear fit is bit for bit
        // what it was (VLM-HF-002); `1 - (1 - u)` is not always `u` in f32.
        let linear_visibility = 1.0 - u;
        let fog_factor = if power == 1.0 { 1.0 - linear_visibility } else { u.powf(power) };
        let target_transmittance = 1.0 - max_opacity * fog_factor;
        let predicted_transmittance = (-sigma * distance).exp();
        let weight = 1.0 / (distance * distance).max(1.0e-8);
        let error = predicted_transmittance - target_transmittance;
        weighted_squared_error += weight * error * error;
        weight_sum += weight;
    }
    weighted_squared_error / weight_sum.max(f32::MIN_POSITIVE)
}

/// The swept volume a particle emitter's plume occupies over one particle
/// lifetime, in the emitter's local frame.
///
/// Derived from emitter shape, lifetime, launch speed, cone angle, gravity and
/// particle size — i.e. from where the particles actually go, not from an
/// authored bounding box. Shared by the smoke and fire translations so the two
/// cannot drift into disagreeing about the same emitter's extent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PlumeBounds {
    /// Offset from the emitter origin to the swept path's midpoint.
    pub(crate) center: Vec3,
    /// Half extents of the swept ellipsoid.
    pub(crate) half_extents: Vec3,
}

pub(crate) fn plume_bounds(emitter: &ParticleEmitter) -> PlumeBounds {
    let life = emitter.life.max(0.0);
    let speed = (emitter.speed.abs() + emitter.speed_variation.abs() * 0.5).max(0.0);
    let cone_angle = (emitter.declination.abs() + emitter.declination_variation.abs() * 0.5)
        .clamp(0.0, std::f32::consts::FRAC_PI_2);
    let vertical_distance = speed * cone_angle.cos() * life;
    let lateral_distance = speed * cone_angle.sin() * life;
    let gravity = Vec3::from_array(emitter.gravity);
    let displacement = Vec3::Y * vertical_distance + gravity * (0.5 * life * life);

    let spawn_half_extents = match emitter.shape {
        EmitterShape::Point => Vec3::ZERO,
        EmitterShape::Box { half_extents } => Vec3::from_array(half_extents).abs(),
        EmitterShape::Sphere { radius } => Vec3::splat(radius.abs()),
        EmitterShape::Cylinder { radius, height } => {
            Vec3::new(radius.abs(), height.abs() * 0.5, radius.abs())
        }
    };
    let particle_radius = ((emitter.start_size.abs() + emitter.start_size_variation.abs() * 0.5)
        .max(emitter.end_size.abs())
        * 0.5)
        .max(0.25);
    let mut half_extents =
        spawn_half_extents + Vec3::splat(particle_radius) + displacement.abs() * 0.5;
    half_extents.x += lateral_distance;
    half_extents.z += lateral_distance;
    half_extents = half_extents.max(Vec3::splat(0.25));

    PlumeBounds {
        // Center the primitive on the swept particle path, not just the
        // emitter origin. Curl/noise modulation happens in the shader.
        center: displacement * 0.5,
        half_extents,
    }
}

/// Translate a particle emitter into whichever participating medium it
/// describes, or `None` to leave it on the billboard path.
///
/// Smoke is tried first: the two classifiers key on disjoint blend modes
/// (alpha-over versus additive) so they cannot both match, but ordering them
/// explicitly keeps that a property of this function rather than an accident
/// of the token lists.
pub(crate) fn medium_from_particle(
    host_name: &str,
    emitter: &ParticleEmitter,
) -> Option<FogVolume> {
    fog_volume_from_particle(host_name, emitter)
        .or_else(|| explosion_volume_from_particle(host_name, emitter))
        .or_else(|| fire_volume_from_particle(host_name, emitter))
}

/// Build the one-shot timeline that makes an explosion genuinely transient.
/// Persistent fire/smoke return `None`; only an impulse needs authored age.
pub(crate) fn combustion_state_from_particle(
    volume: FogVolume,
    emitter: &ParticleEmitter,
    start_time_seconds: f32,
) -> Option<CombustionState> {
    volume
        .profile
        .is_explosion()
        .then(|| CombustionState::one_shot(start_time_seconds, emitter.life))
}

/// Whether additive thermal emitters are replaced by emissive media.
///
/// Set `BYRO_FIRE_VOLUMES=0` to keep them on the legacy billboard path — an
/// A/B escape hatch for comparing the volumetric fire against the sprites it
/// replaces without a rebuild.
fn fire_volumes_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| !matches!(std::env::var("BYRO_FIRE_VOLUMES").as_deref(), Ok("0")))
}

/// Translate a legacy smoke/fog particle emitter into a physical local volume.
///
/// Classification deliberately requires both authored fog semantics (host or
/// texture naming) and alpha-over blending. Additive magic emitters retain
/// their billboard path; additive *thermal* emitters (flame, ember) are
/// handled by [`fire_volume_from_particle`] instead, which gives them an
/// emission source term rather than discarding their luminous intent.
pub(crate) fn fog_volume_from_particle(
    host_name: &str,
    emitter: &ParticleEmitter,
) -> Option<FogVolume> {
    if !is_fog_particle(
        host_name,
        emitter.texture_path.as_deref(),
        emitter.dst_blend,
    ) {
        return None;
    }

    let life = emitter.life.max(0.0);
    let PlumeBounds {
        center,
        half_extents,
    } = plume_bounds(emitter);

    // The legacy billboard alpha describes transmittance through the visible
    // particle footprint. Fold in expected live occupancy so a sparse emitter
    // does not become a solid ellipsoid, then recover sigma_t from Beer-Lambert.
    let endpoint_alpha = ((emitter.start_color[3] + emitter.end_color[3]) * 0.5).clamp(0.0, 0.98);
    // ImportedParticleEmitter currently retains only the first/last color
    // keys. Vanilla smoke often fades to zero at both endpoints while its
    // omitted interior keys and sprite alpha carry the visible density. A
    // semantically explicit alpha-over medium must not collapse to vacuum in
    // that representation; use a conservative proxy until texture-average
    // alpha is available directly at this boundary.
    let mean_alpha = if endpoint_alpha <= 1.0e-4 {
        LOCAL_VOLUME_ALPHA_FALLBACK
    } else {
        endpoint_alpha
    };
    let expected_live = emitter.rate.max(0.0) * life;
    let occupancy = if emitter.max_particles == 0 {
        0.0
    } else {
        (expected_live / emitter.max_particles as f32).clamp(0.05, 1.0)
    };
    let effective_alpha = (mean_alpha * occupancy).clamp(0.0, 0.98);
    if effective_alpha <= 1.0e-4 {
        return None;
    }
    let representative_width_m =
        (2.0 * half_extents.x.min(half_extents.z) / WORLD_UNITS_PER_METER).max(0.01);
    let extinction_per_meter =
        (-(1.0 - effective_alpha).ln() / representative_width_m).clamp(0.0, 20.0);

    let a0 = emitter.start_color[3].max(0.0);
    let a1 = emitter.end_color[3].max(0.0);
    let alpha_sum = a0 + a1;
    let single_scatter_albedo = if alpha_sum > 1.0e-5 {
        let tint = Vec3::new(
            (emitter.start_color[0] * a0 + emitter.end_color[0] * a1) / alpha_sum,
            (emitter.start_color[1] * a0 + emitter.end_color[1] * a1) / alpha_sum,
            (emitter.start_color[2] * a0 + emitter.end_color[2] * a1) / alpha_sum,
        )
        .max(Vec3::ZERO);
        let tint_peak = tint.max_element().max(1.0e-4);
        (tint / tint_peak * LOCAL_VOLUME_ALBEDO_PEAK).clamp(Vec3::ZERO, Vec3::splat(0.99))
    } else {
        // Missing interior colour keys must not turn soot into white steam.
        // This is an absolute albedo, not a tint normalized back to 0.9.
        Vec3::from_array(SMOKE_FALLBACK_ALBEDO)
    };

    Some(FogVolume {
        bounds: Some(FogBounds {
            center,
            rotation: Quat::IDENTITY,
            half_extents,
            shape: FogShape::Ellipsoid,
        }),
        extinction_per_meter,
        single_scatter_albedo: single_scatter_albedo.to_array(),
        edge_softness: LOCAL_VOLUME_EDGE_SOFTNESS,
        profile: FogProfile::Smoke,
        // Alpha-over smoke is passive: cooled soot scatters, it does not
        // radiate. The emissive path belongs to `fire_volume_from_particle`.
        emissive_radiance: [0.0; 3],
        emission_temperature_k: 0.0,
        source: FogSource::ParticleEmitter,
    })
}

/// Optical depth across the width of a flame primitive.
///
/// Unlike smoke, an additive emitter's authored alpha encodes brightness, not
/// opacity, so the Beer-Lambert inversion the smoke path uses has nothing
/// meaningful to invert. Anchor on the directly observable fact instead: a
/// flame is optically thin — you can see through one — which puts its optical
/// depth well below 1. Deriving `sigma_t` from this keeps a small candle and a
/// large bonfire equally translucent instead of making the bonfire opaque
/// purely because it is bigger.
const FLAME_OPTICAL_DEPTH: f32 = 0.4;

/// Short-lived explosion cores are hotter and brighter than an open wood
/// flame before expansion cools them into smoke in the GPU profile.
const EXPLOSION_OPTICAL_DEPTH: f32 = 0.9;

/// Build the shared-medium representation of an impulsive combustion event.
/// The fixed coefficients describe its initial hot state; the explosion GPU
/// profile evolves density, temperature, scattering, and emission together.
pub(crate) fn explosion_volume_from_particle(
    host_name: &str,
    emitter: &ParticleEmitter,
) -> Option<FogVolume> {
    if !fire_volumes_enabled() || !is_explosion_particle(host_name, emitter.texture_path.as_deref())
    {
        return None;
    }

    let PlumeBounds {
        center,
        half_extents,
    } = plume_bounds(emitter);
    // The impulse starts at the emitter origin. Preserve the entire swept
    // particle plume by enlarging the sphere instead of displacing its hot
    // core halfway up the future trajectory.
    let radius = (half_extents.max_element() + center.length()).max(0.25);
    let representative_width_m = (2.0 * radius / WORLD_UNITS_PER_METER).max(0.01);
    let extinction_per_meter = (EXPLOSION_OPTICAL_DEPTH / representative_width_m)
        .clamp(MIN_SIGMA_PER_METER, MAX_SIGMA_PER_METER);
    let profile = explosion_profile_for_particle(host_name, emitter.texture_path.as_deref())?;
    let regime = if profile.is_nuclear_explosion() {
        CombustionRegime::NUCLEAR_EXPLOSION
    } else {
        CombustionRegime::EXPLOSION
    };
    let emissive_radiance = regime.emissive_radiance()?;

    Some(FogVolume {
        bounds: Some(FogBounds {
            center: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            half_extents: Vec3::splat(radius),
            shape: FogShape::Sphere,
        }),
        extinction_per_meter,
        single_scatter_albedo: regime.single_scatter_albedo(),
        edge_softness: 0.3,
        profile,
        emissive_radiance,
        emission_temperature_k: regime.temperature_k(),
        source: FogSource::ParticleEmitter,
    })
}

/// Translate an additive thermal particle emitter into an emissive medium.
///
/// This is the fire counterpart of [`fog_volume_from_particle`], and the two
/// deliberately produce the *same kind of object*. A flame and its smoke are
/// one physical material — soot — separated only by temperature: hot soot has
/// low albedo and a large emission term, cooled soot has high albedo and none.
/// Modelling them as one medium with temperature-dependent coefficients is
/// what lets a fire, its plume, and (later) an explosion's fireball share a
/// single render path instead of three bespoke effects.
///
/// Returns `None` for anything that is not an additive, thermally-named
/// emitter — magic sparkles stay billboards, since their colour comes from an
/// authored palette rather than a blackbody spectrum and inventing a
/// temperature for them would be fabrication.
pub(crate) fn fire_volume_from_particle(
    host_name: &str,
    emitter: &ParticleEmitter,
) -> Option<FogVolume> {
    if !fire_volumes_enabled() {
        return None;
    }
    let regime = fire_regime(host_name, emitter.texture_path.as_deref())?;

    let PlumeBounds {
        center,
        half_extents,
    } = plume_bounds(emitter);

    // Optical depth is defined across the primitive's narrowest horizontal
    // span — the direction a viewer most often looks through a flame.
    let representative_width_m =
        (2.0 * half_extents.x.min(half_extents.z) / WORLD_UNITS_PER_METER).max(0.01);
    let extinction_per_meter = (FLAME_OPTICAL_DEPTH / representative_width_m)
        .clamp(MIN_SIGMA_PER_METER, MAX_SIGMA_PER_METER);

    let emissive_radiance = regime.emissive_radiance()?;

    Some(FogVolume {
        bounds: Some(FogBounds {
            center,
            rotation: Quat::IDENTITY,
            half_extents,
            shape: FogShape::Ellipsoid,
        }),
        extinction_per_meter,
        // Deliberately NOT the authored sprite tint. A flame's colour is a
        // consequence of its temperature, and it already reaches the shader
        // through `emissive_radiance`; tinting the scattering term with the
        // same hue would double-count it. What little light a flame scatters,
        // it scatters neutrally.
        single_scatter_albedo: regime.single_scatter_albedo(),
        edge_softness: LOCAL_VOLUME_EDGE_SOFTNESS,
        profile: FogProfile::Flame,
        emissive_radiance,
        emission_temperature_k: regime.temperature_k(),
        source: FogSource::ParticleEmitter,
    })
}

/// Classify an emitter as a thermal source and return its temperature.
///
/// Classification is by authored naming alone — deliberately **not** by blend
/// mode. An earlier revision required additive blending (Gamebryo destination
/// factor `ONE == 0`) on the theory that luminous effects are always authored
/// additively. Real data says otherwise: every flame emitter in Skyrim's
/// `WhiterunBanneredMare` (`FlamesSmall03-Emitter` / `fxfireatlas02.dds`,
/// `Firearticles-Emitter` / `fxfirecolumnanimloop.dds`) is authored
/// **alpha-over**, so that gate rejected the entire cell. `ParticleEmitter`'s
/// heuristic presets do default to additive, which is what made the
/// assumption look right in unit tests — but `apply_emitter_overlays`
/// overwrites the preset with the authored NIF value before this runs.
///
/// Smoke is excluded explicitly rather than relying on
/// [`medium_from_particle`]'s ordering, so the two classifiers are provably
/// disjoint as standalone functions. This matters because smoke plumes are
/// routinely named for the fire that produced them (`campfiresmoke01`), and
/// the fog token describes what the emitter *emits* while a thermal token in
/// the same string may only describe its parent.
///
/// Ember-family names resolve to the cooler [`CombustionRegime::EMBER`] and are
/// checked first, because vanilla content frequently hosts embers under a
/// parent whose name also contains "fire" — there the cooler, dimmer reading
/// is the correct one.
fn fire_regime(host_name: &str, texture_path: Option<&str>) -> Option<CombustionRegime> {
    let texture_path = texture_path.unwrap_or("");
    if has_fog_token(host_name) || has_fog_token(texture_path) {
        return None;
    }
    if has_explosion_token(host_name) || has_explosion_token(texture_path) {
        return None;
    }
    if has_ember_token(host_name) || has_ember_token(texture_path) {
        return Some(CombustionRegime::EMBER);
    }
    if has_gas_flame_token(host_name) || has_gas_flame_token(texture_path) {
        return Some(CombustionRegime::GAS_FLAME);
    }
    if has_flame_token(host_name) || has_flame_token(texture_path) {
        return Some(CombustionRegime::FLAME);
    }
    None
}

/// Ember / spark / cinder naming. `spark` is matched as a whole-ish component
/// prefix rather than a substring so `sparkle` — the blue magic preset, which
/// is not thermal at all — does not get swept in.
fn has_ember_token(value: &str) -> bool {
    const EMBER_TOKENS: [&str; 3] = ["ember", "cinder", "coal"];
    let value = value.to_ascii_lowercase();
    if EMBER_TOKENS.iter().any(|token| value.contains(token)) {
        return true;
    }
    value
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|component| component.starts_with("spark") && !component.starts_with("sparkle"))
}

fn has_flame_token(value: &str) -> bool {
    const FLAME_TOKENS: [&str; 6] = ["fire", "flame", "torch", "candle", "blaze", "campfire"];
    let value = value.to_ascii_lowercase();
    FLAME_TOKENS.iter().any(|token| value.contains(token))
}

/// Gas appliances need a compact blue reaction zone instead of the orange,
/// soot-rich diffusion flame selected by the generic fire tokens. Keep the
/// table deliberately source-oriented: a future magic or energy weapon can
/// add a regime without pretending that an authored sprite tint is fuel
/// chemistry.
fn has_gas_flame_token(value: &str) -> bool {
    const GAS_FLAME_TOKENS: [&str; 8] = [
        "gas flame",
        "gasflame",
        "natural gas",
        "naturalgas",
        "methane",
        "propane",
        "butane",
        "bunsen",
    ];
    let value = value.to_ascii_lowercase();
    GAS_FLAME_TOKENS.iter().any(|token| value.contains(token))
}

fn has_explosion_token(value: &str) -> bool {
    const EXPLOSION_TOKENS: [&str; 6] = [
        "explosion",
        "explode",
        "detonate",
        "fireball",
        "shockwave",
        "blast",
    ];
    let value = value.to_ascii_lowercase();
    EXPLOSION_TOKENS.iter().any(|token| value.contains(token))
}

fn has_nuclear_explosion_token(value: &str) -> bool {
    const NUCLEAR_TOKENS: [&str; 8] = [
        "nuclear",
        "nuke",
        "atomic",
        "atom bomb",
        "fatman",
        "mini nuke",
        "mininuke",
        "mushroom",
    ];
    let value = value.to_ascii_lowercase();
    NUCLEAR_TOKENS.iter().any(|token| value.contains(token))
}

fn explosion_profile_for_particle(
    host_name: &str,
    texture_path: Option<&str>,
) -> Option<FogProfile> {
    let texture_path = texture_path.unwrap_or("");
    if has_fog_token(host_name) || has_fog_token(texture_path) {
        return None;
    }
    // Some Fallout high-yield emitters are named for the weapon (`FatMan`,
    // `MiniNuke`) rather than the event. Treat a nuclear signature as an
    // explosion signature too, while keeping explicit smoke/fog names above
    // authoritative.
    let nuclear =
        has_nuclear_explosion_token(host_name) || has_nuclear_explosion_token(texture_path);
    let explosion = has_explosion_token(host_name) || has_explosion_token(texture_path) || nuclear;
    if !explosion {
        return None;
    }
    Some(if nuclear {
        FogProfile::NuclearExplosion
    } else {
        FogProfile::OilExplosion
    })
}

fn is_explosion_particle(host_name: &str, texture_path: Option<&str>) -> bool {
    explosion_profile_for_particle(host_name, texture_path).is_some()
}

fn is_fog_particle(host_name: &str, texture_path: Option<&str>, dst_blend: u8) -> bool {
    // Gamebryo destination factor 7 is ONE_MINUS_SRC_ALPHA. Restrict the
    // conversion to alpha-over media; destination ONE (0) is additive light.
    if dst_blend != 7 {
        return false;
    }
    has_fog_token(host_name) || has_fog_token(texture_path.unwrap_or(""))
}

/// Replace an alpha-over fog/smoke quad mesh with an extruded analytic medium.
///
/// Geometry supplies the authored silhouette/bounds; a thin axis is expanded
/// into a real volume so a legacy plane no longer depends on camera-facing
/// transparency. Vertex/material alpha seeds extinction, while procedural
/// density modulation remains shader-owned.
pub(crate) fn fog_volume_from_mesh(
    model_path: Option<&str>,
    texture_path: Option<&str>,
    mesh_name: Option<&str>,
    material: &ImportedMaterial,
    geometry: &ImportedMesh,
) -> Option<FogVolume> {
    if material.is_decal || material.dst_blend_mode != 7 || !material.has_alpha {
        return None;
    }
    if ![model_path, texture_path, mesh_name]
        .into_iter()
        .flatten()
        .any(has_mesh_fog_token)
    {
        return None;
    }

    let first = Vec3::from_array(*geometry.positions.first()?);
    if !first.is_finite() {
        return None;
    }
    let (mut lower, mut upper) = (first, first);
    for position in &geometry.positions[1..] {
        let position = Vec3::from_array(*position);
        if !position.is_finite() {
            continue;
        }
        lower = lower.min(position);
        upper = upper.max(position);
    }
    let center = (lower + upper) * 0.5;
    let mut half_extents = (upper - lower).abs() * 0.5;
    let dominant_extent = half_extents.max_element();
    if dominant_extent <= 1.0e-4 {
        return None;
    }
    let extrusion = (dominant_extent * 0.15).max(4.0);
    if half_extents.x < extrusion {
        half_extents.x = extrusion;
    }
    if half_extents.y < extrusion {
        half_extents.y = extrusion;
    }
    if half_extents.z < extrusion {
        half_extents.z = extrusion;
    }

    let vertex_alpha = if geometry.colors.is_empty() {
        1.0
    } else {
        geometry.colors
            .iter()
            .map(|color| color[3].clamp(0.0, 1.0))
            .sum::<f32>()
            / geometry.colors.len() as f32
    };
    let effective_alpha = (vertex_alpha * material.mat_alpha.clamp(0.0, 1.0)).clamp(1.0e-4, 0.98);
    let thickness_m = (2.0 * half_extents.min_element() / WORLD_UNITS_PER_METER).max(0.01);
    let extinction_per_meter = (-(1.0 - effective_alpha).ln() / thickness_m).clamp(0.0, 20.0);

    let vertex_tint = if geometry.colors.is_empty() {
        Vec3::ONE
    } else {
        geometry.colors.iter().fold(Vec3::ZERO, |sum, color| {
            sum + Vec3::new(color[0], color[1], color[2])
        }) / geometry.colors.len() as f32
    };
    let material_tint = Vec3::from_array(material.diffuse_color).max(Vec3::ZERO);
    let tint = (vertex_tint * material_tint).max(Vec3::ZERO);
    let tint_peak = tint.max_element().max(1.0e-4);
    let single_scatter_albedo =
        (tint / tint_peak * LOCAL_VOLUME_ALBEDO_PEAK).clamp(Vec3::ZERO, Vec3::splat(0.99));

    Some(FogVolume {
        bounds: Some(FogBounds {
            center,
            rotation: Quat::IDENTITY,
            half_extents,
            shape: FogShape::Box,
        }),
        extinction_per_meter,
        single_scatter_albedo: single_scatter_albedo.to_array(),
        edge_softness: 0.35,
        profile: FogProfile::Homogeneous,
        emissive_radiance: [0.0; 3],
        emission_temperature_k: 0.0,
        source: FogSource::AuthoredMesh,
    })
}

/// Replace the explicitly authored window-beam card with a bounded medium.
/// It scatters whichever real lights reach it. The original flat plane also
/// supplies a rectangular sky-aperture candidate in sealed interiors: a clear
/// sun ray must cross that authored plane before the window admits sunlight.
/// The card's depth
/// is expanded separately so it occupies real scattering space.
pub(crate) fn window_beam_volume_from_mesh(
    model_path: Option<&str>,
    mesh: &byroredux_nif::import::ImportedMesh,
) -> Option<FogVolume> {
    let mut path_parts = model_path?.rsplit(['/', '\\']);
    let file = path_parts.next()?;
    let folder = path_parts.next()?;
    let parent = path_parts.next()?;
    if !file.eq_ignore_ascii_case("windowlightbeam.nif")
        || !folder.eq_ignore_ascii_case("ambient")
        || !parent.eq_ignore_ascii_case("effects")
        || mesh.material.material_kind != byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER
        || !mesh.material.has_alpha
    {
        return None;
    }
    let first = Vec3::from_array(*mesh.positions.first()?);
    if !first.is_finite() {
        return None;
    }
    let (mut lower, mut upper) = (first, first);
    for &point in &mesh.positions[1..] {
        let point = Vec3::from_array(point);
        if !point.is_finite() {
            return None;
        }
        lower = lower.min(point);
        upper = upper.max(point);
    }
    let center = (lower + upper) * 0.5;
    let mut half_extents = (upper - lower) * 0.5;
    let span = half_extents.max_element();
    if !span.is_finite() || half_extents.x <= 1.0 || half_extents.y <= 1.0 || half_extents.z > 0.5 {
        return None;
    }
    // FO4's shipped window beam is a zero-thickness 130 x 198 unit card.
    // Give the thin axis a volume comparable to the window width rather than
    // retaining a single raster plane.
    half_extents = half_extents.max(Vec3::splat(span * 0.3));
    Some(FogVolume {
        bounds: Some(FogBounds {
            center,
            rotation: Quat::IDENTITY,
            half_extents,
            shape: FogShape::Box,
        }),
        extinction_per_meter: 0.12,
        single_scatter_albedo: [0.9; 3],
        edge_softness: 0.4,
        profile: FogProfile::LightShaft,
        emissive_radiance: [0.0; 3],
        emission_temperature_k: 0.0,
        source: FogSource::AuthoredMesh,
    })
}

/// Oblivion's ordinary dungeon shafts are alpha-textured, zero-thickness
/// NiTriShape cards. The two `Oblivion/Environment/FXOblivionLightBeam`
/// variants use the exact same geometry and `lightbeam03.dds` texture as the
/// dungeon cards, so they share this conversion. Pink and other set-piece
/// beams may carry authored colors we cannot recover from a single neutral
/// scattering coefficient.
pub(crate) fn oblivion_dungeon_beam_volume_from_mesh(
    model_path: Option<&str>,
    mesh: &byroredux_nif::import::ImportedMesh,
) -> Option<FogVolume> {
    let path = model_path?.replace('/', "\\").to_ascii_lowercase();
    let file = path.rsplit('\\').next()?;
    let is_dungeon_fx =
        path.contains("\\dungeons\\misc\\fx\\") || path.starts_with("dungeons\\misc\\fx\\");
    let is_realm_fx =
        path.contains("\\oblivion\\environment\\") || path.starts_with("oblivion\\environment\\");
    let is_shared_card = (is_dungeon_fx
        && matches!(
            file,
            "fxlightbeam01.nif" | "fxlightbeam02.nif" | "fxlightbeamlong01.nif"
        ))
        || (is_realm_fx
            && matches!(
                file,
                "fxoblivionlightbeam01.nif" | "fxoblivionlightbeamlong01.nif"
            ));
    if !is_shared_card
        || mesh.material.material_kind != 0
        || !mesh.material.has_alpha
        || mesh.positions.len() != 4
        || mesh.indices.len() != 6
    {
        return None;
    }
    let first = Vec3::from_array(mesh.positions[0]);
    if !first.is_finite() {
        return None;
    }
    let (mut lower, mut upper) = (first, first);
    for &point in &mesh.positions[1..] {
        let point = Vec3::from_array(point);
        if !point.is_finite() {
            return None;
        }
        lower = lower.min(point);
        upper = upper.max(point);
    }
    let mut half_extents = (upper - lower) * 0.5;
    // The card is flat in local Y. Give it depth relative to its *width*,
    // not its long axis, so the 344-unit long variant stays narrow.
    if half_extents.y > 1.0e-3 || half_extents.x <= 1.0 || half_extents.z <= 1.0 {
        return None;
    }
    half_extents.y = half_extents.x * 0.75;
    Some(FogVolume {
        bounds: Some(FogBounds {
            center: (lower + upper) * 0.5,
            rotation: Quat::IDENTITY,
            half_extents,
            shape: FogShape::Box,
        }),
        extinction_per_meter: 0.12,
        single_scatter_albedo: [0.9; 3],
        edge_softness: 0.4,
        profile: FogProfile::Homogeneous,
        emissive_radiance: [0.0; 3],
        emission_temperature_k: 0.0,
        source: FogSource::AuthoredMesh,
    })
}

/// Convert the shared FO3/FNV ambient beams and Oblivion's narrow dungeon
/// shaft into analytic cones. The authored mesh supplies the taper, reach,
/// and peak opacity. Most FO3/FNV placements sit beside a local LIGH, so
/// their cone tips are not evidence of an outdoor opening. The uncommon
/// Oblivion pillar shaft has no LIGH placements within 256 units and supplies a solar
/// aperture candidate; the ray query still requires a clear path through it.
/// FNV's `RepLightBeams.nif` uses the same 25-vertex fan five times with a
/// shallower taper; its separate six-vertex light-crack card stays rasterized.
/// Its placements pair with `RepLightSun`/`Sunlight` records at window holes,
/// so the narrow source ring may authorize the outdoor sun only when the
/// geometry ray actually escapes.
pub(crate) fn authored_cone_beam_volume_from_mesh(
    model_path: Option<&str>,
    mesh: &byroredux_nif::import::ImportedMesh,
) -> Option<FogVolume> {
    let mut path_parts = model_path?.rsplit(['/', '\\']);
    let file = path_parts.next()?;
    let folder = path_parts.next()?;
    let parent = path_parts.next()?;
    let fo3_fnv = folder.eq_ignore_ascii_case("ambient")
        && parent.eq_ignore_ascii_case("effects")
        && file
            .get(..11)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("fxlightbeam"))
        && file
            .get(file.len().saturating_sub(4)..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".nif"))
        // NVStrip mixes this 25-vertex cone with a separate 81-vertex effect
        // mesh. Replacing only one would draw both a volume and painted ray.
        && !file.eq_ignore_ascii_case("fxlightbeamnvstrip.nif")
        && mesh.material.material_kind == byroredux_renderer::MATERIAL_KIND_NO_LIGHTING
        && mesh.positions.len() == 25
        && mesh.indices.len() == 66;
    let oblivion = folder.eq_ignore_ascii_case("misc")
        && parent.eq_ignore_ascii_case("dungeons")
        && file.eq_ignore_ascii_case("lightbeam01.nif")
        && mesh.material.material_kind == 0
        && mesh.positions.len() == 14
        && mesh.indices.len() == 36;
    let repcon = folder.eq_ignore_ascii_case("repcon")
        && parent.eq_ignore_ascii_case("architecture")
        && file.eq_ignore_ascii_case("replightbeams.nif")
        && mesh.material.material_kind == byroredux_renderer::MATERIAL_KIND_NO_LIGHTING
        && mesh.positions.len() == 25
        && mesh.indices.len() == 66;
    if !(fo3_fnv || oblivion || repcon)
        || !mesh.material.has_alpha
        || mesh.colors.len() != mesh.positions.len()
        || !mesh.material.mat_alpha.is_finite()
    {
        return None;
    }

    let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_z, mut max_z) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut top_y = f32::NEG_INFINITY;
    let mut peak_alpha = 0.0f32;
    for (point, color) in mesh.positions.iter().zip(&mesh.colors) {
        let point = Vec3::from_array(*point);
        if !point.is_finite() || !color.iter().all(|channel| channel.is_finite()) {
            return None;
        }
        min_x = min_x.min(point.x);
        max_x = max_x.max(point.x);
        min_z = min_z.min(point.z);
        max_z = max_z.max(point.z);
        top_y = top_y.max(point.y);
        peak_alpha = peak_alpha.max(color[3]);
    }
    let center_x = (min_x + max_x) * 0.5;
    let center_z = (min_z + max_z) * 0.5;
    let mut base_radius = 0.0f32;
    let mut base_y = 0.0f32;
    let mut top_radius = 0.0f32;
    for &point in &mesh.positions {
        let radial = Vec3::new(point[0] - center_x, 0.0, point[2] - center_z).length();
        if radial > base_radius {
            base_radius = radial;
            base_y = point[1];
        }
        if top_y - point[1] < 1.0 {
            top_radius = top_radius.max(radial);
        }
    }
    let height = top_y - base_y;
    if !height.is_finite()
        || height <= 10.0
        || !base_radius.is_finite()
        || !top_radius.is_finite()
        || top_radius <= 1.0
        || base_radius
            <= top_radius
                * if repcon {
                    1.1
                } else if oblivion {
                    1.2
                } else {
                    1.5
                }
        || peak_alpha <= 0.0
    {
        return None;
    }
    let effective_alpha = (peak_alpha * mesh.material.mat_alpha).clamp(0.0, 0.95);
    if effective_alpha <= 1.0e-4 {
        return None;
    }
    let extinction_per_meter = if oblivion {
        // The Oblivion cylinder's vertex alpha is uniformly 1; its texture
        // supplies the visual falloff. A fixed modest dust coefficient avoids
        // interpreting that opaque vertex multiplier as 95% optical depth.
        0.12
    } else {
        let height_metres = height / WORLD_UNITS_PER_METER;
        (-(1.0 - effective_alpha).ln() / height_metres).clamp(0.001, 0.3)
    };
    Some(FogVolume {
        bounds: Some(FogBounds {
            center: Vec3::new(center_x, (top_y + base_y) * 0.5, center_z),
            rotation: Quat::IDENTITY,
            half_extents: Vec3::new(base_radius, height * 0.5, top_radius),
            shape: FogShape::Cone,
        }),
        extinction_per_meter,
        single_scatter_albedo: [0.9; 3],
        edge_softness: 0.45,
        profile: if oblivion || repcon {
            FogProfile::LightShaft
        } else {
            FogProfile::Homogeneous
        },
        emissive_radiance: [0.0; 3],
        emission_temperature_k: 0.0,
        source: FogSource::AuthoredMesh,
    })
}

/// New Vegas's Nellis hangar beam asset is painted light: cards drawn where a
/// shaft should appear, not where the shell has an opening. Returning an empty
/// list claims the mesh, so it is neither drawn nor turned into fog. The
/// hangar's shafts come from the froxel sun passing the real window cut-outs
/// (see [`daylight_backdrop_material_flags`]).
pub(crate) fn fnv_nellis_hangar_beam_volumes_from_mesh(
    model_path: Option<&str>,
    mesh: &byroredux_nif::import::ImportedMesh,
) -> Option<Vec<FogVolume>> {
    let mut parts = model_path?.rsplit(['/', '\\']);
    (parts
        .next()?
        .eq_ignore_ascii_case("NVNellisHangarInteriorLightBeam.nif")
        && parts.next()?.eq_ignore_ascii_case("effects")
        && mesh.material.material_kind == byroredux_renderer::MATERIAL_KIND_NO_LIGHTING
        && mesh.material.has_alpha)
        .then(Vec::new)
}

/// The Nellis hangar interiors are wrapped in one unlit box that stands for
/// the daylight outside; it is what shows through their broken windows. A sun
/// ray has to pass through it, or no sunlight can reach the room. Returns the
/// canonical material flag for that shell and 0 for every other mesh.
pub(crate) fn daylight_backdrop_material_flags(
    model_path: Option<&str>,
    mesh: &byroredux_nif::import::ImportedMesh,
) -> u32 {
    let Some(path) = model_path else {
        return 0;
    };
    let mut parts = path.rsplit(['/', '\\']);
    let is_shell = parts
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("NVNellisHangarInteriorLight.nif"))
        && parts
            .next()
            .is_some_and(|dir| dir.eq_ignore_ascii_case("Nellis AFB"))
        && mesh.material.material_kind == byroredux_renderer::MATERIAL_KIND_NO_LIGHTING
        && !mesh.material.has_alpha;
    if is_shell {
        byroredux_renderer::vulkan::material::material_flag::DAYLIGHT_BACKDROP
    } else {
        0
    }
}

/// #7948 — Fallout 3 and New Vegas interior windows put a flat, opaque, white
/// emissive card a few units behind the glass to stand for the daylight
/// outside: two triangles, untextured or textured plain white, with a blended
/// pane in front of it in the same model. True for such a card. In an
/// interior the cell loader gives it the daylight-backdrop flag
/// ([`daylight_backdrop_material_flags`]): it is drawn as the outdoor sky, and
/// its pane is drawn over that sky at the pane's texture alpha. The card stays
/// the occluder: the models are often solid behind it.
///
/// `texture_path` is the card's resolved base texture; `card` carries the
/// card's transform and `geometry` its vertices (they differ only for an FO4
/// precombine alias). `panes` are the model's blended shapes, each as its
/// transform mesh and its vertex mesh.
pub(crate) fn is_window_daylight_card<'a>(
    texture_path: Option<&str>,
    material: &ImportedMaterial,
    card: &ImportedMesh,
    geometry: &ImportedMesh,
    panes: impl IntoIterator<Item = (&'a ImportedMesh, &'a ImportedMesh)>,
) -> bool {
    window_daylight_card_match(texture_path, material, card, geometry, panes).is_some()
}

fn window_daylight_card_match<'a>(
    texture_path: Option<&str>,
    material: &ImportedMaterial,
    card: &ImportedMesh,
    geometry: &ImportedMesh,
    panes: impl IntoIterator<Item = (&'a ImportedMesh, &'a ImportedMesh)>,
) -> Option<()> {
    let white_texture = texture_path.is_none_or(|path| {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        name.eq_ignore_ascii_case("white.dds") || name.eq_ignore_ascii_case("fxwhite.dds")
    });
    if !white_texture
        || material.has_alpha
        || material.alpha_test
        || material.is_decal
        || material.textures.emissive.is_some()
        // NaN-safe: a NaN emission fails the match.
        || material.emissive_mult.is_nan()
        || material.emissive_mult <= 0.0
        || material.emissive_color.iter().any(|&c| c.is_nan() || c < 0.99)
        || geometry.indices.len() != 6
        || !(3..=6).contains(&geometry.positions.len())
    {
        return None;
    }
    let points: Vec<Vec3> = geometry.positions.iter().map(|&p| Vec3::from_array(p)).collect();
    if !points.iter().all(|p| p.is_finite()) {
        return None;
    }
    let triangle = geometry.indices[..3]
        .iter()
        .map(|&i| points.get(i as usize).copied())
        .collect::<Option<Vec<_>>>()?;
    let edges = [triangle[1] - triangle[0], triangle[2] - triangle[1], triangle[0] - triangle[2]];
    let normal = edges[0].cross(edges[1]).try_normalize()?;
    let longest = edges
        .iter()
        .copied()
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))?;
    let u = (longest - normal * longest.dot(normal)).try_normalize()?;
    let v = normal.cross(u);
    let plane = triangle[0].dot(normal);
    if points.iter().any(|p| (p.dot(normal) - plane).abs() > 0.5) {
        return None;
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for p in &points {
        let local = Vec3::new(p.dot(u), p.dot(v), p.dot(normal));
        lo = lo.min(local);
        hi = hi.max(local);
    }
    let half = (hi - lo) * 0.5;
    if half.x < 8.0 || half.y < 8.0 {
        return None;
    }
    let mid = (hi + lo) * 0.5;
    let center = u * mid.x + v * mid.y + normal * plane;

    // A pane must lie close to the card's plane and overlap its rectangle:
    // that is what makes the card the view through a window rather than a
    // lamp's glow quad beside a blended shade.
    let to_model = |mesh: &ImportedMesh, p: Vec3| {
        Vec3::from_array(mesh.translation)
            + Quat::from_array(mesh.rotation) * (p * mesh.scale)
    };
    let card_rotation = Quat::from_array(card.rotation);
    if !card_rotation.is_finite() || card.scale.is_nan() || card.scale <= 0.0 {
        return None;
    }
    let to_card = |p: Vec3| {
        card_rotation.inverse() * (p - Vec3::from_array(card.translation)) / card.scale
    };
    let card_area = 4.0 * half.x * half.y;
    let has_pane = panes.into_iter().any(|(pane, pane_geometry)| {
        let (mut plo, mut phi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for &p in &pane_geometry.positions {
            let local = to_card(to_model(pane, Vec3::from_array(p))) - center;
            let local = Vec3::new(local.dot(u), local.dot(v), local.dot(normal));
            if !local.is_finite() || local.z.abs() > WINDOW_CARD_PANE_DEPTH_BU {
                return false;
            }
            plo = plo.min(local);
            phi = phi.max(local);
        }
        let overlap_x = (phi.x.min(half.x) - plo.x.max(-half.x)).max(0.0);
        let overlap_y = (phi.y.min(half.y) - plo.y.max(-half.y)).max(0.0);
        !pane_geometry.positions.is_empty() && overlap_x * overlap_y >= 0.25 * card_area
    });
    has_pane.then_some(())
}

/// FNV's SuperWide effect is a broad, faded mesh placed chiefly beside LIGH
/// records in sealed interiors. Its upper ring is not evidence of outdoor sky,
/// so keep it a passive cone instead of marking it as a solar aperture.
pub(crate) fn fnv_superwide_beam_volume_from_mesh(
    model_path: Option<&str>,
    mesh: &byroredux_nif::import::ImportedMesh,
) -> Option<FogVolume> {
    let path = model_path?.replace('/', "\\").to_ascii_lowercase();
    if !path.ends_with("effects\\ambient\\fxlightbeamsuperwide01.nif")
        || mesh.material.material_kind != byroredux_renderer::MATERIAL_KIND_NO_LIGHTING
        || !mesh.material.has_alpha
        || mesh.positions.len() != 40
        || mesh.indices.len() != 93
        || mesh.colors.len() != 40
        || !mesh.material.mat_alpha.is_finite()
    {
        return None;
    }
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut outer_radius = 0.0f32;
    let mut peak_alpha = 0.0f32;
    for (position, color) in mesh.positions.iter().zip(&mesh.colors) {
        let point = Vec3::from_array(*position);
        if !point.is_finite() || !color.iter().all(|channel| channel.is_finite()) {
            return None;
        }
        min_y = min_y.min(point.y);
        max_y = max_y.max(point.y);
        outer_radius = outer_radius.max(point.x.hypot(point.z));
        peak_alpha = peak_alpha.max(color[3]);
    }
    let height = max_y - min_y;
    if height <= 10.0 || outer_radius <= 1.0 {
        return None;
    }
    let source_radius = mesh
        .positions
        .iter()
        .filter(|point| max_y - point[1] <= 1.0)
        .map(|point| point[0].hypot(point[2]))
        .fold(0.0f32, f32::max);
    let effective_alpha = (peak_alpha * mesh.material.mat_alpha).clamp(0.0, 0.95);
    if source_radius <= 1.0 || source_radius >= outer_radius || effective_alpha <= 1.0e-4 {
        return None;
    }
    Some(FogVolume {
        bounds: Some(FogBounds {
            center: Vec3::new(0.0, (min_y + max_y) * 0.5, 0.0),
            rotation: Quat::IDENTITY,
            half_extents: Vec3::new(outer_radius, height * 0.5, source_radius),
            shape: FogShape::Cone,
        }),
        extinction_per_meter: (-(1.0 - effective_alpha).ln() / (height / WORLD_UNITS_PER_METER))
            .clamp(0.001, 0.3),
        single_scatter_albedo: [0.9; 3],
        edge_softness: 0.65,
        profile: FogProfile::Homogeneous,
        emissive_radiance: [0.0; 3],
        emission_temperature_k: 0.0,
        source: FogSource::AuthoredMesh,
    })
}

/// The two vault-window meshes form short, horizontal, many-sided fans.
/// Their nearby LIGH placements supply illumination; the mesh itself only
/// contributes a bounded medium and never declares a sky aperture.
pub(crate) fn vault_window_beam_volume_from_mesh(
    model_path: Option<&str>,
    mesh: &byroredux_nif::import::ImportedMesh,
) -> Option<FogVolume> {
    let path = model_path?.replace('/', "\\").to_ascii_lowercase();
    if !(path.ends_with("effects\\ambient\\fxlightbeamsvaultwidow01.nif")
        || path.ends_with("effects\\ambient\\fxlightbeamsvaultwidow02.nif"))
        || mesh.material.material_kind != byroredux_renderer::MATERIAL_KIND_NO_LIGHTING
        || !mesh.material.has_alpha
        || mesh.positions.len() != 80
        || mesh.indices.len() != 360
        || mesh.colors.len() != 80
        || !mesh.material.mat_alpha.is_finite()
    {
        return None;
    }
    let first = Vec3::from_array(mesh.positions[0]);
    if !first.is_finite() {
        return None;
    }
    let (mut lower, mut upper) = (first, first);
    let mut peak_alpha = 0.0f32;
    for (position, color) in mesh.positions.iter().zip(&mesh.colors) {
        let point = Vec3::from_array(*position);
        if !point.is_finite() || !color.iter().all(|channel| channel.is_finite()) {
            return None;
        }
        lower = lower.min(point);
        upper = upper.max(point);
        peak_alpha = peak_alpha.max(color[3]);
    }
    let half_extents = (upper - lower) * 0.5;
    let effective_alpha = (peak_alpha * mesh.material.mat_alpha).clamp(0.0, 0.95);
    if half_extents.min_element() <= 1.0 || effective_alpha <= 1.0e-4 {
        return None;
    }
    Some(FogVolume {
        bounds: Some(FogBounds {
            center: (lower + upper) * 0.5,
            rotation: Quat::IDENTITY,
            half_extents,
            shape: FogShape::Box,
        }),
        extinction_per_meter: (-(1.0 - effective_alpha).ln()
            / (2.0 * half_extents.max_element() / WORLD_UNITS_PER_METER))
            .clamp(0.001, 0.3),
        single_scatter_albedo: [0.9; 3],
        edge_softness: 0.5,
        profile: FogProfile::Homogeneous,
        emissive_radiance: [0.0; 3],
        emission_temperature_k: 0.0,
        source: FogSource::AuthoredMesh,
    })
}

/// FO4's common emergency, fluorescent, and dusty lamp shafts are alpha
/// effect meshes with no light of their own. Replace the beam submeshes with
/// a passive medium; keep the separate glow disks in multi-mesh NIFs so the
/// fixture itself remains visible. These families are overwhelmingly placed
/// beside LIGH records, and their shapes do not authorize outdoor sunlight.
pub(crate) fn fo4_ambient_lamp_beam_volume_from_mesh(
    model_path: Option<&str>,
    mesh: &byroredux_nif::import::ImportedMesh,
) -> Option<FogVolume> {
    let mut parts = model_path?.rsplit(['/', '\\']);
    let file = parts.next()?;
    if !parts.next()?.eq_ignore_ascii_case("ambient")
        || !parts.next()?.eq_ignore_ascii_case("effects")
        || mesh.material.material_kind != byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER
        || !mesh.material.has_alpha
        || mesh.colors.len() != mesh.positions.len()
        || !mesh.material.mat_alpha.is_finite()
    {
        return None;
    }
    let file = file.to_ascii_lowercase();
    let signature = (mesh.positions.len(), mesh.indices.len());
    let horizontal = matches!(
        file.as_str(),
        "fluorescentlightbeam.nif" | "fluorescentlightbeamthin.nif"
    );
    let matches_beam = match file.as_str() {
        "emergencylightbeam01.nif" | "emergencylightbeamset.nif" => signature == (242, 1080),
        "emergencylightbeamsetshort01.nif" => signature == (300, 960),
        "emergencylightbeamshort.nif" => signature == (150, 480),
        "fluorescentlightbeam.nif" | "fluorescentlightbeamthin.nif" => signature == (114, 504),
        "lightbeamthindusty01.nif" | "lightbeamthindustyshort02bright.nif" => {
            signature == (90, 288) || signature == (60, 192)
        }
        "lightbeamthindustyshort.nif" => signature == (30, 96),
        "lightbeamthindustyshort02.nif" => signature == (90, 288),
        _ => false,
    };
    if !matches_beam {
        return None;
    }
    let first = Vec3::from_array(*mesh.positions.first()?);
    if !first.is_finite() {
        return None;
    }
    let (mut lower, mut upper) = (first, first);
    let mut peak_alpha = 0.0f32;
    for (position, color) in mesh.positions.iter().zip(&mesh.colors) {
        let point = Vec3::from_array(*position);
        if !point.is_finite() || !color.iter().all(|channel| channel.is_finite()) {
            return None;
        }
        lower = lower.min(point);
        upper = upper.max(point);
        peak_alpha = peak_alpha.max(color[3]);
    }
    let half_extents = (upper - lower) * 0.5;
    let effective_alpha = (peak_alpha * mesh.material.mat_alpha).clamp(0.0, 0.95);
    if half_extents.min_element() <= 1.0 || effective_alpha <= 1.0e-4 {
        return None;
    }
    // The emergency fans have a real broad base and narrow top. The dusty
    // variants end at a point and swell mid-span, so an ellipsoid better fits
    // those than an inverted cone. Read the taper from geometry rather than
    // the asset name; the far-out alpha-zero card corners then do not set
    // the volume radius.
    let center = (lower + upper) * 0.5;
    let end_band = ((upper.y - lower.y) * 0.02).max(1.0);
    let (mut low_radius, mut high_radius) = (0.0f32, 0.0f32);
    for point in &mesh.positions {
        let radial = (point[0] - center.x).hypot(point[2] - center.z);
        if point[1] - lower.y <= end_band {
            low_radius = low_radius.max(radial);
        }
        if upper.y - point[1] <= end_band {
            high_radius = high_radius.max(radial);
        }
    }
    let tapered = !horizontal && high_radius > 1.0 && low_radius > high_radius * 1.5;
    let (shape, bounds_extents) = if horizontal {
        (FogShape::Box, half_extents)
    } else if tapered {
        (
            FogShape::Cone,
            Vec3::new(low_radius, half_extents.y, high_radius),
        )
    } else {
        (FogShape::Ellipsoid, half_extents)
    };
    Some(FogVolume {
        bounds: Some(FogBounds {
            center,
            rotation: Quat::IDENTITY,
            half_extents: bounds_extents,
            shape,
        }),
        extinction_per_meter: (-(1.0 - effective_alpha).ln()
            / (2.0 * half_extents.max_element() / WORLD_UNITS_PER_METER))
            .clamp(0.001, 0.3),
        single_scatter_albedo: [0.9; 3],
        edge_softness: 0.5,
        profile: FogProfile::Homogeneous,
        emissive_radiance: [0.0; 3],
        emission_temperature_k: 0.0,
        source: FogSource::AuthoredMesh,
    })
}

const FOG_TOKENS: [&str; 6] = ["fog", "smoke", "mist", "steam", "vapor", "cloud"];

fn has_fog_token(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    FOG_TOKENS.iter().any(|token| value.contains(token))
        || value
            .split(|character: char| !character.is_ascii_alphanumeric())
            .any(|component| component.starts_with("dust") || component.starts_with("fxdust"))
}

/// #7538 — classify mesh assets by their own name. The SteamT kit's directory
/// and packed names such as bricksteamt02 can label ordinary architecture.
pub(crate) fn has_mesh_fog_token(value: &str) -> bool {
    let file = value.rsplit(['/', '\\']).next().unwrap_or(value);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    stem.to_ascii_lowercase()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|word| {
            let word = word.strip_prefix("fx").unwrap_or(word);
            FOG_TOKENS.iter().any(|token| word.starts_with(token)) || word.starts_with("dust")
        })
}

#[cfg(test)]
mod tests {

    #[test]
    fn fog_colour_radiance_encodes_back_to_the_authored_display_value() {
        // The output pass sRGB-encodes linear radiance; the decoded fog
        // colour must come back out as the authored display value.
        let encode = |v: f32| {
            if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            }
        };
        for authored in [[0.16, 0.17, 0.19], [0.0, 0.5, 1.0], [0.02, 0.04045, 0.9]] {
            let radiance = super::fog_colour_radiance(authored);
            for (a, r) in authored.iter().zip(radiance) {
                assert!(r <= *a, "decoded fog must not brighten: {a} -> {r}");
                assert!((encode(r) - a).abs() < 1.0e-4, "{a} -> {r} -> {}", encode(r));
            }
        }
        // FNV Atomic Wrangler XCLL fog 0.16 → ~0.022 linear (≈41/255 on screen).
        assert!((super::fog_colour_radiance([0.16; 3])[0] - 0.0222).abs() < 5.0e-4);
        assert_eq!(super::fog_colour_radiance([f32::NAN, -1.0, 0.0]), [0.0; 3]);
    }
    use super::*;

    #[test]
    fn sky_aperture_adds_clear_air_dust_without_overriding_stronger_fog() {
        let clear = FogMedium::DISABLED;
        assert_eq!(
            clear
                .with_sky_aperture_dust_floor(false)
                .extinction_per_meter,
            0.0
        );
        assert_eq!(
            clear
                .with_sky_aperture_dust_floor(true)
                .extinction_per_meter,
            0.005
        );
        let authored = FogMedium {
            extinction_per_meter: 0.02,
            ..clear
        };
        assert_eq!(
            authored
                .with_sky_aperture_dust_floor(true)
                .extinction_per_meter,
            0.02
        );
    }

    /// The fire path is env-gated for A/B; every test below asserts the
    /// enabled behaviour, so skip rather than fail if a developer has the
    /// escape hatch set in their shell.
    fn fire_path_active() -> bool {
        fire_volumes_enabled()
    }

    #[test]
    fn additive_flame_emitter_becomes_an_emissive_medium() {
        if !fire_path_active() {
            return;
        }
        let volume = fire_volume_from_particle("TorchFire01", &ParticleEmitter::torch_flame())
            .expect("an additive flame emitter must become an emissive medium");
        assert!(volume.is_emissive(), "a flame must carry an emission term");
        assert!(volume.is_renderable());
        assert_eq!(
            volume.emission_temperature_k,
            CombustionRegime::FLAME.temperature_k()
        );
        // Blackbody hue at flame temperature: warm, red-dominant.
        let [r, g, b] = volume.emissive_radiance;
        assert!(
            r > g && g > b,
            "flame emission must be warm, got {:?}",
            [r, g, b]
        );
        // Soot absorbs far more than it scatters — this is what makes the
        // emission term dominant rather than decorative.
        assert!(volume.single_scatter_albedo[0] < 0.5);
    }

    #[test]
    fn gas_flame_uses_a_hotter_bluer_source_regime() {
        if !fire_path_active() {
            return;
        }
        let ordinary = fire_volume_from_particle("TorchFire01", &ParticleEmitter::torch_flame())
            .expect("ordinary flame");
        let gas = fire_volume_from_particle("NaturalGasFlame01", &ParticleEmitter::torch_flame())
            .expect("gas flame");
        assert_eq!(
            gas.emission_temperature_k,
            CombustionRegime::GAS_FLAME.temperature_k()
        );
        assert!(gas.emission_temperature_k > ordinary.emission_temperature_k);
        let ordinary_blue_ratio =
            ordinary.emissive_radiance[2] / ordinary.emissive_radiance[0].max(1.0e-6);
        let gas_blue_ratio = gas.emissive_radiance[2] / gas.emissive_radiance[0].max(1.0e-6);
        assert!(
            gas_blue_ratio > ordinary_blue_ratio,
            "gas flame must shift blueward: ordinary {:?}, gas {:?}",
            ordinary.emissive_radiance,
            gas.emissive_radiance
        );
    }

    /// Embers are cooler than flame, so they must be both redder AND
    /// dramatically dimmer. The second half is the part a hand-authored
    /// colour ramp always gets wrong.
    #[test]
    fn embers_are_cooler_dimmer_and_redder_than_flame() {
        if !fire_path_active() {
            return;
        }
        let flame = fire_volume_from_particle("TorchFire01", &ParticleEmitter::torch_flame())
            .expect("flame");
        let embers =
            fire_volume_from_particle("FireEmbers01", &ParticleEmitter::embers()).expect("embers");

        assert!(embers.emission_temperature_k < flame.emission_temperature_k);

        let flame_luma = byroredux_core::radiometry::linear_srgb_luminance(flame.emissive_radiance);
        let ember_luma =
            byroredux_core::radiometry::linear_srgb_luminance(embers.emissive_radiance);
        assert!(
            ember_luma < flame_luma * 0.25,
            "embers ({ember_luma}) must be far dimmer than flame ({flame_luma}) — \
             the T^4 plus spectral-shift coupling, not a small tint difference"
        );

        // Hue is compared on GREEN over red, not blue over red. Across the
        // whole flame/ember range the blue primary is outside the sRGB gamut
        // and clamps to exactly zero, so a blue-based ratio is 0 for both and
        // discriminates nothing. Green is well inside the gamut and is what
        // actually separates a deep-red ember from a yellow-orange flame.
        let warmth = |c: [f32; 3]| c[1] / c[0].max(1.0e-6);
        assert!(
            warmth(embers.emissive_radiance) < warmth(flame.emissive_radiance),
            "cooler embers must be relatively redder than the flame: \
             embers {:?} vs flame {:?}",
            embers.emissive_radiance,
            flame.emissive_radiance
        );
    }

    /// Ember naming wins over flame naming, because vanilla content hosts
    /// ember emitters under parents whose names also say "fire".
    #[test]
    fn ember_naming_takes_precedence_over_a_fire_host() {
        assert_eq!(
            fire_regime("FireEmberSpray", Some("textures\\effects\\embers_d.dds")),
            Some(CombustionRegime::EMBER)
        );
        assert_eq!(
            fire_regime("CampfireFlame", Some("textures\\effects\\flame.dds")),
            Some(CombustionRegime::FLAME)
        );
    }

    /// Regression for the classifier's original blend-mode gate, which
    /// rejected every flame in Skyrim's `WhiterunBanneredMare` because
    /// vanilla authors them ALPHA-OVER, not additive. These are the exact
    /// host/texture pairs observed in that cell's engine log.
    #[test]
    fn vanilla_skyrim_alpha_over_flames_are_classified_as_fire() {
        for (host, texture) in [
            (
                "FlamesSmall03-Emitter",
                "textures\\effects\\fxfireatlas02.dds",
            ),
            (
                "FlamesSmall01-Emitter",
                "textures\\effects\\fxfireatlas02.dds",
            ),
            (
                "Firearticles-Emitter",
                "textures\\effects\\fxfirecolumnanimloop.dds",
            ),
        ] {
            assert_eq!(
                fire_regime(host, Some(texture)),
                Some(CombustionRegime::FLAME),
                "{host} / {texture} is a vanilla Skyrim flame emitter and must \
                 classify as fire regardless of its alpha-over blend mode"
            );
        }
    }

    /// The sibling half of the same cell: its smoke emitters must stay smoke.
    #[test]
    fn vanilla_skyrim_smoke_emitters_stay_passive() {
        for host in ["smoke02-Emitter", "smoke-Emitter"] {
            assert_eq!(
                fire_regime(host, Some("textures\\effects\\smokeparticles01.dds")),
                None,
                "{host} emits smoke and must never be classified as fire"
            );
        }
    }

    /// Blue magic sparkles are not thermal. Inventing a temperature for them
    /// would fabricate physics that the authored content never described.
    #[test]
    fn magic_sparkles_stay_on_the_billboard_path() {
        assert_eq!(
            fire_regime(
                "MagicSparkleEmitter",
                Some("textures\\effects\\glowsoft01.dds")
            ),
            None
        );
        assert!(fire_volume_from_particle(
            "MagicSparkleEmitter",
            &ParticleEmitter::magic_sparkles()
        )
        .is_none());
    }

    /// A fog token means smoke, never fire, regardless of what else the name
    /// says — a plume rising off a fire is routinely named for the fire, and
    /// the fog token describes what is actually emitted.
    #[test]
    fn a_fog_token_always_wins_over_a_thermal_one() {
        assert_eq!(fire_regime("CampfireSmoke", Some("smoke.dds")), None);
        assert_eq!(fire_regime("TorchSteamVent", Some("steam.dds")), None);
        let mut alpha_over_smoke = ParticleEmitter::smoke();
        alpha_over_smoke.dst_blend = 7;
        assert!(fire_volume_from_particle("CampfireSmoke01", &alpha_over_smoke).is_none());
    }

    /// Blend mode must not gate fire classification in either direction: the
    /// same emitter authored additively or alpha-over is the same fire. This
    /// is the invariant whose absence hid the Bannered Mare miss.
    #[test]
    fn blend_mode_does_not_gate_fire_classification() {
        if !fire_path_active() {
            return;
        }
        let mut additive = ParticleEmitter::torch_flame();
        additive.dst_blend = 0;
        let mut alpha_over = ParticleEmitter::torch_flame();
        alpha_over.dst_blend = 7;

        let a = fire_volume_from_particle("FlamesSmall03-Emitter", &additive)
            .expect("additive flame is fire");
        let b = fire_volume_from_particle("FlamesSmall03-Emitter", &alpha_over)
            .expect("alpha-over flame is equally fire");
        assert_eq!(a.emission_temperature_k, b.emission_temperature_k);
        assert_eq!(a.emissive_radiance, b.emissive_radiance);
    }

    /// The two classifiers must partition emitters, never both claim one.
    #[test]
    fn smoke_and_fire_classifiers_are_disjoint() {
        let cases = [
            ("CampfireSmoke01", ParticleEmitter::smoke()),
            ("TorchFire01", ParticleEmitter::torch_flame()),
            ("FireEmbers01", ParticleEmitter::embers()),
            ("ExplosionFireball01", ParticleEmitter::explosion()),
            ("MagicSparkle", ParticleEmitter::magic_sparkles()),
        ];
        for (host, emitter) in cases {
            let smoke = fog_volume_from_particle(host, &emitter).is_some();
            let fire = fire_volume_from_particle(host, &emitter).is_some();
            let explosion = explosion_volume_from_particle(host, &emitter).is_some();
            assert!(
                u8::from(smoke) + u8::from(fire) + u8::from(explosion) <= 1,
                "{host} was claimed by multiple combustion classifiers"
            );
        }
    }

    #[test]
    fn oil_explosion_is_a_grounded_hot_sphere_with_a_one_shot_timeline() {
        if !fire_path_active() {
            return;
        }
        let emitter = ParticleEmitter::explosion();
        let volume = explosion_volume_from_particle("ExplosionFireball01", &emitter)
            .expect("an explosion emitter must become a transient medium");
        let bounds = volume.bounds.expect("explosion bounds");
        assert_eq!(volume.source, FogSource::ParticleEmitter);
        assert_eq!(volume.profile, FogProfile::OilExplosion);
        assert_eq!(bounds.shape, FogShape::Sphere);
        assert_eq!(bounds.center, Vec3::ZERO);
        assert_eq!(bounds.half_extents, Vec3::splat(bounds.half_extents.x));
        assert_eq!(
            volume.emission_temperature_k,
            CombustionRegime::EXPLOSION.temperature_k()
        );
        assert!(volume.is_emissive());

        let state = combustion_state_from_particle(volume, &emitter, 7.0)
            .expect("an explosion needs a one-shot timeline");
        assert_eq!(state.normalized_age(7.0), Some(0.0));
        assert!(state.normalized_age(7.0 + emitter.life).is_none());
    }

    #[test]
    fn smoke_semantics_win_over_explosion_tokens() {
        let mut emitter = ParticleEmitter::explosion();
        emitter.dst_blend = 7;
        emitter.texture_path = Some("textures\\effects\\explosion_smoke.dds".to_string());
        assert!(explosion_volume_from_particle("ExplosionSmoke", &emitter).is_none());
        assert!(fog_volume_from_particle("ExplosionSmoke", &emitter).is_some());
    }

    #[test]
    fn nuclear_tokens_select_the_high_yield_profile_and_regime() {
        if !fire_path_active() {
            return;
        }
        let emitter = ParticleEmitter::explosion();
        let volume = explosion_volume_from_particle("MiniNukeExplosion", &emitter)
            .expect("a nuclear explosion emitter must become a transient medium");
        assert_eq!(volume.profile, FogProfile::NuclearExplosion);
        assert_eq!(
            volume.emission_temperature_k,
            CombustionRegime::NUCLEAR_EXPLOSION.temperature_k()
        );
        assert!(volume.emissive_radiance.iter().sum::<f32>() > 0.0);

        let weapon_named_emitter = explosion_volume_from_particle("FatMan", &emitter)
            .expect("a weapon-named high-yield emitter must still become nuclear medium");
        assert_eq!(weapon_named_emitter.profile, FogProfile::NuclearExplosion);
    }

    /// Smoke must stay passive — the emission field exists, so it would be
    /// easy to accidentally leak a nonzero value into it.
    #[test]
    fn converted_smoke_remains_passive() {
        let smoke = fog_volume_from_particle("CampfireSmoke01", &ParticleEmitter::smoke())
            .expect("smoke converts");
        assert!(!smoke.is_emissive());
        assert_eq!(smoke.emission_temperature_k, 0.0);
    }

    /// Optical depth is pinned by construction, so a bonfire is exactly as
    /// translucent as a candle rather than turning opaque with size.
    #[test]
    fn flame_optical_depth_is_size_invariant() {
        if !fire_path_active() {
            return;
        }
        let mut small = ParticleEmitter::torch_flame();
        small.shape = EmitterShape::Sphere { radius: 1.0 };
        let mut large = ParticleEmitter::torch_flame();
        large.shape = EmitterShape::Sphere { radius: 40.0 };

        for emitter in [small, large] {
            let volume = fire_volume_from_particle("Fire", &emitter).expect("flame");
            let half = volume.bounds.expect("bounded").half_extents;
            let width_m = 2.0 * half.x.min(half.z) / WORLD_UNITS_PER_METER;
            let optical_depth = volume.extinction_per_meter * width_m;
            assert!(
                (optical_depth - FLAME_OPTICAL_DEPTH).abs() < 1.0e-3,
                "optical depth drifted to {optical_depth} for half extents {half:?}"
            );
        }
    }

    /// `medium_from_particle` is the single entry point both spawn paths use;
    /// it must route each emitter family to the right medium.
    #[test]
    fn medium_entry_point_routes_both_families() {
        assert!(
            medium_from_particle("CampfireSmoke01", &ParticleEmitter::smoke())
                .is_some_and(|v| !v.is_emissive())
        );
        if fire_path_active() {
            assert!(
                medium_from_particle("TorchFire01", &ParticleEmitter::torch_flame())
                    .is_some_and(|v| v.is_emissive())
            );
            assert!(
                medium_from_particle("ExplosionFireball", &ParticleEmitter::explosion())
                    .is_some_and(|v| v.profile == FogProfile::OilExplosion)
            );
        }
        assert!(medium_from_particle("MagicSparkle", &ParticleEmitter::magic_sparkles()).is_none());
    }

    #[test]
    fn invalid_or_disabled_ramps_produce_no_medium() {
        assert_eq!(fit_legacy_fog_extinction(100.0, 100.0, None), 0.0);
        assert_eq!(fit_legacy_fog_extinction(200.0, 100.0, None), 0.0);
        assert_eq!(fit_legacy_fog_extinction(f32::NAN, 100.0, None), 0.0);
        assert_eq!(fit_legacy_fog_extinction(0.0, 1000.0, Some(0.0)), 0.0);
    }

    #[test]
    fn fitted_medium_beats_clear_air_for_a_typical_fnv_cell() {
        let near_world = 64.0;
        let far_world = 4000.0;
        let sigma = fit_legacy_fog_extinction(near_world, far_world, None);
        let near_m = near_world / WORLD_UNITS_PER_METER;
        let far_m = far_world / WORLD_UNITS_PER_METER;
        assert!(sigma.is_finite() && sigma > 0.0);
        assert!(
            weighted_fit_error(sigma, near_m, far_m, 1.0, 1.0)
                < weighted_fit_error(0.0, near_m, far_m, 1.0, 1.0)
        );
    }

    #[test]
    fn near_field_weight_prevents_fitting_only_the_far_endpoint() {
        let near_world = 350.0;
        let far_world = 7000.0;
        let sigma = fit_legacy_fog_extinction(near_world, far_world, None);
        let near_m = near_world / WORLD_UNITS_PER_METER;
        let far_m = far_world / WORLD_UNITS_PER_METER;
        let far_endpoint_sigma = -(0.001_f32).ln() / far_m;
        let fitted_near_error = ((-sigma * near_m).exp() - 1.0).abs();
        let endpoint_near_error = ((-far_endpoint_sigma * near_m).exp() - 1.0).abs();
        assert!(fitted_near_error < endpoint_near_error);
    }

    #[test]
    fn lower_authored_max_opacity_fits_lower_extinction() {
        let full = fit_legacy_fog_extinction(0.0, 8000.0, Some(1.0));
        let capped = fit_legacy_fog_extinction(0.0, 8000.0, Some(0.5));
        assert!(capped > 0.0);
        assert!(capped < full);
    }

    #[test]
    fn canonical_weather_blend_never_reconstructs_a_legacy_ramp() {
        let day = FogMedium::from_legacy_ramp(0.0, 20_000.0, None);
        let night = FogMedium::from_legacy_ramp(0.0, 5000.0, None);
        let dusk = day.lerp(night, 0.5);
        assert_eq!(
            dusk.extinction_per_meter,
            (day.extinction_per_meter + night.extinction_per_meter) * 0.5
        );
        assert!(dusk.extinction_per_meter > day.extinction_per_meter);
        assert!(dusk.extinction_per_meter < night.extinction_per_meter);
    }

    #[test]
    fn smoke_particle_becomes_a_finite_ellipsoid() {
        let emitter = ParticleEmitter::smoke();
        let volume = fog_volume_from_particle("CampfireSmoke", &emitter).unwrap();
        let bounds = volume.bounds.unwrap();
        assert_eq!(bounds.shape, FogShape::Ellipsoid);
        assert!(bounds.half_extents.y > bounds.half_extents.x);
        assert!(volume.extinction_per_meter.is_finite());
        assert!(volume.extinction_per_meter > 0.0);
        assert!(volume.is_renderable());
    }

    #[test]
    fn additive_and_non_fog_particles_keep_billboards() {
        assert!(fog_volume_from_particle("FireSparks", &ParticleEmitter::embers()).is_none());
        assert!(
            fog_volume_from_particle("MagicGlow", &ParticleEmitter::magic_sparkles()).is_none()
        );

        let mut alpha_over_flame = ParticleEmitter::torch_flame();
        alpha_over_flame.dst_blend = 7;
        assert!(fog_volume_from_particle("TorchFlame", &alpha_over_flame).is_none());
    }

    #[test]
    fn generic_host_can_be_classified_by_authored_texture() {
        let mut emitter = ParticleEmitter::smoke();
        emitter.texture_path = Some("textures\\fx\\groundmist01.dds".to_string());
        assert!(fog_volume_from_particle("EmitterNode", &emitter).is_some());
    }

    #[test]
    fn smoke_texture_overrides_a_generic_particle_host() {
        let preset = particle_preset(
            "SuperSpray01-Emitter",
            Some("textures\\effects\\fxsmokewispsthin01.dds"),
        );
        assert_eq!(preset.dst_blend, 7);
        assert_eq!(preset.start_color, ParticleEmitter::smoke().start_color);

        let sparks = particle_preset("FireSparks", None);
        assert_eq!(sparks.start_size, ParticleEmitter::embers().start_size);
        assert_eq!(sparks.dst_blend, 0);

        let flash = particle_preset("EmitterNode", Some("textures\\effects\\flash01.dds"));
        assert_eq!(flash.dst_blend, ParticleEmitter::torch_flame().dst_blend);
    }

    #[test]
    fn zero_endpoint_smoke_curve_uses_a_finite_density_fallback() {
        let mut emitter = particle_preset(
            "SuperSpray01-Emitter",
            Some("textures\\effects\\fxsmokewispsthin01.dds"),
        );
        emitter.start_color[3] = 0.0;
        emitter.end_color[3] = 0.0;
        emitter.rate = 35.0;
        emitter.life = 8.333;
        emitter.start_size = 1.5;
        emitter.end_size = 1.5;

        let volume = fog_volume_from_particle("SuperSpray01-Emitter", &emitter).unwrap();
        assert!(volume.extinction_per_meter.is_finite());
        assert!(volume.extinction_per_meter > 0.0);
        assert_eq!(volume.single_scatter_albedo, SMOKE_FALLBACK_ALBEDO);
    }

    #[test]
    fn explosion_texture_selects_the_impulse_preset_before_flame() {
        let preset = particle_preset(
            "FireEmitter",
            Some("textures\\effects\\explosionfireball01.dds"),
        );
        assert_eq!(preset.life, ParticleEmitter::explosion().life);
        assert_eq!(preset.end_size, ParticleEmitter::explosion().end_size);
    }

    #[test]
    fn dust_requires_a_component_boundary() {
        assert!(has_fog_token("textures\\effects\\fxdustcloud01.dds"));
        assert!(has_fog_token("textures/effects/dust_plume.dds"));
        assert!(!has_fog_token(
            "textures\\dungeons\\industrial\\wastelandfakesky01.dds"
        ));
    }

    #[test]
    fn alpha_fog_quad_is_extruded_into_a_box_medium() {
        let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
            vec![
                [-20.0, 0.0, -10.0],
                [20.0, 0.0, -10.0],
                [20.0, 0.0, 10.0],
                [-20.0, 0.0, 10.0],
            ],
            vec![[0.7, 0.8, 0.9, 0.5]; 4],
            vec![[0.0, 1.0, 0.0]; 4],
            Vec::new(),
            vec![[0.0, 0.0]; 4],
            vec![0, 1, 2, 0, 2, 3],
        );
        mesh.material.has_alpha = true;
        mesh.material.dst_blend_mode = 7;
        let volume = fog_volume_from_mesh(
            Some("meshes\\fx\\fxmistlow01.nif"),
            None,
            None,
            &mesh.material,
            &mesh,
        )
        .unwrap();
        let bounds = volume.bounds.unwrap();
        assert_eq!(bounds.shape, FogShape::Box);
        assert!(bounds.half_extents.y >= 4.0);
        assert!(volume.extinction_per_meter.is_finite());
    }

    #[test]
    fn ordinary_alpha_surface_is_not_reclassified_as_fog() {
        let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![[1.0; 4]; 3],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![0, 1, 2],
        );
        mesh.material.has_alpha = true;
        mesh.material.dst_blend_mode = 7;
        for texture in [
            "textures\\architecture\\window.dds",
            "textures\\interiors\\steamt\\bricksteamt02_d.dds",
            "textures/interiors/steamt/mudground02_d.dds",
        ] {
            assert!(
                fog_volume_from_mesh(
                    Some("meshes\\architecture\\windowpane.nif"),
                    Some(texture),
                    None,
                    &mesh.material,
                    &mesh,
                )
                .is_none(),
                "{texture}"
            );
        }
        for texture in [
            "textures/effects/misttilelight_d.dds",
            "textures/effects/smoke01.dds",
        ] {
            assert!(fog_volume_from_mesh(None, Some(texture), None, &mesh.material, &mesh).is_some());
        }
    }

    #[test]
    fn window_beam_card_becomes_scattering_volume_only_for_window_asset() {
        let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
            vec![[-66.0, -183.0, 0.0], [64.0, 15.0, 0.0]],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        mesh.material.material_kind = byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER;
        mesh.material.has_alpha = true;
        let volume =
            window_beam_volume_from_mesh(Some("Meshes/Effects/Ambient/WindowLightBeam.nif"), &mesh)
                .unwrap();
        let bounds = volume.bounds.unwrap();
        assert_eq!(bounds.shape, FogShape::Box);
        assert_eq!(volume.profile, FogProfile::LightShaft);
        assert!(bounds.half_extents.z > 0.0, "flat card needs a 3D volume");
        assert!(volume.is_renderable());
        assert_eq!(volume.emissive_radiance, [0.0; 3]);
        assert!(window_beam_volume_from_mesh(
            Some("Effects\\Ambient\\FluorescentLightBeam.nif"),
            &mesh,
        )
        .is_none());
        assert!(window_beam_volume_from_mesh(
            Some("Effects\\Ambient\\EmergencyLightBeam01.nif"),
            &mesh,
        )
        .is_none());
        mesh.positions[1][2] = 8.0;
        assert!(
            window_beam_volume_from_mesh(Some("Effects/Ambient/WindowLightBeam.nif"), &mesh,)
                .is_none(),
            "a non-planar mesh cannot declare a window aperture"
        );
    }

    #[test]
    fn oblivion_dungeon_beam_card_gets_width_scaled_depth() {
        let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
            vec![
                [-15.0, 0.0, -1.0],
                [15.0, 0.0, 344.0],
                [-15.0, 0.0, 344.0],
                [15.0, 0.0, -1.0],
            ],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![0; 6],
        );
        mesh.material.has_alpha = true;
        let volume = oblivion_dungeon_beam_volume_from_mesh(
            Some("Meshes\\Dungeons\\Misc\\FX\\FXLightBeamLong01.nif"),
            &mesh,
        )
        .unwrap();
        let bounds = volume.bounds.unwrap();
        assert_eq!(bounds.shape, FogShape::Box);
        assert!((bounds.half_extents.x - 15.0).abs() < 1.0e-4);
        assert!((bounds.half_extents.y - 11.25).abs() < 1.0e-4);
        assert!((bounds.half_extents.z - 172.5).abs() < 1.0e-4);
        assert_eq!(volume.emissive_radiance, [0.0; 3]);
        assert!(volume.is_renderable());
        for path in [
            "Meshes\\Oblivion\\Environment\\FXOblivionLightBeamLong01.nif",
            "Oblivion\\Environment\\FXOblivionLightBeam01.nif",
        ] {
            assert!(
                oblivion_dungeon_beam_volume_from_mesh(Some(path), &mesh).is_some(),
                "the realm card shares the dungeon asset's geometry and texture: {path}"
            );
        }
        assert!(oblivion_dungeon_beam_volume_from_mesh(
            Some("Dungeons\\Misc\\FX\\FXLightBeamPink01.nif"),
            &mesh,
        )
        .is_none());
    }

    #[test]
    fn oblivion_pillar_beam_keeps_its_narrow_sky_aperture() {
        let mut positions = Vec::new();
        for y in [-665.24, 1.32] {
            let radius = if y < 0.0 { 29.0 } else { 21.8 };
            for i in 0..7 {
                let angle = i as f32 * std::f32::consts::TAU / 6.0;
                positions.push([radius * angle.cos(), y, radius * angle.sin()]);
            }
        }
        let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
            positions,
            vec![[1.0; 4]; 14],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![0; 36],
        );
        mesh.material.has_alpha = true;
        let volume = authored_cone_beam_volume_from_mesh(
            Some("Meshes\\Dungeons\\Misc\\LightBeam01.nif"),
            &mesh,
        )
        .unwrap();
        let bounds = volume.bounds.unwrap();
        assert_eq!(bounds.shape, FogShape::Cone);
        assert!((bounds.half_extents.x - 29.0).abs() < 0.01);
        assert!((bounds.half_extents.z - 21.8).abs() < 0.01);
        assert_eq!(volume.profile, FogProfile::LightShaft);
        assert_eq!(volume.extinction_per_meter, 0.12);
    }

    #[test]
    fn fo3_fnv_ambient_cone_uses_authored_taper_and_opacity() {
        let mut positions = vec![[0.0, -1802.0, 0.0]; 25];
        positions[0] = [-448.0, -1708.0, 0.0];
        positions[1] = [448.0, -1708.0, 0.0];
        positions[2] = [0.0, -1708.0, -448.0];
        positions[3] = [0.0, -1708.0, 448.0];
        positions[4] = [-96.0, 126.0, 0.0];
        positions[5] = [96.0, 126.0, 0.0];
        positions[6] = [0.0, 126.0, -96.0];
        positions[7] = [0.0, 126.0, 96.0];
        let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
            positions,
            vec![[1.0, 1.0, 1.0, 0.25]; 25],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![0; 66],
        );
        mesh.material.material_kind = byroredux_renderer::MATERIAL_KIND_NO_LIGHTING;
        mesh.material.has_alpha = true;
        let volume = authored_cone_beam_volume_from_mesh(
            Some("Meshes\\Effects\\Ambient\\FXLightBeam01.NIF"),
            &mesh,
        )
        .unwrap();
        let bounds = volume.bounds.unwrap();
        assert_eq!(bounds.shape, FogShape::Cone);
        assert!((bounds.half_extents.x - 448.0).abs() < 1.0e-3);
        assert!((bounds.half_extents.y - 917.0).abs() < 1.0e-3);
        assert!((bounds.half_extents.z - 96.0).abs() < 1.0e-3);
        assert!(volume.extinction_per_meter > 0.0);
        assert_eq!(volume.profile, FogProfile::Homogeneous);
        assert_eq!(volume.emissive_radiance, [0.0; 3]);
        mesh.positions.extend(vec![[0.0; 3]; 55]);
        mesh.colors.extend(vec![[1.0; 4]; 55]);
        assert!(authored_cone_beam_volume_from_mesh(
            Some("Effects\\Ambient\\FXLightBeamsVaultWidow01.nif"),
            &mesh,
        )
        .is_none());
        mesh.positions.truncate(25);
        mesh.colors.truncate(25);
        assert!(authored_cone_beam_volume_from_mesh(
            Some("Effects\\Ambient\\FXLightBeamNVStrip.nif"),
            &mesh,
        )
        .is_none());
        mesh.positions.pop();
        assert!(authored_cone_beam_volume_from_mesh(
            Some("Effects\\Ambient\\FXLightBeam01.nif"),
            &mesh,
        )
        .is_none());
    }

    #[test]
    fn repcon_beam_fan_becomes_a_volume_but_its_light_crack_remains_a_mesh() {
        let mut positions = vec![[0.0, -100.0, 0.0]; 25];
        positions[0] = [120.0, -100.0, 0.0];
        positions[1] = [-120.0, -100.0, 0.0];
        positions[2] = [0.0, -100.0, 120.0];
        positions[3] = [0.0, -100.0, -120.0];
        positions[4] = [96.0, 0.0, 0.0];
        positions[5] = [-96.0, 0.0, 0.0];
        let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
            positions,
            vec![[1.0, 1.0, 1.0, 0.25]; 25],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![0; 66],
        );
        mesh.material.material_kind = byroredux_renderer::MATERIAL_KIND_NO_LIGHTING;
        mesh.material.has_alpha = true;
        let path = "Architecture\\Repcon\\RepLightBeams.nif";
        let volume = authored_cone_beam_volume_from_mesh(Some(path), &mesh).unwrap();
        assert_eq!(volume.bounds.unwrap().shape, FogShape::Cone);
        assert_eq!(volume.profile, FogProfile::LightShaft);
        assert!(volume.extinction_per_meter > 0.0);
        assert!(
            authored_cone_beam_volume_from_mesh(Some("Effects\\Ambient\\FXLightBeam01.nif"), &mesh)
                .is_none(),
            "the shallow taper is specific to the measured RepCon fan"
        );
        mesh.positions.truncate(6);
        mesh.colors.truncate(6);
        mesh.indices.truncate(6);
        mesh.material.material_kind = 0;
        assert!(authored_cone_beam_volume_from_mesh(Some(path), &mesh).is_none());
    }

    #[test]
    fn fnv_superwide_lamp_beam_is_passive_scattering_not_a_sky_portal() {
        let mut positions = vec![[0.0, -525.0, 0.0]; 40];
        positions[0] = [300.0, -739.0, 0.0];
        positions[1] = [1311.0, -525.0, 0.0];
        positions[2] = [0.0, -525.0, 1011.0];
        positions[3] = [300.0, 126.0, 0.0];
        positions[4] = [-300.0, 126.0, 0.0];
        let mut colors = vec![[1.0, 1.0, 1.0, 0.0]; 40];
        colors[5][3] = 0.3;
        let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
            positions,
            colors,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![0; 93],
        );
        mesh.material.material_kind = byroredux_renderer::MATERIAL_KIND_NO_LIGHTING;
        mesh.material.has_alpha = true;
        let volume = fnv_superwide_beam_volume_from_mesh(
            Some("Meshes\\Effects\\Ambient\\FXLightBeamSuperWide01.nif"),
            &mesh,
        )
        .unwrap();
        let bounds = volume.bounds.unwrap();
        assert_eq!(bounds.shape, FogShape::Cone);
        assert_eq!(volume.profile, FogProfile::Homogeneous);
        assert!((bounds.half_extents.x - 1311.0).abs() < 1.0e-4);
        assert!((bounds.half_extents.z - 300.0).abs() < 1.0e-4);
        assert!(volume.extinction_per_meter > 0.0);
        assert_eq!(volume.emissive_radiance, [0.0; 3]);
        assert!(fnv_superwide_beam_volume_from_mesh(
            Some("Effects\\Ambient\\FXLightBeam01.nif"),
            &mesh,
        )
        .is_none());
    }

    #[test]
    fn vault_window_fan_uses_its_three_dimensional_bounds_without_adding_a_sun_portal() {
        let mut positions = vec![[0.0, 100.0, 0.0]; 80];
        positions[0] = [-150.0, 14.0, -147.0];
        positions[1] = [107.0, 194.0, 147.0];
        let mut colors = vec![[1.0, 1.0, 1.0, 0.0]; 80];
        colors[2][3] = 0.08;
        let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
            positions,
            colors,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![0; 360],
        );
        mesh.material.material_kind = byroredux_renderer::MATERIAL_KIND_NO_LIGHTING;
        mesh.material.has_alpha = true;
        let volume = vault_window_beam_volume_from_mesh(
            Some("Meshes/Effects/Ambient/FXLightBeamsVaultWidow02.nif"),
            &mesh,
        )
        .unwrap();
        assert_eq!(volume.bounds.unwrap().shape, FogShape::Box);
        assert_eq!(volume.profile, FogProfile::Homogeneous);
        assert!(volume.extinction_per_meter > 0.0);
        assert_eq!(volume.emissive_radiance, [0.0; 3]);
        assert!(vault_window_beam_volume_from_mesh(
            Some("Effects/Ambient/FXLightBeamNVStrip.nif"),
            &mesh,
        )
        .is_none());
    }

    #[test]
    fn fo4_lamp_beam_conversion_keeps_companion_glow_disks() {
        let mesh_with_signature = |vertices: usize, indices: usize| {
            let mut positions = vec![[0.0, -20.0, 0.0]; vertices];
            positions[0] = [-40.0, -100.0, -30.0];
            positions[1] = [40.0, 20.0, 30.0];
            let mut mesh = byroredux_nif::import::ImportedMesh::from_geometry(
                positions,
                vec![[1.0, 1.0, 1.0, 0.5]; vertices],
                Vec::new(),
                Vec::new(),
                Vec::new(),
                vec![0; indices],
            );
            mesh.material.material_kind = byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER;
            mesh.material.has_alpha = true;
            mesh.material.mat_alpha = 0.35;
            mesh
        };
        for (file, vertices, indices) in [
            ("EmergencyLightBeam01.nif", 242, 1080),
            ("EmergencyLightBeamSet.nif", 242, 1080),
            ("EmergencyLightBeamSetShort01.nif", 300, 960),
            ("EmergencyLightBeamShort.nif", 150, 480),
            ("FluorescentLightBeam.nif", 114, 504),
            ("FluorescentLightBeamThin.nif", 114, 504),
            ("LightBeamThinDusty01.nif", 90, 288),
            ("LightBeamThinDusty01.nif", 60, 192),
            ("LightBeamThinDustyShort.nif", 30, 96),
            ("LightBeamThinDustyShort02.nif", 90, 288),
            ("LightBeamThinDustyShort02Bright.nif", 60, 192),
        ] {
            let path = format!("Meshes/Effects/Ambient/{file}");
            let mesh = mesh_with_signature(vertices, indices);
            let volume = fo4_ambient_lamp_beam_volume_from_mesh(Some(&path), &mesh)
                .unwrap_or_else(|| panic!("beam not converted: {file}"));
            assert_eq!(volume.profile, FogProfile::Homogeneous);
            assert_eq!(volume.emissive_radiance, [0.0; 3]);
            assert!(volume.extinction_per_meter > 0.0);
            assert_eq!(
                volume.bounds.unwrap().shape,
                if file.starts_with("Fluorescent") {
                    FogShape::Box
                } else {
                    FogShape::Ellipsoid
                }
            );
        }
        let glow_disk = mesh_with_signature(58, 168);
        assert!(fo4_ambient_lamp_beam_volume_from_mesh(
            Some("Effects/Ambient/EmergencyLightBeam01.nif"),
            &glow_disk,
        )
        .is_none());
        let floor_disk = mesh_with_signature(57, 252);
        assert!(fo4_ambient_lamp_beam_volume_from_mesh(
            Some("Effects/Ambient/LightBeamThinDustyShort.nif"),
            &floor_disk,
        )
        .is_none());
    }

    #[test]
    fn shipped_fo4_beam_submeshes_match_the_conversion_contract() {
        let Some(archive_path) = std::env::var_os("BYRO_FO4_MESHES_BA2") else {
            return;
        };
        let archive = byroredux_bsa::Ba2Archive::open(archive_path).unwrap();
        let mut pool = byroredux_core::string::StringPool::new();
        for (file, converted_count, retained_count) in [
            ("EmergencyLightBeam01.nif", 1, 1),
            ("EmergencyLightBeamSet.nif", 2, 2),
            ("EmergencyLightBeamSetShort01.nif", 1, 0),
            ("EmergencyLightBeamShort.nif", 1, 0),
            ("FluorescentLightBeam.nif", 1, 0),
            ("FluorescentLightBeamThin.nif", 1, 0),
            ("LightBeamThinDusty01.nif", 2, 0),
            ("LightBeamThinDustyShort.nif", 5, 1),
            ("LightBeamThinDustyShort02Bright.nif", 2, 0),
        ] {
            let path = format!("meshes/effects/ambient/{file}");
            let bytes = archive.extract(&path).unwrap();
            let scene = byroredux_nif::parse_nif(&bytes).unwrap();
            let meshes = byroredux_nif::import::import_nif(&scene, &mut pool);
            let converted = meshes
                .iter()
                .filter(|mesh| fo4_ambient_lamp_beam_volume_from_mesh(Some(&path), mesh).is_some())
                .count();
            assert_eq!(converted, converted_count, "{file}: beam submeshes");
            assert_eq!(
                meshes.len() - converted,
                retained_count,
                "{file}: other visual meshes"
            );
            if matches!(
                file,
                "EmergencyLightBeam01.nif"
                    | "EmergencyLightBeamSet.nif"
                    | "EmergencyLightBeamSetShort01.nif"
            ) {
                for volume in meshes
                    .iter()
                    .filter_map(|mesh| fo4_ambient_lamp_beam_volume_from_mesh(Some(&path), mesh))
                {
                    assert_eq!(
                        volume.bounds.unwrap().shape,
                        FogShape::Cone,
                        "{file}: taper"
                    );
                }
            }
        }
        let path = "meshes/effects/ambient/WindowLightBeam.nif";
        let bytes = archive.extract(path).unwrap();
        let scene = byroredux_nif::parse_nif(&bytes).unwrap();
        let meshes = byroredux_nif::import::import_nif(&scene, &mut pool);
        assert_eq!(meshes.len(), 1);
        let window = window_beam_volume_from_mesh(Some(path), &meshes[0]).unwrap();
        assert_eq!(window.profile, FogProfile::LightShaft);
        assert_eq!(window.bounds.unwrap().shape, FogShape::Box);
    }

    #[test]
    fn shipped_oblivion_realm_beams_share_the_dungeon_card_contract() {
        let Some(archive_path) = std::env::var_os("BYRO_OBLIVION_MESHES_BSA") else {
            return;
        };
        let archive = byroredux_bsa::BsaArchive::open(archive_path).unwrap();
        let mut pool = byroredux_core::string::StringPool::new();
        for file in ["FXOblivionLightBeam01.nif", "FXOblivionLightBeamLong01.nif"] {
            let path = format!("meshes/oblivion/environment/{file}");
            let bytes = archive.extract(&path).unwrap();
            let scene = byroredux_nif::parse_nif(&bytes).unwrap();
            let meshes = byroredux_nif::import::import_nif(&scene, &mut pool);
            assert_eq!(meshes.len(), 1, "{file}: one authored card");
            let volume = oblivion_dungeon_beam_volume_from_mesh(Some(&path), &meshes[0])
                .unwrap_or_else(|| panic!("{file}: card not converted"));
            assert_eq!(volume.bounds.unwrap().shape, FogShape::Box);
            assert_eq!(volume.profile, FogProfile::Homogeneous);
            assert_eq!(volume.emissive_radiance, [0.0; 3]);
        }
    }

    #[test]
    fn shipped_repcon_beam_fans_leave_the_light_crack_card_intact() {
        let Some(archive_path) = std::env::var_os("BYRO_FNV_MESHES_BSA") else {
            return;
        };
        let archive = byroredux_bsa::BsaArchive::open(archive_path).unwrap();
        let path = "meshes/architecture/repcon/RepLightBeams.nif";
        let bytes = archive.extract(path).unwrap();
        let scene = byroredux_nif::parse_nif(&bytes).unwrap();
        let mut pool = byroredux_core::string::StringPool::new();
        let meshes = byroredux_nif::import::import_nif(&scene, &mut pool);
        assert_eq!(meshes.len(), 6, "five beam fans and one light-crack card");
        let volumes: Vec<_> = meshes
            .iter()
            .filter_map(|mesh| authored_cone_beam_volume_from_mesh(Some(path), mesh))
            .collect();
        assert_eq!(volumes.len(), 5, "only the beam fans become media");
        assert!(volumes.iter().all(|volume| {
            volume.bounds.unwrap().shape == FogShape::Cone
                && volume.profile == FogProfile::LightShaft
                && volume.emissive_radiance == [0.0; 3]
        }));
    }

    /// The hangar's beam cards are painted light: claimed, and replaced by no
    /// fog and no sky aperture. Its backdrop box is the one mesh the sun ray
    /// passes through.
    #[test]
    fn shipped_nellis_hangar_drops_its_painted_beam_and_marks_its_backdrop() {
        use byroredux_renderer::vulkan::material::material_flag::DAYLIGHT_BACKDROP;
        let Some(archive_path) = std::env::var_os("BYRO_FNV_MESHES_BSA") else {
            return;
        };
        let archive = byroredux_bsa::BsaArchive::open(archive_path).unwrap();
        let load = |path: &str| {
            let bytes = archive.extract(path).unwrap();
            let scene = byroredux_nif::parse_nif(&bytes).unwrap();
            let mut pool = byroredux_core::string::StringPool::new();
            byroredux_nif::import::import_nif(&scene, &mut pool)
        };

        let beam_path = "meshes/effects/NVNellisHangarInteriorLightBeam.nif";
        let beam = load(beam_path);
        assert_eq!(beam.len(), 1);
        assert_eq!(
            fnv_nellis_hangar_beam_volumes_from_mesh(Some(beam_path), &beam[0]).map(|v| v.len()),
            Some(0)
        );
        assert_eq!(daylight_backdrop_material_flags(Some(beam_path), &beam[0]), 0);

        let shell_path = "meshes/architecture/Nellis AFB/NVNellisHangarInteriorLight.nif";
        let shell = load(shell_path);
        assert_eq!(shell.len(), 1);
        assert_eq!(
            daylight_backdrop_material_flags(Some(shell_path), &shell[0]),
            DAYLIGHT_BACKDROP
        );
        assert_eq!(daylight_backdrop_material_flags(None, &shell[0]), 0);
    }
}

#[cfg(test)]
mod authored_fog_tests {
    use super::*;

    /// VLM-HF-005: the weather and the cell path both translate through `from_authored_fog`, so an
    /// authored near height range becomes the same scale height either way, and no range keeps the
    /// engine default.
    #[test]
    fn an_authored_height_range_reaches_the_medium_through_one_function() {
        let with_range = FogMedium::from_authored_fog(0.0, 8000.0, Some(1.0), Some(0.5), Some(10_000.0));
        let expected = 10_000.0 / byroredux_core::lighting::BETHESDA_UNITS_PER_METER;
        assert!((with_range.scale_height_meters - expected).abs() < 1e-3);
        let without = FogMedium::from_authored_fog(0.0, 8000.0, Some(1.0), Some(0.5), None);
        assert_eq!(without.scale_height_meters, FogMedium::DEFAULT_SCALE_HEIGHT_METERS);
        // The extinction is the powered fit either way.
        assert_eq!(
            with_range.extinction_per_meter,
            FogMedium::from_legacy_ramp_with_power(0.0, 8000.0, Some(1.0), Some(0.5)).extinction_per_meter
        );
        // A range the shader cannot use is ignored, as `with_authored_height_range` says.
        for bad in [0.0, -5.0, f32::NAN] {
            assert_eq!(
                FogMedium::from_authored_fog(0.0, 8000.0, None, None, Some(bad)).scale_height_meters,
                FogMedium::DEFAULT_SCALE_HEIGHT_METERS
            );
        }
    }

    /// VLM-HF-006: the scale height already interpolates in `lerp`, so a day / night or weather
    /// cross-fade carries the authored height with no second interpolator.
    #[test]
    fn a_cross_fade_carries_the_authored_height() {
        let day = FogMedium::from_authored_fog(0.0, 8000.0, None, None, Some(10_000.0));
        let night = FogMedium::from_authored_fog(0.0, 8000.0, None, None, Some(20_000.0));
        let mid = day.lerp(night, 0.5);
        assert!((mid.scale_height_meters - (day.scale_height_meters + night.scale_height_meters) * 0.5).abs() < 1e-4);
    }
}

#[cfg(test)]
mod fog_power_tests {
    use super::*;

    const RAMPS: [(f32, f32, Option<f32>); 6] = [
        (0.0, 8000.0, None),
        (100.0, 8000.0, Some(1.0)),
        (0.0, 4000.0, Some(0.6)),
        (2500.0, 90000.0, None),
        (0.0, 30000.0, Some(0.85)),
        (400.0, 1200.0, Some(0.3)),
    ];

    /// VLM-HF-002: a power of 1 reproduces today's fitted extinction exactly, so every Oblivion
    /// record (no power field) and every power-1 record is unchanged.
    #[test]
    fn disabling_the_power_term_leaves_the_linear_ramp() {
        assert_eq!(super::authored_fog_power(Some(0.25), false), Some(0.25));
        assert_eq!(super::authored_fog_power(Some(0.25), true), None);
    }

    #[test]
    fn unit_fog_power_keeps_the_linear_fit() {
        for (near, far, max) in RAMPS {
            let linear = fit_legacy_fog_extinction(near, far, max);
            for power in [None, Some(1.0)] {
                let powered = fit_legacy_fog_extinction_with_power(near, far, max, power);
                assert_eq!(
                    powered.to_bits(),
                    linear.to_bits(),
                    "ramp ({near}, {far}, {max:?}) power {power:?} drifted from the linear fit"
                );
                assert_eq!(
                    FogMedium::from_legacy_ramp_with_power(near, far, max, power),
                    FogMedium::from_legacy_ramp(near, far, max)
                );
            }
        }
    }

    /// The GECK page's direction: below 1 pushes the curve toward the near value (more fog
    /// sooner, so a larger extinction), above 1 toward the far value (less).
    #[test]
    fn fog_power_pushes_the_curve_the_way_the_geck_describes() {
        for (near, far, max) in RAMPS {
            let linear = fit_legacy_fog_extinction(near, far, max);
            let toward_near = fit_legacy_fog_extinction_with_power(near, far, max, Some(0.45));
            let toward_far = fit_legacy_fog_extinction_with_power(near, far, max, Some(2.5));
            assert!(
                toward_near > linear && linear > toward_far,
                "ramp ({near}, {far}, {max:?}): power 0.45 -> {toward_near}, 1 -> {linear}, 2.5 -> {toward_far}"
            );
        }
    }

    /// A power that is absent, non-finite or not above zero is the linear ramp rather than a
    /// poisoned fit.
    #[test]
    fn an_unusable_fog_power_falls_back_to_linear() {
        let linear = fit_legacy_fog_extinction(0.0, 8000.0, Some(0.9));
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                fit_legacy_fog_extinction_with_power(0.0, 8000.0, Some(0.9), Some(bad)).to_bits(),
                linear.to_bits(),
                "power {bad}"
            );
        }
    }
}

#[cfg(test)]
mod scale_height_tests {
    use super::FogMedium;

    /// #3956 — the canonical default must equal the renderer constant it
    /// stands in for.
    ///
    /// The EXAL boundary resolves the no-authored-data fallback so the
    /// renderer never branches on "was this authored". That only works while
    /// the two constants agree: if they drift, every unauthored weather
    /// silently changes altitude profile with nothing to catch it, because
    /// both sides would still compile and every other test would still pass.
    #[test]
    fn the_default_scale_height_matches_the_renderer_constant() {
        assert_eq!(
            FogMedium::DEFAULT_SCALE_HEIGHT_METERS,
            byroredux_renderer::vulkan::volumetrics::DEFAULT_SCALE_HEIGHT_METERS,
            "byroredux's canonical default and the renderer's constant are the same \
             physical quantity; the boundary substitutes the former where the latter \
             used to be read directly (#3956)"
        );
    }

    /// The conversion is a unit change and nothing else — see
    /// [`FogMedium::with_authored_height_range`] for why no shape factor is
    /// applied.
    #[test]
    fn an_authored_range_converts_world_units_to_metres() {
        const U: f32 = byroredux_core::lighting::BETHESDA_UNITS_PER_METER;
        let m = FogMedium::DISABLED.with_authored_height_range(10_000.0);
        assert!((m.scale_height_meters - 10_000.0 / U).abs() < 1e-3);
        assert!(
            m.scale_height_meters > FogMedium::DEFAULT_SCALE_HEIGHT_METERS,
            "the vanilla FO4 median profile is thicker than the engine default it \
             replaced — ~143 m against 30 m; if this ever inverts, the conversion \
             or the constant moved"
        );
        // Everything else is untouched.
        assert_eq!(
            m.extinction_per_meter,
            FogMedium::DISABLED.extinction_per_meter
        );
    }

    /// The TOD blend must carry the height with it (#3956).
    #[test]
    fn lerp_interpolates_the_scale_height() {
        let day = FogMedium::DISABLED.with_authored_height_range(10_000.0);
        let night = FogMedium::DISABLED.with_authored_height_range(2_000.0);
        let mid = day.lerp(night, 0.5);
        let expected = (day.scale_height_meters + night.scale_height_meters) * 0.5;
        assert!((mid.scale_height_meters - expected).abs() < 1e-4);
        // Approximate at the endpoints: `lerp` is `a + (b - a) * t`, which is
        // not bit-exact at t = 1.0 for any field. That is pre-existing shared
        // behaviour, not something the height lane introduces.
        assert!((day.lerp(night, 0.0).scale_height_meters - day.scale_height_meters).abs() < 1e-4);
        assert!(
            (day.lerp(night, 1.0).scale_height_meters - night.scale_height_meters).abs() < 1e-4
        );
    }
}

#[cfg(test)]
mod exterior_haze_floor_tests {
    use super::*;

    const FLOOR: ExteriorHazeFloor = ExteriorHazeFloor::DEFAULT;

    /// VLM-SH-010: rises toward the horizon, smoothly. The sine of the elevation falls from 1 (noon)
    /// to 0.1 (about 6 degrees), and the floor must never fall as it does.
    #[test]
    fn the_floor_rises_as_the_sun_lowers() {
        let mut last = 0.0;
        for step in 0..=90 {
            let sin = 1.0 - step as f32 * 0.01; // 1.00 .. 0.10
            let value = FLOOR.extinction_per_meter(sin);
            assert!(value >= last - 1e-9, "floor fell from {last} to {value} at sin {sin}");
            last = value;
        }
        let (noon, horizon) = (FLOOR.extinction_per_meter(1.0), FLOOR.extinction_per_meter(0.10));
        assert!((noon - FLOOR.base_per_meter).abs() < 1e-9, "noon is the base: {noon}");
        assert!(horizon > noon * 2.0, "a low sun sees clearly thicker haze: {noon} -> {horizon}");
    }

    /// VLM-SH-010: zero below the horizon at night, with no jump (smooth over the dusk).
    #[test]
    fn the_floor_is_zero_at_night_and_ramps_through_dusk() {
        assert_eq!(FLOOR.extinction_per_meter(-0.05), 0.0);
        assert_eq!(FLOOR.extinction_per_meter(-0.5), 0.0);
        assert_eq!(FLOOR.extinction_per_meter(-1.0), 0.0);
        let mut last = 0.0;
        for step in 0..=300 {
            let sin = -0.05 + step as f32 * 0.0005; // -0.05 .. 0.10
            let value = FLOOR.extinction_per_meter(sin);
            assert!(value - last < FLOOR.base_per_meter * 0.05, "a {last} -> {value} jump at sin {sin}");
            last = value;
        }
    }

    #[test]
    fn an_off_floor_and_bad_input_give_nothing() {
        assert_eq!(ExteriorHazeFloor::OFF.extinction_per_meter(0.5), 0.0);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(FLOOR.extinction_per_meter(bad), 0.0);
        }
        let negative = ExteriorHazeFloor { base_per_meter: -1.0, horizon_gain: 3.0 };
        assert_eq!(negative.extinction_per_meter(0.5), 0.0);
    }

    /// VLM-SH-010: it only ever raises the medium. The floor is in the GPU's units, so the frame
    /// boundary's [`BASE_FOG_STRENGTH`] scale is divided back out: the GPU integrates
    /// `max(authored * 0.8, floor)`.
    #[test]
    fn the_floor_raises_a_thin_medium_and_never_thins_a_thick_one() {
        let thin = FogMedium { extinction_per_meter: 0.0004, ..FogMedium::DISABLED };
        let raised = thin.with_exterior_haze_floor(0.001);
        assert!((raised.extinction_per_meter * BASE_FOG_STRENGTH - 0.001).abs() < 1e-9);

        let thick = FogMedium { extinction_per_meter: 0.01, ..FogMedium::DISABLED };
        assert_eq!(thick.with_exterior_haze_floor(0.001), thick, "authored haze is untouched");
        assert_eq!(thin.with_exterior_haze_floor(0.0), thin);
        assert_eq!(thin.with_exterior_haze_floor(f32::NAN), thin);
        assert_eq!(thin.with_exterior_haze_floor(-1.0), thin);
        // Everything but the coefficient is the authored medium's.
        assert_eq!(raised.single_scatter_albedo, thin.single_scatter_albedo);
        assert_eq!(raised.scale_height_meters, thin.scale_height_meters);
    }

    /// The default is meaningful against the measured clear FNV exterior (0.000349 / m on the GPU):
    /// it raises it at noon and by a clear multiple near the horizon.
    #[test]
    fn the_default_lifts_fnvs_clear_weather_medium() {
        const FNV_CLEAR_GPU: f32 = 0.000349;
        assert!(FLOOR.extinction_per_meter(1.0) > FNV_CLEAR_GPU);
        assert!(FLOOR.extinction_per_meter(0.1) > 3.0 * FNV_CLEAR_GPU);
    }

    /// VLM-SH-010: applied once, at the frame builder, to exteriors only; and reported on `env.health`
    /// from the same helper that applies it (VLM-SH-011).
    #[test]
    fn the_floor_is_applied_to_exteriors_only_at_the_frame_boundary() {
        let render = include_str!("render/mod.rs");
        let at = render.find(".with_exterior_haze_floor(").expect("the frame builder applies the floor");
        let window = &render[at..at + 400];
        assert!(window.contains("!lighting.is_interior"), "exterior only: {window}");
        assert!(window.contains("!fog_overridden"), "not under a diagnostic fog override: {window}");
        assert_eq!(render.matches(".with_exterior_haze_floor(").count(), 1, "one application point");
        let health = include_str!("commands/env_health.rs");
        assert!(health.contains("exterior_haze_floor_now"), "env.health reports the applied value");
    }

    #[test]
    fn the_env_override_parses_off_a_base_and_a_gain_and_refuses_the_rest() {
        assert_eq!(ExteriorHazeFloor::from_env_value("off"), Some(ExteriorHazeFloor::OFF));
        assert_eq!(ExteriorHazeFloor::from_env_value(" OFF "), Some(ExteriorHazeFloor::OFF));
        assert_eq!(
            ExteriorHazeFloor::from_env_value("0.002"),
            Some(ExteriorHazeFloor { base_per_meter: 0.002, horizon_gain: ExteriorHazeFloor::DEFAULT.horizon_gain })
        );
        assert_eq!(
            ExteriorHazeFloor::from_env_value("0.004, 6"),
            Some(ExteriorHazeFloor { base_per_meter: 0.004, horizon_gain: 6.0 })
        );
        for bad in ["", "x", "-1", "0.5", "0.001,99", "0.001,2,3", "nan"] {
            assert_eq!(ExteriorHazeFloor::from_env_value(bad), None, "{bad:?}");
        }
    }
}

#[cfg(test)]
mod window_daylight_card_tests {
    use super::*;

    /// A quad in the model's XZ plane at depth `y`: `w` wide, `h` tall.
    fn quad(y: f32, x0: f32, w: f32, h: f32) -> ImportedMesh {
        ImportedMesh::from_geometry(
            vec![[x0, y, 0.0], [x0 + w, y, 0.0], [x0 + w, y, h], [x0, y, h]],
            vec![[1.0; 4]; 4],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![0, 1, 2, 0, 2, 3],
        )
    }

    /// The shipped shape: an untextured, opaque, white emissive card.
    fn card() -> ImportedMesh {
        let mut card = quad(0.0, 0.0, 60.0, 80.0);
        card.material.emissive_color = [1.0; 3];
        card.material.emissive_mult = 10.0;
        card
    }

    /// A blended pane `y` units in front of the card, covering it.
    fn pane(y: f32) -> ImportedMesh {
        let mut pane = quad(y, 0.0, 60.0, 80.0);
        pane.material.has_alpha = true;
        pane
    }

    fn matches(texture: Option<&str>, card: &ImportedMesh, panes: &[ImportedMesh]) -> bool {
        is_window_daylight_card(texture, &card.material, card, card, panes.iter().map(|p| (p, p)))
    }

    #[test]
    fn a_white_emissive_card_behind_its_pane_is_a_window_card() {
        assert!(matches(None, &card(), &[pane(-3.0)]));
        assert!(matches(Some(r"textures\white.dds"), &card(), &[pane(-3.0)]));
        assert!(matches(Some(r"Textures\Effects\FXWhite.dds"), &card(), &[pane(3.0)]));
        // The pane may sit in its own node: the match compares model space.
        let mut moved = quad(0.0, 0.0, 60.0, 80.0);
        moved.material.has_alpha = true;
        moved.translation = [0.0, -3.0, 0.0];
        assert!(matches(None, &card(), &[moved]));
    }

    #[test]
    fn a_card_without_a_pane_over_it_is_not_a_window_card() {
        // No pane: a lamp's glow quad, a sign's backing.
        assert!(!matches(None, &card(), &[]));
        // A pane beyond the sash depth.
        assert!(!matches(None, &card(), &[pane(-(WINDOW_CARD_PANE_DEPTH_BU + 1.0))]));
        // A pane beside the card, not over it.
        let mut beside = quad(-3.0, 100.0, 60.0, 80.0);
        beside.material.has_alpha = true;
        assert!(!matches(None, &card(), &[beside]));
    }

    #[test]
    fn only_a_plain_white_flat_card_matches() {
        let panes = [pane(-3.0)];
        assert!(!matches(Some(r"textures\architecture\wall01.dds"), &card(), &panes));
        for change in [
            (|c: &mut ImportedMesh| c.material.has_alpha = true) as fn(&mut ImportedMesh),
            |c| c.material.alpha_test = true,
            |c| c.material.is_decal = true,
            |c| c.material.emissive_mult = 0.0,
            |c| c.material.emissive_color = [1.0, 0.8, 0.5],
            // Not flat.
            |c| c.positions[2][1] = 4.0,
            // Too small to be a window.
            |c| c.positions.iter_mut().for_each(|p| *p = [p[0] * 0.1, p[1], p[2] * 0.1]),
            // More than two triangles.
            |c| c.indices.extend([0, 1, 2]),
        ] {
            let mut changed = card();
            change(&mut changed);
            assert!(!matches(None, &changed, &panes));
        }
    }
}
