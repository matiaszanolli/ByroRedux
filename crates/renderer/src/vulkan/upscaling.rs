//! Runtime upscaler selection and the render/output extent contract.
//!
//! This module is the single source of truth for preset sizing and the temporal
//! input contract so extent, jitter, and motion-vector conversion math cannot
//! drift from the SDK dispatch boundary.

use ash::vk;
use byroredux_core::settings::builtin::TEXTURE_ANISOTROPIC_LEVEL_DEFAULT;
use byroredux_fsr3_sys::{self as fsr3, QualityMode};
use std::fmt;
use std::str::FromStr;

/// FSR 3.1 upscaler quality preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsrQuality {
    NativeAa,
    Quality,
    Balanced,
    Performance,
}

impl FsrQuality {
    fn sdk_mode(self) -> QualityMode {
        match self {
            Self::NativeAa => QualityMode::NativeAa,
            Self::Quality => QualityMode::Quality,
            Self::Balanced => QualityMode::Balanced,
            Self::Performance => QualityMode::Performance,
        }
    }
}

impl fmt::Display for FsrQuality {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NativeAa => "native-aa",
            Self::Quality => "quality",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        })
    }
}

impl FromStr for FsrQuality {
    type Err = ParseRendererOptionError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "native-aa" => Ok(Self::NativeAa),
            "quality" => Ok(Self::Quality),
            "balanced" => Ok(Self::Balanced),
            "performance" => Ok(Self::Performance),
            _ => Err(ParseRendererOptionError::FsrQuality(value.to_owned())),
        }
    }
}

/// Temporal reconstruction path selected for the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpscalerMode {
    /// Native-resolution TAA path. `VulkanContext::new` promotes to this
    /// mode automatically (via `set_upscaler_mode`) when the FSR context
    /// fails to construct at startup — see #2480 / REN-D23-2026-08-07-01.
    /// A LATER dispatch failure (mid-session, after FSR was constructed
    /// successfully) does NOT trigger this promotion: `FrameUpscaler`
    /// just latches `dispatch_failure` and degrades to a native blit at
    /// the still-reduced FSR render extent for the rest of the session —
    /// that path fires mid-frame and re-evaluating the mode there is
    /// unsolved (see the frame_upscaler.rs doc on `dispatch_failure`).
    Taa,
    /// FSR 3.1 upscaler-only path. Frame generation is not represented here.
    Fsr3(FsrQuality),
}

impl Default for UpscalerMode {
    /// FSR 3.1 Quality, matching what the CLI selects when `--upscaler` is
    /// absent. The two must agree: a `Default` that differs from the CLI
    /// default is a footgun, since the only thing distinguishing them is
    /// which construction path a caller happened to take.
    ///
    /// Chosen in execution phase 7 of the FSR plan on the benchmark matrix —
    /// +40% to +68% net frame recovery across every measured game scene at
    /// SSIM 0.955 (Cornell) / 0.990 (FO4 Dugout) against the native TAA
    /// render. See `docs/engine/fsr3-upscaler-integration-plan.md`.
    fn default() -> Self {
        Self::Fsr3(FsrQuality::Quality)
    }
}

impl fmt::Display for UpscalerMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Taa => formatter.write_str("taa"),
            Self::Fsr3(quality) => write!(formatter, "fsr3/{quality}"),
        }
    }
}

/// Resolution and reach knobs for the procedural volumetric-fog grid.
///
/// All three values are integers so the process-wide renderer config remains
/// `Eq` and can still be compared cheaply by settings/telemetry code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumetricsConfig {
    /// One froxel column per N render-resolution pixels in X and Y.
    pub froxel_xy_divisor: u32,
    /// Number of depth slices in the view-aligned volume.
    pub froxel_z_slices: u32,
    /// Froxel-grid far plane in physical metres.
    pub grid_far_meters: u32,
}

