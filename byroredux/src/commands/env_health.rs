//! `env.health` — environment-value gate for the exterior smoke matrix
//! (EX-05 / #2368).
//!
//! [`RenderHealthCommand`](super::world_info::RenderHealthCommand) counts
//! non-finite *pixels*; this counts non-finite (and otherwise unusable)
//! *inputs*. The two are complementary and neither substitutes for the other:
//! a NaN sun colour multiplied by a zero-intensity sun leaves the frame clean,
//! and a healthy environment can still be ruined downstream. EX-05 asks for
//! both.
//!
//! The checks below are deliberately limited to properties the producers
//! already guarantee, so a failure means a producer was bypassed rather than
//! that a threshold was set too tight:
//!
//! - **Finite.** `CellLightingRes`, `SkyParamsRes`, `WeatherDataRes` and the
//!   canonical `WaterMaterial` are copied more or less verbatim into the
//!   per-frame UBO / `water.frag` push constants. Nothing between here and
//!   the shaders rejects a NaN, and `fit_legacy_fog_extinction` is the only
//!   consumer that guards its own inputs.
//! - **Non-negative radiance.** Colours and intensities are linear radiance
//!   multipliers. A negative one subtracts light, which no authored record can
//!   express.
//! - **Unit-length directions.** `compute_sun_arc` divides by the vector
//!   length explicitly, and the interior path rotates the Gamebryo model
//!   direction `(1,0,0)` by a quaternion. Both are unit by construction, so a
//!   non-unit vector means neither ran.
//! - **Exterior agreement.** `CellLightingRes::is_interior` and
//!   `SkyParamsRes::is_exterior` are populated independently, by the cell
//!   loader and the weather/sky path respectively. They describe the same
//!   fact, so disagreement means one of the two is stale — the "confirmed
//!   exterior lighting" case the smoke matrix has to gate.
//!
//! #4483 — the gate is deliberately **coverage over the whole canonical env
//! tier**, not just the two legacy resources: a corrupt WATR's NaN reaches
//! `WaterMaterial` (and the push constants) verbatim through
//! `resolve_water_material`'s unclamped scalars — clamping policy belongs to
//! WATAL — so `env.health` is the input gate on that path, exactly as it is
//! for a NaN weather fog distance or a non-finite `FogMedium` coefficient.
//!
//! Fog distances are reported but **not** gated. `fit_legacy_fog_extinction`
//! already treats `far <= near` as "no fog" rather than as an error, so an
//! inverted ramp is a shipped authoring pattern the engine absorbs, not a
//! defect. Gating it would be inventing a rule the engine does not hold.

use super::shared::*;
use byroredux_core::ecs::components::water::{WaterMaterial, WaterPlane};
use crate::components::{CellLightingRes, SkyParamsRes, WeatherDataRes};
use crate::fog::FogMedium;

/// Tolerance on `‖dir‖ == 1`.
///
/// Sized for accumulated `f32` error, not for authoring slop: a quaternion
/// rotation of a unit vector and an explicit `x / len` normalisation each
/// drift by a few ULPs. Anything a producer bypass would yield — a zero
/// vector, an unnormalised Euler triple, a doubled direction — is orders of
/// magnitude outside it.
const UNIT_LENGTH_EPSILON: f32 = 1.0e-3;

/// One violated rule, named by the field that broke it. `field` is a dotted
/// rule name (`lighting.fog_near`, `water[2].ior`, …) — composed for the
/// per-plane/per-medium repeats, hence owned rather than `&'static`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EnvFinding {
    pub(crate) field: String,
    pub(crate) detail: String,
}

fn finding(field: impl Into<String>, detail: impl Into<String>) -> EnvFinding {
    EnvFinding {
        field: field.into(),
        detail: detail.into(),
    }
}

fn check_finite(out: &mut Vec<EnvFinding>, field: &str, values: &[f32]) {
    if let Some((i, v)) = values
        .iter()
        .enumerate()
        .find(|(_, v)| !v.is_finite())
        .map(|(i, v)| (i, *v))
    {
        out.push(finding(field, format!("non-finite at index {i}: {v}")));
    }
}

