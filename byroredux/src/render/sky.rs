//! Sky parameter assembly — extracted from `build_render_data` per #1115.
//!
//! Pure read-only over `SkyParamsRes`, `CellLightingRes`, and
//! `CloudSimState`; returns a `SkyParams` struct that flows into the
//! camera/scene UBO. No mutation of any of `build_render_data`'s output
//! Vecs.

use byroredux_core::ecs::{TotalTime, World};
use byroredux_renderer::vulkan::context::SkyDalcCube;
use byroredux_renderer::{SkyParams, SkyWeatherParams};

use crate::components::{
    CellLightingRes, CloudSimState, DalcCubeYup, InteriorSkyExposureRes, SkyParamsRes,
    WeatherSurfaceState,
};

fn renderer_dalc_cube(cube: DalcCubeYup) -> SkyDalcCube {
    SkyDalcCube {
        pos_x: cube.pos_x,
        neg_x: cube.neg_x,
        pos_y: cube.pos_y,
        neg_y: cube.neg_y,
        pos_z: cube.pos_z,
        neg_z: cube.neg_z,
        specular: cube.specular,
        fresnel_power: cube.fresnel_power,
    }
}

fn interior_dalc_cube(world: &World) -> Option<SkyDalcCube> {
    let cell = world.try_resource::<CellLightingRes>()?;
    if !cell.is_interior {
        return None;
    }
    let faces = cell.directional_ambient.as_ref()?;
    Some(renderer_dalc_cube(DalcCubeYup::from_xcll_zup(
        faces,
        cell.specular_color.unwrap_or([0.0; 3]),
        cell.fresnel_power.unwrap_or(1.0),
    )))
}

/// Assemble per-frame `SkyParams` from world resources.
///
/// Sourced from:
///   * `SkyParamsRes` — the worldspace-scoped outdoor sky (zenith / horizon /
///     sun / cloud-layer tunables, optional DALC cube). It survives the
///     transition into an interior (#1199), and a direct `--cell` interior
///     boot installs the canonical procedural default through
///     `install_interior_outdoor_defaults` (#4902), so every interior has
///     one; `weather_system` advances it either way.
///   * `CellLightingRes` — supplies an interior XCLL ambient cube when
///     present.
///   * `CloudSimState` — survives cell transitions (per-layer scroll
///     offsets accumulated by `weather_system`).
///
/// An interior keeps its own lighting fields at `SkyParams::default()` and
/// carries the outdoor sky only as the portal palette: the window-portal
/// escape colour (#3323), the Show Sky / aperture background, and the portal
/// sun the volumetrics use after a geometry ray proves an opening. None of it
/// is derived here — #4902 removed the render-loop fallback that re-built the
/// procedural sky and sun arc every frame on an interior-only boot.
pub(crate) fn build_sky_params(world: &World) -> SkyParams {
    let interior_cube = interior_dalc_cube(world);

    // #1199 — `SkyParamsRes` is worldspace-scoped and survives cell
    // transitions. Interior surface lighting must retain its own values
    // (#2226). The composite uses the outdoor palette only on clear-depth
    // aperture pixels; the portal sun reaches volumetrics only after a
    // geometry ray proves an opening.
    // SKYAL — snapshot the cell's directional inputs in the same short borrow
    // that decides interiority, so `CellLightingRes` is never held while
    // `SkyParamsRes` is acquired below. That Cell->Sky nesting is the pair
    // #1410's lock-order detector flags; `render::lights::collect_lights`
    // avoids it the same way.
    let cell_directional = world.try_resource::<CellLightingRes>().map(|cell| {
        (
            cell.is_interior,
            cell.directional_color,
            cell.directional_fade,
        )
    });
    let is_interior = cell_directional.is_some_and(|(interior, _, _)| interior);
    if is_interior {
        let interior_show_sky = world
            .try_resource::<InteriorSkyExposureRes>()
            .is_some_and(|exposure| exposure.0);
        // #4902 — no render-time fallback: without the canonical outdoor
        // environment (only a non-cell harness gets here) there is no portal
        // sky at all rather than one re-derived in the render loop.
        let Some(sky_res) = world.try_resource::<SkyParamsRes>() else {
            return SkyParams {
                dalc_cube: interior_cube,
                interior_show_sky,
                ..SkyParams::default()
            };
        };
        let mut outdoor = outdoor_sky_params(world, &sky_res, None);
        drop(sky_res);
        outdoor.is_exterior = true;
        // #4909 — the portal sun is the outdoor palette's own
        // `sun_illuminance`: the exterior's sunlight colour, HNAM dimmer,
        // daylight fraction and cloud transmittance, the same value that
        // lights the exterior terrain. It used to be `sun_color ×
        // sun_intensity` — the sun-disc colour at its raw 0–4 scale, blind to
        // overcast and dimming. Dark while the sun is below the horizon.
        let portal_sun_radiance = if outdoor.sun_direction[1] > 0.0 {
            outdoor.sun_illuminance
        } else {
            [0.0; 3]
        };
        return SkyParams {
            dalc_cube: interior_cube,
            portal_sun_direction: outdoor.sun_direction,
            portal_sun_radiance,
            interior_show_sky,
            // #3323 — the exterior colour lane for `triangle.frag`'s
            // window-portal escape. Pinning it to `SkyParams::default()` made
            // every FNV interior window transmit clear-noon blue at 03:00,
            // which is the exact symptom #925 claimed to have fixed on the
            // exact cells it named (Vault 21/34/22, the Novac motel rooms).
            exterior_zenith_color: outdoor.zenith_color,
            portal_outdoor_sky: Some(outdoor.into()),
            ..SkyParams::default()
        };
    }

    let Some(sky_res) = world.try_resource::<SkyParamsRes>() else {
        return SkyParams {
            dalc_cube: interior_cube,
            ..SkyParams::default()
        };
    };
    outdoor_sky_params(world, &sky_res, cell_directional)
}

