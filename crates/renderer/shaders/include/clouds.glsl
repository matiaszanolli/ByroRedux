// SKYAL — volumetric cloud layer.
//
// Raymarched through a spherical shell above the viewer. It is the cloud
// body `sky_radiance` paints, replacing a 2D FBM approximation that could
// fake neither depth, self-shadowing nor parallax. It runs in both sky
// consumers: once per cube texel in the bake, and once per clear-depth pixel
// in the composite background. Ray-traced rays never march it; they sample
// the baked cube (docs/engine/skyal.md §2.2).
//
// Method follows Schneider & Vos, "The Real-Time Volumetric Cloudscapes of
// Horizon: Zero Dawn", SIGGRAPH 2015 Advances in Real-Time Rendering:
//   * a spherical-shell cloud layer, so clouds bend down to the horizon
//     instead of ending at a flat plane's edge;
//   * low-frequency Perlin-Worley for the base shape, remapped by a
//     coverage signal;
//   * high-frequency Worley erosion applied at the cloud's edges only;
//   * on cumulus, a mid-frequency Worley crease that cuts the body into
//     cauliflower lumps (ours: fair-weather clouds are too flat for the base
//     volume's own cells to shape);
//   * sheet cloud (stratus, stratocumulus) built from rounded masses instead
//     of the 3D base shape, lighter where thin (ours: no sunlight reaches the
//     underside of a sheet, so nothing else gives it form);
//   * a height-gradient that shapes density vertically;
//   * Beer-Lambert transmittance.
//
// Lighting follows Hillaire 2016, "Physically Based Sky, Atmosphere and Cloud
// Rendering in Frostbite" (SIGGRAPH 2016 PBS course notes §5.5-5.8):
//   * energy-conserving analytic slab integration (§5.6.3);
//   * a two-lobe Henyey-Greenstein phase (§5.7);
//   * ambient from the sky over both hemispheres (§5.5.1), dimmed by how
//     deep the sample sits in a cumulus (after Schneider, "Nubis, Evolved",
//     SIGGRAPH 2022: `pow(1 - profile, 0.5)`);
//   * multiple scattering as summed single-scattering octaves (§5.8), after
//     Wrenninge et al. 2013;
//   * albedo ~= 1 ("cloud albedo is very close to 1", §5.8).
// Schneider's powder term is added on top, as an artistic approximation, not
// physics. The source leaves its view-dependent gradient unspecified, so that
// weight is tuned (`CLOUD_POWDER_DEPTH_SCALE`). Powder was part of how an
// earlier version rendered clouds darker than the sky; here it acts after the
// calibration and mostly on views away from the sun.
//
// Units. The sun term is the directional light surfaces receive
// (`SkyDome::sun_illuminance`), in the engine's surface-lighting units, where
// a white diffuse surface facing the sun has radiance E (the diffuse BRDF's
// 1/PI is compensated in `lighting.glsl`). Hillaire notes that a very dense
// cloud "should converge to what an opaque diffuse surface would look like".
// A dense albedo-1 sample's source is K * E * p * sum(a^n); any normalised
// phase averages to 1/(4 PI) over the sphere, so matching the white surface
// on average fixes K = 4 PI / sum(a^n). The phase keeps its angular shape, so
// the forward silver lining exceeds E and the sun-away side falls below it.
//
// The noise volumes are NOT generated here. They are the cloud deck's own
// (`vulkan/cloud_noise/generate.rs`): Perlin-Worley and three Worley
// frequencies in the base's RGBA; a Worley fBm (R) and a horizontal curl
// vector (GB) in the detail. They arrive as function parameters rather than
// bindings so this file does not dictate a descriptor set — the sky-cube bake
// and the composite background bind them in different sets.
//
// Requires `include/sky.glsl` (for `SkyDome`).
#ifndef CLOUDS_GLSL
#define CLOUDS_GLSL

#include "include/medium_transport.glsl"

// CLOUD_LAYER_BOTTOM / _TOP / _PLANET_RADIUS / _LIGHT_STEPS and
// CLOUD_CHEAP_SAMPLES_ZENITH / _HORIZON (the adaptive view march's sample
// budget) come from the `#include`d `shader_constants.glsl`, generated from
// `src/shader_constants_data.rs` — which is where their values and the
// reasoning behind them are documented. Do not redeclare them here.

// Henyey-Greenstein phase function. `g > 0` is forward-scattering, which is
// what puts the bright rim on a cloud between the viewer and the sun.
float cloud_henyey_greenstein(float cos_angle, float g) {
    return medium_henyey_greenstein(cos_angle, g);
}

// Two-lobe cloud phase function, Hillaire 2016 ("Physically Based Sky,
// Atmosphere and Cloud Rendering in Frostbite", SIGGRAPH 2016 PBS course,
// slides 34-38): a forward and a backward Henyey-Greenstein lobe mixed by a
// blend weight. Each lobe is normalised, so the convex mix is too — which is
// the energy-conservation property the notes ask of the combination.
//
// `eccentricity_scale` multiplies both lobes' g. It is 1 for single
// scattering; the multiple-scattering octaves pass a shrinking scale so
// later bounces scatter more uniformly (Wrenninge's approximation, which
// Hillaire uses for clouds).
float cloud_phase(float cos_angle, float eccentricity_scale) {
    return mix(
        cloud_henyey_greenstein(cos_angle, CLOUD_PHASE_G0 * eccentricity_scale),
        cloud_henyey_greenstein(cos_angle, CLOUD_PHASE_G1 * eccentricity_scale),
        CLOUD_PHASE_BLEND
    );
}