/// Radiance must be finite and non-negative. Checked together so a NaN
/// colour reports once rather than tripping both rules.
fn check_radiance(out: &mut Vec<EnvFinding>, field: &str, values: &[f32]) {
    let before = out.len();
    check_finite(out, field, values);
    if out.len() != before {
        return;
    }
    if let Some((i, v)) = values
        .iter()
        .enumerate()
        .find(|(_, v)| **v < 0.0)
        .map(|(i, v)| (i, *v))
    {
        out.push(finding(
            field,
            format!("negative radiance at index {i}: {v}"),
        ));
    }
}

fn check_unit_direction(out: &mut Vec<EnvFinding>, field: &str, dir: [f32; 3]) {
    let before = out.len();
    check_finite(out, field, &dir);
    if out.len() != before {
        return;
    }
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if (len - 1.0).abs() > UNIT_LENGTH_EPSILON {
        out.push(finding(
            field,
            format!("not unit length: ‖{dir:?}‖ = {len:.6}"),
        ));
    }
}

/// All four coefficients of one canonical fog medium are finite. The fitter
/// makes `from_legacy_ramp` values finite by construction (`fog.rs` returns
/// 0.0 for non-finite inputs) and `lerp` preserves finiteness, so a finding
/// here means a producer bypassed both.
fn check_fog_medium(out: &mut Vec<EnvFinding>, prefix: &str, medium: &FogMedium) {
    check_finite(
        out,
        &format!("{prefix}.extinction_per_meter"),
        &[medium.extinction_per_meter],
    );
    check_finite(
        out,
        &format!("{prefix}.single_scatter_albedo"),
        &[medium.single_scatter_albedo],
    );
    check_finite(out, &format!("{prefix}.coverage"), &[medium.coverage]);
    check_finite(
        out,
        &format!("{prefix}.scale_height_meters"),
        &[medium.scale_height_meters],
    );
}

/// The radiance-rule fields `check_water_plane` walks, as (name, values)
/// pairs. Extracted from the inline walk so the #4731 struct-completeness
/// test can tie the walked names to `WaterMaterial`'s own serialized
/// fields instead of trusting a hand-kept list to stay in sync with the
/// struct.
fn water_radiance_fields(mat: &WaterMaterial) -> Vec<(&'static str, &[f32])> {
    vec![
        ("shallow_color", &mat.shallow_color[..]),
        ("deep_color", &mat.deep_color[..]),
        ("underwater_color", &mat.underwater_color[..]),
        ("reflection_tint", &mat.reflection_tint[..]),
        ("day_shallow_color", &mat.day_shallow_color[..]),
        ("day_deep_color", &mat.day_deep_color[..]),
        ("day_reflection_tint", &mat.day_reflection_tint[..]),
        ("night_shallow_color", &mat.night_shallow_color[..]),
        ("night_deep_color", &mat.night_deep_color[..]),
        ("night_reflection_tint", &mat.night_reflection_tint[..]),
    ]
}

