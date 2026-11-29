//! Volumetric lighting pipeline (M55, Tier 8).
//!
//! Frostbite-style froxel volumetrics: a 3D texture indexed by
//! `(screenUV.x, screenUV.y, sliceZ)` where `sliceZ` is a non-linear
//! function of view-space depth (denser slices near the camera).
//! Each froxel stores RGB scattered radiance + alpha transmittance.
//! The composite fragment shader samples the integrated volume and
//! modulates the scene color: `final = scene * vol.a + vol.rgb`.
//!
//! The raw V-buffer stores `(in-scattered radiance.rgb, sigma_t)` and the
//! integrated volume stores `(accumulated radiance.rgb, transmittance)`.
//! Horizontal dimensions derive from the post-upscaler-query render extent;
//! depth uses a 5 m linear floor followed by exponential slices. Injection
//! evaluates procedural density, dual-lobe HG scattering, clustered local
//! lights, and directional/local TLAS visibility. One sample per froxel is
//! blue-noise jittered and reprojected from the previous raw V-buffer.
//!
//! `composite.frag` consumes one integrated 3D sample, adds analytic
//! beyond-grid height fog, and writes volumetric coverage into FSR's reactive
//! and transparency/composition masks.

use super::allocator::SharedAllocator;
use crate::vulkan::gpu_timers::TimerPass;
use super::buffer::GpuBuffer;
use super::descriptors::{
    image_barrier_general_read_to_write, image_barrier_general_write_to_read,
    image_barrier_undef_to_general, memory_barrier, write_acceleration_structure,
    write_combined_image_sampler, write_storage_buffer, write_storage_image, write_uniform_buffer,
    DescriptorPoolBuilder,
};
use super::reflect::{validate_set_layout, ReflectedShader};
use super::scene_buffer::GpuLight;
use super::sync::MAX_FRAMES_IN_FLIGHT;
use super::upscaling::VolumetricsConfig;
use crate::shader_constants::{
    COMBUSTION_LIGHT_GRID_COUNT as GLSL_COMBUSTION_LIGHT_GRID_COUNT, MAX_LIGHTS,
    WORKGROUP_X, WORKGROUP_Y, WORKGROUP_Z,
};
pub use crate::shader_constants::{
    FOG_VOLUME_PROFILE_EXPLOSION, FOG_VOLUME_PROFILE_EXPLOSION_NUCLEAR,
    FOG_VOLUME_PROFILE_EXPLOSION_OIL, FOG_VOLUME_PROFILE_FLAME, FOG_VOLUME_PROFILE_HOMOGENEOUS,
    FOG_VOLUME_PROFILE_LIGHT_SHAFT, FOG_VOLUME_PROFILE_SMOKE, FOG_VOLUME_PROFILE_STEAM,
};
use anyhow::{Context, Result};
use ash::vk;

mod combustion;
mod fog_clusters;
pub(super) mod init;
mod local_grid;
pub(crate) use local_grid::derived_lights_disabled;
#[cfg(test)]
pub(crate) use local_grid::GpuLocalGridParams;
pub(crate) use local_grid::local_grid_reservation_bytes;
#[cfg(test)]
pub(crate) use local_grid::validate_local_grid_layout;
pub use local_grid::LocalFireViews;
pub(crate) mod noise;

// #5094 — the fog-cluster build and the combustion light moments split
// into submodules (this file regrew past #2256's line budget). Re-exported
// so every historical `volumetrics::` path and the inline test modules
// keep resolving.
pub(crate) use combustion::*;
pub(crate) use fog_clusters::*;
pub use fog_clusters::{GpuFogVolume, MAX_GPU_FOG_VOLUMES};
pub(crate) use noise::fog_mean_density_scale;
use noise::{
    cached_base_density_noise, cached_detail_density_noise, BASE_NOISE_SIZE, DETAIL_NOISE_SIZE,
};

pub(super) const VOLUMETRICS_INJECT_COMP_SPV: &[u8] =
    include_bytes!("../../shaders/volumetrics_inject.comp.spv");
pub(super) const VOLUMETRICS_INTEGRATE_COMP_SPV: &[u8] =
    include_bytes!("../../shaders/volumetrics_integrate.comp.spv");

/// Parameters uploaded to the volumetric injection shader as a UBO
/// each frame. Layout matches `VolumetricsParams` in
/// `volumetrics_inject.comp` — `validate_set_layout` enforces the
/// binding shape, but the std140 field layout is the host's
/// responsibility (each `vec4` is 16-byte aligned, `mat4` is
/// 4 × vec4 = 64 bytes).
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct VolumetricsParams {
    /// Inverse view-projection matrix; reconstructs world-space rays
    /// from screen-space (uv, NDC z = 1 = far) per froxel.
    pub inv_view_proj: [[f32; 4]; 4],
    /// Previous view-projection matrix rebased to consume positions relative
    /// to this frame's render origin. Used to reproject V-buffer history.
    pub prev_view_proj: [[f32; 4]; 4],
    /// xyz = camera world position (Bethesda units), w = base extinction
    /// coefficient (1 / world unit).
    pub camera_pos: [f32; 4],
    /// xyz = previous absolute camera position; w = history-valid flag.
    pub prev_camera_pos: [f32; 4],
    /// xyz = direction TO the sun (world space, unit; matches
    /// GpuCamera.sun_direction / GpuLight.direction_angle, #1937), w = HG
    /// phase asymmetry parameter g in (-1, 1).
    pub sun_dir: [f32; 4],
    /// rgb = sun radiance (already scaled by intensity), a = the cell's
    /// XCLL fog-far distance (matches the `screen.w` field
    /// `cluster_cull.comp` uses for its exponential depth-slice
    /// distribution — see `clusters.glsl::getClusterIndex`). Phase 2b
    /// point-light injection needs to compute the SAME cluster index a
    /// froxel's world position would map to, to look up that cluster's
    /// pre-built light list; reusing the identical fog-far basis keeps
    /// the two slicing schemes aligned instead of drifting apart.
    pub sun_color: [f32; 4],
    /// x = grid far plane, y = linear-depth floor, z = fraction of slices
    /// assigned to the linear section, w = monotonic frame index. Distances
    /// are in Bethesda world units.
    pub volume_params: [f32; 4],
    /// #markarth-precision — xyz = camera-relative render origin; the inject
    /// shader adds it to the `inv_view_proj`-reconstructed far point so froxel
    /// world positions (and their TLAS shadow rays) are absolute. w = 1.0 for
    /// an exterior or a Show Sky interior, 0.0 for a sealed interior —
    /// selects the inject shader's shadow-ray strategy: open sky keeps the
    /// single opaque-mask query (no-hit = lit, real open sky). Sealed
    /// interiors require a bounded architectural-glass hit or a clear sun
    /// ray through an authored LightShaft source ring after the opaque ray
    /// misses. An unqualified geometry gap remains dark.
    /// See the interior-godray investigation note in `context/draw.rs` near
    /// `VolumetricsParams` construction.
    pub render_origin: [f32; 4],
    /// x = single-scatter albedo, y = backward HG lobe g,
    /// z = forward-lobe mixture, w = height-fog scale height in world units.
    pub medium_params: [f32; 4],
    /// rgb = normalized linear-light fog chromaticity. The inject shader
    /// multiplies this by `medium_params.x` to recover spectral
    /// single-scatter albedo without letting tint alter extinction or the
    /// authored medium's peak scattering energy. w = the sanitized peak of
    /// the decoded apparent fog radiance, allowing the homogeneous-medium
    /// source term to converge back to that colour even in sunless interiors.
    pub fog_tint: [f32; 4],
    /// x = temporal history weight, y = relative density rejection strength,
    /// z = total time in seconds, w = procedural coverage.
    pub temporal_params: [f32; 4],
    /// xyz = minimum corner of the camera-centered local-volume cluster cube;
    /// w = reciprocal world-space cluster-cell size.
    pub local_volume_grid: [f32; 4],
    /// x = world-space height-fog reference altitude (REN-D16-01 / #2225)
    /// — absolute space, matching `camera_pos`/`render_origin`. A downward
    /// ray-cast ground height near the camera, or the camera's own Y as a
    /// fallback when no ground is found. Consumed by
    /// `proceduralDensityScale`'s `refHeight` parameter instead of
    /// `camera_pos.y`, which made froxel fog density peak at eye level and
    /// follow the player vertically instead of thinning with real
    /// altitude. y = temporal history weight applied where the froxel's
    /// source term is dominated by thermal emission (see
    /// [`DEFAULT_EMISSIVE_HISTORY_WEIGHT`]). z = adaptive maximum local
    /// lights evaluated per froxel. w = simulation delta seconds, filled and
    /// clamped by [`VolumetricsPipeline::dispatch`] after successful-history
    /// time accounting, or [`TRANSPORT_EXPIRED_DT`] once combustion transport
    /// has lapsed (#4775).
    pub fog_reference: [f32; 4],
    /// xy = normalized horizontal wind direction in renderer X/Z space,
    /// z = base wind speed and w = gust amplitude, both in world units per
    /// second. Wind is an external advection velocity; it is deliberately
    /// kept separate from the transported local velocity so changing weather
    /// cannot compound into an ever-growing field.
    pub wind_params: [f32; 4],
    /// x = gust cycles per second. y = BFECC advection error-correction
    /// multiplier — 0.0 when `BYRO_BFECC=0` (see
    /// [`bfecc_error_correction_multiplier`]), 1.0 otherwise. z = the
    /// sun trace mode: 1.0 alpha-aware, 0.0 opaque, -1.0 unoccluded for
    /// exterior comparison captures. w = the open-sky sun dust strength per metre
    /// ([`open_sky_sun_dust_per_meter`], the `BYRO_SUN_DUST` experiment; 0 = off).
    /// All four lanes are now in use: a new parameter needs a new vec4, not a
    /// lane here.
    pub wind_gust: [f32; 4],
}

/// `BYRO_BFECC` same-binary A/B switch for the transported field's BFECC
/// advection error correction (`BYRO_FIRE_VOLUMES` precedent). Read once per
/// process; `BYRO_BFECC=0` returns 0.0, which the inject shader multiplies
/// into `COMBUSTION_BFECC_ERROR_CORRECTION_STRENGTH` to reproduce plain
/// semi-Lagrangian transport exactly.
pub fn bfecc_error_correction_multiplier() -> f32 {
    static MULTIPLIER: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *MULTIPLIER.get_or_init(|| match std::env::var("BYRO_BFECC") {
        Ok(value) if value == "0" => 0.0,
        _ => 1.0,
    })
}

/// `BYRO_SUN_ALPHA=0` same-binary A/B switch for the alpha-aware sun trace (VLM-SH-009): with it the
/// froxel sun trace reads every triangle as solid again, as before. Read once per process.
pub fn sun_alpha_trace_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| !matches!(std::env::var("BYRO_SUN_ALPHA"), Ok(value) if value == "0"))
}

/// Diagnostic control for isolating the contribution of exterior sun occlusion.
/// It does not change interior visibility or surface shadows.
pub fn exterior_sun_occlusion_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        !matches!(std::env::var("BYRO_FROXEL_SUN_OCCLUSION"), Ok(value) if value == "0")
    })
}

/// Diagnostic control for isolating the froxel sun term from local lights and emission.
pub fn froxel_sun_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| !matches!(std::env::var("BYRO_FROXEL_SUN"), Ok(value) if value == "0"))
}

/// Diagnostic control (`BYRO_FREEZE_FROXEL_PATTERN=1`, off by default) that freezes ALL
/// volumetric time, not only the procedural density noise: it uploads `0.0` in
/// `temporal_params.z`, which is also the combustion clock. `VolumetricsPipeline::dispatch`
/// derives `simulation_time` and `simulation_dt` from that lane (so `transport_armed` goes
/// false after the first frame), and the shaders read it as `timeSeconds` for the emitter
/// flicker and the transport's turbulence and wave terms. A cell with fire or smoke therefore
/// stops evolving after its first seeded frame, and the local grid's box holds its first
/// state: use it for "same frame, frozen noise" comparisons only where no combustion source
/// is live (#7388).
pub fn freeze_froxel_pattern() -> bool {
    static FREEZE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FREEZE.get_or_init(|| {
        matches!(std::env::var("BYRO_FREEZE_FROXEL_PATTERN"), Ok(value) if value == "1")
    })
}

/// `BYRO_SUN_DUST=<per metre>` experiment: extra scattering that rides the sun term only under open sky
/// (the exterior counterpart of the interior shaft dust, VLM-INT-007). 0 or unset = off. Read once per process.
pub fn open_sky_sun_dust_per_meter() -> f32 {
    static DUST: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *DUST.get_or_init(|| parse_sun_dust_per_meter(std::env::var("BYRO_SUN_DUST").ok().as_deref()))
}

/// The pure half of [`open_sky_sun_dust_per_meter`]: unset, unparseable, non-finite and
/// non-positive values all mean "off" (0.0).
fn parse_sun_dust_per_meter(value: Option<&str>) -> f32 {
    value
        .and_then(|value| value.trim().parse::<f32>().ok())
        .filter(|value| value.is_finite() && *value > 0.0)
        .unwrap_or(0.0)
}

// SAFETY: every field is `[f32; 4]` or `[[f32; 4]; 4]` — homogeneous
// vec4-shaped arrays already satisfy the struct's `align(16)`, so no
// implicit padding is introduced (#3761).
unsafe impl crate::vulkan::buffer::NoUninit for VolumetricsParams {}


/// Shrink floor for `fog_cluster_refs_scratch`: a typical interior admits a
/// few thousand refs, so a smaller floor would reallocate on ordinary scenes.
const FOG_CLUSTER_REFS_SCRATCH_FLOOR: usize = 4096;

/// #5208 — exact resident bytes of the seven per-slot host-visible buffers
/// `VolumetricsPipeline::new` creates (the sub-table in `memory-budget.md`
/// §Volumetrics). These are **fixed-size**, unlike the section's main
/// froxel-volume table: they key on the 16³ fog-cluster grid, the
/// `MAX_GPU_FOG_VOLUMES`/`COMBUSTION_LIGHT_GRID_COUNT` caps and
/// `VolumetricsParams`' layout, never on render resolution (#5953: the 16 B
/// `IntegrationParams` UBO is the seventh). Mostly
/// CpuToGpu (BAR-eligible) memory — the index lists alone are 3 MiB per
/// slot — which is the pressure class #4889 had to degrade around, so the
/// ledger states it. `MAX_FRAMES_IN_FLIGHT` multiplied in.
pub fn volumetrics_host_buffer_bytes() -> u64 {
    (std::mem::size_of::<VolumetricsParams>()
        + std::mem::size_of::<GpuFogVolumeUpload>()
        + std::mem::size_of::<[GpuFogClusterEntry; FOG_VOLUME_CLUSTER_COUNT]>()
        + FOG_VOLUME_INDEX_COUNT * std::mem::size_of::<u32>()
        + GLSL_COMBUSTION_LIGHT_GRID_COUNT as usize
            * std::mem::size_of::<GpuCombustionLightMoment>()
        + std::mem::size_of::<[u32; FOG_VOLUME_CLUSTER_COUNT]>()
        + std::mem::size_of::<IntegrationParams>()) as u64
        * MAX_FRAMES_IN_FLIGHT as u64
}















// Two asserts, not one `&&`: each bound must hold on its own, and clippy's
// `redundant_comparisons` rejects the conjunction for whichever constant
// currently happens to be the smaller.
const _: () = assert!(
    FOG_VOLUME_CLUSTER_COUNT <= u16::MAX as usize + 1,
    "FogClusterRef stores cluster indices as u16"
);
const _: () = assert!(
    MAX_GPU_FOG_VOLUMES <= u16::MAX as usize + 1,
    "FogClusterRef stores volume indices as u16"
);


/// Gamebryo/Fallout world-coordinate scale. The renderer keeps positions in
/// Bethesda units all the way through TLAS and shader reconstruction.
pub const WORLD_UNITS_PER_METER: f32 = byroredux_core::lighting::BETHESDA_UNITS_PER_METER;
// #3611 / D16-05 — derives from `VolumetricsConfig::DEFAULT` instead of
// repeating its own `128.0` literal, so the two can't drift independently.
pub const DEFAULT_GRID_FAR_METERS: f32 = VolumetricsConfig::DEFAULT.grid_far_meters as f32;
pub const DEFAULT_VOLUME_FAR: f32 = DEFAULT_GRID_FAR_METERS * WORLD_UNITS_PER_METER;
pub const LINEAR_DEPTH_METERS: f32 = 5.0;
pub const LINEAR_DEPTH: f32 = LINEAR_DEPTH_METERS * WORLD_UNITS_PER_METER;
pub const LINEAR_SLICE_FRACTION: f32 = 0.125;

/// Default forward Henyey-Greenstein asymmetry for atmospheric scattering.
pub const DEFAULT_PHASE_G: f32 = 0.8;
pub const DEFAULT_BACKWARD_PHASE_G: f32 = -0.3;
pub const DEFAULT_DUAL_LOBE_MIX: f32 = 0.7;
pub const DEFAULT_SINGLE_SCATTER_ALBEDO: f32 = 0.95;
pub const DEFAULT_SCALE_HEIGHT_METERS: f32 = 30.0;
pub const DEFAULT_TEMPORAL_HISTORY_WEIGHT: f32 = 0.92;
pub const DEFAULT_DENSITY_REJECTION: f32 = 4.0;

/// Temporal history weight for froxels whose source term is dominated by
/// thermal emission, interpolated against [`DEFAULT_TEMPORAL_HISTORY_WEIGHT`]
/// by the emissive fraction in `volumetrics_inject.comp`.
///
/// This is a filter time-constant choice, not a physical constant, so it is
/// stated rather than derived. An exponential filter with weight `w` reaches
/// ~86% of a step change in `-1/ln(w)` frames. A 0.75 base is deliberately
/// calmer than the old 0.5 response; emission-weighted disagreement rejection
/// in the shader still cuts history quickly at a flash/explosion edge.
pub const DEFAULT_EMISSIVE_HISTORY_WEIGHT: f32 = 0.75;

/// Convert linear-light fog radiance into a finite, energy-neutral chromaticity.
///
/// The sRGB-authored fog colour is decoded at the render boundary. This
/// function receives that linear-light apparent in-scattering tint, while the
/// canonical medium stores a separate scalar single-scatter albedo. Dividing
/// by the strongest channel preserves the linear-light channel ratios and leaves
/// that scalar as the peak spectral albedo. Black (or invalid/negative) tint
/// normalizes to zero chromaticity — which the injection shader then handles,
/// not pure absorption: `volumetrics_inject.comp` promotes a zero-chromaticity
/// tint to neutral (white) scatter while extinction > 0 (3ce970a5a), so a
/// clear interior's dust medium stays lit by candles and bulbs instead of
/// going perfectly absorbing, while the alpha-gated equilibrium in-scatter
/// (`pack_fog_tint`'s zero peak) stays zero. This CPU/GPU split is pinned by
/// `injection_shader_promotes_zero_tint_to_neutral_scatter`; the GLSL arm and
/// this contract must change together.
pub fn normalize_fog_tint(color: [f32; 3]) -> [f32; 3] {
    let sanitized = color.map(|channel| {
        if channel.is_finite() {
            channel.max(0.0)
        } else {
            0.0
        }
    });
    let peak = sanitized[0].max(sanitized[1]).max(sanitized[2]);
    if peak <= 1.0e-6 {
        [0.0; 3]
    } else {
        sanitized.map(|channel| (channel / peak).clamp(0.0, 1.0))
    }
}

/// Pack decoded linear-light fog radiance for volumetric injection.
///
/// RGB stores energy-neutral chromaticity for directional/local-light
/// scattering, while A stores the sanitized peak radiance. Their product
/// reconstructs the linear-light fog colour for the medium's equilibrium
/// source term. This is what keeps interior fog visible when a CELL has no
/// directional source: extinction alone can only darken the scene.
pub fn pack_fog_tint(color: [f32; 3]) -> [f32; 4] {
    let sanitized = color.map(|channel| {
        if channel.is_finite() {
            channel.max(0.0)
        } else {
            0.0
        }
    });
    let peak = sanitized[0].max(sanitized[1]).max(sanitized[2]);
    let tint = normalize_fog_tint(sanitized);
    [tint[0], tint[1], tint[2], peak]
}

/// Optical depth through the height medium
/// `sigma_t(y) = sigma0 * exp(-max(y - base_height, 0) / scale_height)`:
/// constant `sigma0` at and below the reference height, an exponential above
/// it. This is the profile the froxel inject applies (`proceduralDensityScale`
/// clamps `worldPos.y - refHeight` at 0) and the one `composite.frag`'s
/// `heightFogOpticalDepth` integrates for the beyond-grid tail (#6728).
///
/// Host mirror of `heightFogOpticalDepth` (`shaders/composite.frag`), same
/// piecewise structure and the same overflow-free end-density form (#6828,
/// #6829): an exponential run is `(sigma_start - sigma_end) / slope` with both
/// end densities taken from their own heights, never `sigma_start * exp(+r)`.
/// `height_fog_optical_depth_matches_a_numeric_integral_of_the_shipped_profile`
/// is the oracle that holds both this function and, by being the same
/// arithmetic, the shader.
///
/// The explicit horizontal branch is intentional: evaluating the analytic
/// quotient at `ray_direction_y → 0` is the classic 0/0 NaN that turns an
/// otherwise ordinary exterior frame white.
pub fn height_fog_optical_depth(
    sigma0: f32,
    ray_origin_y: f32,
    ray_direction_y: f32,
    distance: f32,
    base_height: f32,
    scale_height: f32,
) -> f32 {
    if sigma0 <= 0.0 || distance <= 0.0 {
        return 0.0;
    }
    let safe_scale = scale_height.max(1.0e-4);
    let slope = ray_direction_y / safe_scale;
    let above_start = ray_origin_y - base_height;
    // One exponential run given both end densities (shader `expRunOpticalDepth`).
    let exp_run = |sigma_start: f32, sigma_end: f32, length: f32| -> f32 {
        if slope.abs() < 1.0e-6 {
            sigma_start * length
        } else {
            ((sigma_start - sigma_end) / slope).max(0.0)
        }
    };
    // Horizontal (or nearly): one density for the whole run.
    if ray_direction_y.abs() < 1.0e-6 {
        return sigma0 * (-above_start.max(0.0) / safe_scale).exp() * distance;
    }
    // Distance along the ray at which it crosses the reference height.
    let crossing = (base_height - ray_origin_y) / ray_direction_y;
    if above_start >= 0.0 {
        let sigma_start = sigma0 * (-above_start / safe_scale).exp();
        if ray_direction_y > 0.0 || crossing >= distance {
            let above_end = (above_start + ray_direction_y * distance).max(0.0);
            let sigma_end = sigma0 * (-above_end / safe_scale).exp();
            return exp_run(sigma_start, sigma_end, distance);
        }
        // Descends through the reference: exponential down to it (end density
        // exactly `sigma0`), constant `sigma0` below.
        return exp_run(sigma_start, sigma0, crossing) + sigma0 * (distance - crossing);
    }
    // Starts below the reference.
    if ray_direction_y < 0.0 || crossing >= distance {
        return sigma0 * distance;
    }
    // Rises through the reference: constant `sigma0` up to it, exponential above.
    let above_end = ray_direction_y * (distance - crossing);
    let sigma_end = sigma0 * (-above_end / safe_scale).exp();
    sigma0 * crossing + exp_run(sigma0, sigma_end, distance - crossing)
}

/// Host mirror of `froxelSliceDistance` (`shaders/include/froxel_slices.glsl`).
/// #4346 — the floors match the shader's (far and linear depth at 1.0, not
/// 1e-4), so this mirror can catch a shader drift instead of disagreeing with
/// it on every sub-unit input.
pub fn hybrid_slice_distance(
    normalized_slice: f32,
    far_distance: f32,
    linear_depth: f32,
    linear_fraction: f32,
) -> f32 {
    let u = normalized_slice.clamp(0.0, 1.0);
    let far = far_distance.max(1.0);
    let linear = linear_depth.clamp(1.0, far);
    let fraction = linear_fraction.clamp(1.0e-4, 0.9999);
    if u <= fraction {
        linear * (u / fraction)
    } else {
        let q = (u - fraction) / (1.0 - fraction);
        linear * (far / linear).powf(q)
    }
}

/// Host mirror of `froxelSliceCoordinate`, with the same floors (#4346).
pub fn hybrid_slice_coordinate(
    distance: f32,
    far_distance: f32,
    linear_depth: f32,
    linear_fraction: f32,
) -> f32 {
    let far = far_distance.max(1.0);
    let linear = linear_depth.clamp(1.0, far);
    let fraction = linear_fraction.clamp(1.0e-4, 0.9999);
    let d = distance.clamp(0.0, far);
    if d <= linear {
        fraction * (d / linear)
    } else {
        fraction + (1.0 - fraction) * (d / linear).ln() / (far / linear).ln()
    }
}