// Mean radiance of the analytic sky dome over the whole sphere, without the
// sun disk — the cloud ambient term. Hillaire 2016 (notes, slide 60) computes
// cloud ambient as the sky luminance integrated over uniform sphere
// directions with the sun disk excluded, scattered with a uniform 1/4PI
// phase, so the in-scattered ambient radiance is exactly that mean.
//
// Frostbite estimates the integral from a 64x64 buffer. This engine's sky
// gradient is closed-form, so the integral is taken exactly instead. Under
// uniform sphere measure `dir.y` is uniform on [-1, 1] (Archimedes), so each
// hemisphere contributes half:
//   upper: sky = mix(horizon, zenith, sqrt(y)),  y in [0, 1]
//          mean = horizon + (zenith - horizon) * integral(sqrt(y)) = + 2/3
//   lower: sky = mix(horizon, lower, min(3u, 1)), u = -y in [0, 1]
//          mean = horizon + (lower - horizon) * integral(min(3u, 1)) = + 5/6
// Must track `sky_radiance`'s gradient: if that shape changes, these two
// fractions change with it.
vec3 cloud_ambient_radiance(SkyDome dome) {
    vec3 zenith = dome.sky_zenith.xyz;
    vec3 horizon = dome.sky_horizon.xyz;
    vec3 lower = dome.sky_lower.xyz;
    vec3 upper_mean = horizon + (zenith - horizon) * (2.0 / 3.0);
    vec3 lower_mean = horizon + (lower - horizon) * (5.0 / 6.0);
    return 0.5 * (upper_mean + lower_mean);
}

// Remap `value` from [`from_min`, `from_max`] onto [`to_min`, `to_max`].
// The reference uses this to subtract the coverage signal out of the base
// noise rather than multiplying by it — multiplying thins clouds
// everywhere, remapping erodes them from the edges inward.
float cloud_remap(float value, float from_min, float from_max, float to_min, float to_max) {
    return to_min
        + (clamp(value, from_min, from_max) - from_min)
            / max(from_max - from_min, 1.0e-5)
            * (to_max - to_min);
}

// Vertical density profile by cloud type: 0 stratus, 0.5 stratocumulus,
// 1 cumulus. Each type has four breakpoints — where the base starts and
// fills, where the top starts to thin and ends — so the two are shaped
// independently (Schneider & Vos 2017, slide 28). The values are ours
// (SKYAL §2.6.4, #4314); cumulus fills early and thins over its upper half,
// for a flat base under a rounded top.
float cloud_height_gradient(float height_fraction, float cloud_type) {
    const vec4 stratus = vec4(0.0, 0.05, 0.85, 1.0);
    const vec4 stratocumulus = vec4(0.0, 0.10, 0.70, 1.0);
    const vec4 cumulus = vec4(0.0, 0.07, 0.45, 1.0);
    vec4 profile = cloud_type < 0.5
        ? mix(stratus, stratocumulus, cloud_type * 2.0)
        : mix(stratocumulus, cumulus, cloud_type * 2.0 - 1.0);
    return cloud_remap(height_fraction, profile.x, profile.y, 0.0, 1.0)
        * cloud_remap(height_fraction, profile.z, profile.w, 1.0, 0.0);
}

// The share of the layer a cloud of `cloud_type` stands in over a column of
// local coverage `column`. Fair-weather cumulus is flattened, much wider than
// tall, so a thin column makes a low cloud and only a full one a taller one;
// filling the whole layer over every footprint stood
// them up as pillars. Sheet types stand `CLOUD_SHEET_TOP` deep: filling the
// whole layer cost a long march for a base that looked the same. Heights are
// engine choices until the layer's own thickness is a weather and zone value.
float cloud_top_fraction(float cloud_type, float column) {
    float cumulus_top = mix(CLOUD_CUMULUS_TOP_MIN, CLOUD_CUMULUS_TOP_MAX, column);
    return mix(CLOUD_SHEET_TOP, cumulus_top, clamp(cloud_type * 2.0 - 1.0, 0.0, 1.0));
}

// How much of this weather's cloud is cumulus: 0 for stratus and
// stratocumulus, rising to 1 from there to a fully cumulus sky.
float cloud_cumulus_share(vec4 morphology) {
    return clamp(morphology.z * 2.0 - 1.0, 0.0, 1.0);
}

// The highest height fraction any cloud of this sky reaches: the tallest
// cumulus column, or a sheet's depth plus the hang of its thinnest mass. Above
// it every march has nothing to find. Must stay above every shape
// `cloud_base_shape` can draw.
float cloud_ceiling(vec4 morphology) {
    float cumulus = cloud_cumulus_share(morphology);
    return mix(CLOUD_SHEET_TOP + CLOUD_SHEET_HANG, CLOUD_CUMULUS_TOP_MAX, cumulus);
}

// Weather-driven morphology. The values here are continuous material
// controls, not a second WTHR classification: authored tints/layers retain
// that role. Storm systems use lower-frequency, less-eroded density to form
// coherent decks; clear weather keeps the original broken-cloud shape.
vec4 cloud_morphology(SkyDome dome) {
    float precipitation = max(dome.weather_params.x, dome.weather_params.y);
    // Overcast-class weathers (cloudy 0.70, rain 0.80, storm 0.86 coverage)
    // are a different regime from scattered cumulus: a continuous, deep
    // stratiform deck. `stratiform` is zero up to `CLOUD_STRATIFORM_START`
    // (above the pleasant weather's 0.40, so scattered skies are unchanged)
    // and full at `CLOUD_STRATIFORM_FULL`.
    float stratiform = smoothstep(
        CLOUD_STRATIFORM_START, CLOUD_STRATIFORM_FULL, clamp(dome.weather_aurora.z, 0.0, 1.0));
    float storm = clamp(max(max(precipitation, dome.weather_params.z), stratiform), 0.0, 1.0);
    // x = horizontal scale, y = erosion threshold scale (both follow the storm
    // amount: lower base, deeper deck), z = the cloud type the host chose
    // (`cloud_state.x`, 0 stratus to 1 cumulus), w = stratiform blend
    // (continuous cover).
    return vec4(
        mix(1.0, 0.58, storm), mix(1.0, 0.62, storm), clamp(dome.cloud_state.x, 0.0, 1.0), stratiform);
}