/// The finite-rule fields `check_water_plane` walks — see
/// [`water_radiance_fields`] for why this is a function and not an inline
/// literal (#4731).
fn water_finite_fields(mat: &WaterMaterial) -> Vec<(&'static str, &[f32])> {
    vec![
        ("fog_near", std::slice::from_ref(&mat.fog_near)),
        ("fog_far", std::slice::from_ref(&mat.fog_far)),
        ("depth_amount", std::slice::from_ref(&mat.depth_amount)),
        ("underwater_fog_near", std::slice::from_ref(&mat.underwater_fog_near)),
        ("underwater_fog_far", std::slice::from_ref(&mat.underwater_fog_far)),
        ("underwater_fog_amount", std::slice::from_ref(&mat.underwater_fog_amount)),
        ("opacity", std::slice::from_ref(&mat.opacity)),
        ("alpha_controls", &mat.alpha_controls[..]),
        ("fresnel_f0", std::slice::from_ref(&mat.fresnel_f0)),
        ("reflectivity", std::slice::from_ref(&mat.reflectivity)),
        (
            "reflection_hdr_multiplier",
            std::slice::from_ref(&mat.reflection_hdr_multiplier),
        ),
        ("day_fog_near", std::slice::from_ref(&mat.day_fog_near)),
        ("day_fog_far", std::slice::from_ref(&mat.day_fog_far)),
        ("night_fog_near", std::slice::from_ref(&mat.night_fog_near)),
        ("night_fog_far", std::slice::from_ref(&mat.night_fog_far)),
        ("scroll_a", &mat.scroll_a[..]),
        ("scroll_b", &mat.scroll_b[..]),
        ("scroll_c", &mat.scroll_c[..]),
        ("uv_scale_a", std::slice::from_ref(&mat.uv_scale_a)),
        ("uv_scale_b", std::slice::from_ref(&mat.uv_scale_b)),
        ("uv_scale_c", std::slice::from_ref(&mat.uv_scale_c)),
        ("uv_offset", &mat.uv_offset[..]),
        (
            "noise_amplitude_scales",
            &mat.noise_amplitude_scales[..],
        ),
        ("noise_falloff", std::slice::from_ref(&mat.noise_falloff)),
        ("normal_falloff", &mat.normal_falloff[..]),
        ("displacement", &mat.displacement[..]),
        ("rain_start_size", std::slice::from_ref(&mat.rain_start_size)),
        ("rain_velocity", std::slice::from_ref(&mat.rain_velocity)),
        ("rain_falloff", std::slice::from_ref(&mat.rain_falloff)),
        ("rain_dampener", std::slice::from_ref(&mat.rain_dampener)),
        ("normal_magnitude", std::slice::from_ref(&mat.normal_magnitude)),
        (
            "above_water_fog_amount",
            std::slice::from_ref(&mat.above_water_fog_amount),
        ),
        ("depth_weights", &mat.depth_weights[..]),
        ("effect_controls", &mat.effect_controls[..]),
        ("specular_magnitude", std::slice::from_ref(&mat.specular_magnitude)),
        ("specular_radius", std::slice::from_ref(&mat.specular_radius)),
        ("flowmap_scale", std::slice::from_ref(&mat.flowmap_scale)),
        (
            "absorption_coefficients",
            &mat.absorption_coefficients[..],
        ),
        ("concentration", &mat.concentration[..]),
        ("foam_strength", std::slice::from_ref(&mat.foam_strength)),
        ("shoreline_width", std::slice::from_ref(&mat.shoreline_width)),
        ("ior", std::slice::from_ref(&mat.ior)),
        ("wave_amplitude", std::slice::from_ref(&mat.wave_amplitude)),
        ("wave_frequency", std::slice::from_ref(&mat.wave_frequency)),
        ("angular_velocity", std::slice::from_ref(&mat.angular_velocity)),
        ("rain_response", std::slice::from_ref(&mat.rain_response)),
        ("sun_specular_power", std::slice::from_ref(&mat.sun_specular_power)),
        ("roughness", std::slice::from_ref(&mat.roughness)),
    ]
}

/// Walk one resolved `WaterMaterial` (#4483). Every `f32` here reaches
/// `water.frag`'s push constants verbatim: colours get the radiance rule,
/// every other scalar the finite rule. Structural fields (indices, flags,
/// the normal encoding) have no non-finite value space and are skipped.
fn check_water_plane(out: &mut Vec<EnvFinding>, prefix: &str, mat: &WaterMaterial) {
    for (field, values) in water_radiance_fields(mat) {
        check_radiance(out, &format!("{prefix}.{field}"), values);
    }
    for (field, values) in water_finite_fields(mat) {
        check_finite(out, &format!("{prefix}.{field}"), values);
    }
}

/// The finite-rule fields of [`crate::components::WeatherSkyState`], in the
/// same extracted-list shape as the water rules (#4731) so the
/// struct-completeness test in `env_health_tests.rs` can tie the walked
/// names to the struct's declared fields (#4916).
fn weather_sky_finite_fields(
    state: &crate::components::WeatherSkyState,
) -> Vec<(&'static str, &[f32])> {
    vec![
        ("cloud_coverage", std::slice::from_ref(&state.cloud_coverage)),
        ("cloud_type", std::slice::from_ref(&state.cloud_type)),
        ("cloud_tints[0]", &state.cloud_tints[0][..]),
        ("cloud_tints[1]", &state.cloud_tints[1][..]),
        ("cloud_tints[2]", &state.cloud_tints[2][..]),
        ("cloud_tints[3]", &state.cloud_tints[3][..]),
        ("precipitation", &state.precipitation[..]),
        (
            "thunder_frequency",
            std::slice::from_ref(&state.thunder_frequency),
        ),
        ("sun_glare", std::slice::from_ref(&state.sun_glare)),
        ("moon_glare", std::slice::from_ref(&state.moon_glare)),
        (
            "aurora_intensity",
            std::slice::from_ref(&state.aurora_intensity),
        ),
        ("wind_direction", &state.wind_direction[..]),
        ("wind_speed", std::slice::from_ref(&state.wind_speed)),
        ("anvil", std::slice::from_ref(&state.anvil)),
    ]
}