/// Single source of truth for whether the composite shader actually
/// consumes the integrated volumetric output.
///
/// Current consumer: `composite.frag` reads the integrated volume
/// directly, every frame — `sampleVolumetricColumn` rebuilds the bilinear
/// 2x2 froxel-column footprint with depth-compatibility weights
/// (`volumetricFroxel`, set 0 binding 6) and applies it as
/// `combined = combined * vol.a + vol.rgb` in HDR-linear, pre-ACES (composed around
/// the close-range fire when a local-grid box is on the ray, #6533). No
/// intermediate pass touches the volume between integrate and composite.
///
/// History: gated off 2026-05-09 after a diagnosed per-froxel single-
/// shadow-ray banding artifact on Prospector Saloon cup-and-lantern
/// interior content (commits `f62d4bd`, `33f48b5`). Re-enabled once the
/// banding had a fix — at the time, M-LIGHT v2's 3x3 XY blur over the
/// injection buffer in `volumetrics_integrate.comp` — and #1462
/// (the inject/integrate/composite depth-slice convention mismatch,
/// a ~half-slab fog-depth bias) was reconciled by moving `inject`'s
/// per-slice world-distance sample from slice-CENTER to slice-FRONT-
/// EDGE, matching what `integrate` and `composite` already assumed.
/// That blur is gone: 5be840d2b (2026-08-16) deleted it and moved its
/// edge-softening job into composite's depth-aware reconstruction, so
/// this gate stands on the direct composite consumer above, not on the
/// blur.
///
/// Also resolved alongside: the blanket `is_exterior` zero that used
/// to suppress ALL sun/scattering contribution for interior cells
/// (too blunt — it also blocked real sun-through-window godrays) is
/// gone. `volumetrics_inject.comp`'s shadow ray now checks opaque geometry,
/// authored aperture planes/rings, architectural glass, then a coherent
/// architectural rim for unmarked holes. A bare geometry gap (e.g. a
/// `--cell`-loaded interior's typically-missing ceiling mesh) no longer
/// qualifies on its own — see
/// `VolumetricsParams::render_origin`'s doc comment and the
/// interior-godray investigation note in `context/draw.rs`.
///
/// Integration parameters are per-FIF; changing reach or slice distribution
/// cannot race a prior frame's in-flight UBO read.
///
/// Per-froxel ray budget: despite `volumetrics_inject.comp`'s header
/// describing shadow visibility as the standard single "trace toward
/// light, miss = lit" test, the shader actually casts up to 22 ray-query
/// traversals per froxel in the worst case (1 opaque + 1 glass-masked sun
/// ray + 4 architectural-rim probes, plus up to `MAX_FROXEL_LIGHTS` = 8
/// local lights x up to 2 rays each at ray tier 3; 18 at the open-loop
/// tier 2, whose light cap is 6) — ~20.3M ray queries/frame at the default
/// `froxel_xy_divisor = 8` 160x90x64 grid for a 1280x720 render extent,
/// ~45.6M at 1920x1080. Froxels in a combustion transport region add up to
/// 9 solid-boundary queries on top. See the shader header and
/// REN-D16-2026-08-07-02 / #2509.
pub const VOLUMETRIC_OUTPUT_CONSUMED: bool = true;

/// Integration shader uniform — slab thickness `dt` shared across all
/// slices under linear distribution. Phase 5 will replace this with
/// an exponential per-slice `dt[]` array. std140 alignment: vec4 only.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct IntegrationParams {
    /// x = grid far, y = linear-depth floor, z = linear slice fraction,
    /// w = depth-slice count. Distances are in world units.
    grid: [f32; 4],
}

// SAFETY: one `[f32; 4]` field — no implicit padding possible (#3761).
unsafe impl crate::vulkan::buffer::NoUninit for IntegrationParams {}

/// Derive the froxel volume from the *render* extent. This is deliberately
/// downstream of the FSR preset query: using output resolution here would
/// silently overspend whenever FSR Quality/Balanced/Performance is active.
pub fn froxel_extent(render_extent: vk::Extent2D, config: VolumetricsConfig) -> vk::Extent3D {
    vk::Extent3D {
        width: render_extent
            .width
            .div_ceil(config.froxel_xy_divisor)
            .max(1),
        height: render_extent
            .height
            .div_ceil(config.froxel_xy_divisor)
            .max(1),
        depth: config.froxel_z_slices,
    }
}

/// #4781 / SAFE-D5-2026-09-23-01 — the froxel grid's X/Y are 3D-image
/// dimensions, bounded by `maxImageDimension3D` (2048 on Mesa ANV and
/// lavapipe), not by the 2D limit the render extent itself is checked
/// against. Returns `config` with the XY divisor raised to the smallest value
/// whose grids fit `max_image_dimension_3d`; unchanged when it already fits.
///
/// #6827 — "grids" is plural: the local-grid irradiance image
/// ([`local_grid::irradiance_extent`]) is `IRRADIANCE_WIDTH_FACTOR` times the
/// froxel width, so the froxel *width* is bounded by the limit divided by that
/// factor, not by the limit. The height is only a froxel height.
///
/// The default divisor of 8 covers an 8192-wide render at a 2048 limit (a
/// 16384-wide one needs 16), so this only raises an explicit
/// `--froxel-xy-divisor` below that at very large render extents. A result
/// past the 2..=32 range is left for [`VolumetricsConfig::validate`] to reject
/// by name.
pub fn fit_froxel_divisor_to_device(
    render_extent: vk::Extent2D,
    config: VolumetricsConfig,
    max_image_dimension_3d: u32,
) -> VolumetricsConfig {
    let limit = max_image_dimension_3d.max(1);
    let width_limit = (limit / local_grid::IRRADIANCE_WIDTH_FACTOR).max(1);
    let needed = render_extent
        .width
        .div_ceil(width_limit)
        .max(render_extent.height.div_ceil(limit))
        .max(1);
    VolumetricsConfig {
        froxel_xy_divisor: config.froxel_xy_divisor.max(needed),
        ..config
    }
}

/// RGB scattered radiance (HDR) + alpha transmittance. RGBA16F
/// matches Frostbite's reference layout — 8 bytes per froxel,
/// half-float precision is ample for both scattering ([0, ~10]) and
/// transmittance ([0, 1]). R11G11B10F was considered but its 10-bit
/// alpha-equivalent (the implicit 0.0 we'd reconstruct) loses the
/// transmittance channel entirely.
const FROXEL_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
/// Transported thermochemical and velocity fields share RGBA16F with the
/// V-buffer. Chemistry stores `(fuel, temperature K, total extinction
/// sigma_t, visible-radiance calibration)`; velocity stores world-units/second
/// in xyz plus specific overpressure (m²/s²) in w. Spectral scattering sigma_s
/// lives in the separate optical volume. Half precision covers the bounded
/// canonical ranges while keeping the history fields affordable.
const COMBUSTION_FIELD_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
/// One scalar per froxel recording what fraction of the current source term
/// came from deterministic thermal emission. R32 is a core storage-image
/// format, avoiding a `shaderStorageImageExtendedFormats` requirement for the
/// temporal correctness sidecar. #2809 (REN-D16-04).
const EMISSION_HISTORY_FORMAT: vk::Format = vk::Format::R32_SFLOAT;

/// Froxel volumes allocated per frame-in-flight slot: `lighting`,
/// `emission_history`, `combustion_state`, `combustion_dynamics`,
/// `combustion_optical`, `integrated`.
pub(crate) const FROXEL_VOLUMES_PER_SLOT: usize = 6;
/// Bytes of VRAM per froxel per slot — five RGBA16F volumes at 8 B plus the
/// R32F emission-history sidecar at 4 B.
///
/// #3117 — named so the boot log and `docs/engine/memory-budget.md` cannot
/// silently disagree. The doc's ledger row sat at the pre-Session-62
/// two-volume figure while this grew to six, understating the froxel grid by
/// ~24x; `froxel_grid_cost_matches_the_memory_budget_doc` now pins them
/// together. Multiply by `MAX_FRAMES_IN_FLIGHT` for the resident total.
pub(crate) const FROXEL_BYTES_PER_SLOT: u64 = 44;
const DENSITY_NOISE_FORMAT: vk::Format = vk::Format::R8_UNORM;








/// #3860 — a froxel volume is an owned 3D image plus its view, so it is a
/// [`GpuImage`]. The struct this replaced held `image` / `view` /
/// `allocation` under those same names, so every read site is unchanged.
type FroxelSlot = super::image::GpuImage;
use super::image::{GpuImage, GpuImageDesc};

pub struct VolumetricsPipeline {
    // ── Injection pass ───────────────────────────────────────────────
    pipeline: vk::Pipeline,
    pipeline_layout: vk::PipelineLayout,
    descriptor_set_layout: vk::DescriptorSetLayout,
    descriptor_pool: vk::DescriptorPool,
    descriptor_sets: Vec<vk::DescriptorSet>,
    history_sampler: vk::Sampler,
    transport_sampler: vk::Sampler,
    density_noise_sampler: vk::Sampler,
    base_noise_volume: Option<FroxelSlot>,
    detail_noise_volume: Option<FroxelSlot>,
    extent: vk::Extent3D,
    config: VolumetricsConfig,
    /// Per frame-in-flight injection-pass output: per-froxel
    /// `(rgb=inscatter, a=extinction)`. Read by the integration pass and by
    /// the next frame's temporal reprojection.
    lighting_volumes: Vec<FroxelSlot>,
    /// Per frame-in-flight scalar emissive-source share. Kept separate from
    /// `lighting_volumes` because its RGBA channels are already committed to
    /// in-scatter plus extinction. The injector writes the current slot and
    /// reprojects the previous slot to make fire/explosion history symmetric
    /// on leading and trailing edges.
    emission_history_volumes: Vec<FroxelSlot>,
    /// Canonical transported `(fuel, temperature K, total extinction sigma_t,
    /// visible-radiance calibration)` state, double-buffered by
    /// frame-in-flight slot.
    combustion_state_volumes: Vec<FroxelSlot>,
    /// Canonical combustion dynamics: world-space velocity in xyz (world
    /// units / second) and transported specific overpressure in w (m²/s²).
    /// Sampled linearly for RK2 backtracing and pressure-gradient forces.
    combustion_dynamics_volumes: Vec<FroxelSlot>,
    /// Canonical transported spectral scattering coefficient `sigma_s.rgb`,
    /// double-buffered independently from chemistry and dynamics so optical
    /// tint survives advection without overloading either concern.
    combustion_optical_volumes: Vec<FroxelSlot>,
    /// Per frame-in-flight host-mapped UBO carrying
    /// `VolumetricsParams`. Written each frame from `dispatch()`.
    param_buffers: Vec<GpuBuffer>,
    /// Per-frame host-mapped local-volume primitive, cluster-grid, and
    /// cluster-index SSBOs. Bindings are static; contents are rebuilt for the
    /// idle frame slot before injection.
    fog_volume_buffers: Vec<GpuBuffer>,
    fog_cluster_buffers: Vec<GpuBuffer>,
    fog_cluster_index_buffers: Vec<GpuBuffer>,
    /// GPU-written fixed-point radiant moments, one camera-centred coarse
    /// grid per frame-in-flight slot. The host drains and zeroes a slot only
    /// after its fence, so extraction never stalls the active submission.
    combustion_light_moment_buffers: Vec<GpuBuffer>,
    combustion_light_grid_centers: [[f32; 3]; MAX_FRAMES_IN_FLIGHT],
    combustion_light_grid_valid: [bool; MAX_FRAMES_IN_FLIGHT],
    /// #3835 — "this frame slot's moment buffer may hold non-zero data".
    ///
    /// `volumetrics_inject.comp` ACCUMULATES into the moment buffer with
    /// `atomicAdd`, so it must be zero before every dispatch, and the drain's
    /// `fill(0)` is what re-zeroes it. That fill was unconditional, which made
    /// it quietly load-bearing twice over: it also zeroed the buffer before the
    /// FIRST dispatch (`create_host_readback` does not zero its allocation),
    /// and it self-healed after a reset path cleared `combustion_light_grid_valid`
    /// while accumulated data was still in the buffer.
    ///
    /// Hoisting the `had_grid` early-out above the fill — the obvious reading of
    /// the finding — would have regressed both. This flag carries the real
    /// invariant instead: set when a dispatch accumulates, cleared only by a
    /// drain that actually zeroes, and seeded `true` so the first drain zeroes
    /// the never-initialised allocation exactly as before. The reset paths
    /// deliberately do NOT clear it: after a reset the buffer is still dirty.
    combustion_moment_dirty: [bool; MAX_FRAMES_IN_FLIGHT],
    combustion_light_candidates_scratch: Vec<(f32, GpuLight)>,
    /// Last reduction counters emitted at debug level. Logging only changes
    /// keeps the GPU-readback diagnostic useful without producing one line
    /// per frame during a steady flame.
    /// Counts plus strongest-centroid quarter-metre cell. Including position
    /// makes debug telemetry report real plume motion even when the number of
    /// occupied reduction bins stays constant.
    last_combustion_light_topology: Option<[i32; 8]>,
    /// Reused CPU staging state for cluster construction.
    fog_volume_upload: Box<GpuFogVolumeUpload>,
    fog_cluster_entries: Box<[GpuFogClusterEntry; FOG_VOLUME_CLUSTER_COUNT]>,
    fog_cluster_indices: Box<[u32]>,
    /// Admission-order scratch for the dense index packing (#4792).
    fog_cluster_refs_scratch: Vec<FogClusterRef>,
    /// Last possibly nonzero entry range for each frame slot. The next
    /// upload covers its union with the new range to clear stale counts.
    /// Initially full because host-visible allocations are not zeroed.
    fog_cluster_dirty_range: [(usize, usize); MAX_FRAMES_IN_FLIGHT],
    /// #4784 — CPU staging for the per-frame transport-occupancy seed marks
    /// (transported-source clusters), uploaded into the frame slot's GPU mask
    /// before injection, where the pass adds its own atomic marks.
    fog_cluster_occupancy: Box<[u32; FOG_VOLUME_CLUSTER_COUNT]>,
    /// #4784 — per-frame-in-flight coarse transport-occupancy masks on the
    /// 16³ fog-cluster grid. Slot f is zeroed + seed-marked by the host, marked
    /// by the inject pass's atomics, and read (dilated) by the next frame's
    /// inject as the skip gate. Host-visible; the all-slots fence wait at the
    /// top of `draw_frame` retires the previous reader before the rewrite.
    combustion_occupancy_buffers: Vec<GpuBuffer>,

    // ── Integration pass (Phase 3) ───────────────────────────────────
    integration_pipeline: vk::Pipeline,
    integration_pipeline_layout: vk::PipelineLayout,
    integration_descriptor_set_layout: vk::DescriptorSetLayout,
    integration_descriptor_pool: vk::DescriptorPool,
    integration_descriptor_sets: Vec<vk::DescriptorSet>,
    /// Per frame-in-flight integration-pass output: per-slice
    /// cumulative `(rgb=∫inscatter, a=T_cum)`. Composite samples this
    /// once per fragment with a sampler3D.
    integrated_volumes: Vec<FroxelSlot>,
    /// Per-frame-in-flight integration UBO holding the hybrid-Z grid
    /// parameters. The shader derives each slab's exact view-space width from
    /// these values while walking the column.
    integration_param_buffers: Vec<GpuBuffer>,
    history_valid: bool,
    dispatched_this_frame: bool,
    transport_fields: TransportFieldState,
    /// Last successfully submitted simulation time and the time recorded by
    /// the current command buffer. Promoting pending -> last only from
    /// `mark_frame_completed` keeps failed submissions from advancing dt.
    last_simulation_time_seconds: Option<f32>,
    pending_simulation_time_seconds: Option<f32>,
    /// CPU-side lifetime latch for transported soot after emitters vanish.
    combustion_active_until_seconds: f32,

    /// Per-frame-in-flight latch: `true` once `write_tlas` has written
    /// binding 2 for this slot. The injection descriptor set is created
    /// with bindings 0/1 written but binding 2 (TLAS) deferred — the
    /// caller is required to call `write_tlas` before `dispatch` each
    /// frame the gate is on. `dispatch` debug_asserts this. (#1105 /
    /// REN-D18-003)
    tlas_written: [bool; MAX_FRAMES_IN_FLIGHT],
    /// Same latch shape as `tlas_written`, for bindings 3/4/5 (lights /
    /// cluster grid / light-index SSBOs) written via
    /// `write_lights_and_clusters`. See that method's doc comment.
    lights_written: [bool; MAX_FRAMES_IN_FLIGHT],
    /// Same deferred-write latch for bindings 19/20/21: the current
    /// per-frame instance table and canonical global geometry SSBOs used to
    /// recover rigid triangle normals at combustion boundaries.
    boundary_geometry_written: [bool; MAX_FRAMES_IN_FLIGHT],

    /// World-space combustion local grid (tracking #6531, Phase 1 stages 1b/1c):
    /// simulated alongside the froxel field and drawn by composite's close-range
    /// fire march. `None` when its creation failed; composite then cannot be
    /// built either (see `local_fire_views`).
    local_grid: Option<local_grid::LocalGrid>,
}