/// SKYAL — an authored WTHR sky-dome colour (zenith, horizon, lower) → the
/// radiance the dome paints.
///
/// The legacy sky was a dome mesh whose vertex colours were these values,
/// written straight to a framebuffer with no sRGB encode, so an authored 0.5
/// reached the screen as ~128/255. Here the dome's output is linear HDR that
/// the presentation pass sRGB-encodes, so the raw value displayed as ~188/255
/// even before exposure: FO4's Commonwealth noon horizon (0.51, 0.57, 0.64)
/// went near-white once auto-exposure lifted the scene. Decoding once, here,
/// lands the dome back on its authored display value. Same reasoning, and the
/// same decode, as fog (`fog::fog_colour_radiance`): the dome paints a
/// display-space colour, with no texture carrying the transfer function. The
/// sun and cloud tints are left raw — they multiply, they do not paint.
fn dome_colour_radiance(authored: [f32; 3]) -> [f32; 3] {
    crate::fog::fog_colour_radiance(authored)
}

/// `cell_directional` is the active cell's `(is_interior, directional colour,
/// directional fade)`. `Some` lights the clouds with the sun the cell's
/// surfaces receive; `None` (the interior portal palette, where the cell's
/// directional is the room's XCLL key and not the sky's) lights them with the
/// exterior's own sunlight colour instead, so a cloud seen through a window
/// matches the same weather outdoors (#4839).
fn outdoor_sky_params(
    world: &World,
    sky_res: &SkyParamsRes,
    cell_directional: Option<(bool, [f32; 3], Option<f32>)>,
) -> SkyParams {
    let clouds = world.try_resource::<CloudSimState>();
    let scroll = clouds
        .as_ref()
        .map(|c| {
            (
                c.cloud_scroll,
                c.cloud_scroll_1,
                c.cloud_scroll_2,
                c.cloud_scroll_3,
            )
        })
        .unwrap_or_default();
    let weather = SkyWeatherParams {
        cloud_coverage: sky_res.weather.cloud_coverage,
        cloud_type: clouds
            .as_ref()
            .and_then(|c| c.cloud_type_override)
            .unwrap_or(sky_res.weather.cloud_type),
        anvil: sky_res.weather.anvil,
        cloud_tints: sky_res.weather.cloud_tints,
        precipitation: sky_res.weather.precipitation,
        thunder_frequency: sky_res.weather.thunder_frequency,
        lightning_color: sky_res.weather.lightning_color,
        stars_color: sky_res.weather.stars_color,
        sun_glare: sky_res.weather.sun_glare,
        moon_glare: sky_res.weather.moon_glare,
        aurora_intensity: sky_res.weather.aurora_intensity,
        aurora_follows_sun: sky_res.weather.aurora_follows_sun,
        wind_direction: sky_res.weather.wind_direction,
        wind_speed: sky_res.weather.wind_speed,
        cloud_drift: clouds.as_ref().map_or([0.0; 2], |c| [c.deck_drift_m[0] as f32, c.deck_drift_m[1] as f32]),
        cloud_evolution: clouds.as_ref().map_or(0.0, |c| c.deck_evolution_m as f32),
        precipitation_motion: clouds.as_ref().map_or([0.0; 4], |c| {
            let m = c.precipitation;
            [
                m.rain_cells[0] as f32,
                m.rain_cells[1] as f32,
                m.snow_drift as f32,
                m.lightning_bursts as f32,
            ]
        }),
        surface_wetness: world
            .try_resource::<WeatherSurfaceState>()
            .map_or(0.0, |surface| surface.wetness),
        surface_snow: world
            .try_resource::<WeatherSurfaceState>()
            .map_or(0.0, |surface| surface.snow),
    };
    // A game exterior has ground under its sky; a reference scene's sky stands alone.
    let ground_albedo = if world.try_resource::<crate::cornell::ReferenceEnvironment>().is_some() {
        0.0
    } else {
        byroredux_renderer::SKY_GROUND_ALBEDO
    };
    let zenith_color = dome_colour_radiance(sky_res.zenith_color);
    let mut params = SkyParams {
        ground_albedo,
        zenith_color,
        // On an exterior the two are the same sky by definition; the lane
        // only diverges on interiors (#3323).
        exterior_zenith_color: zenith_color,
        portal_outdoor_sky: None,
        portal_sun_radiance: [0.0; 3],
        portal_sun_direction: [0.0, -1.0, 0.0],
        interior_show_sky: false,
        interior_daylight_backdrop: false,
        horizon_color: dome_colour_radiance(sky_res.horizon_color),
        lower_color: dome_colour_radiance(sky_res.lower_color),
        sun_direction: sky_res.sun_direction,
        sun_color: sky_res.sun_color,
        sun_size: sky_res.sun_size,
        sun_intensity: sky_res.sun_intensity,
        // The same call `collect_lights` makes for the surfaces' directional
        // light, so the volumetric clouds are lit by the sun the terrain is.
        sun_illuminance: {
            let (interior, color, fade) =
                cell_directional.unwrap_or((false, sky_res.weather.sunlight_color, None));
            super::compute_directional_upload(
                &color,
                interior,
                sky_res.sun_intensity,
                fade,
            )
        },
        // Tangent-plane disk approximation valid only for α < ~0.05 rad
        // (derivation documented at the directional-shadow-jitter block in
        // triangle.frag's legacy-WRS arm, next to `sunAngularRadius`; the
        // ReSTIR arm's sampler carries a one-line back-reference to the same
        // spot). Debug-mode guard so a per-cell override above 0.1 rad fails
        // loudly instead of silently producing biased penumbras.
        // (#1109 / REN-D20-002)
        sun_angular_radius: {
            debug_assert!(
                sky_res.sun_angular_radius < 0.10,
                "sun_angular_radius {:.4} rad exceeds tangent-plane approximation \
                 threshold (~0.05 rad); penumbra sampling will be visibly biased.",
                sky_res.sun_angular_radius,
            );
            sky_res.sun_angular_radius
        },
        is_exterior: sky_res.is_exterior,
        cloud_scroll: scroll.0,
        cloud_tile_scale: sky_res.cloud_tile_scale,
        cloud_texture_index: sky_res.cloud_texture_index,
        sun_texture_index: sky_res.sun_texture_index,
        cloud_scroll_1: scroll.1,
        cloud_tile_scale_1: sky_res.cloud_tile_scale_1,
        cloud_texture_index_1: sky_res.cloud_texture_index_1,
        cloud_scroll_2: scroll.2,
        cloud_tile_scale_2: sky_res.cloud_tile_scale_2,
        cloud_texture_index_2: sky_res.cloud_texture_index_2,
        cloud_scroll_3: scroll.3,
        cloud_tile_scale_3: sky_res.cloud_tile_scale_3,
        cloud_texture_index_3: sky_res.cloud_texture_index_3,
        // #993 — pass the per-TOD-lerped 6-axis ambient cube
        // through to the renderer. Engine-Y-up axes (the
        // Zup → Yup swap lives in DalcCubeYup::from_skyrim_zup).
        dalc_cube: sky_res.current_dalc_cube.map(renderer_dalc_cube),
        weather,
        weather_time_seconds: world.try_resource::<TotalTime>().map_or(0.0, |time| time.0),
    };
    if sky_clouds_disabled() {
        disable_sky_clouds(&mut params);
    }
    params
}