impl Default for VolumetricsConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl VolumetricsConfig {
    /// The canonical default, as a `const` (rather than only reachable
    /// through `Default::default()`) so `grid_far_meters` has exactly one
    /// literal in the crate — `volumetrics.rs`'s `DEFAULT_GRID_FAR_METERS`
    /// derives from this field instead of repeating `128.0` (#3611 /
    /// D16-05: three independently-typed copies of the same default had
    /// no pin between them).
    pub const DEFAULT: Self = Self {
        // One froxel column per 8 render pixels. Session 62 shipped `4`
        // (`0ff7b537`) to keep compact fire from collapsing into a single
        // blocky ray column — the right problem, the wrong lever: density
        // is the most expensive possible fix for it, costing 4x VRAM and
        // 4x the inject dispatch globally to serve a local effect.
        //
        // At six volumes and 44 B/froxel/slot across 2 frames in flight,
        // `4` put the froxel grid at 2.92 GB on a native-4K render extent
        // — ~65% of a 4.51 GB fixed floor, breaching the documented < 4 GB
        // ceiling before any content loads. `8` is 730 MB and a 2.32 GB
        // floor, leaving ~1.68 GB for vertices/textures/BLAS against a
        // ~0.97 GB typical FNV interior.
        //
        // Frostbite's own grid is 8x8; `4` was 2x denser than the
        // reference. The compact-fire case belongs in local high-density
        // volumes attached to the effect, which is also where the
        // combustion transport fields belong — once they move, this grid
        // is two volumes at 24 B/froxel and its density stops being a fire
        // question at all. Still tunable per-run via
        // `--froxel-xy-divisor` (validated 2..=32).
        froxel_xy_divisor: 8,
        froxel_z_slices: 64,
        grid_far_meters: 128,
    };