/// The radiance-rule fields of [`crate::components::WeatherSkyState`] (#4916)
/// — the authored colours.
fn weather_sky_radiance_fields(
    state: &crate::components::WeatherSkyState,
) -> Vec<(&'static str, &[f32])> {
    vec![
        ("lightning_color", &state.lightning_color[..]),
        ("stars_color", &state.stars_color[..]),
        ("sunlight_color", &state.sunlight_color[..]),
    ]
}

/// The fields of one image-space slot (#4916) — the exterior grade base that
/// `weather_system` samples and publishes as `ImageSpaceBase`.
fn image_space_fields(im: &byroredux_scripting::ImageSpace) -> Vec<(&'static str, &[f32])> {
    vec![
        ("saturation", std::slice::from_ref(&im.saturation)),
        ("brightness", std::slice::from_ref(&im.brightness)),
        ("contrast", std::slice::from_ref(&im.contrast)),
        ("tint_color", &im.tint_color[..]),
    ]
}

/// Evaluate every environment rule. Pure — no `World`, no renderer — so the
/// rules are unit-testable without a Vulkan device or game data.
///
/// An absent resource is not a finding. `env.health` is run against live cell
/// loads *and* against the pre-load engine state, and "no cell yet" is a
/// legitimate answer; the smoke script gates presence separately, by asserting
/// the worldspace was confirmed.
pub(crate) fn check_environment(
    lighting: Option<&CellLightingRes>,
    sky: Option<&SkyParamsRes>,
    weather: Option<&WeatherDataRes>,
    water_planes: &[WaterMaterial],
) -> Vec<EnvFinding> {
    let mut out = Vec::new();

    if let Some(lit) = lighting {
        check_radiance(&mut out, "lighting.ambient", &lit.ambient);
        check_radiance(
            &mut out,
            "lighting.directional_color",
            &lit.directional_color,
        );
        check_unit_direction(&mut out, "lighting.directional_dir", lit.directional_dir);
        check_radiance(&mut out, "lighting.fog_color", &lit.fog_color);
        check_finite(&mut out, "lighting.fog_near", &[lit.fog_near]);
        check_finite(&mut out, "lighting.fog_far", &[lit.fog_far]);
        check_fog_medium(&mut out, "lighting.fog_medium", &lit.fog_medium);
        if let Some(c) = lit.fog_far_color {
            check_radiance(&mut out, "lighting.fog_far_color", &c);
        }
        if let Some(cube) = lit.directional_ambient {
            for face in cube.iter() {
                check_radiance(&mut out, "lighting.directional_ambient", face);
            }
        }
        if let Some(c) = lit.specular_color {
            check_radiance(&mut out, "lighting.specular_color", &c);
        }
    }

    if let Some(sky) = sky {
        check_unit_direction(&mut out, "sky.sun_direction", sky.sun_direction);
        check_radiance(&mut out, "sky.sun_color", &sky.sun_color);
        check_radiance(&mut out, "sky.sun_intensity", &[sky.sun_intensity]);
        check_radiance(&mut out, "sky.sun_size", &[sky.sun_size]);
        check_radiance(
            &mut out,
            "sky.sun_angular_radius",
            &[sky.sun_angular_radius],
        );
        check_radiance(&mut out, "sky.zenith_color", &sky.zenith_color);
        check_radiance(&mut out, "sky.horizon_color", &sky.horizon_color);
        check_radiance(&mut out, "sky.lower_color", &sky.lower_color);
        // A tile scale multiplies UVs; `0.0` is the documented layer-disabled
        // sentinel, so only negatives and non-finites are wrong.
        check_radiance(
            &mut out,
            "sky.cloud_tile_scale",
            &[
                sky.cloud_tile_scale,
                sky.cloud_tile_scale_1,
                sky.cloud_tile_scale_2,
                sky.cloud_tile_scale_3,
            ],
        );
        if let Some(cube) = sky.current_dalc_cube {
            for face in [
                cube.pos_x,
                cube.neg_x,
                cube.pos_y,
                cube.neg_y,
                cube.pos_z,
                cube.neg_z,
                cube.specular,
            ] {
                check_radiance(&mut out, "sky.current_dalc_cube", &face);
            }
            check_finite(
                &mut out,
                "sky.current_dalc_cube.fresnel_power",
                &[cube.fresnel_power],
            );
        }
    }

    // #4483 — the weather-side canonical inputs: the legacy TOD fog
    // distances (`WeatherDataRes::fog`) feed the `cell_lit` writes every
    // frame and both fitted media feed `fog_medium` verbatim.
    if let Some(wd) = weather {
        check_finite(&mut out, "weather.fog", &wd.fog);
        check_fog_medium(&mut out, "weather.fog_media[0]", &wd.fog_media[0]);
        check_fog_medium(&mut out, "weather.fog_media[1]", &wd.fog_media[1]);
        // #4916 — the weather-state colours/scalars and the four
        // image-space slots reach shaders unchanged (sunlight_color drives
        // the interior portal sun, #4839; the slots are the exterior grade
        // base, #4416), so the same input gate covers them.
        for (field, values) in weather_sky_finite_fields(&wd.weather) {
            check_finite(&mut out, &format!("weather.{field}"), values);
        }
        for (field, values) in weather_sky_radiance_fields(&wd.weather) {
            check_radiance(&mut out, &format!("weather.{field}"), values);
        }
        for (slot, image_space) in wd.image_space.iter().enumerate() {
            for (field, values) in image_space_fields(image_space) {
                check_finite(
                    &mut out,
                    &format!("weather.image_space[{slot}].{field}"),
                    values,
                );
            }
        }
    }

    // #4483 — the canonical water tier. ~40 `f32` fields reach
    // `water.frag`'s push constants verbatim from `resolve_water_material`
    // with no clamp on the corrupt-input path (clamping is WATAL policy),
    // so this gate is the input check for the whole material.
    for (index, mat) in water_planes.iter().enumerate() {
        check_water_plane(&mut out, &format!("water[{index}]"), mat);
    }

    // #4915 — `SkyParamsRes` is worldspace-scoped and survives into every
    // interior (#1199); every producer sets `is_exterior: true`, and an
    // interior-only boot installs the same canonical outdoor sky (#4902). So
    // interior lighting under an exterior sky is the normal interior state.
    // The one inconsistent pair is exterior lighting under a sky that does
    // not describe an exterior.
    if let (Some(lit), Some(sky)) = (lighting, sky)
        && !lit.is_interior && !sky.is_exterior {
            out.push(finding(
                "is_interior/is_exterior",
                format!(
                    "lighting says is_interior={} while sky says is_exterior={} — \
                     one of the two is stale",
                    lit.is_interior, sky.is_exterior
                ),
            ));
        }

    out
}