// The colour the weather's own cloud layers have: each layer's mean texture
// colour (a heavily blurred mip of its authored sprite) times its tint,
// weighted by its mean opacity, so a hidden or empty layer contributes
// nothing. This is where a game's temperature and mood are authored — the
// Pitt's sepia is in its cloud textures, not its tints. `fallback` (the mean
// tint) is returned when no layer is textured.
vec3 cloud_authored_colour(SkyDome dome, vec3 fallback) {
    vec4 params[4] = vec4[4](
        dome.cloud_params, dome.cloud_params_1, dome.cloud_params_2, dome.cloud_params_3);
    vec4 tints[4] = vec4[4](
        dome.cloud_tint_0, dome.cloud_tint_1, dome.cloud_tint_2, dome.cloud_tint_3);
    vec3 weighted = vec3(0.0);
    float weight = 0.0;
    for (int i = 0; i < 4; ++i) {
        if (params[i].z <= 0.0) {
            continue;
        }
        // LOD far past the mip chain clamps to the 1x1 tail: the mean.
        vec4 mean_texel = textureLod(
            textures[nonuniformEXT(floatBitsToUint(params[i].w))], vec2(0.5), 12.0);
        float opacity = mean_texel.a * tints[i].a;
        weighted += mean_texel.rgb * tints[i].rgb * opacity;
        weight += opacity;
    }
    return weight > 1.0e-3 ? weighted / weight : fallback;
}

// Horizontal advection of the cloud field: how far downwind the wind has
// carried it, in metres along world X / Z. One helper so the sky march and the
// cloud-shadow bake drift identically.
//
// The host integrates it (`advance_deck_drift` in `systems/weather.rs`) using
// the resolved direction the wind blows toward. That includes the worldspace
// fallback for weather without an authored direction. The normalized WTHR
// speed scales cloud drift between the 10 m/s calm floor
// (`CLOUD_DECK_CALM_DRIFT_M_PER_S`) and CLOUD_LAYER_MAX_DRIFT_M_PER_S.
// The host wraps the sum at 50 km, where both noise volumes tile (4 base and
// 45 detail periods), and packs X into `weather_wind.w` and Z into `cloud_origin.w`.
// It used to be the current wind times the session time, so any change of
// speed or direction moved the whole deck by the change times the session
// time: kilometres after half an hour, across the cloud-shadow bake too (#6939).
//
// `cloud_field_xz` SUBTRACTS this: the cloud over a point now is the air that
// was upwind of it. Adding it, as the lookups used to, moved the deck upwind,
// against the grass, trees and water under it.
vec2 cloud_wind_offset(SkyDome dome) {
    return vec2(dome.weather_wind.w, dome.cloud_origin.w);
}

// How far the noise has risen through the deck, metres: what makes a cloud
// change shape rather than only slide. The weather map stays put under the
// wind, so a cloud keeps its place and footprint while the 3D noise that
// carves it passes upward through it — the base at this rate and the fray at
// three times it, so edges churn faster than bodies. Vertical only: a
// horizontal difference in speed slides the edges through the body.
// Host-integrated and wrapped like the drift (`advance_deck_evolution`), where
// both rates are a whole number of noise periods.
float cloud_evolution(SkyDome dome) {
    return dome.sun_illuminance.w;
}

// How far the deck leans downwind at `height_fraction` (Schneider & Vos 2017,
// slide 45): the offset to SUBTRACT from a field-space lookup position, as the
// drift is subtracted. Zero at the base and in calm weather.
vec3 cloud_lean(SkyDome dome, float height_fraction) {
    return vec3(dome.weather_wind.x, 0.0, dome.weather_wind.z)
        * (dome.weather_wind.y * CLOUD_MAX_LEAN_M * height_fraction);
}

// The horizontal coordinate every noise lookup reads for a field-space
// `position`, in metres of the fair-weather field. The weather map, the base
// shape and the erosion each scale this one coordinate by their own
// frequency, so a cloud's body and its eroded edges move together. The
// erosion used to add `wind_offset * 3.0` in its own lookup units; at 11.25x
// the base frequency that slid the edges through the body at 73% of its speed.
//
// The wind is not scaled by `morphology.x`. That scale changes continuously
// through a weather transition, and scaling the accumulated displacement
// would sweep the whole field by displacement times the change, which is
// kilometres after an hour of drift. The cost is that a
// storm-morphology deck (scale 0.58) travels 1 / 0.58 = 1.7x its wind.
vec2 cloud_field_xz(vec3 position, vec2 wind_offset, vec4 morphology) {
    return position.xz * morphology.x - wind_offset;
}

// The world offset of the cloud field. Marches run in camera-relative
// metres (the camera at the origin, the planet centre below it); the noise is
// looked up at camera-relative position + this, so the field is fixed to the
// world rather than travelling with the viewer. Horizontal only: the march's
// altitudes stay relative to the viewer, as the sky's shells are.
vec3 cloud_field_origin(SkyDome dome) {
    return vec3(dome.cloud_origin.x, 0.0, dome.cloud_origin.z);
}

// One column of the weather map: its local coverage, 0 to 1, and how far the
// map stands above the host's threshold (negative below it). Coverage reaches
// 1 a ramp above the threshold and says nothing past it; a sheet opens by the
// excess, which keeps changing across the whole map.
struct CloudColumn {
    float coverage;
    float excess;
};