    pub fn validate(self) -> Result<Self, VolumetricsConfigError> {
        if !(2..=32).contains(&self.froxel_xy_divisor) {
            return Err(VolumetricsConfigError::XyDivisor(self.froxel_xy_divisor));
        }
        if !(16..=256).contains(&self.froxel_z_slices) {
            return Err(VolumetricsConfigError::ZSlices(self.froxel_z_slices));
        }
        if !(32..=512).contains(&self.grid_far_meters) {
            return Err(VolumetricsConfigError::FarMeters(self.grid_far_meters));
        }
        Ok(self)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum VolumetricsConfigError {
    #[error("froxel XY divisor {0} is outside the supported 2..=32 range")]
    XyDivisor(u32),
    #[error("froxel Z slice count {0} is outside the supported 16..=256 range")]
    ZSlices(u32),
    #[error("fog grid far plane {0} m is outside the supported 32..=512 m range")]
    FarMeters(u32),
}

/// Renderer options parsed once by the application and passed into Vulkan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RendererConfig {
    pub upscaler: UpscalerMode,
    pub volumetrics: VolumetricsConfig,
    /// Anisotropy of the material samplers (1 = off), from the
    /// `render.anisotropic_level` setting. Capped to the device's limit.
    pub anisotropic_level: u8,
    /// Stage 1 (RENDERING-PLAN.md) — active display transform at boot
    /// (ACES default, AgX behind `--tonemap agx`); the `tonemap` console
    /// command can flip it live afterwards.
    pub tonemap: crate::tonemap::TonemapOp,
    /// Stage 1 — start in auto-exposure mode (Frostbite EV100 metering of
    /// the post-bloom scene). Fixed exposure otherwise. On by default since
    /// 2026-09-28 (`a070baaad`); `--no-auto-exposure` opts out.
    pub auto_exposure: bool,
    /// Explicit diagnostic override for the static-BLAS residency budget.
    /// `None` derives the shipping budget from VRAM. The application only
    /// populates this through the unmistakable
    /// `--rt-test-blas-budget-bytes` correctness-test flag.
    pub rt_test_blas_budget_bytes: Option<u64>,
    /// Positive finite RT-footprint scale encoded with [`f32::to_bits`].
    /// `None` selects the measured shipping constant in `triangle.frag`.
    /// The bits keep this configuration exactly comparable without giving
    /// ordinary runtime settings a floating-point equality contract.
    pub rt_test_lod_scale_bits: Option<u32>,
    /// Enable per-fragment RT-LOD population/ray counters. Kept independent
    /// from the scale override so timing sweeps do not measure debug atomics.
    pub rt_test_lod_telemetry: bool,
    /// Fixed adaptive-ray quality tier for controlled RT measurements.
    /// `None` leaves the shipping GPU-time controller authoritative.
    pub rt_test_ray_quality_tier: Option<u32>,
    /// M-LIGHT RLT-REF-013 — offsets the frame index every RT sampler is
    /// seeded with (`GpuCamera.position.w`, the volumetrics frame), so two
    /// captures of one binary differ only in sampling and an engine-side
    /// noise floor can be measured. `0` is the shipping sequence. Camera
    /// jitter and DOF keep the raw frame counter, so geometry never moves.
    pub rt_test_seed_offset: u32,
    /// M-LIGHT RLT-REF-020 — drop TAA's sub-pixel jitter for every view, so
    /// the `final` view samples pixel centres like the raw debug views do.
    /// With the linear capture taken before TAA, `final` then carries no
    /// temporal reconstruction and no jitter (closure rung, RLT-REF-011).
    /// Honoured under `--upscaler taa`; FSR modes refuse it at parse time.
    pub rt_test_no_jitter: bool,
    /// M-LIGHT RLT-REF-009 — drop the interior dust extinction floor
    /// (`INTERIOR_DUST_EXTINCTION_PER_METER`, 0.006 m⁻¹) the volumetrics pass
    /// applies to every interior with a local emitter, so a reference rung
    /// carries no medium. Without it `final` loses ~1.8 % at 3 m against the
    /// medium-free reference and the closure rung cannot close.
    pub rt_test_no_dust_floor: bool,
    /// M-LIGHT RLT-GI-006 — disable the bounded path's per-sample luminance
    /// clamp (`GI_SAMPLE_LUMINANCE_CLAMP`), so the L4 deficit can be
    /// published with the clamp at its shipped value and without it.
    pub rt_test_no_gi_clamp: bool,
    /// M-LIGHT RLT-SHD-005 — lift ReSTIR's per-reservoir weight cap
    /// (`RESERVOIR_W_CLAMP`, `triangle.frag`), so its bias can be measured
    /// as the luminance-integral delta, clamp on against off.
    pub rt_test_no_reservoir_clamp: bool,
    /// M-LIGHT RLT-SHD-006 — override TAA's variance-clip width γ
    /// (`TAA_VARIANCE_GAMMA`, 1.5) to re-validate it against 1.0, as
    /// `f32::to_bits` so the config stays `Eq` (like `rt_test_lod_scale_bits`).
    pub rt_test_taa_gamma_bits: Option<u32>,
}

impl Default for RendererConfig {
    /// Must agree with `parse_renderer_config` on a bare command line —
    /// pinned by `cli_args::tests::renderer_config_defaults_to_fsr_quality`.
    fn default() -> Self {
        Self {
            upscaler: UpscalerMode::default(),
            volumetrics: VolumetricsConfig::default(),
            tonemap: crate::tonemap::TonemapOp::default(),
            auto_exposure: true,
            rt_test_blas_budget_bytes: None,
            rt_test_lod_scale_bits: None,
            rt_test_lod_telemetry: false,
            rt_test_ray_quality_tier: None,
            rt_test_seed_offset: 0,
            rt_test_no_jitter: false,
            rt_test_no_dust_floor: false,
            rt_test_no_gi_clamp: false,
            rt_test_no_reservoir_clamp: false,
            rt_test_taa_gamma_bits: None,
            anisotropic_level: TEXTURE_ANISOTROPIC_LEVEL_DEFAULT,
        }
    }
}

/// Scene-render and presentation extents for one swapchain generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameExtentSet {
    /// Extent used by scene/G-buffer/ReSTIR/SVGF work.
    pub render: vk::Extent2D,
    /// Extent used by the swapchain and presentation passes.
    pub output: vk::Extent2D,
}