/// `sky.dump` — the per-frame `SkyParams` the renderer receives, built by the
/// same `build_sky_params` the frame uses. The sky is assembled from these in
/// `include/sky.glsl`, so this is what turns a sky screenshot (sRGB-encoded,
/// clipped at 1.0) back into the inputs that produced it.
pub(crate) struct SkyDumpCommand;

impl ConsoleCommand for SkyDumpCommand {
    fn name(&self) -> &str {
        "sky.dump"
    }

    fn description(&self) -> &str {
        "Print the per-frame SkyParams the renderer receives (colours, sun, clouds)"
    }

    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let sky = crate::render::sky::build_sky_params(world);
        let w = &sky.weather;
        let mut lines = vec![
            format!("sky: exterior={} zenith={:.3?} horizon={:.3?} lower={:.3?}",
                sky.is_exterior, sky.zenith_color, sky.horizon_color, sky.lower_color),
            format!("sky: sun dir={:.3?} color={:.3?} intensity={:.3} size={:.5} illuminance={:.3?}",
                sky.sun_direction, sky.sun_color, sky.sun_intensity, sky.sun_size, sky.sun_illuminance),
            // The interior lane the volumetrics actually receive (VLM-INT-002): the portal sun and whether
            // the froxel pass's open-sky gate is on. Zero radiance here means no sun shaft can exist.
            format!("sky: portal sun dir={:.3?} radiance={:.3?} show_sky={} portal_palette={}",
                sky.portal_sun_direction, sky.portal_sun_radiance, sky.interior_show_sky,
                sky.portal_outdoor_sky.is_some()),
            format!("sky: coverage={:.3} glare={:.3} precipitation={:.2?} thunder={:.2} wind={:.2?}x{:.2}",
                w.cloud_coverage, w.sun_glare, w.precipitation, w.thunder_frequency,
                w.wind_direction, w.wind_speed),
        ];
        for (layer, (scale, index)) in [
            (sky.cloud_tile_scale, sky.cloud_texture_index),
            (sky.cloud_tile_scale_1, sky.cloud_texture_index_1),
            (sky.cloud_tile_scale_2, sky.cloud_texture_index_2),
            (sky.cloud_tile_scale_3, sky.cloud_texture_index_3),
        ]
        .into_iter()
        .enumerate()
        {
            lines.push(format!(
                "sky: cloud layer {layer} tile_scale={scale:.4} texture={index} tint={:.3?}",
                w.cloud_tints[layer]
            ));
        }
        CommandOutput::lines(lines)
    }
}