// Schneider & Vos 2015's weather map: how much cloud the COLUMN at
// `position` may hold. Coverage used to be subtracted from the 3D base noise
// at every height independently, and a 3.5 km column through 3D noise
// crosses a dense value somewhere almost always — so the deck was a
// near-total sheet overhead at every coverage, and the ground under a
// "pleasant" 0.40 sky sat in permanent cloud shadow. The reference instead
// decides coverage per column from a 2D weather texture; here that texture
// is one horizontal slice of the same base volume (`CLOUD_WEATHER_SLICE_W`),
// thresholded at `dome.weather_aurora.w` — the host's quantile that makes a
// `coverage` fraction of columns pass (`cloud_column_threshold`). Zero
// outside, rising to one `CLOUD_COLUMN_RAMP` above the threshold: rising only
// to the map's own maximum left all but the peaks too thin to form cloud.
// Sheet weather rises over the wider `CLOUD_SHEET_RAMP`, because a coverage
// step 100 m wide stood the edges of its breaks up as walls. A sheet does not
// read the coverage at all for its edges (`cloud_base_shape`): through the ramp
// they were as steep.
CloudColumn cloud_column_coverage(
    vec3 position,
    float threshold,
    vec2 wind_offset,
    vec4 morphology,
    sampler3D base_noise
) {
    vec2 weather_uv = cloud_field_xz(position, wind_offset, morphology) * CLOUD_BASE_NOISE_FREQUENCY;
    // A second lookup at a lower frequency, so one cloud does not return
    // every base tile. The host's threshold is the quantile of this same
    // maximum (`cloud_column_threshold`).
    vec2 second_uv = weather_uv * CLOUD_WEATHER_SECOND_SCALE
        + vec2(CLOUD_WEATHER_SECOND_OFFSET_U, CLOUD_WEATHER_SECOND_OFFSET_V);
    float weather = max(
        texture(base_noise, vec3(weather_uv, CLOUD_WEATHER_SLICE_W)).r,
        texture(base_noise, vec3(second_uv, CLOUD_WEATHER_SLICE_W)).r);
    // Stratiform weather fills the sky: the weather map stops gating columns.
    float ramp = mix(CLOUD_COLUMN_RAMP, CLOUD_SHEET_RAMP, morphology.w);
    return CloudColumn(
        mix(cloud_remap(weather, threshold, threshold + ramp, 0.0, 1.0), 1.0, morphology.w),
        weather - threshold);
}

// Base cloud shape only: low-frequency noise, coverage and height gradient,
// no erosion. `column` is the weather map's reading of this column
// (`cloud_column_coverage`). `mass` is how thick a sheet cloud's rounded mass is
// here (0 to 1), which also lights it. This is Schneider & Vos's "cheap sample" (slides 74-77): one
// texture fetch, used to find the cloud iso-surface before paying for the
// full sample.
float cloud_base_shape(
    vec3 position,
    float height_fraction,
    CloudColumn column,
    vec2 wind_offset,
    float evolution,
    vec4 morphology,
    sampler3D base_noise,
    out float mass
) {
    mass = 0.5;
    float coverage = column.coverage;
    float cloud_type = morphology.z;
    float cumulus = cloud_cumulus_share(morphology);
    // A cumulus column with no coverage, and a sample above a column's top,
    // hold nothing whatever the noise says: skip the lookup.
    if (cumulus >= 1.0
        && (coverage <= 0.0 || height_fraction >= cloud_top_fraction(cloud_type, coverage))) {
        return 0.0;
    }
    // The volume is tileable, so a plain scaled world position is a valid
    // lookup; wind advects the whole field horizontally.
    vec3 base_uvw = vec3(
        cloud_field_xz(position, wind_offset, morphology) * CLOUD_BASE_NOISE_FREQUENCY,
        (position.y - evolution) * CLOUD_BASE_NOISE_FREQUENCY
    );
    // Perlin-Worley with the web between the Worley cells taken out, which
    // rounds the body into billows (2017 slide 36).
    vec4 low = texture(base_noise, base_uvw);
    float web = 1.0 - dot(low.gba, CLOUD_WORLEY_FBM_WEIGHTS);
    float base = cloud_remap(low.r, web * CLOUD_BASE_BILLOW_EROSION, 1.0, 0.0, 1.0);

    // Coverage is SUBTRACTED, not multiplied (see `cloud_remap`). `coverage`
    // is the column's own (`cloud_column_coverage`); the result is then
    // scaled by it so the small clouds at a column's edge are also the
    // lighter ones (Schneider, "Real-Time Volumetric Cloudscapes", GPU Pro 7,
    // 2016: `base_cloud_with_coverage *= cloud_coverage`).
    float shaped = cloud_remap(base, 1.0 - coverage, 1.0, 0.0, 1.0) * coverage;
    float base_height = height_fraction;
    float thickness = 1.0;
    if (cumulus < 1.0) {
        // Rounded masses, from one level of the base volume: its Perlin-Worley
        // for the broad swell and its Worley fBm for the heads.
        vec4 level = texture(base_noise, vec3(
            cloud_field_xz(position, wind_offset, morphology) * CLOUD_SHEET_FREQUENCY,
            -evolution * CLOUD_SHEET_FREQUENCY));
        mass = mix(level.r, dot(level.gba, CLOUD_WORLEY_FBM_WEIGHTS), 0.6);
        // A column the weather map holds short of the host's threshold opens
        // where the mass is small, and one above it stays shut, at every
        // coverage. The sheet thins toward an opening, so its edge tapers. The
        // opening does not follow the stratiform share: that is a function of
        // coverage, and a sheet that went to a full deck by it jumped from 68%
        // to 100% opaque between coverage 0.70 and 0.75.
        float gap = CLOUD_SHEET_OPENING - CLOUD_SHEET_OPENING_SLOPE * column.excess;
        float edge = cloud_remap(mass, gap, gap + 0.3, 0.0, 1.0);
        float sheet = cloud_remap(edge, 0.0, 0.2, 0.0, 1.0)
            * mix(CLOUD_SHEET_THIN_DENSITY, 1.0, mass);
        shaped = mix(sheet, shaped, cumulus);
        thickness = mix(mix(0.1, 1.0, edge), 1.0, cumulus);
        // Thicker masses hang lower.
        base_height -= CLOUD_SHEET_HANG * (1.0 - mass) * (1.0 - cumulus);
    }
    float local_height = base_height / (cloud_top_fraction(cloud_type, coverage) * thickness);
    return shaped * cloud_height_gradient(local_height, cloud_type);
}