impl FrameExtentSet {
    /// Query the canonical render dimensions for `mode` and validate them
    /// against the selected Vulkan device's 2D-image limit.
    pub fn for_output(
        output: vk::Extent2D,
        mode: UpscalerMode,
        max_image_dimension_2d: u32,
    ) -> Result<Self, FrameExtentError> {
        if output.width == 0 || output.height == 0 {
            return Err(FrameExtentError::ZeroOutput);
        }
        if max_image_dimension_2d == 0
            || output.width > max_image_dimension_2d
            || output.height > max_image_dimension_2d
        {
            return Err(FrameExtentError::DeviceLimit {
                width: output.width,
                height: output.height,
                limit: max_image_dimension_2d,
            });
        }

        let render = match mode {
            UpscalerMode::Taa => output,
            UpscalerMode::Fsr3(quality) => {
                let [width, height] =
                    fsr3::render_resolution(output.width, output.height, quality.sdk_mode())?;
                Self::checked_render_extent(width, height, max_image_dimension_2d)?
            }
        };
        if render.width == 0 || render.height == 0 {
            return Err(FrameExtentError::ZeroRender);
        }

        Ok(Self { render, output })
    }

    /// Validate an SDK-queried render extent against the device 2D-image
    /// limit — reject, never clamp (#2830).
    ///
    /// Clamping the SDK's answer with `min` would rewrite the render extent
    /// *after* the SDK produced it, so [`FsrTemporalState::new`]'s
    /// `jitter_phase_count` and the `render_size` handed to `dispatch` would
    /// describe a scale ratio the SDK never sanctioned — precisely the
    /// hand-computed-vs-queried mismatch this module's doc header exists to
    /// prevent. Unreachable through [`Self::for_output`] today (an over-limit
    /// `output` is rejected before the query, and every shipping preset
    /// returns render <= output); it is a guard for whoever raises the output
    /// ceiling or adds a supersampling preset. Split out so that guard is
    /// testable without contriving an output the earlier check would reject.
    fn checked_render_extent(
        width: u32,
        height: u32,
        max_image_dimension_2d: u32,
    ) -> Result<vk::Extent2D, FrameExtentError> {
        if width > max_image_dimension_2d || height > max_image_dimension_2d {
            return Err(FrameExtentError::RenderDeviceLimit {
                width,
                height,
                limit: max_image_dimension_2d,
            });
        }
        Ok(vk::Extent2D { width, height })
    }

    /// Recommended material-texture mip bias for the selected mode.
    ///
    /// TAA keeps the historical zero bias. FSR follows AMD's
    /// `log2(render_width / output_width) - 1` recommendation.
    pub fn material_mip_bias(self, mode: UpscalerMode) -> f32 {
        match mode {
            UpscalerMode::Taa => 0.0,
            UpscalerMode::Fsr3(_) => {
                (self.render.width as f32 / self.output.width as f32).log2() - 1.0
            }
        }
    }
}

/// One SDK-authored projection-jitter sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FsrJitterSample {
    /// SDK sample in render-resolution pixel units. This exact value is passed
    /// to the FSR dispatch.
    pub pixel: [f32; 2],
    /// Matching Vulkan projection offset. ByroRedux's projection is Y-flipped,
    /// so the SDK's positive pixel Y becomes negative NDC Y.
    pub ndc: [f32; 2],
}

/// Deterministic FSR jitter and reset state.
///
/// The complete SDK sequence is queried once for the active scale ratio. The
/// index advances only through [`Self::mark_dispatch_completed`], which the
/// renderer calls after a successfully submitted FSR frame.
/// Recording failures therefore cannot silently desynchronise projection and
/// reconstruction history.
#[derive(Debug)]
pub struct FsrTemporalState {
    samples: Vec<FsrJitterSample>,
    index: usize,
    reset_pending: bool,
}