/// `env.health` — finite/usable check over the live environment resources.
///
/// Emits `env: PASS` or one `env: FAIL - <field>: <detail>` line per violated
/// rule, so the exterior smoke matrix can gate on a `grep` rather than on
/// re-parsing `light.dump`'s formatted floats. Mirrors the shape
/// `world.owners report` already uses for the EX-08 soak.
pub(crate) struct EnvHealthCommand;


/// The `weather.source=` line (VLM-REG-011): the class of record that chose the weather in effect,
/// the deciding record's EDID and form ID, and for a region its Priority and Override bit. A forced
/// weather names itself; a region class names its region and the weather it picked; the climate
/// classes name the climate. EDIDs come from the loaded index when there is one, else the line
/// carries the form IDs alone.
pub(super) fn weather_source_line(
    installed: &crate::components::InstalledOutdoorEnvironment,
    index: Option<&byroredux_plugin::esm::records::EsmIndex>,
) -> String {
    use crate::env_translate::WeatherSourceClass as Class;
    // A forced weather that resolved replaced whatever the record chain chose (VLM-REG-006); the
    // record keeps the chain's own source so releasing the force restores it (#7572). Without an
    // index nothing says it failed to resolve, so the force stands.
    let forced = installed
        .forced_weather
        .filter(|form| index.is_none_or(|i| i.weathers.contains_key(form)));
    let source = if forced.is_some() {
        crate::env_translate::WeatherSource {
            class: Class::Forced,
            climate: installed.climate,
            ..Default::default()
        }
    } else {
        installed.source
    };
    let edid_of = |form: u32, lookup: &dyn Fn(&byroredux_plugin::esm::records::EsmIndex, u32) -> Option<String>| {
        match index.and_then(|i| lookup(i, form)) {
            Some(edid) if !edid.is_empty() => format!("{edid} ({form:08X})"),
            _ => format!("{form:08X}"),
        }
    };
    let weather_form = match source.class {
        Class::Forced => forced,
        _ => installed.default_weather,
    };
    let weather = weather_form
        .map(|f| edid_of(f, &|i, f| i.weathers.get(&f).map(|w| w.editor_id.clone())))
        .unwrap_or_else(|| "none".into());
    let mut line = format!("env: weather.source={} weather={weather}", source.class.label());
    if let Some(region) = source.region {
        line.push_str(&format!(
            " region={} priority={} override={}",
            edid_of(region, &|i, f| i.regions.get(&f).map(|r| r.editor_id.clone())),
            source.priority.map_or_else(|| "-".into(), |p| p.to_string()),
            u8::from(source.override_bit),
        ));
    }
    if let Some(climate) = source.climate {
        line.push_str(&format!(
            " climate={}",
            edid_of(climate, &|i, f| i.climates.get(&f).map(|c| c.editor_id.clone()))
        ));
    }
    line
}