// Full density at a point in the shell: the base shape creased into lumps and
// eroded by the high-frequency volume. Both only remove density, so
// `cloud_base_shape` stays a safe cheap sample. `sky_share` is how much of the
// ambient sky light reaches the sample: less the deeper it sits in a cumulus,
// and for a sheet more where the mass is thin and less where it is thick, and
// mottled by the detail noise.
float cloud_density(
    vec3 position,
    float height_fraction,
    CloudColumn column,
    vec2 wind_offset,
    float evolution,
    vec4 morphology,
    sampler3D base_noise,
    sampler3D detail_noise,
    out float sky_share
) {
    sky_share = 1.0;
    float mass;
    float shaped = cloud_base_shape(
        position, height_fraction, column, wind_offset, evolution, morphology, base_noise, mass
    );
    if (shaped <= 0.0) {
        return 0.0;
    }

    vec2 field_xz = cloud_field_xz(position, wind_offset, morphology);
    float cloud_type = morphology.z;
    float cumulus = cloud_cumulus_share(morphology);
    float local_height = height_fraction / cloud_top_fraction(cloud_type, column.coverage);
    float footprint = shaped / max(cloud_height_gradient(local_height, cloud_type), 1.0e-3);

    // Only the creases between Worley cells are cut (`CLOUD_LUMP_CREASE`), so
    // the lumps stay and the cloud does not shrink away. The base rises too
    // steeply for the cut to move it, which keeps it flat.
    vec3 cells = texture(base_noise, vec3(
        field_xz * CLOUD_LUMP_FREQUENCY, (position.y - evolution) * CLOUD_LUMP_FREQUENCY)).gba;
    float crease = max(1.0 - dot(cells, CLOUD_WORLEY_FBM_WEIGHTS) - CLOUD_LUMP_CREASE, 0.0)
        * CLOUD_LUMP_STRENGTH * cumulus;
    shaped = cloud_remap(shaped, crease, 1.0, 0.0, 1.0);
    if (shaped <= 0.0) {
        return 0.0;
    }
    float depth = cloud_remap(footprint, crease, 1.0, 0.0, 1.0);
    // Stratus has a more even base than stratocumulus, so less contrast.
    float sheet_share = mix(
        1.0,
        mix(CLOUD_SHEET_BRIGHT, CLOUD_SHEET_DARK, smoothstep(0.25, 0.75, mass)),
        mix(CLOUD_SHEET_STRATUS_CONTRAST, 1.0, clamp(cloud_type * 2.0, 0.0, 1.0)));
    sky_share = mix(
        sheet_share,
        mix(1.0, sqrt(max(1.0 - depth, 0.0)), CLOUD_AMBIENT_OCCLUSION),
        cumulus);

    // Erode the edges with the high-frequency volume. The erosion strength
    // falls off as the base density rises, so it carves wispy boundaries
    // without punching holes through cloud cores.
    // A swirl displaces the lookup, most at the base, so edges curl into
    // wisps instead of following the Worley cells (2015 slide 33).
    vec2 swirl = texture(detail_noise, vec3(
        field_xz * CLOUD_CURL_FREQUENCY,
        (position.y - evolution) * CLOUD_CURL_FREQUENCY)).gb * 2.0 - 1.0;
    field_xz += swirl * (CLOUD_CURL_STRENGTH_M * (1.0 - height_fraction));
    vec3 detail_uvw = vec3(
        field_xz * CLOUD_DETAIL_NOISE_FREQUENCY,
        (position.y - 3.0 * evolution) * CLOUD_DETAIL_NOISE_FREQUENCY
    );
    float detail = texture(detail_noise, detail_uvw).r;
    // A sheet's sky light is mottled by the same sample: the mass map alone is a
    // swell 625 m across at its finest, and a sheet's colour is nearly all sky
    // light, so without it the underside is smooth. A cumulus has its own
    // occlusion and takes none.
    sky_share *= 1.0 + CLOUD_SHEET_MOTTLE * (2.0 * detail - 1.0) * (1.0 - cumulus);
    float erosion = mix(detail, 1.0 - detail, clamp(local_height * 3.0, 0.0, 1.0));
    return clamp(
        cloud_remap(shaped, erosion * 0.45 * morphology.y * mix(0.4, 1.0, cumulus), 1.0, 0.0, 1.0),
        0.0,
        1.0
    );
}

// Altitude of `position` above the planet surface, in the same radial
// convention `cloud_shell_distance` bounds the march with. The viewer sits at
// the surface, so the planet centre is `CLOUD_PLANET_RADIUS` below the origin
// and the altitude is `|position + R*y| - R`.
//
// Evaluating that literally would subtract two numbers near 6.371e6, where a
// float32 ulp is ~0.76 m, so it is rearranged to divide instead: with
// `|p + R*y|^2 = R^2 + 2*R*p.y + |p|^2`, the difference of squares gives
// `(2*R*p.y + |p|^2) / (|p + R*y| + R)`. The denominator is ~2R and never
// approaches zero, so no cancellation survives.
//
// Flat `position.y` is NOT this quantity. It agrees only near the zenith: at
// elevation 0.05 the bottom shell is crossed 28.7 km out, where the flat
// height reads 1436 m against the true 1500 m, and the top shell reads 4395 m
// against 5000 m — so the density profile would span [0, 0.83] of a gradient
// that is zero at 0, truncating the layer from both ends (#4313).
float cloud_altitude(vec3 position) {
    float numerator =
        2.0 * CLOUD_PLANET_RADIUS * position.y + dot(position, position);
    float radius = sqrt(CLOUD_PLANET_RADIUS * CLOUD_PLANET_RADIUS + numerator);
    return numerator / (radius + CLOUD_PLANET_RADIUS);
}