impl FsrTemporalState {
    pub fn new(extents: FrameExtentSet) -> Result<Self, FsrTemporalError> {
        let phase_count = fsr3::jitter_phase_count(extents.render.width, extents.output.width)?;
        if phase_count <= 0 {
            return Err(FsrTemporalError::InvalidPhaseCount(phase_count));
        }
        let samples = (0..phase_count as u32)
            .map(|index| {
                let pixel = fsr3::jitter_offset(index, phase_count)?;
                Ok(FsrJitterSample {
                    pixel,
                    ndc: fsr_pixel_jitter_to_ndc(pixel, extents.render),
                })
            })
            .collect::<Result<Vec<_>, fsr3::Error>>()?;

        Ok(Self {
            samples,
            index: 0,
            reset_pending: true,
        })
    }

    pub fn current(&self) -> FsrJitterSample {
        self.samples[self.index]
    }

    pub fn phase_count(&self) -> usize {
        self.samples.len()
    }

    pub fn sequence_index(&self) -> usize {
        self.index
    }

    pub fn reset_pending(&self) -> bool {
        self.reset_pending
    }

    /// Reset both reconstruction history and the deterministic jitter phase.
    pub fn signal_reset(&mut self) {
        self.index = 0;
        self.reset_pending = true;
    }