impl VolumetricsPipeline {
    /// Dispatch both volumetric compute passes for this frame:
    ///   1. **Injection** writes per-froxel `(rgb=inscatter, a=extinction)`
    ///      from sun lighting + Henyey-Greenstein phase function into
    ///      the lighting volume.
    ///   2. **Integration** Z-scans the lighting volume per (x,y) column
    ///      and writes `(rgb=∫inscatter, a=T_cum)` into the integrated
    ///      volume — the result composite samples once per fragment.
    ///
    /// Must be called AFTER the main render pass ends (so caustic /
    /// SVGF have already scheduled their reads against the G-buffer)
    /// and BEFORE composite (so the integrated volume is ready to
    /// sample). Recorded by `record_volumetrics_pass` in
    /// `context/post_passes.rs`: caustic → volumetrics → SSAO → composite.
    ///
    /// # Safety
    ///
    /// Caller must ensure all passed Vulkan handles (`device`, `cmd`) are
    /// valid and live, `cmd` is in the recording state, the device is not
    /// lost, and the froxel images and bound buffers are not in use by
    /// another in-flight command buffer.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn dispatch(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
        params: &VolumetricsParams,
        fog_volumes: &[GpuFogVolume],
        mut timers: Option<&mut super::gpu_timers::GpuPerFrameTimers>,
        rt_tier: u32,
        fog_cluster_ns: &mut u64,
        bindless_set: vk::DescriptorSet,
    ) -> Result<()> {
        // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
        // covered by the caller contract documented on the function.
        unsafe {
            // #1105 / REN-D18-003 — injection descriptor binding 2 (TLAS) is
            // not written at construction; caller is required to call
            // write_tlas() each frame before dispatch. Without this latch
            // the validation layer reports "descriptor not updated" noise in
            // debug, and the injection shader's shadow ray would read an
            // undefined acceleration structure.
            debug_assert!(
                self.tlas_written[frame],
                "VolumetricsPipeline::dispatch called without prior write_tlas() for frame {}",
                frame,
            );
            // Reset latch so the assert fires if write_tlas() is skipped next frame.
            self.tlas_written[frame] = false;
            // Same shape for bindings 3/4/5 (Phase 2b lights/clusters) —
            // see `write_lights_and_clusters`.
            debug_assert!(
                self.lights_written[frame],
                "VolumetricsPipeline::dispatch called without prior write_lights_and_clusters() for frame {}",
                frame,
            );
            self.lights_written[frame] = false;
            debug_assert!(
                self.boundary_geometry_written[frame],
                "VolumetricsPipeline::dispatch called without prior write_boundary_geometry() for frame {}",
                frame,
            );
            self.boundary_geometry_written[frame] = false;
            // ── Stage A: write injection-pass UBO ────────────────────────
            // The buffer is HOST_VISIBLE + HOST_COHERENT via
            // `GpuBuffer::create_host_visible`, but the execution
            // dependency (HOST → COMPUTE) is still required by the spec
            // to make the write visible to the compute stage.
            let mut frame_params = *params;
            frame_params.prev_camera_pos[3] = if self.history_valid { 1.0 } else { 0.0 };
            let simulation_time = if frame_params.temporal_params[2].is_finite() {
                frame_params.temporal_params[2].max(0.0)
            } else {
                self.last_simulation_time_seconds.unwrap_or(0.0)
            };
            let simulation_dt = if self.history_valid {
                self.last_simulation_time_seconds
                    .map(|previous| (simulation_time - previous).clamp(0.0, 1.0 / 15.0))
                    .unwrap_or(1.0 / 60.0)
            } else {
                // Seed a newly created/reset field with one nominal frame of
                // source input so a flame is visible immediately.
                1.0 / 60.0
            };
            // #3131 (PERF-D5-01) — `transportCombustion`'s whole RK2 advection
            // block (source/midpoint/destination probes, 18-fetch neighbour
            // gather) is gated in-shader on `dt > 0.0`. Without a scene-level
            // gate here, every froxel of every fog-bearing cell pays it even
            // when nothing is burning: `combustionActivity(...) < 0.08` is the
            // *quiet* case, so the expensive neighbour gather fires precisely
            // on the froxels with no combustion. `combustion_active_until_seconds`
            // is exactly the CPU-side "combustion is (or was recently) active"
            // signal `requires_dispatch` already maintains — reuse it to skip
            // the stencil outright when nothing is transporting, and (#4775) to
            // drop the lapsed residual rather than freeze it.
            let combustion_active = combustion_transport_active(
                fog_volumes,
                simulation_time,
                self.combustion_active_until_seconds,
            );
            frame_params.fog_reference[3] = if self.transport_fields.prepare(frame, combustion_active) {
                TRANSPORT_KNOWN_EMPTY_DT
            } else {
                transport_simulation_dt(combustion_active, simulation_dt)
            };
            self.pending_simulation_time_seconds = Some(simulation_time);
            let camera_position = [
                frame_params.camera_pos[0],
                frame_params.camera_pos[1],
                frame_params.camera_pos[2],
            ];
            self.combustion_light_grid_centers[frame] = camera_position;
            self.combustion_light_grid_valid[frame] = true;
            // #3835 / #4786 — only a live transport source can contribute a
            // luminous moment. With no emitter and no linger, transport receives
            // the expiry sentinel and writes an empty field, so this slot's moment
            // buffer remains zero and does not need a host drain.
            self.combustion_moment_dirty[frame] |= combustion_active;
            let fog_far = self.far_distance_world().max(1.0);
            if let Some(grid) = self.local_grid.as_mut() {
                grid.begin_frame(
                    device,
                    frame,
                    fog_volumes,
                    camera_position,
                    fog_far.min(local_grid::LOCAL_GRID_REACH_METERS * WORLD_UNITS_PER_METER),
                    simulation_time,
                    COMBUSTION_HISTORY_LINGER_SECONDS,
                )?;
            }
            let fog_cluster_t0 = std::time::Instant::now();
            // #2242 (REN-D16-04) — `fog_volume_upload.count` (the shader's
            // `fogVolumeCount`) is rewritten unconditionally in BOTH branches
            // below, even though the cluster/index GPU buffer writes further
            // down are skipped in this empty branch as a pure optimisation
            // (nothing to cluster). That's what makes it safe to skip them:
            // `localFogCluster`'s `fogVolumeCount == 0u` early-out always
            // gates the exact case where the cluster/index buffers weren't
            // touched this frame, so their contents (which could be a
            // previous frame's, or a previous cell's) are never read.
            let mut cluster_hi = 0usize;
            let mut cluster_lo = FOG_VOLUME_CLUSTER_COUNT;
            let mut index_len = 0usize;
            frame_params.local_volume_grid = if fog_volumes.is_empty() {
                self.fog_volume_upload.count = [0; 4];
                // #4784 — no volumes means no CPU seed marks; the uploaded mask
                // is all zeroes (GPU marks from the inject pass still accumulate
                // on top for next frame's gate).
                self.fog_cluster_occupancy.fill(0);
                let cell_size = (2.0 * fog_far) / FOG_VOLUME_CLUSTER_DIM as f32;
                [
                    camera_position[0] - fog_far,
                    camera_position[1] - fog_far,
                    camera_position[2] - fog_far,
                    cell_size.recip(),
                ]
            } else {
                // #4792 — mirrors the shader: `localSkyAperture` runs only when
                // `render_origin.w` does not permit open-sky misses, and its visibility only
                // scales `sun_color.rgb`.
                let sealed_interior = frame_params.render_origin[3] <= 0.5;
                let sun_radiates = frame_params.sun_color[..3].iter().any(|c| *c > 0.0);
                let build = build_fog_volume_clusters(
                    fog_volumes,
                    camera_position,
                    fog_far,
                    [frame_params.sun_dir[0], frame_params.sun_dir[1], frame_params.sun_dir[2]],
                    sealed_interior && sun_radiates,
                    &mut self.fog_volume_upload,
                    &mut self.fog_cluster_entries,
                    &mut self.fog_cluster_indices,
                    &mut self.fog_cluster_refs_scratch,
                    &mut self.fog_cluster_occupancy,
                );
                cluster_hi = build.cluster_hi;
                cluster_lo = build.cluster_lo;
                index_len = build.index_len;
                build.grid
            };
            // Header lane 1 was padding. Publish the actual adaptive/pinned tier
            // even with zero local volumes: global interior dust can use rim rays.
            self.fog_volume_upload.count[1] = rt_tier;
            let local_stats = self
                .local_grid
                .as_ref()
                .map(local_grid::LocalGrid::stats)
                .unwrap_or_default();
            if let Some(timers) = timers.as_deref_mut() {
                let (max_density_count, max_portal_count) = self.fog_cluster_entries[..cluster_hi]
                    .iter().fold((0, 0), |(density, portal), entry| {
                        (density.max(entry.count), portal.max(entry.portal_count))
                    });
                timers.note_volumetrics_state(frame, byroredux_core::ecs::resources::VolumetricsFrameState {
                    rt_tier,
                    light_cap: frame_params.fog_reference[2].max(0.0) as u32,
                    froxel_extent: [self.extent.width, self.extent.height, self.extent.depth],
                    transport_armed: combustion_active && simulation_dt > 0.0,
                    fog_volume_count: self.fog_volume_upload.count[0],
                    max_density_count,
                    max_portal_count,
                    local_grid_boxes: local_stats.boxes,
                    local_grid_cells: local_stats.active_cells,
                    local_grid_hash: local_stats.state_hash,
                });
            }
            self.param_buffers[frame].write_mapped(device, std::slice::from_ref(&frame_params))?;
            if let Some(grid) = self.local_grid.as_mut() {
                grid.write_params(device, frame, &frame_params)?;
            }
            // #3834 — bound to the header plus the volumes actually populated.
            // The shader early-outs on `fogVolumeCount == 0u` and otherwise reads
            // `volumes[i]` only for `i < count`, and `count` is rewritten in BOTH
            // branches above (#2242), so the untouched tail is never read. This is
            // the one write that must stay unconditional: the empty branch still
            // has to publish `count = 0`.
            self.fog_volume_buffers[frame].write_mapped_prefix(
                device,
                std::slice::from_ref(self.fog_volume_upload.as_ref()),
                fog_volume_upload_bytes(self.fog_volume_upload.count[0] as usize),
            )?;
            if !fog_volumes.is_empty() {
                // Only entry counts need a stale-range union. The packed index
                // array still uploads its live prefix because zero-count entries
                // never dereference old indices.
                let (write_lo, write_hi) = fog_cluster_write_range(
                    (cluster_lo, cluster_hi), self.fog_cluster_dirty_range[frame],
                );
                // #5958 — widen the slot's dirty range to everything this frame
                // may touch BEFORE the fallible uploads. If the entry write
                // flushes (or the index write fails) after copying bytes, the
                // early return leaves counts in the mapped slice that the
                // narrowed range would not cover; the union keeps them inside the
                // next frame's rewrite. Narrowed to this frame's range only once
                // both writes have succeeded.
                self.fog_cluster_dirty_range[frame] = (write_lo, write_hi);
                if write_lo < write_hi {
                    self.fog_cluster_buffers[frame].write_mapped_at(
                        device,
                        write_lo * std::mem::size_of::<GpuFogClusterEntry>(),
                        &self.fog_cluster_entries[write_lo..write_hi],
                    )?;
                }
                if index_len > 0 {
                    self.fog_cluster_index_buffers[frame]
                        .write_mapped(device, &self.fog_cluster_indices[..index_len])?;
                }
                self.fog_cluster_dirty_range[frame] = (cluster_lo, cluster_hi);
            }
            // #4784 — publish this frame's occupancy mask: zeroed + CPU
            // seed-marked above (build or the empty branch), GPU atomic marks
            // accumulate on top during injection. Rewritten unconditionally so a
            // slot can never carry marks older than one frame; the all-slots
            // fence wait at the top of `draw_frame` has retired the previous
            // frame (the slot's last reader) before this host write.
            self.combustion_occupancy_buffers[frame]
                .write_mapped(device, &self.fog_cluster_occupancy[..])?;
            *fog_cluster_ns = fog_cluster_t0.elapsed().as_nanos() as u64;
            // HOST → COMPUTE_SHADER (UBO flush). Defense-in-depth, not a spec
            // requirement (#4182): mapped writes made before `queue_submit` are
            // already visible per Vulkan 1.3 §7.9 host-write ordering; the
            // barrier guards a future non-coherent memory type or a
            // post-recording host write.
            memory_barrier(
                device,
                cmd,
                vk::PipelineStageFlags::HOST,
                vk::AccessFlags::HOST_WRITE,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::AccessFlags::UNIFORM_READ
                    | vk::AccessFlags::SHADER_READ
                    | vk::AccessFlags::SHADER_WRITE,
            );

            let subresource = super::descriptors::color_subresource_single_mip();

            // ── Stage B: pre-injection history barriers ─────────────────
            // The raw lighting volumes, scalar emission-provenance sidecars, and
            // transported chemistry/velocity/optical fields
            // live in GENERAL across their lifetime (set by
            // `initialize_layouts`), so no layout transitions occur. Sequence
            // the slot being recycled from last frame's history READ to this
            // frame's WRITE, and publish the previous slot's WRITE to both
            // reprojected history reads.
            let previous = (frame + MAX_FRAMES_IN_FLIGHT - 1) % MAX_FRAMES_IN_FLIGHT;
            // One pair per history field: this frame's slot READ → WRITE, the
            // previous slot WRITE → READ.
            //
            // #5215 — the previous slot's combustion-occupancy mask has the same
            // WRITE→READ edge (frame N-1's inject `atomicOr` marks on binding 24
            // → this frame's inject read of the previous slot on binding 25), but
            // deliberately carries NO buffer barrier here: it is ordered by the
            // global COMPUTE `SHADER_WRITE` → `SHADER_READ` `memory_barrier` in
            // `record_volumetrics_pass` (the cluster_cull buffers' barrier — its
            // source scope reaches back across the submission boundary to the
            // previous frame's inject). If that barrier is ever narrowed to a
            // buffer barrier, add the mask to ITS destination scope (or a
            // dedicated buffer barrier here); any barrier edit is a
            // needs-syncval change. The mask's host-write half rests on the
            // all-slots fence wait instead — rider 15 in `sync.rs`.
            let history_barriers = [
                &self.lighting_volumes,
                &self.emission_history_volumes,
                &self.combustion_state_volumes,
                &self.combustion_dynamics_volumes,
                &self.combustion_optical_volumes,
            ]
            .map(|slots| {
                [
                    image_barrier_general_read_to_write(slots[frame].image),
                    image_barrier_general_write_to_read(slots[previous].image),
                ]
            });
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                history_barriers.as_flattened(),
            );

            // ── Stage B2: world-space local grid (#6533) ─────────────────────
            // Simulate the boxes BEFORE the injection: the injection hands the
            // fire inside a box off to the grid (it reads this frame's atlas), and
            // writes the irradiance field the composite march lights it with.
            // Reads the same set 0 as the injection and writes only its own atlas.
            if let Some(grid) = self.local_grid.as_mut() {
                grid.record_frame(
                    device,
                    cmd,
                    frame,
                    self.descriptor_sets[frame],
                    timers.as_deref_mut(),
                );
            }

            if let Some(timers) = timers.as_deref_mut() {
                timers.cmd_start(TimerPass::VolumetricsInject, device, cmd, frame);
            }
            // ── Stage C: dispatch injection ──────────────────────────────
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipeline);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.pipeline_layout,
                0,
                // set 1 = the TextureRegistry's bindless array (alpha-aware sun trace, VLM-SH-009).
                &[self.descriptor_sets[frame], bindless_set],
                &[],
            );
            let inj_groups_x = self.extent.width.div_ceil(WORKGROUP_X);
            let inj_groups_y = self.extent.height.div_ceil(WORKGROUP_Y);
            let inj_groups_z = self.extent.depth.div_ceil(WORKGROUP_Z);
            device.cmd_dispatch(cmd, inj_groups_x, inj_groups_y, inj_groups_z);
            if let Some(timers) = timers.as_deref_mut() {
                timers.cmd_end(TimerPass::VolumetricsInject, device, cmd, frame);
            }
            // ── Stage D: barrier between injection and integration ──────
            // Sequence the injection WRITE on the lighting volume against
            // the integration READ of the same image. The integration
            // shader reads every froxel of the lighting volume; without
            // this barrier the recurrence reads stale (or partially-
            // written) data.
            let inj_to_int = image_barrier_general_write_to_read(self.lighting_volumes[frame].image);
            // Plus a barrier on the integrated volume so last frame's
            // composite READ (sampler3D in fragment shader) is sequenced
            // against this frame's integration WRITE. #3647 — the slot's
            // prior use may instead have been `record_neutral_frame`'s
            // `vkCmdClearColorImage` (a TRANSFER_WRITE), which is always the
            // case at scene load while no TLAS exists yet; without TRANSFER
            // in the source scope that clear has no dependency chain into
            // this write.
            let pre_int_write = vk::ImageMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_WRITE)
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(self.integrated_volumes[frame].image)
                .subresource_range(subresource);
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER
                    | vk::PipelineStageFlags::FRAGMENT_SHADER
                    | vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[inj_to_int, pre_int_write],
            );

            if let Some(timers) = timers.as_deref_mut() {
                timers.cmd_start(TimerPass::VolumetricsIntegrate, device, cmd, frame);
            }
            // ── Stage E: dispatch integration ────────────────────────────
            device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.integration_pipeline,
            );
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.integration_pipeline_layout,
                0,
                &[self.integration_descriptor_sets[frame]],
                &[],
            );
            // 2D dispatch: one thread per (x, y) column; each thread Z-marches
            // all depth slices internally.
            let int_groups_x = self.extent.width.div_ceil(WORKGROUP_X);
            let int_groups_y = self.extent.height.div_ceil(WORKGROUP_Y);
            device.cmd_dispatch(cmd, int_groups_x, int_groups_y, 1);
            if let Some(timers) = timers {
                timers.cmd_end(TimerPass::VolumetricsIntegrate, device, cmd, frame);
            }

            // ── Stage F: post-integration barrier ────────────────────────
            // Make the integrated-volume WRITE visible to the composite
            // fragment shader's sampler3D READ.
            let post_int = image_barrier_general_write_to_read(self.integrated_volumes[frame].image);
            // Plus the local grid's atlas and irradiance field, which composite's
            // close-range fire march samples (#6533).
            let local_published = self
                .local_grid
                .as_ref()
                .map(|grid| grid.composite_barriers(frame));
            if let Some(grid) = self.local_grid.as_ref() {
                grid.record_publish_bricks(device, cmd);
            }
            // One barrier, or four with the grid: a stack array, not a per-frame Vec (#6841).
            let mut published = [post_int; 4];
            let published_len = match local_published {
                Some(grid) => {
                    published[1..].copy_from_slice(&grid);
                    4
                }
                None => 1,
            };
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &published[..published_len],
            );
            // Publish binding 18's atomic writes to the host. The actual read is
            // deferred until this slot's fence is waited on at its next reuse;
            // the barrier supplies the device->host memory dependency that the
            // fence's device-only access scope does not create by itself.
            memory_barrier(
                device,
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::AccessFlags::SHADER_WRITE,
                vk::PipelineStageFlags::HOST,
                vk::AccessFlags::HOST_READ,
            );

            self.dispatched_this_frame = true;
            Ok(())
        }
    }

    pub fn signal_history_reset(&mut self) {
        self.history_valid = false;
        self.dispatched_this_frame = false;
        self.transport_fields = TransportFieldState::default();
        self.last_simulation_time_seconds = None;
        self.pending_simulation_time_seconds = None;
        self.combustion_active_until_seconds = f32::NEG_INFINITY;
        self.combustion_light_grid_valid.fill(false);
        if let Some(grid) = self.local_grid.as_mut() {
            grid.reset();
        }
    }

    /// Advance temporal validity only after the command buffer that wrote the
    /// new V-buffer was submitted successfully.
    pub fn mark_frame_completed(&mut self) {
        if self.dispatched_this_frame {
            self.history_valid = true;
            self.transport_fields.submitted();
            self.dispatched_this_frame = false;
            self.last_simulation_time_seconds = self.pending_simulation_time_seconds.take();
            if let Some(grid) = self.local_grid.as_mut() {
                grid.mark_frame_completed();
            }
        }
    }

    pub fn config(&self) -> VolumetricsConfig {
        self.config
    }

    pub fn extent(&self) -> vk::Extent3D {
        self.extent
    }

    pub fn far_distance_world(&self) -> f32 {
        self.config.grid_far_meters as f32 * WORLD_UNITS_PER_METER
    }

    /// Drain the prior use of `frame`'s transported-field radiant moments,
    /// reset the buffer for this frame's injector, and append a bounded set of
    /// inverse-square surface lights. The caller must have waited the frame
    /// slot's fence. One frame-slot of latency is deliberate: it removes a
    /// GPU->CPU stall while still following the advected/cooled field rather
    /// than the current source primitive.
    pub fn append_combustion_surface_lights(
        &mut self,
        device: &ash::Device,
        frame: usize,
        source_volumes: &[GpuFogVolume],
        lights: &mut Vec<GpuLight>,
    ) -> Result<usize> {
        let camera_world = self.combustion_light_grid_centers[frame];
        let had_grid = std::mem::take(&mut self.combustion_light_grid_valid[frame]);
        // #3835 — skip the invalidate + 256-bin decode + 8 KB fill + flush when
        // the buffer is already known to be all zeros: no dispatch has
        // accumulated into this slot since the last drain zeroed it. That is
        // every frame of every fog-free scene, which is most frames in most
        // cells.
        //
        // Gated on `combustion_moment_dirty`, NOT on `had_grid`: a reset path
        // can clear `had_grid` after a dispatch already accumulated, and the
        // buffer would still need zeroing. See the field's doc. `latched_drain`
        // consumes the flag only after the read/zero/flush succeeded (#4535).
        let moments = {
            let latch = &mut self.combustion_moment_dirty[frame];
            let buffer = &mut self.combustion_light_moment_buffers[frame];
            latched_drain(latch, || {
                buffer.invalidate_if_needed(device)?;
                let mut moments =
                    [GpuCombustionLightMoment::default(); COMBUSTION_LIGHT_GRID_COUNT];
                {
                    let bytes = buffer.mapped_slice_mut()?;
                    let stride = std::mem::size_of::<GpuCombustionLightMoment>();
                    anyhow::ensure!(
                        bytes.len() >= stride * COMBUSTION_LIGHT_GRID_COUNT,
                        "combustion light moment buffer is truncated"
                    );
                    for (index, moment) in moments.iter_mut().enumerate() {
                        let start = index * stride;
                        *moment = decode_combustion_light_moment(&bytes[start..start + stride]);
                    }
                    bytes[..stride * COMBUSTION_LIGHT_GRID_COUNT].fill(0);
                }
                buffer.flush_if_needed(device)?;
                Ok(moments)
            })?
        };
        let Some(moments) = moments else {
            return Ok(0);
        };
        if !had_grid {
            return Ok(0);
        }

        let occupied_bins = moments.iter().filter(|moment| moment.weight > 0).count();
        let weight_quanta: u64 = moments.iter().map(|moment| u64::from(moment.weight)).sum();
        let radiance_quanta: u64 = moments
            .iter()
            .map(|moment| {
                u64::from(moment.radiant_r)
                    + u64::from(moment.radiant_g)
                    + u64::from(moment.radiant_b)
            })
            .sum();
        let authored_count = lights.len();
        // #4968 — against the grid these moments were accumulated on, not
        // the whole submitted list: a distant cloud the grid culled must not
        // dim every nearby fire's surface light.
        let nuclear_source_active =
            nuclear_source_reaches_grid(source_volumes, camera_world, self.far_distance_world());
        let mut decoded_candidates = 0;
        let mut suppressed_candidates = 0;
        self.combustion_light_candidates_scratch.clear();
        for (bin_index, moment) in moments.into_iter().enumerate() {
            let Some(mut light) = combustion_light_from_moment(bin_index, moment, camera_world)
            else {
                continue;
            };
            if nuclear_source_active {
                light.color_type[..3]
                    .iter_mut()
                    .for_each(|channel| *channel *= NUCLEAR_COMBUSTION_SURFACE_LIGHT_SCALE);
                light.position_radius[3] *= NUCLEAR_COMBUSTION_SURFACE_LIGHT_SCALE.sqrt();
            }
            decoded_candidates += 1;
            // An authored LIGH inside a steady source volume is already the
            // content's surface-light surrogate. Suppress only while this
            // centroid is also inside that same canonical volume; once the
            // transported field leaves it (plume or blast), it contributes.
            if combustion_light_is_inside_authored_source(
                &light,
                source_volumes,
                &lights[..authored_count],
            ) {
                suppressed_candidates += 1;
                continue;
            }
            self.combustion_light_candidates_scratch
                .push((light.gi_priority_score(), light));
        }
        self.combustion_light_candidates_scratch
            .sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let available = MAX_LIGHTS.saturating_sub(lights.len());
        let append_count = available
            .min(MAX_COMBUSTION_SURFACE_LIGHTS)
            .min(self.combustion_light_candidates_scratch.len());
        lights.extend(
            self.combustion_light_candidates_scratch[..append_count]
                .iter()
                .map(|(_, light)| *light),
        );
        let strongest_centroid_metres = self
            .combustion_light_candidates_scratch
            .first()
            .map(|(_, light)| {
                [
                    light.position_radius[0] / WORLD_UNITS_PER_METER,
                    light.position_radius[1] / WORLD_UNITS_PER_METER,
                    light.position_radius[2] / WORLD_UNITS_PER_METER,
                ]
            })
            .unwrap_or([0.0; 3]);
        // Radiant intensity (luma) of the strongest appended light, for the
        // device A/B: the reach alone cannot say how much light a fire adds.
        let strongest_radiant_luma = self
            .combustion_light_candidates_scratch
            .first()
            .map(|(_, light)| {
                byroredux_core::radiometry::linear_srgb_luminance([
                    light.color_type[0],
                    light.color_type[1],
                    light.color_type[2],
                ])
            })
            .unwrap_or(0.0);
        // W2.13 canary — max cull radius among the APPENDED lights (the
        // suppressed/appended split matters: a suppressed centroid never
        // reaches the scene). Folded into the topology tuple so a
        // transition to/from oversized re-logs, and surfaced at WARN while
        // oversized: this line is what the device A/B greps.
        let max_appended_cull_radius_bu = self.combustion_light_candidates_scratch
            [..append_count]
            .iter()
            .map(|(_, light)| light.position_radius[3])
            .fold(0.0f32, f32::max);
        let reach_oversized =
            max_appended_cull_radius_bu > COMBUSTION_REACH_CANARY_CULL_RADIUS_BU;
        let topology = [
            occupied_bins as i32,
            decoded_candidates,
            suppressed_candidates,
            append_count as i32,
            (strongest_centroid_metres[0] * 4.0).round() as i32,
            (strongest_centroid_metres[1] * 4.0).round() as i32,
            (strongest_centroid_metres[2] * 4.0).round() as i32,
            reach_oversized as i32,
        ];
        if self.last_combustion_light_topology != Some(topology) {
            if reach_oversized {
                log::warn!(
                    "combustion light reduction (OVERSIZED REACH — \
                     verify against vanilla torch scale on device): \
                     occupied_bins={occupied_bins} \
                     decoded_candidates={decoded_candidates} \
                     suppressed_candidates={suppressed_candidates} \
                     appended_lights={append_count} \
                     max_cull_radius_bu={max_appended_cull_radius_bu:.0} \
                     strongest_radiant_luma={strongest_radiant_luma:.1} \
                     (canary threshold {} BU, vanilla torch ~512 BU)",
                    COMBUSTION_REACH_CANARY_CULL_RADIUS_BU,
                );
            } else {
                log::debug!(
                    "combustion light reduction: occupied_bins={occupied_bins} \
                     decoded_candidates={decoded_candidates} \
                     suppressed_candidates={suppressed_candidates} appended_lights={append_count} \
                     weight_quanta={weight_quanta} radiance_quanta={radiance_quanta} \
                     strongest_radiant_luma={strongest_radiant_luma:.1} \
                     strongest_centroid_m={:.2},{:.2},{:.2}",
                    strongest_centroid_metres[0],
                    strongest_centroid_metres[1],
                    strongest_centroid_metres[2],
                );
            }
            self.last_combustion_light_topology = Some(topology);
        }
        Ok(append_count)
    }

    /// `(len, capacity)` of the persistent CPU scratches this pipeline owns,
    /// in `fill_scratch_telemetry` row order (#5952). The names must end with
    /// the field names so `scratch_telemetry_coverage_tests` finds them.
    pub(crate) fn scratch_telemetry(&self) -> [(&'static str, usize, usize, usize); 2] {
        [
            (
                "fog_cluster_refs_scratch",
                self.fog_cluster_refs_scratch.len(),
                self.fog_cluster_refs_scratch.capacity(),
                std::mem::size_of::<FogClusterRef>(),
            ),
            (
                "combustion_light_candidates_scratch",
                self.combustion_light_candidates_scratch.len(),
                self.combustion_light_candidates_scratch.capacity(),
                std::mem::size_of::<(f32, GpuLight)>(),
            ),
        ]
    }

    /// Shrink the persistent CPU scratches back toward the last frame's
    /// working set once a pathological scene has grown them (#5952). Same
    /// "grow fast, shrink on pressure" policy as the context's per-frame
    /// scratches (`shrink_frame_scratch`). `fog_cluster_refs_scratch` is
    /// cleared and refilled by every cluster build, so its `len()` is the
    /// working set; the candidate list is refilled only on frames that drain
    /// the moment buffer, and is bounded by the 256 light-grid bins.
    pub(crate) fn shrink_scratch(&mut self) {
        let working_refs = self.fog_cluster_refs_scratch.len();
        let working_candidates = self.combustion_light_candidates_scratch.len();
        super::acceleration::shrink_scratch_if_oversized(
            &mut self.fog_cluster_refs_scratch,
            working_refs,
            FOG_CLUSTER_REFS_SCRATCH_FLOOR,
        );
        super::acceleration::shrink_scratch_if_oversized(
            &mut self.combustion_light_candidates_scratch,
            working_candidates,
            GLSL_COMBUSTION_LIGHT_GRID_COUNT as usize,
        );
    }

    /// Decide whether the two volumetric passes need to run this frame.
    /// Transported soot must outlive its emitter, so the old
    /// `global fog || current volumes` test was insufficient: deleting an
    /// explosion entity immediately froze/cleared its smoke. The latch is
    /// canonical-profile based and therefore carries no source-game policy.
    pub fn requires_dispatch(
        &mut self,
        total_time_seconds: f32,
        has_global_medium: bool,
        fog_volumes: &[GpuFogVolume],
    ) -> bool {
        let now = if total_time_seconds.is_finite() {
            total_time_seconds.max(0.0)
        } else {
            self.last_simulation_time_seconds.unwrap_or(0.0)
        };
        if has_transport_emitter(fog_volumes) {
            self.combustion_active_until_seconds = now + COMBUSTION_HISTORY_LINGER_SECONDS;
        }
        has_global_medium
            || !fog_volumes.is_empty()
            || (self.history_valid && now <= self.combustion_active_until_seconds)
    }

    /// Clear a frame slot to the neutral composite value when required RT or
    /// clustered-light inputs are unavailable. This prevents the last valid
    /// fog volume from hanging over a newly loaded scene.
    ///
    /// # Safety
    ///
    /// `cmd` must be recording outside a render pass and `frame` must name an
    /// idle frame-in-flight slot.
    pub unsafe fn record_neutral_frame(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
    ) {
        self.record_skipped_frame(frame);
        let subresource = super::descriptors::color_subresource_single_mip();
        let image = self.integrated_volumes[frame].image;
        // #3647 — the source scope must reach TRANSFER because a repeat
        // neutral frame on the same slot is the common case at load: every
        // frame is neutral until the TLAS exists, so the slot's prior visit
        // was this same clear. `clear_general_accumulator` supplies that half
        // structurally (#3844). Consumers: composite samples the integrated
        // volume (FRAGMENT) and integration writes it (COMPUTE).
        // SAFETY: caller (this fn is itself `unsafe`, see its own doc above)
        // guarantees the frame-in-flight slot is idle; `device`, `cmd`, and
        // `image` are all live for this frame.
        unsafe {
            super::descriptors::clear_general_accumulator(
                device,
                cmd,
                image,
                subresource,
                vk::ClearColorValue {
                    float32: [0.0, 0.0, 0.0, 1.0],
                },
                vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER,
            );
        }
    }

    /// #4780 — the CPU-side temporal half of [`Self::record_neutral_frame`],
    /// extracted so it can run on EVERY skipped frame, not just the first of
    /// a streak. The #3685 latch correctly suppresses the redundant GPU
    /// clear on repeat skips, but it must not also suppress this reset: the
    /// injection history is ping-ponged per FIF slot, so it is valid only if
    /// the immediately preceding frame dispatched. In the sequence
    /// dispatch (slot x) → skip (slot y, already latched) → dispatch (slot x),
    /// a surviving `history_valid = true` made the second dispatch read slot
    /// y's combustion/fog state from whenever that slot last ran — stale
    /// smoke resurrected through `transportCombustion`, ghosted atmospheric
    /// fog at the 0.92 steady-state history weight. Resetting costs nothing
    /// on the GPU, so #3685's performance win is untouched.
    pub fn record_skipped_frame(&mut self, frame: usize) {
        self.history_valid = false;
        self.dispatched_this_frame = false;
        self.transport_fields = TransportFieldState::default();
        self.last_simulation_time_seconds = None;
        self.pending_simulation_time_seconds = None;
        self.combustion_active_until_seconds = f32::NEG_INFINITY;
        self.combustion_light_grid_valid[frame] = false;
        if let Some(grid) = self.local_grid.as_mut() {
            grid.invalidate_history();
        }
    }

    /// All per-frame-in-flight integration-output views, in slot order.
    /// Composite consumes this at construction time to bind one view
    /// per frame-in-flight descriptor set. This is the volume composite
    /// SAMPLES — not the injection-output (which is internal to the
    /// volumetrics pipeline; integration consumes it).
    pub fn integrated_views(&self) -> Vec<vk::ImageView> {
        self.integrated_volumes.iter().map(|s| s.view).collect()
    }

    /// Handles composite binds (set 0, bindings 12..=17) to draw the
    /// close-range fire from the world-space local grid (#6533). `None` when
    /// the grid could not be created, in which case composite cannot be built
    /// either: its layout requires the bindings.
    pub fn local_fire_views(&self) -> Option<local_grid::LocalFireViews> {
        self.local_grid.as_ref().map(local_grid::LocalGrid::fire_views)
    }

    /// Whether this frame's local-grid table has sun radiance. A missing
    /// grid leaves the caller on the general-purpose sunlit variant.
    pub fn local_fire_sunlit(&self) -> bool {
        self.local_grid.as_ref().is_none_or(local_grid::LocalGrid::sunlit)
    }

    /// The composite specialization for a successfully recorded volumetric
    /// pass. The upload uses `has_work()` to publish the same live box mask.
    pub(super) fn local_fire_mode(&self) -> super::composite::LocalFireMode {
        use super::composite::LocalFireMode;
        match self.local_grid.as_ref().filter(|grid| grid.has_work()) {
            None => LocalFireMode::Disabled,
            Some(grid) if grid.sunlit() => LocalFireMode::Sunlit,
            Some(_) => LocalFireMode::Sunless,
        }
    }

    /// Switch off every consumer of the local-grid table for `frame`. Called
    /// on a frame the volumetric passes did not run: the atlas and irradiance
    /// field are stale, and composite must not march them.
    pub fn clear_local_grid_params(&mut self, device: &ash::Device, frame: usize) -> Result<()> {
        match self.local_grid.as_mut() {
            Some(grid) => grid.clear_params(device, frame),
            None => Ok(()),
        }
    }

    /// Update the injection descriptor set's binding 2 (TLAS) for
    /// `frame`. Mirrors [`super::caustic::CausticPipeline::write_tlas`]
    /// — the TLAS is rebuilt each frame, so this MUST be called every
    /// frame from `draw_frame` before `dispatch`. If the caller has no
    /// TLAS available for this frame (RT unsupported, scene not yet
    /// built), they should skip both `write_tlas` AND `dispatch` and let the
    /// skip latch record [`Self::record_neutral_frame`] — composite then
    /// samples an empty medium rather than a stale volume (#3685).
    pub fn write_tlas(
        &mut self,
        device: &ash::Device,
        frame: usize,
        tlas: vk::AccelerationStructureKHR,
    ) {
        let accel_structs = [tlas];
        let mut accel_write = vk::WriteDescriptorSetAccelerationStructureKHR::default()
            .acceleration_structures(&accel_structs);
        let write = write_acceleration_structure(self.descriptor_sets[frame], 2, &mut accel_write);
        // SAFETY: the injection descriptor set for `frame` is live and not in use
        // by an in-flight frame (caller invokes write_tlas before this frame's
        // dispatch); `accel_structs`/`accel_write` outlive the call.
        unsafe { device.update_descriptor_sets(&[write], &[]) };
        // Latch so dispatch's debug_assert can verify the binding was
        // written this session. (#1105 / REN-D18-003)
        self.tlas_written[frame] = true;
    }

    /// Update the injection descriptor set's bindings 3/4/5 (lights /
    /// cluster grid / light-index SSBOs) for `frame` — Phase 2b
    /// point/spot light injection. Reuses the exact same per-frame
    /// buffers `ClusterCullPipeline` already builds for the fragment
    /// shader (`scene_buffers.light_buffers()`,
    /// `cluster_cull.scene_cluster_grid_buffers`,
    /// `cluster_cull.scene_light_index_buffers`) rather than a
    /// separate froxel-space light-culling structure — see the
    /// Phase 2b design note on `volumetrics_inject.comp`.
    ///
    /// Mirrors `write_tlas`: the buffer *contents* are rebuilt every
    /// frame (cluster_cull's compute dispatch runs earlier in the
    /// same command buffer), so this MUST be called every frame from
    /// `draw.rs` before `dispatch`, after `cluster_cull.dispatch()`
    /// has recorded and after the compute→compute barrier that makes
    /// its writes visible (see the barrier note in `draw.rs`).
    pub fn write_lights_and_clusters(
        &mut self,
        device: &ash::Device,
        frame: usize,
        light: vk::DescriptorBufferInfo,
        cluster_grid: vk::DescriptorBufferInfo,
        light_index: vk::DescriptorBufferInfo,
    ) {
        let light_info = [light];
        let cluster_info = [cluster_grid];
        let index_info = [light_index];
        let set = self.descriptor_sets[frame];
        let writes = [
            write_storage_buffer(set, 3, &light_info),
            write_storage_buffer(set, 4, &cluster_info),
            write_storage_buffer(set, 5, &index_info),
        ];
        // SAFETY: the injection descriptor set for `frame` is live and not in
        // use by an in-flight frame (caller invokes this before this frame's
        // dispatch); the *_info arrays outlive the call.
        unsafe { device.update_descriptor_sets(&writes, &[]) };
        self.lights_written[frame] = true;
    }

    /// Update bindings 19/20/21/32 with the exact geometry (and, for the alpha-aware sun trace, the
    /// material table) backing this frame's
    /// TLAS. `instance_custom_index` is defined to index the supplied
    /// `instance_buffer`; the vertex/index offsets in that entry address the
    /// two global geometry buffers. This keeps combustion collision response
    /// on the renderer's canonical scene representation rather than building
    /// a parallel obstacle grid or importing source-game rules into runtime.
    pub fn write_boundary_geometry(
        &mut self,
        device: &ash::Device,
        frame: usize,
        instance: vk::DescriptorBufferInfo,
        vertex: vk::DescriptorBufferInfo,
        index: vk::DescriptorBufferInfo,
        material: vk::DescriptorBufferInfo,
    ) {
        let material_info = [material];
        let instance_info = [instance];
        let vertex_info = [vertex];
        let index_info = [index];
        let set = self.descriptor_sets[frame];
        let writes = [
            write_storage_buffer(set, 19, &instance_info),
            write_storage_buffer(set, 20, &vertex_info),
            write_storage_buffer(set, 21, &index_info),
            write_storage_buffer(set, 32, &material_info),
        ];
        // SAFETY: this frame slot is idle and all four buffers are live for
        // the subsequent dispatch; the descriptor infos outlive the call.
        unsafe { device.update_descriptor_sets(&writes, &[]) };
        self.boundary_geometry_written[frame] = true;
    }

    /// Destroy all froxel images, views, buffers, and pipeline objects.
    ///
    /// # Safety
    ///
    /// Caller must ensure `device` and `allocator` are valid and live, the
    /// device is not lost, and that no object owned by `self` is still in use
    /// by an in-flight command buffer.
    pub unsafe fn destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
        // covered by the caller contract documented on the function.
        unsafe {
            if let Some(mut grid) = self.local_grid.take() {
                // SAFETY: same contract as this function — the GPU is done with
                // every resource of the pipeline.
                grid.destroy(device, allocator);
            }
            for slot in self
                .lighting_volumes
                .drain(..)
                .chain(self.emission_history_volumes.drain(..))
                .chain(self.combustion_state_volumes.drain(..))
                .chain(self.combustion_dynamics_volumes.drain(..))
                .chain(self.combustion_optical_volumes.drain(..))
                .chain(self.integrated_volumes.drain(..))
                .chain(self.base_noise_volume.take())
                .chain(self.detail_noise_volume.take())
            {
                // #3860 — view, image and slab in one call, in that order.
                let mut slot = slot;
                slot.destroy(device, allocator);
            }
            for buf in &mut self.param_buffers {
                buf.destroy(device, allocator);
            }
            // #732 LIFE-N1 pattern — drop the GpuBuffer structs after
            // their GPU allocations are freed so each one's
            // `Arc<Mutex<Allocator>>` clone releases now, not when
            // VulkanContext::Drop's `Arc::try_unwrap` has already given up.
            self.param_buffers.clear();
            for buf in &mut self.fog_volume_buffers {
                buf.destroy(device, allocator);
            }
            self.fog_volume_buffers.clear();
            for buf in &mut self.fog_cluster_buffers {
                buf.destroy(device, allocator);
            }
            self.fog_cluster_buffers.clear();
            for buf in &mut self.fog_cluster_index_buffers {
                buf.destroy(device, allocator);
            }
            self.fog_cluster_index_buffers.clear();
            for buf in &mut self.combustion_light_moment_buffers {
                buf.destroy(device, allocator);
            }
            self.combustion_light_moment_buffers.clear();
            for buf in &mut self.combustion_occupancy_buffers {
                buf.destroy(device, allocator);
            }
            self.combustion_occupancy_buffers.clear();
            for buf in &mut self.integration_param_buffers {
                buf.destroy(device, allocator);
            }
            self.integration_param_buffers.clear();
            // SAFETY: the caller's contract (no in-flight work references the pass's pipeline or pool);
            // `destroy_pass_objects` skips null handles and nulls what it destroys (#6371).
            super::descriptors::destroy_pass_objects(
                device,
                super::descriptors::PassHandles {
                    pipeline: &mut self.integration_pipeline,
                    layout: &mut self.integration_pipeline_layout,
                    pool: &mut self.integration_descriptor_pool,
                    set_layout: &mut self.integration_descriptor_set_layout,
                },
            );
            // SAFETY: the caller's contract (no in-flight work references the pass's pipeline or pool);
            // `destroy_pass_objects` skips null handles and nulls what it destroys (#6371).
            super::descriptors::destroy_pass_objects(
                device,
                super::descriptors::PassHandles {
                    pipeline: &mut self.pipeline,
                    layout: &mut self.pipeline_layout,
                    pool: &mut self.descriptor_pool,
                    set_layout: &mut self.descriptor_set_layout,
                },
            );
            if self.history_sampler != vk::Sampler::null() {
                device.destroy_sampler(self.history_sampler, None);
                self.history_sampler = vk::Sampler::null();
            }
            if self.transport_sampler != vk::Sampler::null() {
                device.destroy_sampler(self.transport_sampler, None);
                self.transport_sampler = vk::Sampler::null();
            }
            if self.density_noise_sampler != vk::Sampler::null() {
                device.destroy_sampler(self.density_noise_sampler, None);
                self.density_noise_sampler = vk::Sampler::null();
            }
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use byroredux_core::math::{Quat, Vec3};
    use crate::shader_constants::{
        ATTENUATION_MODEL_INVERSE_SQUARE, COMBUSTION_LIGHT_FIXED_SCALE,
        COMBUSTION_LIGHT_VOLUME_FIXED_SCALE, FOG_VOLUME_SHAPE_BOX, VISIBILITY_MASK_FULL,
    };

    /// W2.13 — the restored oversized-reach canary must be REACHABLE: the
    /// maximum physics-derived cull radius (MAX_RANGE clamp × extension ×
    /// BU/m) has to sit strictly above the canary threshold, or the warn
    /// is dead code that can never fire. And the threshold itself must
    /// sit above the vanilla torch scale it references (~512 BU), so a
    /// normal derived flame cannot trip it.
    #[allow(clippy::assertions_on_constants)] // the canary threshold relationships are compile-time-true const pins
    #[test]
    fn reach_canary_threshold_sits_between_vanilla_torch_scale_and_max_derived_reach() {
        let max_derived_cull_radius_bu = COMBUSTION_LIGHT_MAX_RANGE_METERS
            * COMBUSTION_LIGHT_RANGE_EXTENSION
            * WORLD_UNITS_PER_METER;
        assert!(
            max_derived_cull_radius_bu > COMBUSTION_REACH_CANARY_CULL_RADIUS_BU,
            "max derived cull radius {max_derived_cull_radius_bu} BU must \
             exceed the canary threshold {} BU or the canary is dead code",
            COMBUSTION_REACH_CANARY_CULL_RADIUS_BU
        );
        assert!(
            COMBUSTION_REACH_CANARY_CULL_RADIUS_BU > 512.0,
            "the canary threshold must exceed the ~512 BU vanilla torch \
             scale or ordinary derived flames trip it constantly"
        );
    }


    #[test]
    fn physical_volume_reach_and_extinction_are_converted_to_world_units() {
        let reach_metres = DEFAULT_VOLUME_FAR / WORLD_UNITS_PER_METER;
        assert!((reach_metres - 128.0).abs() < 1.0e-4);

        // Unit conversion must preserve the authored optical depth:
        // sigma_world * distance_world == sigma_m * distance_m.
        let sigma_per_metre = 0.02;
        let sigma_per_world_unit = sigma_per_metre / WORLD_UNITS_PER_METER;
        let world_optical_depth = sigma_per_world_unit * DEFAULT_VOLUME_FAR;
        let metre_optical_depth = sigma_per_metre * reach_metres;
        assert!((world_optical_depth - metre_optical_depth).abs() < 1.0e-6);
    }

    /// Regression for #3611 / D16-05. The volumetric far plane's default
    /// used to have three independently-typed copies with no pin between
    /// them: `VolumetricsConfig::default().grid_far_meters` (upscaling.rs),
    /// `DEFAULT_GRID_FAR_METERS` (this file), and `VOLUME_FAR`
    /// (shader_constants_data.rs — necessarily a standalone literal, since
    /// that file is `include!`d by `build.rs`, which cannot depend on this
    /// crate's own types to derive it). `DEFAULT_GRID_FAR_METERS` now
    /// derives from `VolumetricsConfig::DEFAULT` directly (see its
    /// definition above), collapsing two of the three; this test pins the
    /// one copy that can't be derived away.
    #[test]
    fn volume_far_shader_constant_agrees_with_the_volumetrics_config_default() {
        use crate::shader_constants::VOLUME_FAR;

        assert_eq!(
            DEFAULT_GRID_FAR_METERS,
            VolumetricsConfig::DEFAULT.grid_far_meters as f32,
            "DEFAULT_GRID_FAR_METERS must track VolumetricsConfig::DEFAULT (#3611)"
        );
        assert_eq!(
            VOLUME_FAR, DEFAULT_VOLUME_FAR,
            "shader_constants_data.rs's VOLUME_FAR literal has drifted from \
             DEFAULT_GRID_FAR_METERS * WORLD_UNITS_PER_METER — update \
             VOLUME_FAR to {DEFAULT_VOLUME_FAR:?} and recompile every \
             shader that includes shader_constants.glsl. (#3611)"
        );
    }

    #[test]
    fn authored_fog_tint_preserves_chromaticity_and_peak_energy() {
        let tint = normalize_fog_tint([0.65, 0.7, 0.8]);
        assert!((tint[0] - 0.8125).abs() < 1.0e-6);
        assert!((tint[1] - 0.875).abs() < 1.0e-6);
        assert_eq!(tint[2], 1.0);

        let spectral_albedo = tint.map(|channel| channel * DEFAULT_SINGLE_SCATTER_ALBEDO);
        assert_eq!(
            spectral_albedo[2], DEFAULT_SINGLE_SCATTER_ALBEDO,
            "fog tint must not increase the medium's peak scattering energy"
        );
    }

    #[test]
    fn packed_fog_tint_reconstructs_authored_equilibrium_radiance() {
        let authored = [0.65, 0.7, 0.8];
        let packed = pack_fog_tint(authored);
        assert!((packed[3] - 0.8).abs() < 1.0e-6);
        for channel in 0..3 {
            assert!((packed[channel] * packed[3] - authored[channel]).abs() < 1.0e-6);
        }

        assert_eq!(pack_fog_tint([f32::NAN, -1.0, f32::INFINITY]), [0.0; 4]);
    }

    /// CPU side of the zero-tint contract (see `normalize_fog_tint`): black
    /// and invalid inputs still normalize to a finite, all-zero chromaticity.
    /// Since 3ce970a5a the injection shader promotes that zero to neutral
    /// scatter while extinction > 0, so "zero chromaticity" no longer means
    /// "purely absorptive" — the GLSL arm is pinned by
    /// `injection_shader_promotes_zero_tint_to_neutral_scatter`.
    #[test]
    fn black_or_invalid_fog_tint_stays_finite_and_zero_chromaticity() {
        assert_eq!(normalize_fog_tint([0.0; 3]), [0.0; 3]);
        assert_eq!(
            normalize_fog_tint([f32::NAN, -1.0, f32::INFINITY]),
            [0.0; 3]
        );
        assert_eq!(normalize_fog_tint([f32::NAN, 2.0, -4.0]), [0.0, 1.0, 0.0]);
    }

    /// Source-shape tie for the zero-tint contract (REN-D8): the CPU
    /// `normalize_fog_tint` sends black/zero tint as zero chromaticity, and
    /// `volumetrics_inject.comp` deliberately scatters that neutrally while
    /// extinction > 0 (3ce970a5a) so interior dust shafts stay lit. Pin the
    /// GLSL arm so the two sides cannot silently diverge — a future edit
    /// "restoring" CPU-side absorption or deleting the shader branch fails
    /// here instead of changing shipped visuals.
    #[test]
    fn injection_shader_promotes_zero_tint_to_neutral_scatter() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        for contract in [
            "max(fog_chromaticity.r, max(fog_chromaticity.g, fog_chromaticity.b)) <= 1.0e-6",
            "&& global_extinction > 0.0",
            "fog_chromaticity = vec3(1.0);",
        ] {
            assert!(
                shader.contains(contract),
                "volumetrics_inject.comp lost the zero-tint neutral-scatter arm \
                 that normalize_fog_tint's black-tint contract is documented \
                 against (3ce970a5a): {contract}"
            );
        }
    }

    /// #4532 — `VOLUMETRIC_OUTPUT_CONSUMED`'s doc justifies the gate by the
    /// CURRENT consumer: composite reads the integrated volume directly
    /// (`sampleVolumetricColumn`, `combined = (volIn.rgb + volIn.a * fire.rgb) + fire.a * (...)`, which
    /// is `combined * vol.a + vol.rgb` when no local-grid box is on the ray).
    /// The doc used to credit the 3x3 XY injection blur deleted from
    /// `volumetrics_integrate.comp` by 5be840d2b; pin both halves so the doc
    /// site cannot silently rot again — if composite stops consuming, or the
    /// blur ever returns, the doc needs re-deriving alongside the shader.
    #[allow(clippy::assertions_on_constants)] // the gate-is-live assertion is a const pin on the shipped configuration
    #[test]
    fn volumetric_output_gate_doc_matches_the_actual_consumer() {
        assert!(
            VOLUMETRIC_OUTPUT_CONSUMED,
            "the gate is off — the VOLUMETRIC_OUTPUT_CONSUMED doc and \
             record_volumetrics_pass describe a live composite consumer"
        );
        let composite = include_str!("../../shaders/composite.frag");
        for contract in [
            "uniform sampler3D volumetricFroxel;",
            "vec4 vol = sampleVolumetricColumn(fragUV, sliceTexel, depth);",
            // #6533 — the fog around the close-range fire; reduces to
            // `combined * vol.a + vol.rgb` when no local-grid box is on the ray.
            "combined = (volIn.rgb + volIn.a * fire.rgb)",
        ] {
            assert!(
                composite.contains(contract),
                "composite.frag no longer consumes the integrated volume via \
                 `{contract}` — rewrite the VOLUMETRIC_OUTPUT_CONSUMED doc in \
                 volumetrics.rs to the new consumer (#4532)"
            );
        }
        let integrate = include_str!("../../shaders/volumetrics_integrate.comp");
        assert!(
            !integrate.contains("sampleInjectionBlurred"),
            "the 3x3 XY injection blur the VOLUMETRIC_OUTPUT_CONSUMED doc \
             used to credit came back — reconcile the doc with the new \
             mechanism (#4532)"
        );
    }

    /// `BYRO_SUN_DUST` (open-sky sun dust): the term rides the sun in-scatter alone, so extinction, ambient and
    /// shadowed air cannot move, is shaped to zero at a high sun (flat dust washed a noon frame out entirely),
    /// and is off with the host lane at 0.
    #[test]
    fn open_sky_sun_dust_rides_the_sun_term_only_and_fades_with_a_high_sun() {
        use crate::shader_constants::{SUN_DUST_FULL_BELOW_SUN_SIN, SUN_DUST_ZERO_ABOVE_SUN_SIN};
        const {
            assert!(
                0.0 < SUN_DUST_FULL_BELOW_SUN_SIN
                    && SUN_DUST_FULL_BELOW_SUN_SIN < SUN_DUST_ZERO_ABOVE_SUN_SIN
                    && SUN_DUST_ZERO_ABOVE_SUN_SIN <= 1.0,
                "the shaping edges must be an increasing pair of elevation sines"
            )
        };
        let shader = crate::source_scan::volumetrics_inject_glsl();
        let decl = shader
            .find("vec3 openSkySunDust")
            .expect("the open-sky sun dust must be declared");
        let declared = &shader[decl..decl + 400];
        assert!(
            declared.contains("params.wind_gust.w")
                && declared.contains("smoothstep(SUN_DUST_FULL_BELOW_SUN_SIN, SUN_DUST_ZERO_ABOVE_SUN_SIN, params.sun_dir.y)"),
            "the dust must come from the host lane and fade with the sun's elevation sine"
        );
        assert_eq!(
            shader.matches("openSkySunDust").count(),
            2,
            "openSkySunDust is declared once and used once, in the sun term; any other use would move the extinction or ambient"
        );
        assert!(
            shader.contains("(global_scattering_coef + interiorShaftDust + openSkySunDust) * phase * params.sun_color.rgb * visibility"),
            "the dust must sit inside the sun in-scatter term, multiplied by sun visibility"
        );
    }

    /// The parse behind `BYRO_SUN_DUST`: only a finite, positive number turns the experiment on.
    /// (Tested on the pure parser — the `OnceLock` wrapper reads the live environment, which a
    /// developer running the experiment has set.)
    #[test]
    fn sun_dust_env_parse_is_off_unless_a_positive_finite_number() {
        assert_eq!(parse_sun_dust_per_meter(None), 0.0);
        assert_eq!(parse_sun_dust_per_meter(Some("")), 0.0);
        assert_eq!(parse_sun_dust_per_meter(Some("abc")), 0.0);
        assert_eq!(parse_sun_dust_per_meter(Some("0")), 0.0);
        assert_eq!(parse_sun_dust_per_meter(Some("-1.5")), 0.0);
        assert_eq!(parse_sun_dust_per_meter(Some("NaN")), 0.0);
        assert_eq!(parse_sun_dust_per_meter(Some("inf")), 0.0);
        assert_eq!(parse_sun_dust_per_meter(Some("0.25")), 0.25);
        assert_eq!(parse_sun_dust_per_meter(Some(" 2 ")), 2.0);
    }

    /// #4793 / #4785 — every sun-visibility ray (opaque, aperture scan,
    /// glass, rim probes, soot march) sits behind the `sunTermLive` test, so
    /// a zero-radiance sun (night; interiors' portal sun at night) or a
    /// froxel with no scattering medium traces none of them. The sun term is
    /// `scattering_coef * phase * sun_color * visibility` (split into the global and
    /// species-phase local shares), so the skip is
    /// output-identical.
    #[test]
    fn sun_visibility_rays_are_gated_on_a_live_sun_term() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        let gate = shader
            .find("if (sunTermLive) {")
            .expect("the sun block must be gated on sunTermLive (#4793)");
        assert!(
            shader.contains("any(greaterThan(params.sun_color.rgb, vec3(0.0)))")
                && shader.contains("any(greaterThan(scattering_coef, vec3(0.0)))"),
            "sunTermLive must test both factors of the sun in-scatter term"
        );
        let inscatter = shader
            .find("(global_scattering_coef + interiorShaftDust + openSkySunDust) * phase * params.sun_color.rgb * visibility")
            .expect("sun in-scatter term");
        assert!(
            gate < inscatter,
            "the gate must precede the sun in-scatter term"
        );
        let gated = &shader[gate..inscatter];
        for call in [
            "traceShadowBinary(",
            "localSkyAperture(ray_origin, ray_dir",
            "traceArchitecturalWindowGlass(",
            "hasArchitectureRimAroundSkyRay(",
            "transportedCombustionTransmittance(",
        ] {
            assert!(
                gated.contains(call),
                "{call} must stay inside the sunTermLive block (#4793)"
            );
        }
        let before_gate = &shader[..gate];
        let sun_block_start = before_gate
            .rfind("vec3 ray_dir = -light_in;")
            .expect("sun ray setup");
        assert!(
            !before_gate[sun_block_start..].contains("traceShadowBinary("),
            "no sun-visibility ray may be traced before the sunTermLive gate"
        );
    }

    #[test]
    fn architectural_glass_portal_checks_every_candidate_layer() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        let function = shader
            .split_once("bool traceArchitecturalWindowGlass(")
            .expect("architectural glass query")
            .1
            .split_once("bool traceArchitectureDistance(")
            .expect("next helper")
            .0;
        assert!(!function.contains("gl_RayFlagsTerminateOnFirstHitEXT"));
        // #4945 — all BLAS geometry is OPAQUE, so an opaque-flagged query
        // commits every hit internally and the candidate loop never runs.
        assert!(function.contains("gl_RayFlagsNoOpaqueEXT"));
        assert!(!function.contains("gl_RayFlagsOpaqueEXT"));
        assert!(function.contains("while (rayQueryProceedEXT(rq))"));
        assert!(function.contains("rayQueryGetIntersectionTypeEXT(rq, false)"));
        assert!(function.contains("rayQueryGetIntersectionInstanceCustomIndexEXT(rq, false)"));
        assert!(function.contains("if (layer == RENDER_LAYER_ARCHITECTURE) return true"));
        assert!(function.contains("return false;"));
    }

    #[test]
    fn local_visibility_work_is_gated_on_nonzero_scattering() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        let gated = shader
            .split("if (any(greaterThan(scattering_coef, vec3(0.0))) || needsLightField) {")
            .nth(1)
            .expect("empty froxels must skip local lighting")
            .split("vec4 current = vec4(inscatter, extinction_coef)")
            .next()
            .unwrap();
        assert!(gated.contains("ci < cluster.count && budgetedLocalLights < adaptiveLightCap"));
        assert!(gated.contains("traceShadowBinary("));
        assert!(gated.contains("transportedCombustionTransmittance("));
        assert!(gated.contains("inscatter += (global_scattering_coef * localPhase"));
    }

    /// #4971 — the froxel local-light budget is charged only for local lights
    /// that reach the froxel. Truncating the cluster list to the cap first
    /// let the directional (present in every cluster) and zero-attenuation
    /// entries spend slots the loop then discarded.
    #[test]
    fn froxel_light_budget_charges_only_contributing_local_lights() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        let body = shader
            .split("uint budgetedLocalLights = 0u;")
            .nth(1)
            .expect("froxel local-light budget counter")
            .split("vec4 current = vec4(inscatter, extinction_coef)")
            .next()
            .unwrap();
        assert!(
            !shader.contains("min(cluster.count, adaptiveLightCap)"),
            "the cluster list must not be truncated to the cap before rejection"
        );
        let directional = body.find("if (lightType > 1.5) {").expect("directional skip");
        let zero_atten = body.find("if (atten <= 1.0e-4) {").expect("zero-atten skip");
        let charge = body.find("budgetedLocalLights++;").expect("budget charge");
        let trace = body.find("traceShadowBinary(").expect("visibility trace");
        assert!(directional < charge, "the directional must be skipped uncharged");
        assert!(zero_atten < charge, "unreachable lights must be skipped uncharged");
        assert!(charge < trace, "a traced light must be charged before its ray");
        assert_eq!(body.matches("budgetedLocalLights++").count(), 1);
    }

    #[test]
    fn tier_zero_sheds_unmarked_rim_rays_but_preserves_explicit_windows() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        assert!(shader.contains("uint fogRayQualityTier;"));
        let main = shader.split("void main()").nth(1).unwrap();
        let tier_gate = main.find("fogRayQualityTier > 0u").unwrap();
        assert!(main.find("localSkyAperture(ray_origin, ray_dir").unwrap() < tier_gate);
        assert!(main.find("traceArchitecturalWindowGlass(").unwrap() < tier_gate);
        assert!(tier_gate < main.find("hasArchitectureRimAroundSkyRay(").unwrap());
        let host = crate::source_scan::production_text(include_str!("volumetrics.rs"));
        let dispatch = host.split("pub unsafe fn dispatch(").nth(1).unwrap();
        let tier_write = dispatch
            .find("self.fog_volume_upload.count[1] = rt_tier;")
            .unwrap();
        assert!(
            dispatch
                .find("frame_params.local_volume_grid = if fog_volumes.is_empty()")
                .unwrap()
                < tier_write
        );
        assert!(
            tier_write
                < dispatch
                    .find("self.fog_volume_buffers[frame].write_mapped_prefix(")
                    .unwrap()
        );
    }

    #[test]
    fn injector_consumes_authored_spectral_albedo_and_density_volumes() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        for contract in [
            "vec4 fog_tint;",
            "params.fog_tint.rgb",
            "params.fog_tint.a",
            "vec3 authored_inscatter = global_extinction",
            "global_extinction * global_albedo",
            "sampler3D baseDensityNoise",
            "sampler3D detailDensityNoise",
            "sampledDensity(metres, 96.0, 23.0)",
        ] {
            assert!(
                shader.contains(contract),
                "procedural fog lost its authored spectral-albedo contract: {contract}"
            );
        }
    }

    #[test]
    fn combustion_profiles_feed_one_canonical_transported_contract() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        for contract in [
            "bool isLocalProfile(float actual, float expected)",
            "FOG_VOLUME_PROFILE_EXPLOSION",
            "layout(rgba16f, set = 0, binding = 14) uniform writeonly image3D combustionState;",
            "layout(set = 0, binding = 15) uniform sampler3D previousCombustionState;",
            "layout(rgba16f, set = 0, binding = 16) uniform writeonly image3D combustionDynamics;",
            "layout(set = 0, binding = 17) uniform sampler3D previousCombustionDynamics;",
            "layout(rgba16f, set = 0, binding = 22) uniform writeonly image3D combustionOptical;",
            "layout(set = 0, binding = 23) uniform sampler3D previousCombustionOptical;",
            "vec4 wind_params;",
            "vec4 wind_gust;",
            "vec3 blackbodyChromaticity(float kelvin)",
            "vec3 atmosphericWindVelocity(vec3 worldPos)",
            "void transportCombustion(",
            "intersectUnitSphereSegment",
            "intersectUnitBoxSegment",
            "densityProfile *= segmentCoverage;",
            "out float stateProfile",
            "reactionStateMask * sourceRadianceLuma",
            "FLAME_FUEL_BOUNDARY_HEIGHT_FRACTION",
            "FLAME_REACTION_ZONE_HEIGHT_FRACTION",
            "FLAME_REACTION_ZONE_FADE_START_FRACTION",
            "FLAME_SOURCE_LATERAL_SPEED_MPS",
            "FLAME_SOURCE_VELOCITY_RESPONSE_PER_SECOND",
            "chemistry.z = max(chemistry.z, sourceSigmaT);",
            "optical.rgb = max(optical.rgb, sourceSigmaT * sourceAlbedo);",
            "dynamics.xz = mix(dynamics.xz, lateralTarget, velocityResponse);",
            "vec3 sourcePosition = worldPos",
            "midpointDynamics.xyz + midpointWind",
            "bool sourceInHistory = samplePreviousTransport(",
            "&& carriesCombustion(sourceChemistry, sourceOptical)",
            "bool incomingDynamicsFromNeighbors(",
            "float closingSpeed = dot(",
            "combustionPathBlocked(\n                candidatePosition,",
            "float combustionActivity(vec4 chemistry, vec4 optical)",
            "bool destinationDynamicsExtended = false;",
            "if (destinationDynamicsExtended",
            "vec3 neighbor_step_z = field_segment_end - field_segment_start;",
            "bool combustionPathBlocked(",
            "VISIBILITY_MASK_SOLID",
            "layout(std430, set = 0, binding = 19) readonly buffer BoundaryInstanceBuffer",
            "layout(std430, set = 0, binding = 20) readonly buffer BoundaryVertexBuffer",
            "layout(std430, set = 0, binding = 21) readonly buffer BoundaryIndexBuffer",
            "rayQueryGetIntersectionInstanceCustomIndexEXT(boundaryQuery, true)",
            "bool rigidBoundaryNormal(",
            "float inwardSpeed = min(dot(dynamics.xyz, boundaryNormal), 0.0);",
            "dynamics.xyz -= boundaryNormal * inwardSpeed;",
            "vec3 predictedPosition = worldPos",
            "atmosphericWindVelocity(worldPos)",
            "float ageSeconds = age * lifetime;",
            "EXPLOSION_IMPULSE_DURATION_SECONDS * 0.35",
            "radius / EXPLOSION_EXPANSION_TIME_SECONDS",
            "ignitionCoverage * impulseEnvelope",
            ": densityProfile * smokeEnvelope * 0.38;",
            "float fuelFraction = clamp(chemistry.x, 0.0, 1.0);",
            "float oxidizer = 1.0 - fuelFraction;",
            "COMBUSTION_REACTION_RATE_PER_SECOND",
            "float reactionRate = COMBUSTION_REACTION_RATE_PER_SECOND",
            "ADIABATIC_FLAME_TEMPERATURE_K - chemistry.y",
            "float reactionHeatFraction = 1.0 - exp(",
            "COMBUSTION_REACTION_HEAT_RESPONSE",
            "chemistry.y += temperatureDeficit * reactionHeatFraction;",
            "float sootYield = mix(",
            "COMBUSTION_RICH_SOOT_YIELD",
            "COMBUSTION_LEAN_SOOT_YIELD",
            "float hotSootOxidation = smoothstep(",
            "COMBUSTION_SOOT_OXIDATION_RATE_PER_SECOND",
            "COMBUSTION_SOOT_SINGLE_SCATTER_ALBEDO_RGB",
            "COMBUSTION_LOCAL_LIGHT_PHASE_FORWARD_G",
            "COMBUSTION_LOCAL_LIGHT_PHASE_BACKWARD_G",
            "COMBUSTION_LOCAL_LIGHT_PHASE_MIX",
            "COMBUSTION_MULTISCATTER_OCTAVE1_WEIGHT",
            "COMBUSTION_MULTISCATTER_OCTAVE2_WEIGHT",
            "vec3 multiscatter_gain = vec3(1.0)",
            "+ authored_medium.scattering * multiscatter_gain;",
            "COMBUSTION_BFECC_ERROR_CORRECTION_STRENGTH",
            "COMBUSTION_BFECC_ERROR_TRACE_THRESHOLD",
            "void applyBfeccErrorCorrection(",
            "* bfeccStrengthMultiplier();",
            "chemistry = clamp(",
            "texelFetch(previousCombustionState, coord, 0)",
            "applyBfeccErrorCorrection(\n                worldPos,",
            "float localCosTheta = dot(-toLightDir, view_dir);",
            "inscatter += (global_scattering_coef * localPhase",
            "COMBUSTION_SOOT_OXIDATION_START_TEMPERATURE_K",
            "COMBUSTION_SOOT_OXIDATION_FULL_TEMPERATURE_K",
            "float sootRetention = exp(",
            "chemistry.z *= exp(-COMBUSTION_AEROSOL_DISSIPATION_PER_SECOND * dt);",
            "optical *= exp(-COMBUSTION_AEROSOL_DISSIPATION_PER_SECOND * dt);",
            "float specificOverpressure = 0.5 * expansionSpeedMps * expansionSpeedMps;",
            "dynamics.w = max(",
            "struct CombustionDifferential {",
            "bool previousCombustionDifferential(",
            "mat3 inverseBasis = inverse(basis);",
            "mat3 velocityJacobian = velocityDifferences * inverseBasis;",
            "differential.velocityDivergence = velocityJacobian[0][0]",
            "differential.activityGradient =",
            "vec3 pressureAcceleration = -differential.pressureGradient",
            "COMBUSTION_MAX_PRESSURE_ACCELERATION_MPS2",
            "COMBUSTION_MAX_DILUTION_RATE_PER_SECOND",
            "float dilutionRate = clamp(",
            "float dilution = exp(-dilutionRate * dt);",
            "COMBUSTION_OVERPRESSURE_DISSIPATION_PER_SECOND",
            "vec3 vorticityAcceleration = cross(",
            "COMBUSTION_VORTICITY_CONFINEMENT_SPEED_MPS",
            "COMBUSTION_MAX_VORTICITY_ACCELERATION_MPS2",
            "float decompressedWeight = 1.0 - smoothstep(",
            "COMBUSTION_TURBULENCE_COARSE_EDDY_SCALE_METERS",
            "COMBUSTION_TURBULENCE_DETAIL_EDDY_SCALE_METERS",
            "COMBUSTION_TURBULENCE_COARSE_RISE_SPEED_MPS",
            "COMBUSTION_TURBULENCE_DETAIL_RISE_SPEED_MPS",
            "coarseCurl * 0.72 + detailCurl * 0.42",
            "blackbodyVisibleRadianceRatio(chemistry.y, 1850.0)",
            "float buoyantAcceleration = min(temperatureExcess, 7.0)",
            "COMBUSTION_AEROSOL_LIFT_EXTINCTION_SCALE",
            "COMBUSTION_AEROSOL_LIFT_ACCELERATION_MPS2",
            "float aerosolLift = clamp(",
            "COMBUSTION_FUEL_VAPOUR_REMOVAL_PER_SECOND",
            "COMBUSTION_RADIANCE_REMOVAL_PER_SECOND",
            "COMBUSTION_THERMAL_COOLING_PER_SECOND",
            "COMBUSTION_THERMAL_BUOYANCY_ACCELERATION_MPS2",
            "COMBUSTION_VELOCITY_DAMPING_PER_SECOND",
            "COMBUSTION_REACTION_HEAT_RESPONSE",
            "LocalMedium combustionMedium(vec4 chemistry, vec4 optical)",
            "float sigmaT = chemistry.z + fuelVapourSigmaT;",
            "vec3 sigmaS = optical.rgb",
            "vec3 sigmaA = vec3(sigmaT) - sigmaS;",
            "medium.emission = sigmaA * thermalRadiance;",
            "float flameSourceSampleRatio(vec3 fieldWorldPos, vec3 sampleWorldPos)",
            "sampleDensitySum / centerDensitySum",
            "transported_combustion.emission *= flame_source_sample_ratio;",
            "imageStore(combustionState, coord, chemistry);",
            "imageStore(combustionOptical, coord, combustion_optical);",
            "layout(std430, set = 0, binding = 18) buffer CombustionLightMomentBuffer",
            "void accumulateCombustionLightMoment(",
            "medium.emission * cellVolumeWorld",
            "combustionLightMoments[binIndex].radiant_r",
        ] {
            assert!(
                shader.contains(contract),
                "transported combustion lost a coupled physical contract: {contract}"
            );
        }
        let analytic_sampler = shader.split_once("LocalMedium sampleLocalMedium(vec3 worldPos)")
            .expect("analytic sampler").1;
        let reject = analytic_sampler.find("isTransportedProfile(authoredProfile)")
            .expect("dynamic profiles must not also render their old analytic body");
        let continue_at = analytic_sampler[reject..].find("continue;").unwrap() + reject;
        let evaluate = analytic_sampler.find("evaluateLocalFogVolume(").unwrap();
        assert!(continue_at < evaluate,
            "transported profiles must be discarded before density and turbulence evaluation (#4787)");
        assert!(
            !shader.contains("bool blocked = carriesCombustion(probeChemistry)"),
            "solid crossing must be gated by advected source chemistry, not the destination cell"
        );
        assert!(
            !shader.contains("chemistry.y + burnedFuel * 2350.0"),
            "combustion heat must approach equilibrium rather than add a runaway fixed increment"
        );
        assert!(
            !shader.contains("radius / lifetime"),
            "smoke lifetime must not slow the explosion's radial impulse"
        );
        assert!(
            !shader.contains("cooledSmokeAlbedo")
                && !shader.contains("oxidizer fraction"),
            "transport must preserve canonical optical coefficients instead of inventing a cooled-smoke material"
        );
        assert!(
            shader.contains(
                "vec3 sourceAlbedo = clamp(volume.albedo_edge.rgb, vec3(0.0), vec3(1.0));"
            ) && !shader.contains("dot(clamp(volume.albedo_edge.rgb"),
            "transport must retain authored RGB aerosol albedo rather than collapse it to luminance"
        );
        assert!(
            !shader.contains("float sigmaS = dynamics.w")
                && !shader.contains("float sigmaT = dynamics.w"),
            "canonical dynamics must not regain an optical side channel"
        );
        let differential_solver = shader
            .split_once("bool previousCombustionDifferential(")
            .and_then(|(_, tail)| tail.split_once("bool carriesCombustion("))
            .map(|(body, _)| body)
            .expect("canonical combustion differential body");
        assert!(
            !differential_solver.contains("profileKind")
                && !differential_solver.contains("FOG_VOLUME_PROFILE_")
                && !differential_solver.contains("GameKind"),
            "local flow differentials must depend on transported state, never source identity"
        );
        assert!(
            !shader.contains("GameKind")
                && !shader.contains("Fallout")
                && !shader.contains("Skyrim"),
            "the combustion solver must consume canonical profiles, never source-game identity"
        );
    }

    #[test]
    fn transported_combustion_attenuates_directional_and_local_light_paths() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        for contract in [
            "const float COMBUSTION_FUEL_VAPOUR_SIGMA_T = 0.0035;",
            "const int COMBUSTION_LIGHT_TRANSMITTANCE_STEPS = 8;",
            "const float COMBUSTION_LIGHT_TRANSMITTANCE_REACH_METERS = 2.0;",
            "float transportedCombustionTransmittance(",
            "texture(previousCombustionState, previousUvw)",
            "opticalDepth += sigmaT * (distanceEnd - distanceStart);",
            "return exp(-clamp(opticalDepth, 0.0, 20.0));",
            "transportedMediumActive = transported_combustion.extinction > 1.0e-7;",
            "visibility *= transportedCombustionTransmittance(",
            "localVisibility *= transportedCombustionTransmittance(",
        ] {
            assert!(
                shader.contains(contract),
                "transported combustion lost light-space attenuation: {contract}"
            );
        }
        assert_eq!(
            shader.matches("0.0035").count(),
            1,
            "camera- and light-space transport must share one fuel-vapour extinction constant"
        );
        let transmittance_body = shader
            .split_once("float transportedCombustionTransmittance(")
            .and_then(|(_, tail)| tail.split_once("\n}\n\nuint quantizeCombustionMoment"))
            .map(|(body, _)| body)
            .expect("transmittance function must remain independently inspectable");
        for forbidden in ["profileKind", "FogVolume", "GameKind", "Fallout", "Skyrim"] {
            assert!(
                !transmittance_body.contains(forbidden),
                "light transmittance must consume canonical state, not {forbidden}"
            );
        }
    }

    #[test]
    fn combustion_light_moment_abi_is_eight_std430_words() {
        assert_eq!(std::mem::size_of::<GpuCombustionLightMoment>(), 32);
        assert_eq!(std::mem::align_of::<GpuCombustionLightMoment>(), 4);
        assert_eq!(COMBUSTION_LIGHT_GRID_COUNT, 256);
    }

    #[test]
    fn transported_moment_decodes_to_bin_centroid_and_physical_light() {
        let fixed_scale = COMBUSTION_LIGHT_FIXED_SCALE as u32;
        let moment = GpuCombustionLightMoment {
            weight: 16,
            weighted_x: 8,
            weighted_y: 8,
            weighted_z: 8,
            radiant_r: fixed_scale,
            radiant_g: fixed_scale / 2,
            radiant_b: fixed_scale / 4,
            luminous_volume: COMBUSTION_LIGHT_VOLUME_FIXED_SCALE as u32,
        };
        let light = combustion_light_from_moment(0, moment, [0.0; 3])
            .expect("nonzero radiant moment must produce a light");
        let expected = [-28.0, -12.0, -28.0].map(|metres| metres * WORLD_UNITS_PER_METER);
        for (actual, expected) in light.position_radius[..3].iter().zip(expected) {
            assert!((actual - expected).abs() < 1.0e-3);
        }
        assert_eq!(
            &light.color_type[..3],
            &[
                COMBUSTION_SURFACE_LIGHT_BOOST,
                COMBUSTION_SURFACE_LIGHT_BOOST * 0.5,
                COMBUSTION_SURFACE_LIGHT_BOOST * 0.25,
            ]
        );
        assert_eq!(light.params[2], VISIBILITY_MASK_FULL as f32);
        assert_eq!(light.params[3], ATTENUATION_MODEL_INVERSE_SQUARE as f32);
        assert!(
            light.params[1] > 0.0,
            "luminous volume must derive source radius"
        );
    }

    /// #4535 — a failed combustion-moment drain must NOT consume the
    /// `combustion_moment_dirty` latch. The drain's read/zero/flush is
    /// fallible (mapped-buffer invalidation, truncation check, flush) and
    /// the slot is only all-zero once it succeeds; consuming the latch up
    /// front made a failed drain skip the zero while stale moments remained
    /// — which the next inject pass `atomicAdd`s onto, surfacing one cycle
    /// of stale combustion light. `append_combustion_surface_lights` is
    /// device-bound, so the latch ordering itself is pinned here through
    /// `latched_drain`, the seam it delegates the decision to.
    #[test]
    fn failed_combustion_moment_drain_leaves_the_slot_latched() {
        let mut latched = true;
        let mut drain_calls = 0;

        // A failed drain propagates the error and keeps the latch set...
        let outcome = latched_drain(&mut latched, || {
            drain_calls += 1;
            Err::<(), _>(anyhow::anyhow!("mapped read failed"))
        });
        assert!(outcome.is_err());
        assert!(
            latched,
            "a failed drain must leave the slot latched so the next drain \
             re-runs the zero"
        );

        // ...the retry on the next pass is what consumes it.
        let drained = latched_drain(&mut latched, || {
            drain_calls += 1;
            Ok(7u32)
        })
        .expect("successful drain");
        assert_eq!(drained, Some(7));
        assert!(!latched);

        // A clear latch skips the fallible body entirely — the #3835
        // fog-free-scene early-out.
        let skipped = latched_drain(&mut latched, || {
            drain_calls += 1;
            Ok(9u32)
        })
        .expect("a clear latch is not an error");
        assert_eq!(skipped, None);
        assert_eq!(drain_calls, 2, "a clear latch must not run the drain body");
    }

    #[test]
    fn authored_companion_suppresses_only_inside_its_canonical_source() {
        let field_light = GpuLight {
            position_radius: [10.0, 20.0, 30.0, 100.0],
            params: [1.0, 8.0, VISIBILITY_MASK_FULL as f32, 1.0],
            ..GpuLight::default()
        };
        let source = GpuFogVolume {
            center_shape: [10.0, 20.0, 30.0, 0.0],
            half_extents_extinction: [20.0, 20.0, 20.0, 0.01],
            profile_params: [FOG_VOLUME_PROFILE_FLAME, 0.0, 0.0, 0.0],
            ..GpuFogVolume::default()
        };
        let nearby = GpuLight {
            position_radius: [20.0, 20.0, 30.0, 100.0],
            ..GpuLight::default()
        };
        assert!(combustion_light_is_inside_authored_source(
            &field_light,
            &[source],
            &[nearby]
        ));
        let far = GpuLight {
            position_radius: [500.0, 20.0, 30.0, 100.0],
            ..GpuLight::default()
        };
        assert!(!combustion_light_is_inside_authored_source(
            &field_light,
            &[source],
            &[far]
        ));
        let directional = GpuLight {
            color_type: [1.0, 1.0, 1.0, 2.0],
            position_radius: field_light.position_radius,
            ..GpuLight::default()
        };
        assert!(!combustion_light_is_inside_authored_source(
            &field_light,
            &[source],
            &[directional]
        ));
        let transported_light = GpuLight {
            position_radius: [200.0, 20.0, 30.0, 100.0],
            ..field_light
        };
        assert!(!combustion_light_is_inside_authored_source(
            &transported_light,
            &[source],
            &[nearby],
        ));
    }

    /// #4968 — the nuclear surface-light dimmer only counts a cloud the
    /// grid could have accumulated moments from.
    #[test]
    fn nuclear_dimmer_ignores_a_cloud_the_grid_culls() {
        let far = 1000.0;
        let cloud = |x: f32| GpuFogVolume {
            center_shape: [x, 0.0, 0.0, 0.0],
            half_extents_extinction: [100.0, 100.0, 100.0, 0.0],
            inverse_rotation: [0.0, 0.0, 0.0, 1.0],
            profile_params: [FOG_VOLUME_PROFILE_EXPLOSION_NUCLEAR, 0.0, 0.0, 0.0],
            ..GpuFogVolume::default()
        };
        let near = cloud(500.0);
        let distant = cloud(50_000.0);
        assert!(nuclear_source_reaches_grid(&[near], [0.0; 3], far));
        assert!(!nuclear_source_reaches_grid(&[distant], [0.0; 3], far));
        // Measured from the grid's own centre, not the origin.
        assert!(nuclear_source_reaches_grid(&[distant], [49_500.0, 0.0, 0.0], far));
        // A near fire is not a nuclear source.
        let fire = GpuFogVolume {
            profile_params: [FOG_VOLUME_PROFILE_FLAME, 0.0, 0.0, 0.0],
            ..near
        };
        assert!(!nuclear_source_reaches_grid(&[fire, distant], [0.0; 3], far));

        // Parity with the grid filter the dispatch uses.
        let mut kept = Vec::new();
        let sun = [0.0, 0.0, 1.0];
        filter_fog_volumes_for_grid(&[near, distant], [0.0; 3], far, sun, true, &mut kept);
        assert_eq!(kept.len(), 1);
        assert!(nuclear_source_reaches_grid(&kept, [0.0; 3], far));
    }

    #[test]
    fn transport_emitter_detection_uses_canonical_profiles() {
        let volume = |profile| GpuFogVolume {
            profile_params: [profile, 0.0, 0.0, 0.0],
            ..GpuFogVolume::default()
        };
        assert!(!has_transport_emitter(&[volume(
            FOG_VOLUME_PROFILE_HOMOGENEOUS
        )]));
        assert!(!has_transport_emitter(&[volume(FOG_VOLUME_PROFILE_LIGHT_SHAFT)]));
        for profile in [
            FOG_VOLUME_PROFILE_SMOKE,
            FOG_VOLUME_PROFILE_FLAME,
            FOG_VOLUME_PROFILE_EXPLOSION,
        ] {
            assert!(has_transport_emitter(&[volume(profile)]));
        }
        assert!(!has_transport_emitter(&[volume(f32::NAN)]));
    }

    /// Regression: #3131 (PERF-D5-01). No emitter and an expired linger
    /// window must zero the shader's `dt` and skip the combustion transport
    /// stencil; a live emitter or an unexpired linger window must not.
    #[test]
    fn combustion_transport_skips_only_once_nothing_is_burning_or_lingering() {
        // No emitter, never active (fresh/reset state) -> inactive.
        assert!(!combustion_transport_active(&[], 10.0, f32::NEG_INFINITY));
        // No emitter, but still inside the linger window -> stays active.
        assert!(combustion_transport_active(&[], 10.0, 12.0));
        // Exactly at the linger boundary -> still active (inclusive).
        assert!(combustion_transport_active(&[], 12.0, 12.0));
        // Linger window expired -> inactive again.
        assert!(!combustion_transport_active(&[], 13.0, 12.0));
        // A live transport emitter overrides an expired/absent linger window.
        let smoke = GpuFogVolume {
            profile_params: [FOG_VOLUME_PROFILE_SMOKE, 0.0, 0.0, 0.0],
            ..GpuFogVolume::default()
        };
        assert!(combustion_transport_active(
            &[smoke],
            10.0,
            f32::NEG_INFINITY
        ));
    }

    /// #4780 / CONC-D2-2026-09-23-01 — the #3685 skip latch must suppress
    /// only the *GPU* clear on repeat skips, never the CPU-side temporal
    /// reset. The injection history ping-pongs per FIF slot, so
    /// `history_valid` may only survive while every intervening frame
    /// dispatched; a skip landing on an already-latched slot otherwise let
    /// the next dispatch read that slot's stale combustion/fog state.
    /// `VolumetricsPipeline` needs a live device, so pin the split with
    /// source scans (the `record_neutral_frame` delegation, the reset's
    /// full lane list, and the caller's latched-skip branch).
    #[test]
    fn every_skipped_frame_drops_the_temporal_history_not_just_the_first() {
        let host = crate::source_scan::production_text(include_str!("volumetrics.rs"));
        let neutral = host
            .split("pub unsafe fn record_neutral_frame(")
            .nth(1)
            .expect("record_neutral_frame must exist")
            .split("pub fn record_skipped_frame(")
            .next()
            .unwrap();
        assert!(
            neutral.contains("self.record_skipped_frame(frame);"),
            "the neutral frame (first skip of a streak) must run the same \
             temporal reset as every other skip (#4780)"
        );
        let reset = host
            .split("pub fn record_skipped_frame(")
            .nth(1)
            .expect("record_skipped_frame must exist");
        for lane in [
            "self.history_valid = false;",
            "self.dispatched_this_frame = false;",
            "self.transport_fields = TransportFieldState::default();",
            "self.last_simulation_time_seconds = None;",
            "self.pending_simulation_time_seconds = None;",
            "self.combustion_active_until_seconds = f32::NEG_INFINITY;",
            "self.combustion_light_grid_valid[frame] = false;",
        ] {
            assert!(
                reset.contains(lane),
                "record_skipped_frame dropped `{lane}` — a stale value there \
                 is exactly the #4780 stale-history resurrection"
            );
        }

        let caller = crate::source_scan::production_text(include_str!(
            "context/post_passes.rs"
        ));
        let body = caller
            .split("fn record_volumetrics_pass(")
            .nth(1)
            .expect("record_volumetrics_pass must exist")
            .split("fn record_taa_pass(")
            .next()
            .unwrap();
        assert!(
            body.contains("} else if !ran {")
                && body.contains("vol.record_skipped_frame(frame);"),
            "a latched skip must still run the CPU-side temporal reset — the \
             #3685 latch owns the GPU clear only (#4780)"
        );
        // A failed dispatch never wrote the slot either (#4780): the Err arm
        // must report the frame as skipped, not as ran.
        let err_arm = body
            .split("log::warn!(\"Volumetrics dispatch failed: {e}\");")
            .nth(1)
            .expect("the volumetrics dispatch Err arm must exist")
            .split('}')
            .next()
            .unwrap();
        assert!(
            err_arm.trim_end().ends_with("false"),
            "the dispatch Err arm must return `false` so the skip path resets \
             the temporal history (#4780)"
        );
    }

    /// #6751 — the local combustion grid has its own temporal state (box
    /// history, the per-slot atlas table) and #4780's lesson applies to it:
    /// a skipped or failed volumetrics frame must drop the box history and
    /// blank the slot's table, and history may be promoted only by the
    /// completed submit. Each of those is one line a refactor can delete with
    /// every behavioural test green (they need a device), so pin the three
    /// call sites and the grid methods they reach.
    #[test]
    fn the_local_grid_follows_the_skip_and_completion_wiring() {
        let host = crate::source_scan::production_text(include_str!("volumetrics.rs"));
        let skipped = host
            .split("pub fn record_skipped_frame(")
            .nth(1)
            .expect("record_skipped_frame must exist")
            .split("pub fn ")
            .next()
            .unwrap();
        assert!(
            skipped.contains("grid.invalidate_history();"),
            "a skipped frame must drop the local grid's box history, or the next \
             dispatch resumes from boxes whose atlas slot was never written (#6751)"
        );
        let completed = host
            .split("pub fn mark_frame_completed(")
            .nth(1)
            .expect("mark_frame_completed must exist")
            .split("pub fn ")
            .next()
            .unwrap();
        assert!(
            completed.contains("grid.mark_frame_completed();"),
            "box history may be promoted only by the completed submit (#6751)"
        );

        let grid = crate::source_scan::production_text(include_str!("volumetrics/local_grid.rs"));
        let grid_completed = grid
            .split("pub(crate) fn mark_frame_completed(")
            .nth(1)
            .expect("LocalGrid::mark_frame_completed must exist")
            .split("pub(crate) fn ")
            .next()
            .unwrap();
        assert!(
            grid_completed.contains("self.boxes.commit_history();"),
            "LocalGrid::mark_frame_completed must commit the box history (#6751)"
        );
        let grid_invalidated = grid
            .split("pub(crate) fn invalidate_history(&mut self) {\n        self.dispatched_this_frame")
            .nth(1)
            .expect("LocalGrid::invalidate_history must exist")
            .split("pub(crate) fn ")
            .next()
            .unwrap();
        assert!(
            grid_invalidated.contains("self.boxes.invalidate_history();"),
            "LocalGrid::invalidate_history must drop the box history (#6751)"
        );

        let caller = crate::source_scan::production_text(include_str!("context/post_passes.rs"));
        let body = caller
            .split("fn record_volumetrics_pass(")
            .nth(1)
            .expect("record_volumetrics_pass must exist")
            .split("fn record_taa_pass(")
            .next()
            .unwrap();
        let after_ran = body
            .split("if !ran {")
            .last()
            .expect("record_volumetrics_pass must branch on `!ran`");
        assert!(
            after_ran.contains("vol.clear_local_grid_params(&self.device, frame)"),
            "a frame that did not dispatch must blank the slot's local-grid table so \
             composite cannot march a stale atlas (#6751)"
        );
    }

    /// Regression: #4775 / REN-D8-2026-09-23-03. After the linger window the
    /// host sent `dt = 0` while the pass kept dispatching (any fogged
    /// exterior or dusty interior), and the shader carried the ≤ 3 % soot
    /// residual forward undecayed forever. Expiry now has its own signal,
    /// distinct from a paused frame's hold, and the shader drops the field.
    #[allow(clippy::assertions_on_constants)] // the transport dt sentinels are pinned relationships, not runtime checks
    #[test]
    fn lapsed_transport_drops_its_residual_while_a_pause_holds_it() {
        assert!(TRANSPORT_EXPIRED_DT < 0.0);
        assert_eq!(
            transport_simulation_dt(false, 1.0 / 60.0),
            TRANSPORT_EXPIRED_DT
        );
        // A paused frame while transport is live: hold, not expire.
        assert_eq!(transport_simulation_dt(true, 0.0), 0.0);
        assert_eq!(transport_simulation_dt(true, 1.0 / 60.0), 1.0 / 60.0);

        let shader = crate::source_scan::volumetrics_inject_glsl();
        for contract in [
            // The sentinel never reaches the physics as a negative step…
            "float simulationDt = clamp(params.fog_reference.w, 0.0, 1.0 / 15.0);",
            // …but is read as expiry…
            "bool transportExpired = params.fog_reference.w < 0.0;",
            // …which skips the history probe, so the no-history arm writes
            // the empty transport state.
            "bool hadHistory = !expired && samplePreviousTransport(",
        ] {
            assert!(
                shader.contains(contract),
                "inject shader lost `{contract}` (#4775)"
            );
        }
    }

    #[test]
    fn every_contributing_local_fog_light_obeys_structural_visibility() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        for contract in [
            "visibilityMaskNeedsTrace(lights[li].params.z)",
            "visibilityOpaqueMask(lights[li].params.z)",
            "visibilityMaskUsesGlass(lights[li].params.z)",
            "world_pos, toLightDir, 0.05, shadowDist, opaqueMask",
        ] {
            assert!(
                shader.contains(contract),
                "local volumetric light lost structural visibility contract: {contract}"
            );
        }
        assert!(
            !shader.contains("MAX_SHADOWED_FROXEL_LIGHTS"),
            "a contributing local fog light must not bypass visibility by list position"
        );
    }

    #[test]
    fn temporal_history_never_filters_across_camera_ray_columns() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        for contract in [
            "vec4 sampleHistoryColumn(vec3 uvw)",
            "ivec2 column = clamp(",
            "texelFetch(previousFroxel, ivec3(column, z0), 0)",
            "vec4 history = sampleHistoryColumn(previousUvw);",
        ] {
            assert!(
                shader.contains(contract),
                "volumetric history lost its wall-safe column contract: {contract}"
            );
        }
        assert!(
            !shader.contains("texture(previousFroxel"),
            "trilinear history sampling can blend light through opaque XY boundaries"
        );
    }

    #[test]
    fn emissive_history_uses_previous_provenance_on_trailing_edges() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        for contract in [
            "layout(r32f, set = 0, binding = 12) uniform writeonly image3D emissionHistory;",
            "layout(set = 0, binding = 13) uniform sampler3D previousEmissionHistory;",
            "imageStore(emissionHistory, coord, vec4(currentEmissionFraction",
            "float previousEmissionFraction = clamp(",
            "float temporalEmissionFraction = max(",
            "currentEmissionFraction,",
            "previousEmissionFraction",
            "mix(steadyWeight, emissiveWeight, temporalEmissionFraction)",
        ] {
            assert!(
                shader.contains(contract),
                "emissive history lost its symmetric leading/trailing-edge contract: {contract}"
            );
        }
        assert!(
            shader.contains("texelFetch(previousEmissionHistory, ivec3(column, z0), 0).r"),
            "emission provenance must use the same wall-safe column reprojection as radiance"
        );
    }

    #[test]
    fn exponential_slab_transport_saturates_dense_smoke() {
        fn source_integral(extinction: f32, width: f32) -> f32 {
            let optical_depth = extinction * width;
            if optical_depth < 1.0e-3 {
                width * (1.0 - 0.5 * optical_depth + optical_depth * optical_depth / 6.0)
            } else {
                (1.0 - (-optical_depth).exp()) / extinction
            }
        }

        // For q = sigma_t * L_eq, an optically thick homogeneous slab must
        // approach L_eq rather than the rectangle rule's unbounded q*dt.
        let extinction = 100.0;
        let width = 1.0;
        let equilibrium_radiance = 3.5;
        let source = extinction * equilibrium_radiance;
        let exact = source * source_integral(extinction, width);
        assert!((exact - equilibrium_radiance).abs() < 1.0e-5);
        assert!(source * width > exact * 50.0);

        // The series branch preserves the vacuum/thin-medium limit.
        let thin = source_integral(1.0e-7, 2.0);
        assert!((thin - 2.0).abs() < 1.0e-6);
        assert_eq!(source_integral(0.0, 2.0), 2.0, "emitting vacuum limit");
        for tau in [1e-8_f32, 1e-5, 0.000999, 0.001, 0.01, 1.0, 100.0] {
            let reference = -(-(tau as f64)).exp_m1() / tau as f64;
            let actual = source_integral(tau, 1.0) as f64;
            assert!(
                (actual - reference).abs() < 2e-5,
                "tau={tau}: {actual} != {reference}"
            );
        }

        let shader = include_str!("../../shaders/volumetrics_integrate.comp");
        for contract in [
            "vec2 transport = medium_slab(extinction, dt);",
            "float sourceIntegral = transport.y;",
            "inscatter_total += inscatter * trans_cumulative * sourceIntegral;",
        ] {
            assert!(
                shader.contains(contract),
                "integration shader lost exact homogeneous-slab transport: {contract}"
            );
        }
        assert!(
            !shader.contains("inscatter * trans_cumulative * dt"),
            "rectangle-rule source integration would over-brighten dense smoke"
        );
        let shared = include_str!("../../shaders/include/medium_transport.glsl");
        assert!(shared.contains("(1.0 - transmittance) / sigma"));
        let clouds = include_str!("../../shaders/include/clouds.glsl");
        assert!(clouds.contains("medium_slab(sigma_t, step_size)"));
        for source in [
            clouds,
            crate::source_scan::volumetrics_inject_glsl(),
        ] {
            assert!(source.contains("return medium_henyey_greenstein("));
            assert!(source.contains("#include \"include/medium_transport.glsl\""));
        }
    }

    #[test]
    fn horizontal_height_fog_ray_is_finite_and_matches_constant_density() {
        let tau = height_fog_optical_depth(0.01, 140.0, 0.0, 1_000.0, 0.0, 2_100.0);
        let expected = 0.01 * (-140.0_f32 / 2_100.0).exp() * 1_000.0;
        assert!(tau.is_finite());
        assert!((tau - expected).abs() < 1.0e-5);
    }

    #[test]
    fn steep_downward_height_fog_ray_stays_finite() {
        let tau = height_fog_optical_depth(0.01, 10_000.0, -1.0, 1.0e8, 0.0, 2_100.0);
        assert!(tau.is_finite());
        assert!(tau >= 0.0);
    }

    /// f64 reference: Simpson integration of the shipped profile
    /// `sigma0 * exp(-max(y - base, 0) / H)` along the ray, split at the
    /// reference-height crossing so each piece is smooth.
    fn numeric_height_fog_optical_depth(
        sigma0: f64,
        origin_y: f64,
        dir_y: f64,
        distance: f64,
        base: f64,
        scale: f64,
    ) -> f64 {
        let density = |s: f64| sigma0 * (-(origin_y + dir_y * s - base).max(0.0) / scale).exp();
        let simpson = |a: f64, b: f64| -> f64 {
            if b <= a {
                return 0.0;
            }
            const N: usize = 200_000; // even
            let h = (b - a) / N as f64;
            let mut sum = density(a) + density(b);
            for i in 1..N {
                sum += density(a + h * i as f64) * if i % 2 == 1 { 4.0 } else { 2.0 };
            }
            sum * h / 3.0
        };
        let crossing = if dir_y.abs() > 1.0e-12 {
            (base - origin_y) / dir_y
        } else {
            f64::INFINITY
        };
        if crossing > 0.0 && crossing < distance {
            simpson(0.0, crossing) + simpson(crossing, distance)
        } else {
            simpson(0.0, distance)
        }
    }

    /// #6828 / #6829 — the host function is checked against a numeric integral
    /// of the profile the grid and the shader share: horizontal, rising and
    /// descending rays, crossing the reference in both directions, and starts
    /// from 100+ scale heights up, where the previous form (`sigma_start *
    /// exp(+r)`, clamped at 80) returned `inf` or a wrong answer.
    #[test]
    fn height_fog_optical_depth_matches_a_numeric_integral_of_the_shipped_profile() {
        const SIGMA0: f32 = 0.002;
        const SCALE: f32 = 30.0;
        // (origin height above the reference in scale heights, dir_y, distance)
        let cases: &[(f32, f32, f32)] = &[
            (0.0, 0.0, 5_000.0),    // horizontal at the reference
            (3.0, 0.0, 5_000.0),    // horizontal above it
            (-2.0, 0.0, 5_000.0),   // horizontal below it (constant sigma0)
            (2.0, 0.4, 4_000.0),    // rising, above
            (2.0, -0.2, 200.0),     // descending, stays above
            (5.0, -0.5, 4_000.0),   // descending through the reference
            (-3.0, 0.6, 4_000.0),   // rising through the reference
            (-3.0, -0.6, 4_000.0),  // descending below it
            (66.7, -0.5, 100_000.0), // large but formerly exact (r < 80)
            (80.0, -0.5, 100_000.0),
            (86.7, -0.5, 100_000.0), // formerly 99.5 against a true 5.32
            (90.0, -0.5, 100_000.0), // formerly inf
            (166.7, -0.5, 100_000.0),
            (400.0, -0.9, 1.0e6),
            (120.0, 0.7, 1.0e6),     // rising from far above: ~0
        ];
        for &(r, dir_y, distance) in cases {
            let origin_y = 10.0 + r * SCALE; // a non-zero reference height too
            let got = height_fog_optical_depth(SIGMA0, origin_y, dir_y, distance, 10.0, SCALE);
            assert!(got.is_finite() && got >= 0.0, "r={r} dir={dir_y}: {got}");
            let want = numeric_height_fog_optical_depth(
                f64::from(SIGMA0),
                f64::from(origin_y),
                f64::from(dir_y),
                f64::from(distance),
                10.0,
                f64::from(SCALE),
            );
            // f32 end densities: a few 1e-6 relative on the segment plus the
            // cancellation in `sigma_start - sigma_end` for shallow slopes.
            let tolerance = 2.0e-3 * want.max(1.0e-3);
            assert!(
                (f64::from(got) - want).abs() <= tolerance,
                "r={r} dir={dir_y} distance={distance}: host {got} vs numeric {want}"
            );
            // Bounded by the profile's own maximum density (a ray cannot be
            // thicker than sigma0 over its length).
            assert!(
                f64::from(got) <= f64::from(SIGMA0) * f64::from(distance) * 1.001,
                "r={r}: {got} exceeds sigma0 * distance"
            );
        }
    }

    #[test]
    fn hybrid_slice_mapping_round_trips_and_keeps_first_five_metres_linear() {
        let far = DEFAULT_VOLUME_FAR;
        for u in [0.0, 0.03, LINEAR_SLICE_FRACTION, 0.25, 0.5, 1.0] {
            let distance = hybrid_slice_distance(u, far, LINEAR_DEPTH, LINEAR_SLICE_FRACTION);
            let reconstructed =
                hybrid_slice_coordinate(distance, far, LINEAR_DEPTH, LINEAR_SLICE_FRACTION);
            assert!((reconstructed - u).abs() < 1.0e-5);
        }
        assert_eq!(
            hybrid_slice_distance(
                LINEAR_SLICE_FRACTION,
                far,
                LINEAR_DEPTH,
                LINEAR_SLICE_FRACTION,
            ),
            LINEAR_DEPTH
        );
    }

    /// #4782 / SAFE-D7-2026-09-23-01 — the raw V-buffer temporal history is
    /// the one history buffer without a non-finite guard (TAA #903 and SVGF
    /// reject theirs): one NaN/Inf froxel made `historyWeight` NaN, the
    /// blend re-stored it every frame, and the column's linear z taps
    /// spread it a slice per frame. Pin both halves of the fix on the
    /// shader text: the history rejection before the blend, and the
    /// store-side clamp into the finite fp16 range (the target is RGBA16F)
    /// that keeps the rejection's fallback value finite.
    #[test]
    fn v_buffer_history_rejects_non_finite_and_the_store_clamps_to_fp16() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        let blend_block = shader
            .split("vec4 history = sampleHistoryColumn(previousUvw);")
            .nth(1)
            .expect("the raw V-buffer history sample must exist")
            .split("imageStore(froxel, coord, current);")
            .next()
            .unwrap();
        let guard = blend_block
            .find("if (any(isnan(history)) || any(isinf(history))) {")
            .expect("the history non-finite guard (#4782)");
        let fallback = blend_block
            .find("history = current;")
            .expect("the guard's fallback is the current value");
        let blend = blend_block
            .find("current = mix(current, history, historyWeight);")
            .expect("the temporal blend");
        assert!(
            guard < fallback && fallback < blend,
            "the guard must replace the history with `current` BEFORE the \
             blend — after it, the NaN is already in the output (#4782)"
        );
        let store = shader
            .find("imageStore(froxel, coord, current);")
            .expect("the final froxel store");
        let clamp = shader
            .find("if (any(isnan(current)) || any(isinf(current))) {")
            .expect("the store-side non-finite scrub (#4782)");
        let fp16_ceiling = shader
            .find("clamp(current.rgb, vec3(0.0), vec3(6.0e4))")
            .expect("the finite fp16 range clamp (#4782)");
        assert!(
            clamp < fp16_ceiling && fp16_ceiling < store,
            "the store must clamp into the finite fp16 range — the RGBA16F \
             target overflows above 65504 and Inf re-enters next frame \
             through `current`, where the history guard cannot scrub it (#4782)"
        );
    }

    /// #5958 — `fog_cluster_dirty_range[frame]` describes which entry slots the
    /// GPU-side array may hold non-zero counts in. It must be widened to the
    /// union before the fallible mapped writes and narrowed only after both
    /// succeed; committing the narrow range after a failed flush leaves the
    /// failed frame's counts outside the next frame's rewrite.
    #[test]
    fn fog_cluster_dirty_range_widens_before_the_uploads_and_narrows_after() {
        let src = crate::source_scan::production_text(include_str!("volumetrics.rs"));
        let widen = src
            .find("self.fog_cluster_dirty_range[frame] = (write_lo, write_hi);")
            .expect("the dirty range must be widened to the union first (#5958)");
        let entries = src
            .find("self.fog_cluster_buffers[frame].write_mapped_at(")
            .expect("the entry upload");
        let indices = src
            .find(".write_mapped(device, &self.fog_cluster_indices[..index_len])?;")
            .expect("the index upload");
        let narrow = src
            .find("self.fog_cluster_dirty_range[frame] = (cluster_lo, cluster_hi);")
            .expect("the dirty range narrows to this frame's range");
        assert!(
            widen < entries && entries < indices && indices < narrow,
            "widen -> entry write -> index write -> narrow (#5958)"
        );
    }

    /// #5957 — the integration pass sums up to `froxel_z_slices` slabs in fp32
    /// and stores to the RGBA16F `integrated` volume, which composite and bloom
    /// read with no non-finite guard. The #4782 clamp stops at the injection
    /// store, so the integrate store needs its own: non-finite scrubbed, the
    /// rest clamped into the finite fp16 range, before the `imageStore`.
    #[test]
    fn integrate_store_scrubs_non_finite_and_clamps_to_fp16() {
        let shader = include_str!("../../shaders/volumetrics_integrate.comp");
        let scrub = shader
            .find("if (any(isnan(integratedStore)) || any(isinf(integratedStore))) {")
            .expect("the integrate store-side non-finite scrub (#5957)");
        let ceiling = shader
            .find("clamp(integratedStore, vec4(0.0), vec4(6.0e4))")
            .expect("the finite fp16 range clamp on the integrate store (#5957)");
        let store = shader
            .find("imageStore(integrated, ivec3(col, slice), integratedStore);")
            .expect("the integrate store must write the guarded value");
        assert!(
            scrub < ceiling && ceiling < store,
            "the integrate store must scrub and clamp before the RGBA16F write \
             — composite/bloom have no non-finite guard (#5957)"
        );
        assert!(
            !shader.contains("vec4(inscatter_total, trans_cumulative)\n        );"),
            "the raw running sums must not be stored directly (#5957)"
        );
    }

    /// #4774 / REN-D8-2026-09-23-02 — the transported combustion field must
    /// be WRITTEN at the texel-centre distance, the distance of the
    /// normalized midpoint. Writing at the arithmetic mean of the two
    /// slab-endpoint distances put every carried value δ ≈ 0.0072 texels
    /// (default grid) away from where the next frame's texture() tap reads
    /// texel i back — sliceCoordinate(d) maps the texel centre to
    /// sliceDistance((i + 0.5) / N), the geometric mean of the endpoints in
    /// the exponential region. The constant offset acted as upwind advection
    /// toward the camera on every carried value (frame-rate dependent, and
    /// invisible to BFECC, whose probe and error terms carried the same
    /// bias). Pin the convention numerically through the host twins of the
    /// shared slice mapping, and on the GLSL write site.
    #[test]
    fn combustion_field_written_at_the_texel_centre() {
        let far = DEFAULT_VOLUME_FAR;
        let slices = 64.0_f32;
        for z in [8, 20, 40, 63] {
            let centre_u = (z as f32 + 0.5) / slices;
            // The fixed convention: write at the texel centre, read back at
            // the same place — the mapping is an exact inverse here.
            let centre_distance =
                hybrid_slice_distance(centre_u, far, LINEAR_DEPTH, LINEAR_SLICE_FRACTION);
            let read_back = hybrid_slice_coordinate(
                centre_distance,
                far,
                LINEAR_DEPTH,
                LINEAR_SLICE_FRACTION,
            ) * slices;
            assert!(
                (read_back - z as f32 - 0.5).abs() < 1.0e-4,
                "texel {z}: the centre convention must read back at itself"
            );
            // The retired convention: the arithmetic mean of the endpoint
            // distances lands ahead of the texel centre everywhere in the
            // exponential region — the documented camera-ward drift.
            let d_front = hybrid_slice_distance(
                z as f32 / slices,
                far,
                LINEAR_DEPTH,
                LINEAR_SLICE_FRACTION,
            );
            let d_back = hybrid_slice_distance(
                (z + 1) as f32 / slices,
                far,
                LINEAR_DEPTH,
                LINEAR_SLICE_FRACTION,
            );
            let mean_read_back = hybrid_slice_coordinate(
                0.5 * (d_front + d_back),
                far,
                LINEAR_DEPTH,
                LINEAR_SLICE_FRACTION,
            ) * slices;
            assert!(
                mean_read_back > z as f32 + 0.5,
                "texel {z}: the arithmetic mean must sit camera-ward of the \
                 centre (the drift this test pins out) — if not, the mapping \
                 changed and the GLSL convention below needs re-deriving"
            );
        }
        // The linear region is convention-independent: both means coincide.
        let d_front =
            hybrid_slice_distance(4.0 / slices, far, LINEAR_DEPTH, LINEAR_SLICE_FRACTION);
        let d_back =
            hybrid_slice_distance(5.0 / slices, far, LINEAR_DEPTH, LINEAR_SLICE_FRACTION);
        let mean = 0.5 * (d_front + d_back);
        let centre = hybrid_slice_distance(
            4.5 / slices,
            far,
            LINEAR_DEPTH,
            LINEAR_SLICE_FRACTION,
        );
        assert!((mean - centre).abs() < 1.0e-3 * LINEAR_DEPTH);

        // And the shader writes it that way.
        let shader = crate::source_scan::volumetrics_inject_glsl();
        assert!(
            shader.contains("float fieldT = sliceDistance(0.5 * (sliceFront + sliceBack));"),
            "the inject shader must derive fieldT from the normalized midpoint \
             — the texel centre — not from the mean of the endpoint distances (#4774)"
        );
        assert!(
            !shader.contains("0.5 * (fieldFrontT + fieldBackT)"),
            "the retired arithmetic-mean convention is back (#4774)"
        );
    }

    /// #4346 — the slice mapping lives in one GLSL include with the host
    /// mirror's floors, and no consumer re-types it.
    #[test]
    fn froxel_slice_mapping_is_shared_and_matches_the_host_floors() {
        let include = include_str!("../../shaders/include/froxel_slices.glsl");
        for floor in [
            "float farDistance = max(grid.x, 1.0);",
            "float linearDepth = clamp(grid.y, 1.0, farDistance);",
            "float linearFraction = clamp(grid.z, 1.0e-4, 0.9999);",
        ] {
            assert!(include.contains(floor), "froxel_slices.glsl lost `{floor}`");
        }
        for (name, src) in [
            (
                "volumetrics_inject.comp",
                crate::source_scan::volumetrics_inject_glsl(),
            ),
            (
                "volumetrics_integrate.comp",
                include_str!("../../shaders/volumetrics_integrate.comp"),
            ),
            (
                "composite.frag",
                include_str!("../../shaders/composite.frag"),
            ),
        ] {
            assert!(
                src.contains("#include \"include/froxel_slices.glsl\""),
                "{name} must use the shared slice mapping"
            );
            assert!(
                !src.contains("pow(farDistance / linearDepth"),
                "{name} re-types the slice mapping instead of calling the include"
            );
        }
        // The host floor is 1.0, as in the shader: sub-unit inputs clamp up.
        assert_eq!(hybrid_slice_distance(1.0, 0.5, 0.25, 0.5), 1.0);
    }

    #[test]
    fn froxel_extent_uses_render_resolution_and_configured_divisor() {
        // Derive from the config rather than snapshotting the default: this
        // test is named for the *relationship*, and hardcoding `[320, 180, 64]`
        // made it a tripwire on the default's value instead (it broke when the
        // divisor moved 4 -> 8, which is a retune, not a regression).
        let config = VolumetricsConfig::default();
        let render = vk::Extent2D {
            width: 1280,
            height: 720,
        };
        let extent = froxel_extent(render, config);
        assert_eq!(
            [extent.width, extent.height, extent.depth],
            [
                render.width.div_ceil(config.froxel_xy_divisor),
                render.height.div_ceil(config.froxel_xy_divisor),
                config.froxel_z_slices,
            ]
        );
        // And pin an explicit divisor so the relationship itself is covered
        // independently of whatever the default happens to be.
        let explicit = froxel_extent(
            render,
            VolumetricsConfig {
                froxel_xy_divisor: 4,
                ..config
            },
        );
        assert_eq!([explicit.width, explicit.height], [320, 180]);
    }

    /// #4776 / REN-D8-2026-09-23-04 — the inject shader's temporal jitter
    /// was `fract(rank + frame * R3)` in float32, whose fractional resolution
    /// coarsens with the frame count (8 levels by ~1.4 M frames, none at
    /// 2^23), and the eye-point `view_dir` was `normalize(camera - world)`,
    /// a 0/0 for a zero-jitter slice-0 sample. Mirrors the shader's
    /// fixed-point rotation from its own source so the two cannot drift.
    #[test]
    fn froxel_jitter_rotation_keeps_full_resolution_over_a_session() {
        const R3: [f64; 3] = [0.754877666, 0.569840296, 0.438289];
        let src = crate::source_scan::volumetrics_inject_glsl();
        let decl = src
            .split("const uvec3 R3_ROTATION_FIXED_0_32 = uvec3(")
            .nth(1)
            .expect("the fixed-point R3 rotation constant must stay in the shader (#4776)");
        let fixed: Vec<u32> = decl[..decl.find(')').unwrap()]
            .split(',')
            .map(|c| c.trim().trim_end_matches('u').parse().unwrap())
            .collect();
        assert_eq!(fixed.len(), 3);
        for (fixed, c) in fixed.iter().zip(R3) {
            assert_eq!(
                *fixed,
                (c * 4294967296.0).round() as u32,
                "constant for R3 {c}"
            );
        }

        let rotation = |frame: u32, lane: usize| {
            (frame.wrapping_mul(fixed[lane]) >> 8) as f32 * (1.0 / 16777216.0)
        };
        // Early frames agree with the float formula it replaces.
        for frame in [1u32, 2, 17, 1000] {
            for (lane, r3) in R3.iter().enumerate() {
                let old = (frame as f32 * *r3 as f32).fract();
                assert!((rotation(frame, lane) - old).abs() < 1.0e-4);
            }
        }
        // Late in a session every consecutive frame still gets a distinct
        // rotation; the float32 product has collapsed to a handful of values.
        let late = (1u32 << 23) - 256..(1u32 << 23);
        let distinct = |values: Vec<f32>| {
            let mut bits: Vec<u32> = values.into_iter().map(f32::to_bits).collect();
            bits.sort_unstable();
            bits.dedup();
            bits.len()
        };
        let fixed_distinct = distinct(late.clone().map(|f| rotation(f, 0)).collect());
        let float_distinct = distinct(late.map(|f| (f as f32 * R3[0] as f32).fract()).collect());
        assert_eq!(fixed_distinct, 256);
        assert!(
            float_distinct <= 2,
            "float32 baseline lost its collapse: {float_distinct}"
        );

        assert!(
            src.contains("vec3 view_dir = -froxel_ray_dir(sampleUv);"),
            "view_dir must come from the froxel ray, not normalize(camera - world) (#4776)"
        );
        assert!(!src.contains("normalize(params.camera_pos.xyz - world_pos)"));
    }

    /// #4781 / SAFE-D5-2026-09-23-01 — the froxel grid's X/Y are 3D-image
    /// dimensions. `maxImageDimension3D` is 2048 on Mesa ANV and lavapipe,
    /// the 2D limit a render extent can reach is 16384, and only
    /// `--froxel-xy-divisor` guarded the gap between them.
    #[test]
    fn froxel_divisor_is_raised_to_fit_the_device_3d_limit() {
        const MESA_MAX_3D: u32 = 2048;
        const MAX_2D: u32 = 16384;
        let largest = vk::Extent2D {
            width: MAX_2D,
            height: MAX_2D,
        };
        // #6827 — every 3D image the pass builds from the froxel grid must fit,
        // not just the froxel volumes: the local-grid irradiance image is
        // `IRRADIANCE_WIDTH_FACTOR` times the froxel width.
        let fits = |render: vk::Extent2D, config: VolumetricsConfig, limit: u32| {
            let froxel = froxel_extent(render, config);
            let irradiance = local_grid::irradiance_extent(froxel);
            froxel.width <= limit
                && froxel.height <= limit
                && irradiance.width <= limit
                && irradiance.height <= limit
        };

        // The shipped default (divisor 8) covers an 8192-wide render at a
        // 2048 limit untouched; its irradiance image is exactly the limit.
        let default = VolumetricsConfig::default();
        let eight_k = vk::Extent2D {
            width: 8192,
            height: 8192,
        };
        assert_eq!(
            fit_froxel_divisor_to_device(eight_k, default, MESA_MAX_3D),
            default,
            "default divisor 8 x 1024 covers an 8192-wide render"
        );
        assert!(fits(eight_k, default, MESA_MAX_3D));
        // One more pixel and the doubled irradiance width would pass the limit
        // even though the froxel width (1025) still fits: the divisor rises.
        let past = vk::Extent2D {
            width: 8193,
            height: 1080,
        };
        assert!(
            froxel_extent(past, default).width <= MESA_MAX_3D,
            "the froxel alone still fits, which is what #4781 checked"
        );
        let fitted = fit_froxel_divisor_to_device(past, default, MESA_MAX_3D);
        assert_eq!(fitted.froxel_xy_divisor, 9);
        assert!(fits(past, fitted, MESA_MAX_3D));
        // A 16384-wide render needs divisor 16 at a 2048 limit.
        assert_eq!(
            fit_froxel_divisor_to_device(largest, default, MESA_MAX_3D).froxel_xy_divisor,
            16
        );

        // Divisor 2 at a 5120-wide render would be a 2560-wide 3D image; the
        // doubled irradiance width forces divisor 5 (1024-wide froxels).
        let fine = VolumetricsConfig {
            froxel_xy_divisor: 2,
            ..default
        };
        let wide = vk::Extent2D {
            width: 5120,
            height: 2880,
        };
        let fitted = fit_froxel_divisor_to_device(wide, fine, MESA_MAX_3D);
        assert_eq!(fitted.froxel_xy_divisor, 5);
        assert_eq!(
            [fitted.froxel_z_slices, fitted.grid_far_meters],
            [fine.froxel_z_slices, fine.grid_far_meters]
        );
        assert!(fits(wide, fitted, MESA_MAX_3D));
        // The report's 2560-wide render at divisor 2 (a 1280-wide froxel, a
        // 2560-wide irradiance image) is the smallest concrete trigger.
        let qhd = vk::Extent2D {
            width: 2560,
            height: 1440,
        };
        assert!(!fits(qhd, fine, MESA_MAX_3D));
        assert!(fits(
            qhd,
            fit_froxel_divisor_to_device(qhd, fine, MESA_MAX_3D),
            MESA_MAX_3D
        ));

        // The taller axis is bounded too (a froxel height, not doubled).
        let tall = vk::Extent2D {
            width: 1080,
            height: 8192,
        };
        let fitted = fit_froxel_divisor_to_device(tall, fine, MESA_MAX_3D);
        assert_eq!(fitted.froxel_xy_divisor, 4);
        assert!(fits(tall, fitted, MESA_MAX_3D));

        // Every divisor at every render extent up to the 2D limit fits, on
        // both the Mesa limit and a smaller hypothetical one.
        for limit in [MESA_MAX_3D, 4096] {
            for divisor in 2..=32 {
                let config = VolumetricsConfig {
                    froxel_xy_divisor: divisor,
                    ..default
                };
                let fitted = fit_froxel_divisor_to_device(largest, config, limit);
                assert!(
                    fitted.froxel_xy_divisor >= divisor,
                    "never lowers the request"
                );
                assert!(fitted.validate().is_ok());
                assert!(
                    fits(largest, fitted, limit),
                    "divisor {divisor} at limit {limit}: froxel {:?} / irradiance {:?}",
                    froxel_extent(largest, fitted),
                    local_grid::irradiance_extent(froxel_extent(largest, fitted)),
                );
            }
        }

        // A device with a larger 3D limit keeps the fine request.
        assert_eq!(fit_froxel_divisor_to_device(wide, fine, MAX_2D), fine);
    }

    #[test]
    fn gpu_fog_volume_layout_matches_std430_shader_contract() {
        assert_eq!(std::mem::size_of::<GpuFogVolume>(), 96);
        assert_eq!(std::mem::align_of::<GpuFogVolume>(), 16);
        assert_eq!(
            std::mem::size_of::<GpuFogVolumeUpload>(),
            16 + MAX_GPU_FOG_VOLUMES * 96
        );
        assert_eq!(std::mem::size_of::<GpuFogClusterEntry>(), 16);
    }

    /// #2228 / REN-D3-01 — the size/align pin above cannot catch a within-
    /// struct field reorder: every `GpuFogVolume` field is an identically
    /// sized 16 B `vec4`, so any permutation still sums to 96 B / align 16
    /// and passes that test while silently swapping what each field means
    /// on the GPU (e.g. `inverse_rotation` read as `albedo_edge`). Pin each
    /// field's exact byte offset here — the source-of-truth order the GLSL
    /// struct below is checked against.
    #[test]
    fn gpu_fog_volume_field_offsets_match_declared_order() {
        use std::mem::offset_of;
        assert_eq!(offset_of!(GpuFogVolume, center_shape), 0);
        assert_eq!(offset_of!(GpuFogVolume, half_extents_extinction), 16);
        assert_eq!(offset_of!(GpuFogVolume, inverse_rotation), 32);
        assert_eq!(offset_of!(GpuFogVolume, albedo_edge), 48);
        assert_eq!(offset_of!(GpuFogVolume, emission_temperature), 64);
        assert_eq!(offset_of!(GpuFogVolume, profile_params), 80);
    }

    /// #2228 / REN-D3-01 — cross-checks `volumetrics_inject.comp`'s
    /// `struct GpuFogVolume` declaration order against the Rust field order
    /// pinned above (the offset source of truth). A GLSL-only reorder is
    /// invisible to every Rust-side test — including the one above — since
    /// nothing on the Rust side reads the shader source. This closes that
    /// gap the same way `gpu_material_glsl_field_order_matches_rust_struct`
    /// does for `GpuMaterial` (scene_buffer/gpu_instance_layout_tests.rs).
    #[test]
    fn gpu_fog_volume_glsl_field_order_matches_rust_struct() {
        const RUST_FIELD_ORDER: [&str; 6] = [
            "center_shape",
            "half_extents_extinction",
            "inverse_rotation",
            "albedo_edge",
            "emission_temperature",
            "profile_params",
        ];

        let glsl_src = crate::source_scan::volumetrics_inject_glsl();
        let struct_start = glsl_src
            .find("struct GpuFogVolume {")
            .expect("volumetrics_inject.comp must declare `struct GpuFogVolume`");
        let body_end = glsl_src[struct_start..]
            .find("};")
            .expect("GpuFogVolume struct body must be closed with `};`");
        let body = &glsl_src[struct_start..struct_start + body_end];

        let glsl_fields: Vec<&str> = body
            .lines()
            .skip(1) // the `struct GpuFogVolume {` line itself
            .filter_map(|line| {
                let line = line.split("//").next().unwrap_or("").trim();
                if line.is_empty() {
                    return None;
                }
                // "vec4 center_shape;" -> "center_shape"
                line.trim_end_matches(';').split_whitespace().nth(1)
            })
            .collect();

        assert_eq!(
            glsl_fields, RUST_FIELD_ORDER,
            "volumetrics_inject.comp's `struct GpuFogVolume` field order must match the \
             Rust struct's offset order {RUST_FIELD_ORDER:?} — a reorder on either side \
             compiles clean and passes the size/align pin while silently corrupting every \
             fog-volume sample on the GPU (#2228 / REN-D3-01)",
        );
    }

    // -----------------------------------------------------------------
    // #3834 — bounded per-frame fog uploads. `dispatch` uploads only the
    // touched cluster prefix instead of the full fixed-size staging set, which is
    // sound only while the two invariants below hold. Neither is observable
    // from `cargo test` on the GPU side, so pin them on the CPU side here.
    // -----------------------------------------------------------------

    /// The `count` header is 16 B and each volume 96 B, so an N-volume frame
    /// is `16 + 96N` — 112 B for one volume, not the full-capacity struct.
    #[test]
    fn fog_volume_upload_bytes_covers_header_plus_populated_volumes() {
        assert_eq!(
            fog_volume_upload_bytes(0),
            16,
            "empty frame writes only the count header"
        );
        assert_eq!(fog_volume_upload_bytes(1), 16 + 96);
        assert_eq!(
            fog_volume_upload_bytes(MAX_GPU_FOG_VOLUMES),
            std::mem::size_of::<GpuFogVolumeUpload>(),
            "a full frame must still write the whole struct"
        );
    }

    /// A count past the array bound clamps instead of asking for more bytes
    /// than the struct has.
    #[test]
    fn fog_volume_upload_bytes_clamps_an_impossible_count() {
        assert_eq!(
            fog_volume_upload_bytes(MAX_GPU_FOG_VOLUMES + 1_000),
            std::mem::size_of::<GpuFogVolumeUpload>()
        );
    }

    #[test]
    fn cone_cluster_bounds_cover_both_radial_axes_after_rotation() {
        let cone = GpuFogVolume {
            center_shape: [0.0, 0.0, 0.0, 3.0],
            half_extents_extinction: [10.0, 100.0, 2.0, 0.01],
            inverse_rotation: Quat::IDENTITY.to_array(),
            ..GpuFogVolume::default()
        };
        assert_eq!(fog_volume_world_aabb_half_extents(&cone), Some([10.0, 100.0, 10.0]));
        let rotated = GpuFogVolume {
            inverse_rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)
                .conjugate()
                .to_array(),
            ..cone
        };
        let world = fog_volume_world_aabb_half_extents(&rotated).unwrap();
        assert!((world[0] - 100.0).abs() < 1.0e-4);
        assert!((world[1] - 10.0).abs() < 1.0e-4);
        assert!((world[2] - 10.0).abs() < 1.0e-4);
    }

    /// THE invariant the prefix upload rests on: the returned `cluster_hi`
    /// bounds every cluster this frame gave a non-zero `count`. If a touched
    /// cluster could sit at or above it, `dispatch` would skip uploading that
    /// entry and the shader would read a stale count.
    #[test]
    fn build_fog_volume_clusters_reports_a_hi_that_bounds_every_touched_cluster() {
        let volume = GpuFogVolume {
            center_shape: [0.0, 0.0, 0.0, 1.0],
            half_extents_extinction: [10.0, 20.0, 10.0, 0.01],
            inverse_rotation: [0.0, 0.0, 0.0, 1.0],
            albedo_edge: [0.9, 0.9, 0.9, 0.4],
            emission_temperature: [0.0; 4],
            profile_params: [FOG_VOLUME_PROFILE_SMOKE, 0.0, 0.0, 0.0],
        };
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        let FogClusterBuild {
            cluster_hi,
            index_len,
            ..
        } = cluster_frame(
            &[volume],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );

        assert!(
            cluster_hi > 0,
            "a volume inside the grid must touch a cluster"
        );
        for (index, entry) in entries.iter().enumerate() {
            if entry.count > 0 || entry.portal_count > 0 {
                assert!(
                    index < cluster_hi,
                    "cluster {index} has count {} but sits at or above cluster_hi {cluster_hi} — \
                     dispatch would not upload it (#3834)",
                    entry.count
                );
                // #4792 — `dispatch` uploads only `indices[..index_len]`, so
                // every live segment must fall inside it.
                assert!(
                    entry.offset as usize + entry.count as usize <= index_len,
                    "cluster {index} reads indices past the uploaded index prefix (#4792)"
                );
                assert!(
                    entry.portal_offset as usize + entry.portal_count as usize <= index_len,
                    "cluster {index} reads portal indices past the uploaded prefix (#4792)"
                );
            }
        }
        assert!(
            entries[cluster_hi..]
                .iter()
                .all(|e| e.count == 0 && e.portal_count == 0),
            "every entry at or above cluster_hi must be zero, or the prefix upload \
             would leave a live count unwritten (#3834)"
        );
    }

    #[test]
    fn authored_source_ring_indexes_a_sun_moving_shaft_beyond_static_fog_bounds() {
        let shaft = GpuFogVolume {
            center_shape: [0.0, 0.0, 0.0, 3.0],
            half_extents_extinction: [10.0, 10.0, 2.0, 0.01],
            inverse_rotation: Quat::IDENTITY.to_array(),
            profile_params: [FOG_VOLUME_PROFILE_LIGHT_SHAFT, 0.0, 0.0, 0.0],
            ..GpuFogVolume::default()
        };
        let cluster_at = |x: f32, y: f32, z: f32| {
            let axis = |value: f32| ((value + 160.0) / 20.0).floor() as usize;
            axis(x) + axis(y) * FOG_VOLUME_CLUSTER_DIM
                + axis(z) * FOG_VOLUME_CLUSTER_DIM * FOG_VOLUME_CLUSTER_DIM
        };
        let below = cluster_at(0.0, -80.0, 0.0);
        let moved = cluster_at(-90.0, -80.0, 0.0);
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);

        cluster_frame(
            &[shaft],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert_eq!(entries[below].count, 0, "painted cone ends near y=-10");
        assert_eq!(entries[below].portal_count, 1);
        assert_eq!(indices[entries[below].portal_offset as usize], 0);
        assert_eq!(entries[moved].portal_count, 0);

        let FogClusterBuild { cluster_hi, .. } = cluster_frame(
            &[shaft],
            [1.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert_eq!(entries[below].portal_count, 0);
        assert_eq!(entries[moved].portal_count, 1);
        assert_eq!(indices[entries[moved].portal_offset as usize], 0);
        assert!(moved < cluster_hi, "portal-only cluster must be uploaded");
    }

    #[test]
    fn flat_window_plane_indexes_its_sun_swept_portal_beyond_the_card_volume() {
        let window = GpuFogVolume {
            center_shape: [0.0, 0.0, 0.0, 2.0],
            half_extents_extinction: [20.0, 30.0, 1.0, 0.01],
            inverse_rotation: Quat::IDENTITY.to_array(),
            profile_params: [FOG_VOLUME_PROFILE_LIGHT_SHAFT, 0.0, 0.0, 1.0],
            ..GpuFogVolume::default()
        };
        let mut unmarked_beam = window;
        unmarked_beam.profile_params[3] = 0.0;
        assert!(fog_portal_swept_bounds(
            &unmarked_beam,
            Vec3::Z,
            Vec3::splat(-160.0),
            160.0
        )
        .is_none());
        let cluster_at = |x: f32, y: f32, z: f32| {
            let axis = |value: f32| ((value + 160.0) / 20.0).floor() as usize;
            axis(x) + axis(y) * FOG_VOLUME_CLUSTER_DIM
                + axis(z) * FOG_VOLUME_CLUSTER_DIM * FOG_VOLUME_CLUSTER_DIM
        };
        let straight = cluster_at(0.0, 0.0, -120.0);
        let shifted = cluster_at(-120.0, 0.0, -120.0);
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);

        cluster_frame(
            &[window],
            [0.0, 0.0, 1.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert_eq!(entries[straight].count, 0, "card density ends near z=0");
        assert_eq!(entries[straight].portal_count, 1);
        assert_eq!(entries[shifted].portal_count, 0);

        let FogClusterBuild { cluster_hi, .. } = cluster_frame(
            &[window],
            [1.0, 0.0, 1.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert_eq!(entries[straight].portal_count, 0);
        assert_eq!(entries[shifted].portal_count, 1);
        assert_eq!(indices[entries[shifted].portal_offset as usize], 0);
        assert!(shifted < cluster_hi);
    }

    /// An empty frame touches nothing, so the prefix is empty — and
    /// `dispatch` skips the cluster writes entirely on that branch (#2242).
    #[test]
    fn build_fog_volume_clusters_reports_zero_hi_when_nothing_intersects() {
        let far_away = GpuFogVolume {
            center_shape: [100_000.0, 100_000.0, 100_000.0, 1.0],
            half_extents_extinction: [1.0, 1.0, 1.0, 0.01],
            inverse_rotation: [0.0, 0.0, 0.0, 1.0],
            albedo_edge: [0.9, 0.9, 0.9, 0.4],
            emission_temperature: [0.0; 4],
            profile_params: [FOG_VOLUME_PROFILE_SMOKE, 0.0, 0.0, 0.0],
        };
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        let FogClusterBuild { cluster_hi, .. } = cluster_frame(
            &[far_away],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert_eq!(cluster_hi, 0);
        assert!(entries.iter().all(|e| e.count == 0));
    }

    #[test]
    fn local_volume_cluster_grid_references_center_primitive() {
        let volume = GpuFogVolume {
            center_shape: [0.0, 0.0, 0.0, 1.0],
            half_extents_extinction: [10.0, 20.0, 10.0, 0.01],
            inverse_rotation: [0.0, 0.0, 0.0, 1.0],
            albedo_edge: [0.9, 0.9, 0.9, 0.4],
            emission_temperature: [0.0; 4],
            profile_params: [FOG_VOLUME_PROFILE_SMOKE, 0.0, 0.0, 0.0],
        };
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        let grid = cluster_frame(
            &[volume],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );

        assert_eq!(upload.count[0], 1);
        assert_eq!(grid.grid, [-160.0, -160.0, -160.0, 0.05]);
        let center = FOG_VOLUME_CLUSTER_DIM / 2;
        let center_cluster = center
            + center * FOG_VOLUME_CLUSTER_DIM
            + center * FOG_VOLUME_CLUSTER_DIM * FOG_VOLUME_CLUSTER_DIM;
        assert_eq!(entries[center_cluster].count, 1);
        assert_eq!(indices[entries[center_cluster].offset as usize], 0);
    }

    #[test]
    fn volume_outside_cluster_cube_produces_no_references() {
        let volume = GpuFogVolume {
            center_shape: [10_000.0, 0.0, 0.0, 1.0],
            half_extents_extinction: [1.0, 1.0, 1.0, 0.01],
            inverse_rotation: [0.0, 0.0, 0.0, 1.0],
            albedo_edge: [0.9, 0.9, 0.9, 0.4],
            emission_temperature: [0.0; 4],
            profile_params: [FOG_VOLUME_PROFILE_HOMOGENEOUS, 0.0, 0.0, 0.0],
        };
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        cluster_frame(
            &[volume],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert!(entries.iter().all(|entry| entry.count == 0));
    }

    /// Test harness: the fixed camera-at-origin, 160-unit grid every cluster
    /// test uses, with the portal sweep on (a sealed, sunlit interior) and
    /// fresh reference scratch.
    fn cluster_frame(
        volumes: &[GpuFogVolume],
        sun_direction: [f32; 3],
        upload: &mut GpuFogVolumeUpload,
        entries: &mut [GpuFogClusterEntry; FOG_VOLUME_CLUSTER_COUNT],
        indices: &mut [u32],
        occupancy: &mut [u32; FOG_VOLUME_CLUSTER_COUNT],
    ) -> FogClusterBuild {
        build_fog_volume_clusters(
            volumes,
            [0.0; 3],
            160.0,
            sun_direction,
            true,
            upload,
            entries,
            indices,
            &mut Vec::new(),
            occupancy,
        )
    }

    fn smoke_at(center: [f32; 3], half_extent: f32) -> GpuFogVolume {
        GpuFogVolume {
            center_shape: [center[0], center[1], center[2], 1.0],
            half_extents_extinction: [half_extent, half_extent, half_extent, 0.01],
            inverse_rotation: [0.0, 0.0, 0.0, 1.0],
            albedo_edge: [0.9, 0.9, 0.9, 0.4],
            emission_temperature: [0.0; 4],
            profile_params: [FOG_VOLUME_PROFILE_SMOKE, 0.0, 0.0, 0.0],
        }
    }

    #[test]
    fn empty_apertures_keep_portal_references_without_consuming_density_slots() {
        let shaft = GpuFogVolume {
            center_shape: [0.0, 0.0, 0.0, 3.0],
            half_extents_extinction: [10.0, 10.0, 2.0, 0.0],
            inverse_rotation: Quat::IDENTITY.to_array(),
            profile_params: [FOG_VOLUME_PROFILE_LIGHT_SHAFT, 0.0, 0.0, 0.0],
            ..GpuFogVolume::default()
        };
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        cluster_frame(
            &[shaft],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert!(entries.iter().all(|e| e.count == 0));
        assert!(entries.iter().any(|e| e.portal_count > 0));

        let mut volumes = vec![shaft; MAX_FOG_VOLUMES_PER_CLUSTER + 1];
        let smoke_index = volumes.len() as u32;
        volumes.push(smoke_at([0.0; 3], 5.0));
        cluster_frame(
            &volumes,
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert!(entries.iter().any(|e| e.count == 1));
        for entry in entries.iter().filter(|e| e.count > 0) {
            assert_eq!(entry.count, 1);
            assert_eq!(indices[entry.offset as usize], smoke_index);
        }

        // Even extremely thin authored medium still scatters and must not
        // disappear just because it shares its profile with a pure aperture.
        let mut thin = shaft;
        thin.half_extents_extinction[3] = 1.0e-9;
        cluster_frame(
            &[thin],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert!(entries.iter().any(|e| e.count > 0));
        assert!(entries.iter().any(|e| e.portal_count > 0));
    }

    #[test]
    fn cluster_upload_range_excludes_untouched_prefix_and_clears_old_counts() {
        let volume = smoke_at([10.0, 10.0, 70.0], 5.0);
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        let build = cluster_frame(&[volume], [0.0; 3], &mut upload, &mut entries, &mut indices, &mut occupancy);
        assert!(build.cluster_lo > 0);
        assert!(build.cluster_lo < build.cluster_hi);
        for (index, entry) in entries.iter().enumerate() {
            if entry.count > 0 || entry.portal_count > 0 {
                assert!((build.cluster_lo..build.cluster_hi).contains(&index));
            }
        }
        let empty = (FOG_VOLUME_CLUSTER_COUNT, 0);
        let current = (build.cluster_lo, build.cluster_hi);
        assert_eq!(fog_cluster_write_range(current, empty), current);
        assert_eq!(fog_cluster_write_range(empty, current), current);
        assert_eq!(fog_cluster_write_range(current, (0, FOG_VOLUME_CLUSTER_COUNT)),
            (0, FOG_VOLUME_CLUSTER_COUNT));
        assert_eq!(fog_cluster_write_range((100, 120), (300, 350)), (100, 350));
    }

    #[allow(clippy::assertions_on_constants)] // the transport dt sentinels are pinned relationships, not runtime checks
    #[test]
    fn transport_empty_slots_require_submitted_clears_and_rearm_for_new_sources() {
        let mut fields = TransportFieldState::default();
        assert!(!fields.prepare(0, false));
        // Abandoned recording must not establish an empty-field proof.
        assert!(!fields.prepare(0, false));
        fields.submitted();
        assert!(fields.prepare(0, false));
        assert!(!fields.prepare(1, false));
        fields.submitted();
        assert!(fields.prepare(1, false));
        // Paused-but-active transport must retain its history, not skip it.
        assert!(!fields.prepare(0, true));
        fields.submitted();
        assert!(!fields.prepare(1, false));
        fields.submitted();
        assert!(!fields.prepare(0, false));
        fields.submitted();
        assert!(fields.prepare(0, false));
        assert!(fields.prepare(1, false));
        assert!(TRANSPORT_KNOWN_EMPTY_DT < TRANSPORT_EXPIRED_DT);
    }

    #[allow(clippy::assertions_on_constants)] // the transport dt sentinels are pinned relationships, not runtime checks
    #[test]
    fn known_empty_transport_skips_history_stores_and_source_sampling() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        let main = shader.split_once("void main()").unwrap().1;
        let guarded = main.split_once("if (!transportKnownEmpty) {").unwrap().1
            .split_once("// View direction").unwrap().0;
        for operation in ["transportCombustion(", "imageStore(combustionState",
            "combustionDynamics,", "imageStore(combustionOptical"] {
            assert!(guarded.contains(operation), "missing empty-field gate: {operation}");
        }
        let active_only = main.split_once("if (!transportExpired) {").unwrap().1
            .split_once("local_medium.extinction +=").unwrap().0;
        assert!(active_only.contains("accumulateCombustionLightMoment("));
        assert!(active_only.contains("flameSourceSampleRatio("));
    }

    #[test]
    fn distant_transport_emitters_do_not_arm_grid_simulation() {
        let mut flame = smoke_at([10_000.0, 0.0, 0.0], 10.0);
        flame.profile_params[0] = FOG_VOLUME_PROFILE_FLAME;
        let mut filtered = Vec::new();
        filter_fog_volumes_for_grid(&[flame], [0.0; 3], 100.0, [0.0, 1.0, 0.0], false, &mut filtered);
        assert!(filtered.is_empty());
        assert!(!combustion_transport_active(&filtered, 50.0, f32::NEG_INFINITY));
        // Moving the grid to the same source admits it without changing its data.
        filter_fog_volumes_for_grid(&[flame], [10_000.0, 0.0, 0.0], 100.0, [0.0, 1.0, 0.0], false, &mut filtered);
        assert!(combustion_transport_active(&filtered, 50.0, f32::NEG_INFINITY));
        let pointer = filtered.as_ptr();
        filter_fog_volumes_for_grid(&[], [0.0; 3], 100.0, [0.0, 1.0, 0.0], false, &mut filtered);
        assert!(filtered.is_empty());
        assert_eq!(filtered.as_ptr(), pointer);
        // Culling a source does not erase the existing transported plume's linger.
        assert!(combustion_transport_active(&filtered, 50.0, 60.0));
    }

    #[test]
    fn volume_grid_filter_keeps_intersecting_extents_and_remote_sun_apertures() {
        let large = smoke_at([150.0, 0.0, 0.0], 60.0);
        let mut portal = smoke_at([0.0, 200.0, 0.0], 5.0);
        portal.center_shape[3] = FOG_VOLUME_SHAPE_BOX as f32;
        portal.profile_params = [FOG_VOLUME_PROFILE_LIGHT_SHAFT, 0.0, 0.0, 1.0];
        let distant = smoke_at([500.0, 0.0, 0.0], 5.0);
        let invalid = smoke_at([f32::NAN, 0.0, 0.0], 5.0);
        let mut filtered = Vec::new();
        filter_fog_volumes_for_grid(&[large, portal, distant, invalid], [0.0; 3], 100.0,
            [0.0, 1.0, 0.0], true, &mut filtered);
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].center_shape, large.center_shape);
        assert_eq!(filtered[1].center_shape, portal.center_shape);
        // An aperture only needs remote retention when its sun sweep is used.
        filter_fog_volumes_for_grid(&[portal], [0.0; 3], 100.0, [0.0, 1.0, 0.0], false, &mut filtered);
        assert!(filtered.is_empty());
        filter_fog_volumes_for_grid(&[portal], [0.0; 3], 100.0, [0.0, -1.0, 0.0], true, &mut filtered);
        assert!(filtered.is_empty());
    }

    /// #4792 — the index list is packed densely: its live length equals the
    /// admitted references, not `cluster_hi × FOG_CLUSTER_INDEX_STRIDE`. The
    /// fixed 192-slot segments made one fog volume at the camera upload
    /// ~1.7 MB of indices per frame; it must now cost a handful of u32s.
    #[test]
    fn camera_cluster_volume_uploads_only_its_live_indices() {
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        // Half-extent 5 inside one 20-unit cell centred on the camera.
        let build = cluster_frame(
            &[smoke_at([5.0, 5.0, 5.0], 4.0)],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        let live: usize = entries
            .iter()
            .map(|e| (e.count + e.portal_count) as usize)
            .sum();
        assert_eq!(live, 1, "one small volume lands in exactly one cluster");
        assert_eq!(build.index_len, live);
        let index_bytes = build.index_len * std::mem::size_of::<u32>();
        assert!(
            index_bytes <= 64,
            "a single camera-cluster volume must upload a few index bytes, not \
             cluster_hi × stride ({} B before #4792); got {index_bytes} B",
            build.cluster_hi * FOG_CLUSTER_INDEX_STRIDE * std::mem::size_of::<u32>()
        );
    }

    /// #4792 — segments tile `indices[..index_len]` exactly, in cluster order
    /// with no gaps or overlaps, and each volume keeps its admission order
    /// within a cluster (overflow keeps the nearest volumes).
    #[test]
    fn packed_segments_tile_the_live_index_prefix_in_admission_order() {
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        let volumes = [
            smoke_at([0.0, 0.0, 0.0], 30.0),
            smoke_at([10.0, 0.0, 0.0], 30.0),
            smoke_at([-60.0, 20.0, 40.0], 15.0),
        ];
        let build = cluster_frame(
            &volumes,
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        let mut cursor = 0u32;
        for entry in &entries[..build.cluster_hi] {
            if entry.count == 0 && entry.portal_count == 0 {
                continue;
            }
            assert_eq!(
                entry.offset, cursor,
                "density segment must start at the cursor"
            );
            let density = &indices[entry.offset as usize..(entry.offset + entry.count) as usize];
            assert!(
                density.windows(2).all(|pair| pair[0] < pair[1]),
                "admission order (volume order) must survive packing: {density:?}"
            );
            cursor += entry.count;
            assert_eq!(entry.portal_offset, cursor);
            cursor += entry.portal_count;
        }
        assert_eq!(cursor as usize, build.index_len);
    }

    /// #3133 / #2242 — a buffer reused across frames still clears counts
    /// and repacks: a cluster whose volume is gone reports `count == 0` (so
    /// it is never read), and the next frame's list starts at offset 0.
    #[test]
    fn stale_counts_clear_and_offsets_repack_across_frames() {
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        let center = FOG_VOLUME_CLUSTER_DIM / 2;
        let center_cluster = center
            + center * FOG_VOLUME_CLUSTER_DIM
            + center * FOG_VOLUME_CLUSTER_DIM * FOG_VOLUME_CLUSTER_DIM;

        cluster_frame(
            &[
                smoke_at([-100.0, -100.0, -100.0], 30.0),
                smoke_at([5.0, 5.0, 5.0], 4.0),
            ],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert_eq!(entries[center_cluster].count, 1);
        assert!(
            entries[center_cluster].offset > 0,
            "packed after the far volume's clusters"
        );

        let build = cluster_frame(
            &[smoke_at([5.0, 5.0, 5.0], 4.0)],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert_eq!(entries[center_cluster].count, 1);
        assert_eq!(
            entries[center_cluster].offset, 0,
            "the only live segment starts the list"
        );
        assert_eq!(build.index_len, 1);

        cluster_frame(
            &[],
            [0.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        assert!(
            entries.iter().all(|e| e.count == 0 && e.portal_count == 0),
            "a cluster's list must clear once its volume is gone"
        );
    }

    /// #4792 — the sun-swept portal lists are built only when the inject
    /// shader can read them (sealed interior, radiating sun); otherwise a
    /// LightShaft cone contributes no portal references at all.
    #[test]
    fn portal_sweep_off_builds_no_portal_references() {
        let shaft = GpuFogVolume {
            center_shape: [0.0, 0.0, 0.0, 3.0],
            half_extents_extinction: [10.0, 10.0, 2.0, 0.01],
            inverse_rotation: Quat::IDENTITY.to_array(),
            profile_params: [FOG_VOLUME_PROFILE_LIGHT_SHAFT, 0.0, 0.0, 0.0],
            ..GpuFogVolume::default()
        };
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        let swept = cluster_frame(
            &[shaft],
            [1.0, 1.0, 0.0],
            &mut upload,
            &mut entries,
            &mut indices,
        &mut occupancy,
        );
        let swept_portals: u32 = entries.iter().map(|e| e.portal_count).sum();
        assert!(swept_portals > 0, "fixture must exercise the sweep");

        let gated = build_fog_volume_clusters(
            &[shaft],
            [0.0; 3],
            160.0,
            [1.0, 1.0, 0.0],
            false,
            &mut upload,
            &mut entries,
            &mut indices,
            &mut Vec::new(),
            &mut occupancy,
        );
        assert!(entries.iter().all(|e| e.portal_count == 0));
        assert!(gated.index_len < swept.index_len);
    }

    /// #3117 — `docs/engine/memory-budget.md` is the authoritative VRAM source
    /// (`/audit-performance` Dimension 3 forbids re-deriving ceilings from
    /// anywhere else), and it sat at the pre-Session-62 two-volume figure while
    /// the froxel grid grew along two axes: `froxel_xy_divisor` 8 → 4 and the
    /// per-slot volume set 2 → 6. The ledger row understated the grid ~24x, and
    /// the doc's own detail section disagreed with its ledger by a further ~9x.
    ///
    /// The code already knew the right number — the boot log prints it. This
    /// pins the doc to the same constants so they cannot drift apart silently.
    #[test]
    fn froxel_grid_cost_matches_the_memory_budget_doc() {
        const DOC: &str = include_str!("../../../../docs/engine/memory-budget.md");

        // The six volume vectors this cost is derived from must still exist.
        let src = crate::source_scan::production_text(include_str!("volumetrics.rs"));
        let volume_fields = [
            "lighting_volumes: Vec<FroxelSlot>",
            "integrated_volumes: Vec<FroxelSlot>",
            "emission_history_volumes: Vec<FroxelSlot>",
            "combustion_state_volumes: Vec<FroxelSlot>",
            "combustion_dynamics_volumes: Vec<FroxelSlot>",
            "combustion_optical_volumes: Vec<FroxelSlot>",
        ];
        assert_eq!(
            volume_fields.len(),
            FROXEL_VOLUMES_PER_SLOT,
            "FROXEL_VOLUMES_PER_SLOT disagrees with the list this test checks"
        );
        for field in volume_fields {
            assert!(
                src.contains(field),
                "`{field}` is gone — the per-slot volume set changed, so \
                 FROXEL_BYTES_PER_SLOT ({FROXEL_BYTES_PER_SLOT}) and the \
                 memory-budget ledger both need re-deriving (#3117)"
            );
        }
        // 5 x RGBA16F (8 B) + 1 x R32F (4 B).
        assert_eq!(FROXEL_BYTES_PER_SLOT, 5 * 8 + 4);

        // The doc must state the same per-slot cost and volume count.
        assert!(
            DOC.contains(&format!("{FROXEL_BYTES_PER_SLOT} B/froxel/slot")),
            "memory-budget.md does not state `{FROXEL_BYTES_PER_SLOT} B/froxel/slot` \
             — the froxel cost changed and the ledger was not updated (#3117)"
        );
        assert!(
            DOC.contains(&format!("{FROXEL_VOLUMES_PER_SLOT} volumes")),
            "memory-budget.md does not state `{FROXEL_VOLUMES_PER_SLOT} volumes` (#3117)"
        );
        // The exact stale strings this issue was filed for must not come back.
        assert!(
            !DOC.contains("(2 volumes, 2 FIF)"),
            "memory-budget.md's ledger row is back to the pre-Session-62 \
             two-volume figure (#3117)"
        );

        // And the headline totals must match the formula, so a divisor change
        // cannot leave the table behind. Decimal MB, as the doc uses.
        // Read the divisor from the config rather than hardcoding it, so a
        // future retune fails on the DOC assertions below — which is the point
        // — instead of on stale arithmetic here.
        let config = crate::vulkan::upscaling::VolumetricsConfig::default();
        let total_mb = |w: u64, h: u64| -> f64 {
            let d = config.froxel_xy_divisor as u64;
            let (fx, fy) = (w.div_ceil(d), h.div_ceil(d));
            (fx * fy
                * config.froxel_z_slices as u64
                * FROXEL_BYTES_PER_SLOT
                * MAX_FRAMES_IN_FLIGHT as u64) as f64
                / 1.0e6
        };
        assert!(
            (total_mb(1920, 1080) - 182.5).abs() < 1.0,
            "1080p native: {} MB",
            total_mb(1920, 1080)
        );
        assert!(
            (total_mb(3840, 2160) - 729.9).abs() < 1.0,
            "4K native: {} MB",
            total_mb(3840, 2160)
        );
        assert!(
            DOC.contains("~183 MB") && DOC.contains("~730 MB"),
            "memory-budget.md's volumetrics totals no longer match the formula \
             at the shipped froxel_xy_divisor of {} (#3117)",
            config.froxel_xy_divisor
        );
    }
}

// Shader workgroup drift tests moved to shader_constants::tests after #1038
// folded all shared constants into the build.rs codegen path. The canonical
// checks are now:
//   shader_constants::tests::affected_shaders_include_constants_header
//   shader_constants::tests::generated_header_contains_all_defines

/// #4784 — the coarse transport-occupancy mask. The CPU half seeds exactly
/// the clusters transported-source volumes span; the GPU half (gate + marks)
/// is pinned by `transport_occupancy_gate_is_wired_into_the_inject_pass`.
#[cfg(test)]
mod transport_occupancy_tests {
    use super::*;

    fn volume_at(center: [f32; 3], half_extent: f32, profile: f32) -> GpuFogVolume {
        GpuFogVolume {
            center_shape: [center[0], center[1], center[2], 1.0],
            half_extents_extinction: [half_extent, half_extent, half_extent, 0.01],
            inverse_rotation: [0.0, 0.0, 0.0, 1.0],
            albedo_edge: [0.9, 0.9, 0.9, 0.4],
            emission_temperature: [0.0; 4],
            profile_params: [profile, 0.0, 0.0, 0.0],
        }
    }

    fn build_marks(volumes: &[GpuFogVolume]) -> Box<[u32; FOG_VOLUME_CLUSTER_COUNT]> {
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        build_marks_into(&mut occupancy, volumes);
        occupancy
    }

    /// #5216 — the shared-buffer form. Production hands
    /// `build_fog_volume_clusters` the persistent `fog_cluster_occupancy`
    /// slice, so a build that forgot to reset would inherit whatever the
    /// previous call left in it; every test that cares must go through THIS
    /// helper, not allocate a fresh zeroed mask per call (a fresh zeroed
    /// buffer makes the reset unpinnable — it passes with the `fill(0)`
    /// deleted).
    fn build_marks_into(
        occupancy: &mut [u32; FOG_VOLUME_CLUSTER_COUNT],
        volumes: &[GpuFogVolume],
    ) {
        let mut upload = GpuFogVolumeUpload::default();
        let mut entries = fog_cluster_entries();
        let mut indices = vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice();
        let mut refs = Vec::new();
        build_fog_volume_clusters(
            volumes,
            [0.0; 3],
            160.0,
            [0.0, 1.0, 0.0],
            false,
            &mut upload,
            &mut entries,
            &mut indices,
            &mut refs,
            occupancy,
        );
    }

    /// Transported profiles (flame, smoke, explosions) seed their clusters;
    /// homogeneous dust and light shafts — the analytic, never-transported
    /// profiles — must not, or the mask degrades to "everywhere a fog
    /// volume exists" and the gate saves nothing.
    #[test]
    fn transported_sources_seed_the_occupancy_mask() {
        let marks = build_marks(&[
            volume_at([10.0, 10.0, 70.0], 5.0, FOG_VOLUME_PROFILE_FLAME),
            volume_at([-60.0, 0.0, 0.0], 20.0, FOG_VOLUME_PROFILE_HOMOGENEOUS),
            volume_at([40.0, 0.0, -40.0], 10.0, FOG_VOLUME_PROFILE_LIGHT_SHAFT),
        ]);
        assert!(
            marks.iter().any(|&bit| bit != 0),
            "the flame volume must seed its clusters"
        );
        let marked: Vec<usize> = marks
            .iter()
            .enumerate()
            .filter(|&(_, &bit)| bit != 0)
            .map(|(index, _)| index)
            .collect();
        // Grid: 160 m half-extent, 20 m cells, min corner (-160, -160, -160).
        // The flame spans x∈[5,15] → cell 8, y same, z∈[65,75] → cell 11.
        for &index in &marked {
            let (x, y, z) = (
                index % FOG_VOLUME_CLUSTER_DIM,
                (index / FOG_VOLUME_CLUSTER_DIM) % FOG_VOLUME_CLUSTER_DIM,
                index / (FOG_VOLUME_CLUSTER_DIM * FOG_VOLUME_CLUSTER_DIM),
            );
            let within_flame = (7..=8).contains(&x) && (7..=8).contains(&y) && (11..=12).contains(&z);
            assert!(
                within_flame,
                "a mark appeared outside the flame's AABB at cell ({x},{y},{z}) — \
                 the analytic volumes must not seed transport occupancy (#4784)"
            );
        }
    }

    /// A fresh build must not inherit the previous frame's marks: the mask
    /// is rewritten every frame (zero + seed), with GPU marks accumulating
    /// only on top of the current frame's copy. ONE buffer across both
    /// builds — the engine's mask is a persistent slot slice, so a deleted
    /// `occupancy.fill(0)` leaves build 1's marks in it and fails here
    /// (#5216: a fresh zeroed allocation per build cannot see that).
    #[test]
    fn occupancy_marks_reset_between_builds() {
        let mut occupancy = Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]);
        build_marks_into(
            &mut occupancy,
            &[volume_at([10.0, 10.0, 70.0], 5.0, FOG_VOLUME_PROFILE_FLAME)],
        );
        assert!(
            occupancy.iter().any(|&bit| bit != 0),
            "build 1 must seed marks — otherwise this test asserts nothing"
        );

        // Same buffer, flame at a disjoint spot: every surviving mark must
        // sit in build 2's cells (x/y 3..=6 with a one-cell slop), so any
        // mark inherited from build 1 (x/y 7..=8) fails. Same z band on
        // purpose — only x/y has to disambiguate the two builds.
        build_marks_into(
            &mut occupancy,
            &[volume_at([-60.0, -60.0, 70.0], 5.0, FOG_VOLUME_PROFILE_FLAME)],
        );
        let marked: Vec<usize> = occupancy
            .iter()
            .enumerate()
            .filter(|&(_, &bit)| bit != 0)
            .map(|(index, _)| index)
            .collect();
        assert!(
            !marked.is_empty(),
            "build 2 must seed marks — otherwise this test asserts nothing"
        );
        for &index in &marked {
            let (x, y, _z) = (
                index % FOG_VOLUME_CLUSTER_DIM,
                (index / FOG_VOLUME_CLUSTER_DIM) % FOG_VOLUME_CLUSTER_DIM,
                index / (FOG_VOLUME_CLUSTER_DIM * FOG_VOLUME_CLUSTER_DIM),
            );
            assert!(
                (3..=6).contains(&x) && (3..=6).contains(&y),
                "a mark survived at cell ({x},{y}) outside build 2's span — the \
                 second build inherited the first build's marks, i.e. \
                 `build_fog_volume_clusters` no longer resets the occupancy \
                 mask (#5216)"
            );
        }
    }

    /// #5216 — the empty-volume arm never calls `build_fog_volume_clusters`;
    /// it zeroes the mask directly in `dispatch` (an interior frame uploads
    /// an all-zero mask so no stale CPU seed survives), and only a
    /// production-text scan can see it. Anchored on the empty branch's own
    /// opening so the needle cannot match the build-armed `fill(0)`.
    #[test]
    fn the_dispatch_empty_branch_resets_the_occupancy_mask() {
        let src = crate::source_scan::production_text(include_str!("volumetrics.rs"));
        let branch = src
            .split_once("frame_params.local_volume_grid = if fog_volumes.is_empty() {")
            .expect("dispatch's empty-volume branch")
            .1
            .split_once("} else {")
            .expect("the empty arm closes before the cluster build")
            .0;
        assert!(
            branch.contains("self.fog_cluster_occupancy.fill(0);"),
            "the empty-volume arm must reset `fog_cluster_occupancy` — a frame \
             with no volumes would otherwise upload the last placement's CPU \
             seed marks and keep stale transport alive (#4784, #5216)"
        );
    }

    /// The GPU half: the inject pass must gate the RK2 transport block on
    /// the dilated previous-frame mask and mark this frame's mask wherever
    /// the state it writes carries combustion. Source-scan rather than
    /// SPIR-V-disassembly: the surrounding contracts
    /// (`combustion_profiles_feed_one_canonical_transported_contract`)
    /// already pin this shader's text shape the same way.
    #[test]
    fn transport_occupancy_gate_is_wired_into_the_inject_pass() {
        let shader = crate::source_scan::volumetrics_inject_glsl();
        for contract in [
            "layout(std430, set = 0, binding = 24) buffer CombustionOccupancyOut",
            "layout(std430, set = 0, binding = 25) readonly buffer CombustionOccupancyIn",
            "bool combustionNeighborhoodOccupied(uint clusterIndex)",
            "bool transportOccupied = simulationDt > 0.0",
            "if (hadHistory && dt > 0.0 && transportOccupied) {",
            "atomicOr(combustionOccupancyOut[clusterIndex], 1u);",
        ] {
            assert!(
                shader.contains(contract),
                "the transport occupancy gate lost its wiring: {contract} (#4784)"
            );
        }
        // The mark must sit after the field writes it samples, inside the
        // transport-armed branch — not before the state exists.
        let mark = shader
            .find("atomicOr(combustionOccupancyOut[clusterIndex], 1u);")
            .expect("occupancy mark");
        let store = shader
            .find("imageStore(combustionOptical, coord, combustion_optical);")
            .expect("optical store");
        assert!(
            store < mark,
            "the occupancy mark must follow the field writes it classifies (#4784)"
        );
        // And the gate must actually guard the RK2 block, not sit on a dead
        // branch: `transportCombustion` receives the flag. No fallback
        // needle (#5216) — the parameter declaration `bool transportOccupied,`
        // in `transportCombustion`'s signature also matches a bare
        // `"transportOccupied,"` search, so the old `.or_else` let a call
        // site regressed to `true` stay green. The call-site argument pair
        // (`transportOccupied,` then `chemistry,`) is indented sixteen
        // spaces (inside the local-grid `else`); the declaration, four — matching the pair pins the CALL.
        let arg = ["\n                transportOccupied,\n                chemistry,"].concat();
        assert!(
            shader.contains(&arg),
            "`transportCombustion` must receive the occupancy gate at its call \
             site — passing a literal `true` (or dropping the argument) \
             silently undoes the #4784 transport skip (#5216)"
        );
    }
}

/// #5208 — the per-slot host-visible buffer sub-table in
/// `memory-budget.md` §Volumetrics must state what the code allocates.
///
/// The rows were absent until the 2026-10-03 audit: the section ledgers
/// the six froxel volumes and the noise pair but none of the fixed-size
/// host-visible SSBOs (~6.27 MiB across both slots, mostly the
/// BAR-eligible 3 MiB/slot cluster-index lists — the pressure class
/// #4889 degraded around). Same shape as the SKYAL/EXAL ledger pin in
/// `groundcover.rs`: figures held to a size helper the allocation code
/// shares, so a cap change fails here instead of silently rotting the
/// doc.
#[cfg(test)]
mod memory_budget_ledger_tests {
    fn grouped(n: u64) -> String {
        let digits = n.to_string();
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(c);
        }
        out
    }

    #[test]
    fn volumetrics_host_buffer_ledger_matches_the_code() {
        let doc = include_str!("../../../../docs/engine/memory-budget.md");
        let section = doc
            .split_once("### Volumetrics (M55)")
            .expect("memory-budget.md must keep its Volumetrics section")
            .1;
        let section = &section[..section.find("\n## ").unwrap_or(section.len())];
        let total = super::volumetrics_host_buffer_bytes();
        let per_slot = total / super::MAX_FRAMES_IN_FLIGHT as u64;
        let row = section
            .lines()
            .find(|line| line.starts_with("| **Total** (`volumetrics_host_buffer_bytes`) |"))
            .unwrap_or_else(|| panic!("no host-buffer total row in the Volumetrics ledger"));
        assert!(
            row.contains(&format!("**{} B**", grouped(per_slot)))
                && row.contains(&format!("**{} B**", grouped(total))),
            "memory-budget.md states a stale host-buffer total for Volumetrics; \
             the code allocates {}/{} B (per slot/total): {row}",
            grouped(per_slot),
            grouped(total)
        );
        // The named rows must all be present too — a missing row is the
        // original finding, not just a stale number.
        for buffer in [
            "fog_cluster_index_buffers",
            "fog_cluster_buffers",
            "fog_volume_buffers",
            "combustion_occupancy_buffers",
            "combustion_light_moment_buffers",
            "param_buffers",
            "integration_param_buffers",
        ] {
            assert!(
                section.contains(&format!("`{buffer}`")),
                "the Volumetrics host-buffer table lost its `{buffer}` row (#5208)"
            );
        }
    }

    /// VLM-INT-007 / #6727 — the interior shaft dust is earned only by a ray PROVEN to pass through an
    /// authored aperture, rides the SUN term alone, and is the one place the shaft gain is applied.
    #[test]
    fn interior_shaft_dust_is_earned_by_an_aperture_and_rides_the_sun_term_only() {
        let shader = include_str!("../../shaders/volumetrics_inject.comp");
        assert!(shader.contains("viaAuthoredAperture = visibility > 0.5;"), "the opaque-hit aperture arm");
        assert!(shader.contains("viaAuthoredAperture = authoredAperture;"), "the clear-ray aperture arm");
        // The declaration plus exactly the two aperture arms: open sky, glass and the rim probes never earn it.
        assert_eq!(shader.matches("viaAuthoredAperture = ").count(), 3);
        assert!(shader.contains(
            "INTERIOR_SHAFT_DUST_ALBEDO * INTERIOR_SHAFT_DUST_PER_METER / WORLD_UNITS_PER_METER"
        ));
        // The local-light term keeps the plain coefficient: the dust is the sun shaft's, not the room's.
        assert!(shader.contains("inscatter += (global_scattering_coef * localPhase"));
        assert_eq!(shader.matches("interiorShaftDust").count(), 2, "declared once, used once in the sun term");
    }
}