// `cloud_altitude` mapped onto the layer, which is what the density gradient
// and the noise erosion ramp are parameterised by.
float cloud_height_fraction(vec3 position) {
    return clamp(
        (cloud_altitude(position) - CLOUD_LAYER_BOTTOM)
            / (CLOUD_LAYER_TOP - CLOUD_LAYER_BOTTOM),
        0.0,
        1.0
    );
}

// Distance along `dir` from a viewer `height` metres above the planet
// surface to a shell of radius `planet + shell`. Returns a negative value
// when the ray never reaches it.
float cloud_shell_distance(vec3 dir, float height, float shell) {
    float r = CLOUD_PLANET_RADIUS + height;
    float target = CLOUD_PLANET_RADIUS + shell;
    float b = r * dir.y;
    float c = r * r - target * target;
    float disc = b * b - c;
    if (disc < 0.0) {
        return -1.0;
    }
    return -b + sqrt(disc);
}

// March the cloud layer along `dir` and return premultiplied
// (scattered radiance, coverage alpha). `mean_distance` receives the
// opacity-weighted distance to the scattering (the layer's start when nothing
// scattered): the depth the layer's radiance comes from on average, which is
// where `sky_radiance` applies the aerial perspective.
//
// `coverage` is `SkyDome::weather_aurora.z`, which EXAL derives from the WTHR
// classification flags in `env_translate::fog_coverage_from_weather`. This
// file adds no mapping of its own — but that one is uncited (a fixed
// 0.86 / 0.80 / 0.70 / 0.40 / 0.55 per flag), see docs/engine/skyal.md.
//
// `jitter` in [0, 1) offsets every view sample within its step. The bake
// passes 0.5 (step-centred, deterministic): the cube is re-baked each frame
// and reflections have no temporal filter of their own, so a varying offset
// would flicker there. The composite background passes a per-pixel,
// per-frame blue-noise rank, which TAA / FSR integrate, so the adaptive
// march's sample budget (CLOUD_CHEAP_SAMPLES_ZENITH at the zenith up to
// CLOUD_CHEAP_SAMPLES_HORIZON at the horizon) does not band.
vec4 cloud_march(
    SkyDome dome,
    vec3 dir,
    sampler3D base_noise,
    sampler3D detail_noise,
    float jitter,
    out float mean_distance
) {
    mean_distance = 0.0;
    float coverage = clamp(dome.weather_aurora.z, 0.0, 1.0);
    // The horizon fade the 2D body this march replaced used, carried over
    // verbatim rather than re-tuned. Near the horizon the shell is ~100 km
    // away and one pixel spans kilometres of it, so the march aliases into
    // noise; the fade is what kept that off-screen before, and still does.
    float horizon_fade = smoothstep(0.015, 0.16, dir.y);
    if (coverage <= 0.001 || horizon_fade <= 0.0) {
        return vec4(0.0);
    }

    // Viewer at the layer's own reference height (0): the cubemap is a
    // distant environment, so there is no camera parallax to preserve.
    float start = cloud_shell_distance(dir, 0.0, CLOUD_LAYER_BOTTOM);
    float end = cloud_shell_distance(dir, 0.0, CLOUD_LAYER_TOP);
    if (start < 0.0 || end <= start) {
        return vec4(0.0);
    }
    mean_distance = start;

    vec3 sun_dir = dome.sun_dir.xyz;
    vec3 sun_illuminance = dome.sun_illuminance.xyz;
    float cos_angle = dot(dir, sun_dir);

    // Diffuse-surface calibration K = 4 PI / sum_{n<N} a^n — see the header.
    float octave_scattering_sum = 0.0;
    {
        float scale = 1.0;
        for (int n = 0; n < int(CLOUD_MS_OCTAVES); ++n) {
            octave_scattering_sum += scale;
            scale *= CLOUD_MS_SCATTERING_FALLOFF;
        }
    }
    float diffuse_calibration = 12.566370614359172 / octave_scattering_sum;
    // Constant along the ray, so evaluated once rather than per step.
    vec3 ambient = cloud_ambient_radiance(dome);

    vec2 wind = cloud_wind_offset(dome);
    float evolution = cloud_evolution(dome);
    vec4 morphology = cloud_morphology(dome);
    vec3 field_origin = cloud_field_origin(dome);
    float column_threshold = dome.weather_aurora.w;

    // Adaptive march (Schneider & Vos 2015, slides 74-80). A fixed step was
    // aliasing: at the sourced extinction a ~73 m step has optical depth
    // ~9, so each step boundary showed as a terrace (or, jittered, as grain
    // — pinning the jitter proved it was the steps, not the upscaler).
    //
    //  * Cheap mode: base shape only, at the cheap step (64 potential samples
    //    at the zenith, 128 at the horizon), until a cloud iso-surface.
    //  * On entry: "we always take a step backward before switching to high
    //    detail samples" — but never behind a point a full sample has already
    //    covered, so a base-shape cloud eroded to nothing cannot trap the
    //    march re-entering the same stretch.
    //  * Full mode: the step is one mean free path at the sample's own
    //    density, `1 / (sigma * density)`, capped at
    //    `CLOUD_IN_CLOUD_STEP_CAP` of the cheap step.
    //  * An empty full sample short of the cheap sample that found the cloud
    //    is still looking for the surface: it advances `cheap_step /
    //    CLOUD_REFINE_SUBSTEPS`. Past that sample it advances a whole cheap
    //    step and returns to cheap mode: the source's "several consecutive
    //    samples that return zero density", expressed as distance instead of
    //    a count. Either way only the sample itself counts as covered, so
    //    the next step back can search what was jumped over.
    //    Jumping from the first empty sample straight back to where the cloud
    //    was found drew cumulus as contour lines and horizontal slices: a ray
    //    through a flat base lost its jitter and sampled at fixed heights.
    //  * Stop once alpha saturates (slide 78).
    float ray_length = end - start;
    float cheap_samples = mix(
        float(CLOUD_CHEAP_SAMPLES_HORIZON),
        float(CLOUD_CHEAP_SAMPLES_ZENITH),
        clamp(dir.y, 0.0, 1.0)
    );
    float cheap_step = ray_length / cheap_samples;
    // The step stays that of the whole layer; the search ends where cloud can.
    float ceiling_fraction = cloud_ceiling(morphology);
    float sheet_sun = mix(CLOUD_SHEET_SUN, 1.0, cloud_cumulus_share(morphology));
    float cloud_end = cloud_shell_distance(
        dir, 0.0, mix(CLOUD_LAYER_BOTTOM, CLOUD_LAYER_TOP, ceiling_fraction));
    float mean_free_path = 1.0 / CLOUD_EXTINCTION_PER_METER;
    float fine_step = cheap_step / CLOUD_REFINE_SUBSTEPS;
    // The cheap sample that last found cloud.
    float found_at = start;

    float t = start + jitter * cheap_step;
    float marched_until = start;
    bool full_mode = false;
    float transmittance = 1.0;
    vec3 scattered = vec3(0.0);
    // Sum of (opacity gained in a slab x the slab's centre distance).
    float weighted_distance = 0.0;

    for (int i = 0; i < int(CLOUD_MAX_MARCH_ITERATIONS); ++i) {
        if (transmittance < 0.01 || t >= cloud_end) {
            break;
        }
        vec3 position = dir * t;
        float height_fraction = cloud_height_fraction(position);
        vec3 field_position = position + field_origin - cloud_lean(dome, height_fraction);
        CloudColumn column = cloud_column_coverage(
            field_position, column_threshold, wind, morphology, base_noise);
        // #7941 CLD-SHAPE-008: an anvil above zero widens coverage near the top
        // of the layer (2017 slide 46: coverage = pow(coverage, remap(h, 0.7,
        // 0.8, 1.0, mix(1.0, 0.5, anvil)))). Only the part above 0.7 of the
        // layer is affected; below that coverage is unchanged.
        if (dome.cloud_state.y > 0.0) {
            float h = height_fraction;
            float exponent = mix(
                1.0,
                mix(1.0, 0.5, dome.cloud_state.y),
                smoothstep(0.7, 0.8, h));
            column.coverage = pow(column.coverage, exponent);
        }

        if (!full_mode) {
            float mass;
            float base_shape =
                cloud_base_shape(field_position, height_fraction, column, wind, evolution, morphology, base_noise, mass);
            if (base_shape > 0.0) {
                full_mode = true;
                found_at = t;
                t = max(t - cheap_step, marched_until) + jitter * fine_step;
            } else {
                t += cheap_step;
            }
            continue;
        }

        float sky_share;
        float density =
            cloud_density(
                field_position, height_fraction, column, wind, evolution, morphology, base_noise, detail_noise,
                sky_share
            );
        float step_size = density > 0.0
            ? min(mean_free_path / density, cheap_step * CLOUD_IN_CLOUD_STEP_CAP)
            : (t < found_at ? fine_step : cheap_step);
        step_size = min(step_size, end - t);
        if (density <= 0.0) {
            full_mode = t < found_at;
            marched_until = t + fine_step;
            t += step_size;
            continue;
        }

        // Self-shadowing march toward the sun. Six fixed 583 m steps aliased
        // exactly the way the view march did: whether a near-surface point
        // was lit flipped on whether one coarse sample, the first 290 m out,
        // happened to land in cloud. Samples are now spaced geometrically
        // (Hillaire 2016 §5.5.2: a base distance multiplied by a constant
        // factor per sample), with six of them (Schneider & Vos 2015,
        // slide 89). Neither source states the distances, so both ends are
        // derived:
        //  * first sample one mean free path out, so the layer that decides
        //    lit-versus-shadowed resolves at optical-depth scale;
        //  * last sample where the sun ray rises above the highest cloud
        //    (`cloud_ceiling`), which is also Schneider's far sample "to
        //    capture shadows cast by distant clouds" and stays finite for a
        //    low sun. Reaching for the top of the layer instead spent half
        //    the samples in empty air and striped the thin cumulus.
        // Schneider's cone offsets are omitted: their radius is unstated.
        //
        // The samples still slide within their geometric cells by the march
        // jitter: `ratio^(jitter - 0.5)` shifts the whole sequence by up to
        // half a cell either way. Hillaire §5.5.2 relies on temporal
        // jittering for "smooth/soft shadow estimation"; fixed distances
        // swept the noise field into horizontal striations. The bake passes
        // jitter 0.5, so its offset is exactly zero and reflections cannot
        // flicker.
        float light_first = mean_free_path;
        float light_far = max(
            cloud_shell_distance(sun_dir, max(cloud_altitude(position), 0.0),
                mix(CLOUD_LAYER_BOTTOM, CLOUD_LAYER_TOP, ceiling_fraction)),
            light_first
        );
        float light_ratio = pow(light_far / light_first, 1.0 / float(CLOUD_LIGHT_STEPS - 1));
        float light_optical_depth = 0.0;
        float light_previous = 0.0;
        float light_sample_sky;
        float light_distance = light_first * pow(light_ratio, jitter - 0.5);
        for (int j = 0; j < CLOUD_LIGHT_STEPS; ++j) {
            vec3 light_pos = position + sun_dir * light_distance;
            float lh = cloud_height_fraction(light_pos);
            vec3 light_field = light_pos + field_origin - cloud_lean(dome, lh);
            // Each sample stands for the segment back to the previous one.
            if (lh < ceiling_fraction) {
                light_optical_depth +=
                    cloud_density(
                        light_field, lh,
                        cloud_column_coverage(light_field, column_threshold, wind, morphology, base_noise),
                        wind, evolution, morphology, base_noise, detail_noise, light_sample_sky
                    )
                    * (light_distance - light_previous);
            }
            light_previous = light_distance;
            light_distance *= light_ratio;
        }

        // `light_optical_depth` is still the density integral toward the sun;
        // scale it to extinction once, here.
        light_optical_depth *= CLOUD_EXTINCTION_PER_METER;

        // Multiple scattering: N single-scattering octaves, octave n using
        // scattering * a^n and extinction * b^n (Hillaire 2016 §5.8, Eq. 19-20,
        // p. 41), and phase eccentricity * c^n, where Eq. 20 as printed scales
        // the angle instead (see `CLOUD_MS_OCTAVES`). Later octaves reach further into the
        // shadowed interior and scatter more uniformly, which is what lets
        // light "punch through the medium in order to reveal inner details
        // on the shadowed sides" (§5.8).
        float octave_sum = 0.0;
        float scattering_scale = 1.0;
        float extinction_scale = 1.0;
        float eccentricity_scale = 1.0;
        for (int n = 0; n < int(CLOUD_MS_OCTAVES); ++n) {
            octave_sum += scattering_scale
                * exp(-light_optical_depth * extinction_scale)
                * cloud_phase(cos_angle, eccentricity_scale);
            scattering_scale *= CLOUD_MS_SCATTERING_FALLOFF;
            extinction_scale *= CLOUD_MS_EXTINCTION_FALLOFF;
            eccentricity_scale *= CLOUD_MS_ECCENTRICITY_FALLOFF;
        }
        float sun_gain = diffuse_calibration * octave_sum;
        // Toward the sun the forward lobe puts a thin edge at ten times a
        // white surface and more, which tonemapped to a hard white outline
        // round every cloud. Roll it off above `CLOUD_RIM_KNEE`, never past
        // `CLOUD_RIM_LIMIT`. The away side is untouched, so at a right angle
        // the two meet with a step of up to 3.5%, in cloud with almost nothing
        // toward the sun; accepted, and bounded by a test in `sky_cube.rs`.
        float over = sun_gain - CLOUD_RIM_KNEE;
        if (cos_angle > 0.0 && over > 0.0) {
            float room = CLOUD_RIM_LIMIT - CLOUD_RIM_KNEE;
            sun_gain = CLOUD_RIM_KNEE + room * over / (room + over);
        }
        // Beer's-powder (Schneider & Vos 2015, slide 62), an artistic
        // approximation: darken the sun-facing edges, where little cloud lies
        // toward the sun. Weighted toward views away from the sun; the weight
        // is tuned (see `CLOUD_POWDER_DEPTH_SCALE`).
        float powder = 1.0 - exp(-CLOUD_POWDER_DEPTH_SCALE * light_optical_depth);
        sun_gain *= mix(1.0, powder, 0.5 - 0.5 * cos_angle);
        // A sheet's thin edges catch the sun from every side and drew a bright
        // band round each opening, so sheet weather takes less of it.
        vec3 sun_radiance = sun_illuminance * (sun_gain * sheet_sun);

        float sigma_t = density * CLOUD_EXTINCTION_PER_METER;
        vec2 transport = medium_slab(sigma_t, step_size);
        // Energy-conserving integration of the slab (Hillaire 2015): the
        // analytic integral of in-scatter over the slab, not `S * dt`,
        // which over-brightens at large step sizes.
        // The sky light's share is what gives an underside its light and dark
        // patches: no sunlight arrives there to shade it.
        vec3 sky_light = ambient * sky_share;
        vec3 slab = (sun_radiance + sky_light) * sigma_t * transport.y;
        scattered += transmittance * slab;
        weighted_distance += transmittance * (1.0 - transport.x) * (t + 0.5 * step_size);
        transmittance *= transport.x;
        t += step_size;
        marched_until = t;
    }

    if (transmittance < 1.0) {
        mean_distance = weighted_distance / (1.0 - transmittance);
    }

    // WTHR stays the artistic colour authority: the game's colour temperature
    // and mood (the Pitt's sepia, Point Lookout's teal, Dead Money's orange)
    // are authored in its cloud tints, and the volumetric puffs must read as
    // that world's clouds, not as white physical ones. Physical lighting sets
    // the puffs' brightness and shading; the mean authored layer tint sets
    // their CHROMA (its colour at unit luminance, so a dim tint does not dim
    // the cloud, floored so a subdued tint cannot collapse it, and capped so a
    // saturated one cannot blow a channel out). Opacity scales by the
    // authored layer alpha.
    vec4 tint = (dome.cloud_tint_0 + dome.cloud_tint_1
        + dome.cloud_tint_2 + dome.cloud_tint_3) * 0.25;
    float authored_alpha = clamp(tint.a, 0.0, 1.0);
    vec3 mood = max(cloud_authored_colour(dome, tint.rgb), vec3(0.08));
    vec3 mood_chroma = min(mood / max(dot(mood, LUMA_REC709), 1.0e-3), vec3(2.5));
    vec3 tinted = scattered * mix(vec3(1.0), mood_chroma, CLOUD_MOOD_CHROMA_WEIGHT);

    // Premultiplied throughout, so the colour must be scaled by exactly
    // what the alpha is scaled by — including the 0.96 cap the 2D body used
    // to keep a trace of sky visible through the densest deck.
    float raw_alpha = (1.0 - transmittance) * horizon_fade * mix(0.78, 1.0, authored_alpha);
    float alpha = min(raw_alpha, 0.96);
    float colour_scale = raw_alpha > 1.0e-5
        ? alpha / (1.0 - transmittance)
        : 0.0;
    return vec4(tinted * colour_scale, alpha);
}

#endif // CLOUDS_GLSL