impl ConsoleCommand for EnvHealthCommand {
    fn name(&self) -> &str {
        "env.health"
    }

    fn description(&self) -> &str {
        "Gate CellLightingRes + SkyParamsRes + WeatherDataRes + WaterMaterial on finite, usable values (#2368, #4483)"
    }

    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let fog_height = world
            .try_resource::<byroredux_core::ecs::ActiveCamera>()
            .and_then(|active| {
                world
                    .get::<byroredux_core::ecs::components::Transform>(active.0)
                    .map(|t| t.translation)
            })
            .map(|pos| (crate::render::fog_height_reference(world, pos), pos.y));
        // `froxel_open_sky` is the renderer's own test on the same sky parameters the frame is
        // built from.
        let froxel_open_sky = crate::render::sky::build_sky_params(world).froxel_open_sky();
        let haze_floor_now = crate::render::exterior_haze_floor_now(world);
        let aperture_dust = world
            .try_resource::<crate::fog::ApertureDustFloorApplied>()
            .and_then(|applied| applied.0);
        // #7473 — owned copies, so no guard on one of these is held while another is taken: the frame
        // takes each pair of `CellLightingRes`, `SkyParamsRes` and `WeatherDataRes` (the last is
        // read further down, alone).
        let sky = world.try_resource::<SkyParamsRes>().map(|sky| (*sky).clone());
        let lighting = world.try_resource::<CellLightingRes>().map(|lit| (*lit).clone());
        let weather_present = world.try_resource::<WeatherDataRes>().is_some();
        let water_planes: Vec<WaterMaterial> = world
            .query::<WaterPlane>()
            .map(|query| query.iter().map(|(_, plane)| plane.material).collect())
            .unwrap_or_default();
        let mut lines = vec![format!(
            "env: resources lighting={} sky={} weather={} water_planes={}",
            if lighting.is_some() {
                "present"
            } else {
                "absent"
            },
            if sky.is_some() { "present" } else { "absent" },
            if weather_present {
                "present"
            } else {
                "absent"
            },
            water_planes.len(),
        )];

        // VLM-REG-011 — which record chose the weather in effect. Evidence, not a gate.
        if let Some(installed) = world.try_resource::<crate::components::InstalledOutdoorEnvironment>() {
            let index = world.try_resource::<crate::cell_loader::LoadedCellIndex>();
            lines.push(weather_source_line(&installed, index.as_deref().map(|i| &*i.0)));
        }

        // VLM-HF-008 — the choices the engine makes where the content authored none, so a capture
        // can name them (EXAL §3.3, PRD §10 Q19): the authored fog power shapes the linear ramp as
        // `saturate((d - near) / (far - near)) ^ power`, a form the GECK page does not state, over
        // view-space distance; overlapping non-override region weather tables merge and the highest
        // chance wins (VLM-REG-002, §10 Q9); a region's table replaces the climate's weather list
        // rather than adding to it (§10 Q20); and a cell's own XCCM climate outranks its regions'
        // tables (VLM-REG-013; #7426 closed: the vanilla Oblivion, FO3 and FNV stacks place no
        // exterior cell with an `XCCM`, so the order only matters for mods).
        lines.push(
            "env: engine_choices fog_curve=ramp-pow fog_distance=view-space \
             region_non_override=merged-highest-chance region_table=replaces-climate-list \
             weather_order=cell-climate-over-regions"
                .to_string(),
        );