/// Diagnostic for measuring aerial perspective against clear sky. It is
/// process-wide, so read it once rather than querying the environment per frame.
fn sky_clouds_disabled() -> bool {
    static DISABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DISABLED.get_or_init(|| std::env::var("BYRO_DISABLE_SKY_CLOUDS").as_deref() == Ok("1"))
}

fn disable_sky_clouds(params: &mut SkyParams) {
    params.weather.cloud_coverage = 0.0;
    params.cloud_tile_scale = 0.0;
    params.cloud_tile_scale_1 = 0.0;
    params.cloud_tile_scale_2 = 0.0;
    params.cloud_tile_scale_3 = 0.0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{GameTimeRes, WeatherSkyState};

    #[test]
    fn clear_sky_diagnostic_disables_all_cloud_layers_without_changing_sun() {
        let mut params = SkyParams {
            sun_direction: [0.2, 0.9, 0.3],
            cloud_tile_scale: 1.0,
            cloud_tile_scale_1: 2.0,
            cloud_tile_scale_2: 3.0,
            cloud_tile_scale_3: 4.0,
            ..SkyParams::default()
        };
        params.weather.cloud_coverage = 0.7;
        disable_sky_clouds(&mut params);
        assert_eq!(params.weather.cloud_coverage, 0.0);
        assert_eq!(
            [
                params.cloud_tile_scale,
                params.cloud_tile_scale_1,
                params.cloud_tile_scale_2,
                params.cloud_tile_scale_3
            ],
            [0.0; 4]
        );
        assert_eq!(params.sun_direction, [0.2, 0.9, 0.3]);
    }

    /// A direct `--cell` interior boot as the cell loader leaves it: the
    /// room's lighting plus the canonical outdoor defaults (#4902), advanced
    /// once by `weather_system` exactly as the frame loop does.
    fn interior_boot_world(hour: f32) -> World {
        let mut world = World::new();
        world.insert_resource(GameTimeRes::frozen_at(hour));
        world.insert_resource(interior_lighting(None));
        crate::scene::install_interior_outdoor_defaults(&mut world);
        crate::systems::weather::weather_system(&world, 0.0);
        world
    }

    fn interior_lighting(directional_ambient: Option<[[f32; 3]; 6]>) -> CellLightingRes {
        CellLightingRes {
            ambient: [0.0; 3],
            directional_color: [0.0; 3],
            directional_dir: [0.0, -1.0, 0.0],
            is_interior: true,
            fog_color: [0.0; 3],
            fog_near: 0.0,
            fog_far: 0.0,
            // #5814 — bare() base with this fixture's authored
            // specular triple and explicitly disabled medium.
            fog_medium: crate::fog::FogMedium::DISABLED,
            directional_ambient,
            specular_color: Some([0.2, 0.4, 0.6]),
            specular_alpha: Some(0.0),
            fresnel_power: Some(1.5),
            ..CellLightingRes::bare(
                [0.0; 3],
                [0.0; 3],
                [0.0, -1.0, 0.0],
                true,
                [0.0; 3],
                0.0,
                0.0,
            )
        }
    }

    #[test]
    fn interior_xcll_cube_reaches_sky_params_without_exterior_resource() {
        let mut world = World::new();
        let faces = [
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [5.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
        ];
        world.insert_resource(interior_lighting(Some(faces)));

        let cube = build_sky_params(&world)
            .dalc_cube
            .expect("interior XCLL ambient cube must reach the renderer");
        assert_eq!(cube.pos_x, faces[0]);
        assert_eq!(cube.neg_x, faces[1]);
        assert_eq!(cube.neg_z, faces[2]);
        assert_eq!(cube.pos_z, faces[3]);
        assert_eq!(cube.pos_y, faces[4]);
        assert_eq!(cube.neg_y, faces[5]);
        assert_eq!(cube.specular, [0.2, 0.4, 0.6]);
        assert_eq!(cube.fresnel_power, 1.5);
    }

    #[test]
    fn missing_xcll_cube_preserves_default_sky_params() {
        let mut world = World::new();
        world.insert_resource(interior_lighting(None));

        assert!(build_sky_params(&world).dalc_cube.is_none());
    }

    fn stale_exterior_daytime_sky() -> SkyParamsRes {
        // Simulates a `SkyParamsRes` left over from a prior exterior
        // worldspace load (#1199 — worldspace-scoped, survives cell
        // unload/transition by design, always constructed with
        // `is_exterior: true`). Every field is deliberately non-default
        // so the regression test below can prove none of them leak.
        SkyParamsRes {
            tod_hours: crate::env_translate::FB_TOD_HOURS,
            zenith_color: [0.3, 0.5, 0.9],
            horizon_color: [0.8, 0.8, 0.9],
            lower_color: [0.4, 0.4, 0.45],
            sun_direction: [0.5, 0.8, 0.3],
            sun_color: [1.0, 0.95, 0.85],
            sun_size: 0.02,
            sun_intensity: 4.0,
            sun_angular_radius: 0.020,
            is_exterior: true,
            cloud_tile_scale: 0.6,
            cloud_texture_index: 7,
            sun_texture_index: 3,
            cloud_tile_scale_1: 0.5,
            cloud_texture_index_1: 8,
            cloud_tile_scale_2: 0.4,
            cloud_texture_index_2: 9,
            cloud_tile_scale_3: 0.3,
            cloud_texture_index_3: 10,
            current_dalc_cube: None,
            weather: crate::components::WeatherSkyState::default(),
        }
    }

    /// M-LIGHT RLT-SHD-007 / Q3 — the exterior sun carries the radius the EXAL
    /// translate step set (physical), while an interior's own directional key
    /// keeps `SkyParams::default()`'s 0.020 rad even when a physical-radius
    /// `SkyParamsRes` survives the transition into it.
    #[test]
    fn exterior_sun_radius_is_physical_and_interior_keeps_the_key_default() {
        let physical = crate::env_translate::SUN_ANGULAR_RADIUS;
        let physical_sky = || {
            let mut sky = stale_exterior_daytime_sky();
            sky.sun_angular_radius = physical;
            sky
        };

        let mut exterior = World::new();
        exterior.insert_resource(physical_sky());
        assert_eq!(build_sky_params(&exterior).sun_angular_radius, physical);

        let mut interior = World::new();
        interior.insert_resource(interior_lighting(None));
        interior.insert_resource(physical_sky());
        assert_eq!(build_sky_params(&interior).sun_angular_radius, 0.020);
        assert_eq!(SkyParams::default().sun_angular_radius, 0.020);
    }

    /// REN-D18-01 / #2226 — a stale exterior `SkyParamsRes` surviving a
    /// transition into an interior cell must not leak *any* field, not
    /// just `dalc_cube`. Every non-cube field must fall back to
    /// `SkyParams::default()` (in particular `is_exterior: false` and
    /// `cloud_tile_scale: 0.0`, which gate the TOD sky/sun/cloud terms
    /// off in the shader) even though `SkyParamsRes` is present.
    #[test]
    fn stale_exterior_sky_params_res_does_not_leak_into_interior() {
        let mut world = World::new();
        world.insert_resource(interior_lighting(None));
        world.insert_resource(stale_exterior_daytime_sky());
        world.insert_resource(WeatherSurfaceState {
            wetness: 0.8,
            snow: 0.6,
        });

        let params = build_sky_params(&world);
        let default = SkyParams::default();

        assert!(!params.is_exterior, "must not report exterior");
        assert_eq!(params.zenith_color, default.zenith_color);
        assert_eq!(params.horizon_color, default.horizon_color);
        assert_eq!(params.sun_direction, default.sun_direction);
        assert_eq!(params.sun_intensity, default.sun_intensity);
        assert_eq!(params.portal_sun_direction, [0.5, 0.8, 0.3]);
        // #4909 — the portal sun is the outdoor palette's own illuminance,
        // not the disc colour × raw intensity ([4.0, 3.8, 3.4] here): at most
        // the full-daylight sunlight colour.
        assert_eq!(
            params.portal_sun_radiance,
            params.portal_outdoor_sky.as_ref().unwrap().sun_illuminance
        );
        assert!(params.portal_sun_radiance[0] <= 1.0);
        assert_eq!(params.cloud_tile_scale, default.cloud_tile_scale);
        assert_eq!(params.cloud_texture_index, default.cloud_texture_index);
        assert!(params.dalc_cube.is_none());
        assert_eq!(params.weather.surface_wetness, 0.0);
        assert_eq!(params.weather.surface_snow, 0.0);
        assert_eq!(
            params.sun_illuminance, default.sun_illuminance,
            "the room's own sky lane must stay unlit by the exterior sun — \
             only the portal palette carries it (#4839)"
        );
        // #3323 — the one deliberate exception, added *after* #2226 and
        // narrower than what #2226 removed. `exterior_zenith_color` is a
        // separate lane read by exactly one shader branch (the window-portal
        // escape, where the ray provably left the cell), so it carries the
        // live sky while every field asserted above stays defaulted.
        assert_eq!(
            params.exterior_zenith_color,
            dome_colour_radiance([0.3, 0.5, 0.9]),
            "the exterior sky lane must survive into an interior — that is \
             the whole point of #3323"
        );
        assert_ne!(
            params.exterior_zenith_color, params.zenith_color,
            "the two lanes must not collapse into one: `zenith_color` also \
             drives CompositeParams::sky_zenith, which is the interior sky \
             leak #2226 removed"
        );
        let outside = params.portal_outdoor_sky.as_ref().unwrap();
        assert!(outside.is_exterior);
        assert_eq!(outside.zenith_color, dome_colour_radiance([0.3, 0.5, 0.9]));
        assert_eq!(outside.sun_direction, [0.5, 0.8, 0.3]);
    }

    /// #4839 — clouds seen through an aperture are lit by the exterior's own
    /// sunlight. Not the room's XCLL directional (a different quantity), and
    /// not `portal_sun_radiance` (sun-disc colour × 0–4, different units).
    #[test]
    fn interior_portal_sky_clouds_are_lit_by_the_exterior_sunlight() {
        let mut world = World::new();
        let mut room = interior_lighting(None);
        room.directional_color = [0.2, 0.2, 0.2];
        world.insert_resource(room);
        let mut sky = stale_exterior_daytime_sky();
        // Clear sky at full daylight, so the illuminance is exactly the colour.
        sky.weather = WeatherSkyState {
            cloud_coverage: 0.0,
            sunlight_color: [0.9, 0.6, 0.3],
            ..WeatherSkyState::default()
        };
        world.insert_resource(sky);

        let outside = build_sky_params(&world).portal_outdoor_sky.unwrap();
        assert_eq!(outside.sun_illuminance, [0.9, 0.6, 0.3]);

        // SKYAL — the clouds are lit by the sun ABOVE them; their own march
        // self-shadows, so weather coverage must not dim the light they
        // receive a second time.
        world
            .try_resource_mut::<SkyParamsRes>()
            .unwrap()
            .weather
            .cloud_coverage = 1.0;
        let overcast = build_sky_params(&world).portal_outdoor_sky.unwrap();
        assert_eq!(overcast.sun_illuminance, outside.sun_illuminance);
    }

    /// A game exterior lights its downward faces from a ground; a reference scene's sky stands alone, or
    /// the raster would diverge from the reference render lit by that sky as it is.
    #[test]
    fn only_a_game_exterior_puts_ground_under_the_diffuse_sky() {
        let mut world = World::new();
        world.insert_resource(stale_exterior_daytime_sky());
        assert_eq!(build_sky_params(&world).ground_albedo, byroredux_renderer::SKY_GROUND_ALBEDO);
        world.insert_resource(crate::cornell::ReferenceEnvironment);
        assert_eq!(build_sky_params(&world).ground_albedo, 0.0);
    }

    /// Direct `--cell` boot still has a procedural outdoor sky for the
    /// window-escape cube, even though no exterior has been loaded — from the
    /// canonical `SkyParamsRes` the cell loader installs (#4902), not from a
    /// render-loop re-derivation.
    #[test]
    fn interior_only_session_bakes_procedural_outdoor_sky() {
        let world = interior_boot_world(12.0);
        let params = build_sky_params(&world);
        assert_eq!(
            params.exterior_zenith_color,
            dome_colour_radiance(
                crate::env_translate::procedural_fallback_sky([0.0, 1.0, 0.0]).zenith_color
            ),
            "direct interior boot should use the procedural exterior palette"
        );
        assert!(params.portal_outdoor_sky.unwrap().is_exterior);
    }

    /// #7391 — every interior that has an outdoor environment carries a portal sky, so the
    /// renderer's interior sky mode reads 2 (bounded apertures, none marked in a sealed room) for
    /// it and never 0; mode 0 means an exterior or no `SkyParamsRes` at all. The renderer-side
    /// `interior_sky_mode` test builds its no-palette case by hand because production cannot.
    #[test]
    fn a_plain_interior_with_an_outdoor_environment_carries_a_portal_sky() {
        let params = build_sky_params(&interior_boot_world(12.0));
        assert!(!params.is_exterior);
        assert!(!params.interior_show_sky, "a plain interior is not a Show Sky cell");
        assert!(
            params.portal_outdoor_sky.is_some(),
            "the renderer's mode 2 premise: every loaded interior has an outdoor palette (#7391)"
        );
    }

    /// #4902 — with no outdoor environment resource there is no portal sky:
    /// the renderer no longer invents one. (The cell loader always installs
    /// it for an interior; only a non-cell harness can reach this.)
    #[test]
    fn interior_without_an_outdoor_environment_gets_no_portal_sky() {
        let mut world = World::new();
        world.insert_resource(interior_lighting(None));
        world.insert_resource(GameTimeRes::frozen_at(12.0));
        let params = build_sky_params(&world);
        assert!(params.portal_outdoor_sky.is_none());
        assert_eq!(params.portal_sun_radiance, [0.0; 3]);
    }

    #[test]
    fn interior_only_boot_uses_live_clock_for_portal_sun() {
        let noon = build_sky_params(&interior_boot_world(12.0));
        assert!(noon.portal_sun_direction[1] > 0.0);
        assert!(
            noon.portal_sun_radiance
                .iter()
                .all(|channel| *channel > 0.0)
        );
        let noon_outside = noon.portal_outdoor_sky.as_ref().unwrap();
        assert!(noon_outside.is_exterior);
        assert_eq!(noon_outside.sun_direction, noon.portal_sun_direction);
        assert!(noon_outside.sun_intensity > 0.0);
        assert!(
            noon_outside.sun_illuminance.iter().all(|c| *c > 0.0),
            "the procedural exterior's sun must light its clouds through an \
             interior aperture too (#4839)"
        );
        // #4909 — the portal sun IS the outdoor palette's illuminance.
        assert_eq!(noon.portal_sun_radiance, noon_outside.sun_illuminance);
        assert_eq!(noon.sun_direction, SkyParams::default().sun_direction);
        assert!(!noon.is_exterior);

        let midnight = build_sky_params(&interior_boot_world(0.0));
        assert_eq!(midnight.portal_sun_radiance, [0.0; 3]);
        let midnight_outside = midnight.portal_outdoor_sky.unwrap();
        assert_eq!(midnight_outside.sun_intensity, 0.0);
        assert_eq!(midnight_outside.sun_illuminance, [0.0; 3]);
    }

    /// #4909 / SKYAL — the portal sun is the sun above the clouds, like the
    /// exterior key. Overcast still dims it: the renderer multiplies it by the
    /// camera's cloud-shadow column (`volumetric_sun`'s `cloud_transmittance`),
    /// which is cast by the clouds actually drawn, so weather coverage must
    /// not dim it a second time here.
    #[test]
    fn the_portal_sun_is_the_sun_above_the_clouds() {
        let world = interior_boot_world(12.0);
        let clear = build_sky_params(&world).portal_sun_radiance;
        assert!(clear.iter().all(|c| *c > 0.0), "noon portal sun must be lit");
        world
            .try_resource_mut::<SkyParamsRes>()
            .unwrap()
            .weather
            .cloud_coverage = 1.0;
        assert_eq!(build_sky_params(&world).portal_sun_radiance, clear);
    }

    #[test]
    fn interior_portal_sun_stays_dark_below_horizon() {
        let mut world = World::new();
        world.insert_resource(interior_lighting(None));
        let mut sky = stale_exterior_daytime_sky();
        sky.sun_direction = [0.0, -1.0, 0.0];
        world.insert_resource(sky);

        let params = build_sky_params(&world);
        assert_eq!(params.portal_sun_radiance, [0.0; 3]);
    }

    #[test]
    fn show_sky_interior_allows_open_sky_visibility_without_exterior_lighting() {
        let mut world = World::new();
        world.insert_resource(interior_lighting(None));
        world.insert_resource(InteriorSkyExposureRes(true));

        let params = build_sky_params(&world);
        assert!(params.interior_show_sky);
        assert!(!params.is_exterior);
        assert_eq!(params.sun_direction, SkyParams::default().sun_direction);
    }

    /// On an exterior the two lanes describe the same sky, so they must
    /// agree — a divergence there would mean the portal and the composite
    /// pass paint different skies through the same window.
    #[test]
    fn exterior_cell_reports_the_same_sky_on_both_lanes() {
        let mut world = World::new();
        world.insert_resource(stale_exterior_daytime_sky());
        world.insert_resource(WeatherSurfaceState {
            wetness: 0.8,
            snow: 0.6,
        });

        let params = build_sky_params(&world);
        assert!(params.is_exterior);
        assert_eq!(params.exterior_zenith_color, params.zenith_color);
        assert_eq!(params.portal_sun_radiance, [0.0; 3]);
        assert_eq!(params.exterior_zenith_color, dome_colour_radiance([0.3, 0.5, 0.9]));
        // SKYAL — the dome paints its authored display value: every dome
        // colour is decoded once, here, and comes back out on encode.
        assert_eq!(params.horizon_color, dome_colour_radiance([0.8, 0.8, 0.9]));
        assert_eq!(params.lower_color, dome_colour_radiance([0.4, 0.4, 0.45]));
        assert!(params.zenith_color[2] < 0.9 && params.zenith_color[2] > 0.75);
        assert_eq!(params.weather.surface_wetness, 0.8);
        assert_eq!(params.weather.surface_snow, 0.6);
    }

    /// Sibling of the above with an XCLL cube present: the interior cube
    /// must still win even though a stale exterior `SkyParamsRes` (with
    /// its own `current_dalc_cube`) is also present.
    #[test]
    fn stale_exterior_sky_params_res_does_not_override_interior_xcll_cube() {
        let mut world = World::new();
        let faces = [
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [5.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
        ];
        world.insert_resource(interior_lighting(Some(faces)));
        world.insert_resource(stale_exterior_daytime_sky());

        let params = build_sky_params(&world);
        assert!(!params.is_exterior);
        let cube = params
            .dalc_cube
            .expect("interior XCLL ambient cube must reach the renderer");
        assert_eq!(cube.pos_x, faces[0]);
    }
}