    /// Consume one successfully submitted FSR dispatch.
    ///
    /// `delivered_reset` is the `reset` flag the frame that just submitted
    /// actually handed FSR — i.e. the value [`Self::reset_pending`]
    /// returned when `assemble_camera_and_lights` read it, plus
    /// `draw_frame`'s camera-cut override. Only a reset FSR was actually
    /// told about is cleared.
    ///
    /// #4007 — this used to clear `reset_pending` unconditionally, which
    /// made [`Self::signal_reset`] phase-dependent: a reset raised AFTER
    /// the read (both `record_post_passes` callers of
    /// `signal_temporal_discontinuity` are in that position) was wiped by
    /// this call before the next frame could see it. Today no live caller
    /// hits that — `#2519` signals only when the dispatch failed, so this
    /// is not reached, and `#3605` fires only in `UpscalerMode::Taa`,
    /// where `fsr_temporal` is `None` — but that is an accident of which
    /// states can coexist, not a property anything enforces.
    pub fn mark_dispatch_completed(&mut self, delivered_reset: bool) {
        self.index = (self.index + 1) % self.samples.len();
        if delivered_reset {
            self.reset_pending = false;
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FsrTemporalError {
    #[error("FSR jitter query failed: {0}")]
    Sdk(#[from] fsr3::Error),
    #[error("FSR returned invalid jitter phase count {0}")]
    InvalidPhaseCount(i32),
}

/// Convert the SDK's render-pixel jitter into ByroRedux's Vulkan NDC offset.
///
/// SIGN CONVENTION (#2772 / REN-D13-05): Y is negated to convert the FSR
/// SDK's render-pixel jitter axis into this engine's Vulkan clip-space NDC
/// axis. `context::draw::taa_jitter` negates its own Halton Y to match
/// this convention, so `GpuCamera.jitter.y` carries the SAME sign meaning
/// under both upscalers; `triangle.frag`'s `DBG_VIZ_FSR_TEMPORAL` debug
/// view relies on that agreement to reconstruct SDK render-pixel units
/// correctly regardless of which upscaler produced the value.
pub fn fsr_pixel_jitter_to_ndc(pixel: [f32; 2], render: vk::Extent2D) -> [f32; 2] {
    [
        2.0 * pixel[0] / render.width as f32,
        -2.0 * pixel[1] / render.height as f32,
    ]
}

/// Scale passed to FSR for the engine's `current_uv - previous_uv` motion
/// texture. FSR expects `previous_pixel - current_pixel`, hence both negative
/// render dimensions and no display-resolution/jitter-cancellation flags.
pub fn fsr_motion_vector_scale(render: vk::Extent2D) -> [f32; 2] {
    [-(render.width as f32), -(render.height as f32)]
}

/// Numerical form of the boundary conversion, used by contract tests and
/// motion debug tooling. Production dispatch passes the source texture plus
/// [`fsr_motion_vector_scale`] rather than rewriting every pixel.
pub fn engine_motion_to_fsr_pixels(motion_uv: [f32; 2], render: vk::Extent2D) -> [f32; 2] {
    let scale = fsr_motion_vector_scale(render);
    [motion_uv[0] * scale[0], motion_uv[1] * scale[1]]
}

/// Camera values required by FSR, validated at the renderer boundary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FsrCameraParameters {
    pub near: f32,
    pub far: f32,
    pub fov_y_radians: f32,
}

pub fn fsr_camera_parameters(
    near: f32,
    far: f32,
    fov_y_radians: f32,
) -> Option<FsrCameraParameters> {
    let values = [near, far, fov_y_radians];
    if values.into_iter().all(f32::is_finite)
        && near > 0.0
        && far > near
        && fov_y_radians > 0.0
        && fov_y_radians < std::f32::consts::PI
    {
        Some(FsrCameraParameters {
            near,
            far,
            fov_y_radians,
        })
    } else {
        None
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FrameExtentError {
    #[error("output extent must be non-zero")]
    ZeroOutput,
    #[error("render extent queried from FSR must be non-zero")]
    ZeroRender,
    #[error("output extent {width}x{height} exceeds device 2D-image limit {limit}")]
    DeviceLimit { width: u32, height: u32, limit: u32 },
    #[error(
        "FSR-queried render extent {width}x{height} exceeds device 2D-image limit {limit}; \
         the extent cannot be clamped without desynchronising the SDK's jitter phase count"
    )]
    RenderDeviceLimit { width: u32, height: u32, limit: u32 },
    #[error("FSR render-resolution query failed: {0}")]
    Fsr(#[from] fsr3::Error),
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseRendererOptionError {
    #[error("unknown upscaler '{0}'; expected 'taa' or 'fsr3'")]
    Upscaler(String),
    #[error("unknown FSR quality '{0}'; expected native-aa, quality, balanced, or performance")]
    FsrQuality(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_HD: vk::Extent2D = vk::Extent2D {
        width: 1920,
        height: 1080,
    };

    fn extents(mode: UpscalerMode) -> FrameExtentSet {
        FrameExtentSet::for_output(FULL_HD, mode, 16_384).unwrap()
    }

    /// The CLI's no-flag default and `UpscalerMode::default()` must not
    /// drift apart — `cli_args` relies on them agreeing.
    #[test]
    fn default_mode_is_fsr_quality() {
        assert_eq!(
            UpscalerMode::default(),
            UpscalerMode::Fsr3(FsrQuality::Quality)
        );
    }

    #[test]
    fn default_volumetrics_resolve_one_froxel_per_eight_pixels() {
        let config = VolumetricsConfig::default();
        // Frostbite's reference density. Was 4 between `0ff7b537` and this
        // change; see the `Default` impl for why it moved back.
        assert_eq!(config.froxel_xy_divisor, 8);
        assert_eq!(config.froxel_z_slices, 64);
        // The froxel grid is the single largest resolution-scaled allocation
        // in the engine, so pin what this default actually costs: 6 volumes x
        // 44 B/slot x 2 FIF = 88 B/froxel.
        let froxels_4k = (3840u64.div_ceil(config.froxel_xy_divisor as u64))
            * (2160u64.div_ceil(config.froxel_xy_divisor as u64))
            * config.froxel_z_slices as u64;
        let bytes_4k = froxels_4k * 44 * 2;
        assert!(
            (bytes_4k as f64 / 1.0e6 - 729.9).abs() < 1.0,
            "native-4K froxel residency is {} MB, not the ~730 MB this default \
             was chosen for — re-derive docs/engine/memory-budget.md",
            bytes_4k as f64 / 1.0e6
        );
    }

    #[test]
    fn taa_is_native_and_preserves_legacy_mip_bias() {
        let set = extents(UpscalerMode::Taa);
        assert_eq!(set.render, FULL_HD);
        assert_eq!(set.output, FULL_HD);
        assert_eq!(set.material_mip_bias(UpscalerMode::Taa), 0.0);
    }

    #[test]
    fn every_fsr_preset_uses_the_sdk_resolution_query() {
        let cases = [
            (FsrQuality::NativeAa, [1920, 1080]),
            (FsrQuality::Quality, [1280, 720]),
            (FsrQuality::Balanced, [1129, 635]),
            (FsrQuality::Performance, [960, 540]),
        ];
        for (quality, expected) in cases {
            let set = extents(UpscalerMode::Fsr3(quality));
            assert_eq!([set.render.width, set.render.height], expected);
            assert_eq!(set.output, FULL_HD);
        }
    }

    #[test]
    fn fsr_mip_bias_tracks_the_actual_rounded_extent() {
        let native = extents(UpscalerMode::Fsr3(FsrQuality::NativeAa));
        assert!(
            (native.material_mip_bias(UpscalerMode::Fsr3(FsrQuality::NativeAa)) + 1.0).abs() < 1e-6
        );

        let performance = extents(UpscalerMode::Fsr3(FsrQuality::Performance));
        assert!(
            (performance.material_mip_bias(UpscalerMode::Fsr3(FsrQuality::Performance)) + 2.0)
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn invalid_extents_are_rejected_before_allocation() {
        assert!(matches!(
            FrameExtentSet::for_output(vk::Extent2D::default(), UpscalerMode::Taa, 16_384),
            Err(FrameExtentError::ZeroOutput)
        ));
        assert!(matches!(
            FrameExtentSet::for_output(FULL_HD, UpscalerMode::Taa, 1024),
            Err(FrameExtentError::DeviceLimit { .. })
        ));
    }

    /// #2830 — an SDK render extent above the device 2D-image limit must be
    /// an error, not a silent `min` that leaves the jitter phase count and the
    /// dispatch `render_size` describing a ratio the SDK never returned.
    #[test]
    fn an_over_limit_render_extent_is_rejected_not_clamped() {
        assert_eq!(
            FrameExtentSet::checked_render_extent(1280, 720, 16_384).unwrap(),
            vk::Extent2D {
                width: 1280,
                height: 720
            }
        );
        assert!(matches!(
            FrameExtentSet::checked_render_extent(2048, 720, 1024),
            Err(FrameExtentError::RenderDeviceLimit { limit: 1024, .. })
        ));
        assert!(matches!(
            FrameExtentSet::checked_render_extent(720, 2048, 1024),
            Err(FrameExtentError::RenderDeviceLimit { limit: 1024, .. })
        ));
        // The guard stays dead for every shipping preset at a real device
        // limit — the reason the clamp it replaced went unnoticed.
        for quality in [
            FsrQuality::NativeAa,
            FsrQuality::Quality,
            FsrQuality::Balanced,
            FsrQuality::Performance,
        ] {
            let set = extents(UpscalerMode::Fsr3(quality));
            assert!(set.render.width <= FULL_HD.width && set.render.height <= FULL_HD.height);
        }
    }

    #[test]
    fn quality_names_are_stable_cli_contracts() {
        for (name, quality) in [
            ("native-aa", FsrQuality::NativeAa),
            ("quality", FsrQuality::Quality),
            ("balanced", FsrQuality::Balanced),
            ("performance", FsrQuality::Performance),
        ] {
            assert_eq!(name.parse::<FsrQuality>().unwrap(), quality);
            assert_eq!(quality.to_string(), name);
        }
    }

    #[test]
    fn fsr_jitter_phase_count_tracks_every_scale_ratio() {
        let cases = [
            (FsrQuality::NativeAa, 8),
            (FsrQuality::Quality, 18),
            (FsrQuality::Balanced, 23),
            (FsrQuality::Performance, 32),
        ];
        for (quality, expected_phases) in cases {
            let state = FsrTemporalState::new(extents(UpscalerMode::Fsr3(quality))).unwrap();
            assert_eq!(state.phase_count(), expected_phases, "{quality}");
            assert!(state.reset_pending());
            assert_eq!(state.sequence_index(), 0);
        }
    }

    #[test]
    fn fsr_jitter_is_deterministic_bounded_and_repeats() {
        let extents = extents(UpscalerMode::Fsr3(FsrQuality::Quality));
        let mut state = FsrTemporalState::new(extents).unwrap();
        let first = state.current();
        assert!(first
            .pixel
            .into_iter()
            .all(|component| component.abs() <= 1.0));
        assert_ne!(first.pixel, [0.0, 0.0]);

        for phase in 0..state.phase_count() {
            // The first submitted frame is the one that carries the
            // constructor's pending reset to FSR.
            state.mark_dispatch_completed(phase == 0);
        }
        assert_eq!(state.current(), first);
        assert!(!state.reset_pending());

        state.signal_reset();
        assert_eq!(state.current(), first);
        assert_eq!(state.sequence_index(), 0);
        assert!(state.reset_pending());
    }

    /// #4007 (REN-2026-09-06-D13-01) — `signal_reset` raised AFTER the
    /// frame read `reset_pending` must survive that frame's completed
    /// dispatch. `assemble_camera_and_lights` reads the flag near the top
    /// of `draw_frame`; both `record_post_passes` callers of
    /// `signal_temporal_discontinuity` run hundreds of lines later, and an
    /// unconditional clear here silently swallowed their reset.
    #[test]
    fn a_reset_raised_after_the_frame_read_it_survives_that_frames_dispatch() {
        let mut state = FsrTemporalState::new(extents(UpscalerMode::Fsr3(FsrQuality::Quality)))
            .expect("quality preset builds a jitter sequence");

        // Frame 1: delivers the constructor's pending reset, then submits.
        let delivered = state.reset_pending();
        assert!(delivered);
        state.mark_dispatch_completed(delivered);
        assert!(!state.reset_pending(), "a delivered reset is consumed");

        // Frame 2: reads `false`, dispatches, and only THEN discovers a
        // discontinuity — the `record_post_passes` phase.
        let delivered = state.reset_pending();
        assert!(!delivered);
        state.signal_reset();
        state.mark_dispatch_completed(delivered);
        assert!(
            state.reset_pending(),
            "a reset raised after the read must reach the next frame — clearing it \
             here is what made signal_temporal_discontinuity phase-dependent"
        );

        // Frame 3 delivers it.
        let delivered = state.reset_pending();
        assert!(delivered);
        state.mark_dispatch_completed(delivered);
        assert!(!state.reset_pending());
    }

    #[test]
    fn fsr_pixel_jitter_flips_vulkan_projection_y() {
        let render = vk::Extent2D {
            width: 1280,
            height: 720,
        };
        assert_eq!(
            fsr_pixel_jitter_to_ndc([0.5, 0.25], render),
            [1.0 / 1280.0, -0.5 / 720.0]
        );
    }

    #[test]
    fn motion_adapter_converts_current_uv_minus_previous_to_fsr_pixels() {
        let render = vk::Extent2D {
            width: 1000,
            height: 500,
        };
        assert_eq!(fsr_motion_vector_scale(render), [-1000.0, -500.0]);
        assert_eq!(
            engine_motion_to_fsr_pixels([0.010, -0.020], render),
            [-10.0, 10.0]
        );
        assert_eq!(engine_motion_to_fsr_pixels([0.0, 0.0], render), [0.0, 0.0]);
    }

    #[test]
    fn authored_camera_parameters_survive_a_large_depth_range_exactly() {
        let near = 0.1;
        let far = 300_000.0;
        let fov = 70.0_f32.to_radians();
        let params = fsr_camera_parameters(near, far, fov).unwrap();
        assert_eq!(params.near, near);
        assert_eq!(params.far, far);
        assert_eq!(params.fov_y_radians, fov);
    }
}