        // Evidence, not gates — see the module doc on why fog ordering is
        // reported rather than asserted.
        if let Some(lit) = lighting.as_ref() {
            // EXT-D1-2026-09-29-02 — `BASE_FOG_STRENGTH` (0.8) scales the
            // medium's extinction at the frame boundary, so the value the
            // GPU integrates is NOT the stored medium's. Print both: tuning
            // or debugging fog from the raw medium alone read 25 % denser
            // than what was actually rendered.
            lines.push(format!(
                "env: fog near={:.1} far={:.1} extinction={:.6}/m gpu_extinction={:.6}/m \
                 (medium × {:.2} frame scale){}",
                lit.fog_near,
                lit.fog_far,
                lit.fog_medium.extinction_per_meter,
                lit.fog_medium.extinction_per_meter * crate::fog::BASE_FOG_STRENGTH,
                crate::fog::BASE_FOG_STRENGTH,
                if lit.fog_far <= lit.fog_near {
                    " (inverted ramp — fog disabled by the fitter)"
                } else {
                    ""
                },
            ));
        }
        if let Some((height, camera_y)) = fog_height {
            lines.push(format!(
                "env: fog_height_reference={:.1} camera_y={:.1} (world units)",
                height, camera_y,
            ));
        }
        // VLM-SH-011 — the exterior haze floor's live value: the number the frame builder applies
        // to an exterior's medium right now (0 indoors, below the horizon, or with the floor off).
        {
            let floor = world
                .try_resource::<crate::fog::ExteriorHazeFloor>()
                .map_or(crate::fog::ExteriorHazeFloor::DEFAULT, |floor| *floor);
            let exterior = lighting.as_ref().is_some_and(|lit| !lit.is_interior);
            lines.push(format!(
                "env: haze_floor={:.6}/m (exterior only{}; base {:.6}/m, horizon gain {:.2})",
                if exterior { haze_floor_now } else { 0.0 },
                if exterior { "" } else { ", inactive here" },
                floor.base_per_meter,
                floor.horizon_gain,
            ));
        }
        // VLM-INT-008 — the interior aperture dust floor as the last built frame decided it. The
        // value is the floor in the GPU's units (0 when not applied), like `haze_floor`.
        {
            let floor = crate::fog::SKY_APERTURE_DUST_FLOOR_PER_METER;
            let (live, state) = match aperture_dust {
                Some(true) => (floor * crate::fog::BASE_FOG_STRENGTH, "applied"),
                Some(false) => (0.0, "not applied"),
                None => (0.0, "unknown: no frame built"),
            };
            lines.push(format!(
                "env: aperture_dust_floor={live:.6}/m ({state}; medium floor {floor:.6}/m x {:.2} \
                 frame scale)",
                crate::fog::BASE_FOG_STRENGTH,
            ));
        }
        // VLM-INT-007 — the interior shaft dust. The shader adds it per froxel, to the sun term
        // only, where the sun came through an authored aperture, so this reports whether it can
        // apply in this cell, not whether any froxel took it.
        {
            use byroredux_renderer::shader_constants::{
                INTERIOR_SHAFT_DUST_ALBEDO, INTERIOR_SHAFT_DUST_PER_METER,
            };
            let (live, state) = match lighting.as_ref() {
                None => (0.0, "unknown: no cell lighting"),
                Some(lit) if !lit.is_interior => (0.0, "inactive here: exterior"),
                Some(_) if froxel_open_sky => (0.0, "inactive here: open sky"),
                Some(_) => (INTERIOR_SHAFT_DUST_PER_METER, "armed for authored apertures"),
            };
            lines.push(format!(
                "env: shaft_dust={live:.6}/m ({state}; sun term only, albedo {:.2})",
                INTERIOR_SHAFT_DUST_ALBEDO,
            ));
        }
        if let Some(sky) = sky.as_ref() {
            lines.push(format!(
                "env: sun dir=[{:.3}, {:.3}, {:.3}] intensity={:.3}",
                sky.sun_direction[0], sky.sun_direction[1], sky.sun_direction[2], sky.sun_intensity,
            ));
        }

        // `WeatherDataRes` has no `Clone`; its guard covers only the pure check.
        let findings = {
            let weather = world.try_resource::<WeatherDataRes>();
            check_environment(lighting.as_ref(), sky.as_ref(), weather.as_deref(), &water_planes)
        };
        if findings.is_empty() {
            lines.push("env: PASS".to_string());
        } else {
            for f in &findings {
                lines.push(format!("env: FAIL - {}: {}", f.field, f.detail));
            }
        }
        CommandOutput::lines(lines)
    }
}

#[cfg(test)]
#[path = "env_health_tests.rs"]
mod tests;
