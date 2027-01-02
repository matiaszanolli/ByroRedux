//! Render-resolution linear-HDR scene-composition pass.
//!
//! Owns the HDR color intermediate images that the main render pass writes
//! to, and the fullscreen composite pipeline that samples those images,
//! combines all scene lighting, and writes one complete linear-HDR image for
//! the frame upscaler. Tone mapping and swapchain presentation happen after
//! the upscale boundary.
//!
//! Runs as a dedicated render pass after the main render pass ends:
//!
//!   main render pass → (HDR image in SHADER_READ_ONLY layout)
//!   scene composition → (linear HDR in SHADER_READ_ONLY layout)
//!   frame upscale → output-resolution HDR
//!   presentation → swapchain
//!
//! ## Per-frame HDR images
//!
//! With MAX_FRAMES_IN_FLIGHT in flight simultaneously, a single HDR image
//! would create a read-after-write hazard: frame N's composite reads HDR
//! while frame N+1's main render pass writes it. We use one HDR image
//! per frame-in-flight slot. Memory cost: ~16 MB at 1080p (2 × RGBA16F).
//!
//! The composed scene is also per-frame-in-flight, avoiding overlap between
//! a frame being reconstructed and the next frame being composed.

use super::allocator::SharedAllocator;
use super::buffer::GpuBuffer;
use super::cloud_noise::CloudNoiseViews;
use super::descriptors::{
    image_barrier_general_write_to_read, image_barrier_undef_to_general,
    write_combined_image_sampler, write_storage_buffer, write_storage_image, write_uniform_buffer,
    DescriptorPoolBuilder,
};
use super::gbuffer::{FSR_MASK_FORMAT, TRANSPARENCY_SUN_FORMAT};
use super::image::{GpuImage, GpuImageDesc};
use super::reflect::{validate_set_layout, ReflectedShader};
use super::sync::MAX_FRAMES_IN_FLIGHT;
use super::upscaling::FrameExtentSet;
use crate::vulkan::descriptors::clamp_sampler;
use crate::vulkan::descriptors::layout_binding;
use anyhow::{Context, Result};
use ash::vk;
use crate::vulkan::descriptors::{
    depth_read_only_image_info, general_sampled_image_info, image_info, sampled_image_info,
};

/// Composite binding 11's source: the direct-shadow spatial filter's
/// per-frame correction views in `GENERAL`, or — with the filter absent —
/// any always-valid per-frame view with its layout (composite then never
/// reads it: `caustic_flags.y` is 0).
#[derive(Clone, Copy)]
pub struct ShadowCorrectionViews<'a> {
    pub views: &'a [vk::ImageView],
    pub layout: vk::ImageLayout,
}

/// Every image the composite shader samples, borrowed from the passes that produce them.
///
/// [`CompositePipeline::new`] and [`CompositePipeline::recreate_on_resize`] both take exactly this
/// set, so the constructor and the resize rebuild cannot drift apart on which bindings they wire
/// (REN-D10-NEW-08). `bindless_layout` and `pipeline_cache` are device-owned and survive a resize,
/// so they are passed to `new` alone.
#[derive(Clone, Copy)]
pub struct CompositeInputs<'a> {
    /// The SVGF output in `GENERAL`, or the raw G-buffer output in `SHADER_READ_ONLY_OPTIMAL`;
    /// which one is baked into the descriptor sets, per [`Self::indirect_is_general`].
    pub indirect_views: &'a [vk::ImageView],
    pub indirect_is_general: bool,
    pub albedo_views: &'a [vk::ImageView],
    pub depth_view: vk::ImageView,
    pub caustic_views: &'a [vk::ImageView],
    /// #1257 / Phase E of #1210.
    pub water_caustic_views: &'a [vk::ImageView],
    pub volumetric_views: &'a [vk::ImageView],
    pub local_fire: &'a super::volumetrics::LocalFireViews,
    pub bloom_views: &'a [vk::ImageView],
    pub reactive_views: &'a [vk::ImageView],
    pub transparency_views: &'a [vk::ImageView],
    pub shadow_correction: ShadowCorrectionViews<'a>,
    pub cloud_noise: CloudNoiseViews,
}

pub(super) const COMPOSITE_VERT_SPV: &[u8] = include_bytes!("../../shaders/composite.vert.spv");
pub(super) const COMPOSITE_FRAG_SPV: &[u8] = include_bytes!("../../shaders/composite.frag.spv");
pub(super) const FAR_SUN_COMP_SPV: &[u8] = include_bytes!("../../shaders/far_sun_shadow.comp.spv");
const COMPOSITE_SHADERS: &[ReflectedShader<'static>] = &[
    ReflectedShader {
        name: "composite.vert",
        spirv: COMPOSITE_VERT_SPV,
    },
    ReflectedShader {
        name: "composite.frag",
        spirv: COMPOSITE_FRAG_SPV,
    },
    ReflectedShader {
        name: "far_sun_shadow.comp",
        spirv: FAR_SUN_COMP_SPV,
    },
];

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct FarSunProjection {
    pub inv_view_proj: [[f32; 4]; 4],
    pub clip_sun_direction: [f32; 4],
}

// SAFETY: five contiguous vec4 lanes matching the compute push block.
unsafe impl super::buffer::NoUninit for FarSunProjection {}

pub const MAX_SKY_APERTURES: usize = crate::shader_constants::MAX_COMPOSITE_SKY_APERTURES as usize;

/// Window plane consumed by the composite sky mask. Spare lanes hold a
/// conservative square in UV space, preserving the 48-byte stride and the
/// Vulkan minimum 16 KiB uniform-buffer range for all 256 apertures.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CompositeSkyAperture {
    /// xyz: camera origin in aperture coordinates; w: screen-bound center X.
    pub camera_local_origin: [f32; 4],
    /// xy: plane half extents; z: screen-bound center Y; w: screen half size.
    pub half_extents: [f32; 4],
    pub inverse_rotation: [f32; 4],
}

/// Project the four corners of the aperture's source plane once per frame.
/// Eye-plane crossings use the whole viewport: dividing a crossing edge by
/// W would produce an unbounded rectangle. No far/near depth cull is applied
/// because the shader's plane contract uses ray distance, not clip depth.
pub(super) fn prepare_sky_aperture(
    volume: &super::volumetrics::GpuFogVolume,
    camera: byroredux_core::math::Vec3,
    render_origin: byroredux_core::math::Vec3,
    view_proj: byroredux_core::math::Mat4,
) -> Option<CompositeSkyAperture> {
    use byroredux_core::math::{Quat, Vec2, Vec3};
    let center = Vec3::from_slice(&volume.center_shape[..3]);
    let half = Vec2::from_slice(&volume.half_extents_extinction[..2]);
    let inverse = Quat::from_array(volume.inverse_rotation);
    if !center.is_finite()
        || !half.is_finite()
        || half.min_element() <= 0.0
        || !inverse.is_finite()
        || !camera.is_finite()
    {
        return None;
    }
    let origin = inverse * (camera - center);
    let rotation = inverse.conjugate();
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
        let point = center - render_origin + rotation * Vec3::new(x * half.x, y * half.y, 0.0);
        view_proj * point.extend(1.0)
    });
    let mut lo = Vec2::ZERO;
    let mut hi = Vec2::ONE;
    if corners.iter().all(|p| p.is_finite()) {
        if corners.iter().all(|p| p.w <= 0.0) {
            return None;
        }
        if corners.iter().all(|p| p.w > 1.0e-5) {
            lo = Vec2::splat(f32::INFINITY);
            hi = Vec2::splat(f32::NEG_INFINITY);
            for p in corners {
                let uv = Vec2::new(p.x, p.y) / p.w * 0.5 + Vec2::splat(0.5);
                lo = lo.min(uv);
                hi = hi.max(uv);
            }
            // Outward padding covers projection/rotation rounding at the
            // exact aperture edge. Clamp only after the off-screen reject.
            lo -= Vec2::splat(2.0e-4);
            hi += Vec2::splat(2.0e-4);
            if hi.x < 0.0 || hi.y < 0.0 || lo.x > 1.0 || lo.y > 1.0 {
                return None;
            }
            lo = lo.max(Vec2::ZERO);
            hi = hi.min(Vec2::ONE);
        }
    }
    let screen_center = (lo + hi) * 0.5;
    let screen_half_size = (hi - lo).max_element() * 0.5 + 1.0e-6;
    Some(CompositeSkyAperture {
        camera_local_origin: [origin.x, origin.y, origin.z, screen_center.x],
        half_extents: [half.x, half.y, screen_center.y, screen_half_size],
        inverse_rotation: volume.inverse_rotation,
    })
}

/// Composite parameter UBO — fog state + sky rendering parameters.
///
/// Layout must match `CompositeParams` in `composite.frag` exactly.
/// The struct is uploaded once per frame before the composite dispatch.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CompositeParams {
    /// xyz = RGB, w = fog enabled (1.0 = yes, 0.0 = no).
    pub fog_color: [f32; 4],
    /// Legacy XCLL curve inputs retained for the offline physical-fit
    /// conversion. Runtime fog does not evaluate this linear/cubic ramp.
    pub fog_params: [f32; 4],
    /// x = exterior-cell flag for outdoor weather/fog; Show-Sky interior sky
    /// is carried separately by `sky_lower.w`. y = legacy render-debug flags
    /// bitcast through `f32`, z = structured `RenderDebugMode` discriminant
    /// bitcast through `f32`, w = frame index for pre-resolve blue-noise
    /// dither. The z lane was the vestigial volumetric-consumed flag until
    /// #1926 made that consumption unconditional.
    pub depth_params: [f32; 4],
    /// x = froxel grid far plane, y = linear-depth floor, z = linear
    /// slice fraction, w = pre-resolve dither amplitude.
    pub volume_params: [f32; 4],
    /// x = base extinction, y = exponential scale height, z = albedo,
    /// w = analytic beyond-grid fallback enabled.
    pub height_fog_params: [f32; 4],
    /// xyz = zenith (top-of-sky) color in linear RGB, w = sun angular size (cos threshold).
    pub sky_zenith: [f32; 4],
    /// xyz = horizon color in linear RGB, w = froxel grid slice count
    /// (#2470 — `volumetrics_integrate.comp`'s `extent().depth`, needed to
    /// remap `hybridSliceCoordinate`'s normalized depth onto the
    /// `sampler3D` texel-center grid before the `volumetricFroxel` tap;
    /// see the shader-side comment for the back-face/texel-center gap).
    pub sky_horizon: [f32; 4],
    /// `xyz` = below-horizon ground colour from WTHR's `SKY_LOWER`
    /// group (real `Sky-Lower` per nif.xml NAM0 schema, slot 7
    /// post-#729). `w` = interior sky mode (0 disabled, 1 Show Sky,
    /// 2 bounded aperture). The colour drives the `compute_sky` shader
    /// branch when `dir.y < 0`. Pre-#541 the shader faked this as
    /// `sky_horizon * 0.3` and the authored colour was discarded.
    pub sky_lower: [f32; 4],
    /// xyz = sun direction (normalized, world-space Y-up), w = sun intensity.
    pub sun_dir: [f32; 4],
    /// xyz = sun disc color in linear RGB, w = bindless texture index
    /// for the CLMT FNAM sun sprite stored via `f32::from_bits(idx)`;
    /// `0` = procedural disc (pre-#478 behaviour). Reinterpreted as
    /// `uint` in the shader.
    pub sun_color: [f32; 4],
    /// Cloud layer 0 parameters.
    ///
    /// - `x` = scroll U (accumulated over time × wind speed)
    /// - `y` = scroll V
    /// - `z` = tile scale (0.0 disables clouds — shader skips the sample)
    /// - `w` = bindless texture index for cloud_textures[0], stored via
    ///   `f32::from_bits(idx as u32)`; reinterpreted as uint in the shader.
    pub cloud_params: [f32; 4],
    /// Cloud layer 1 parameters (WTHR CNAM). Same packing as cloud_params.
    /// Drifts in the opposite U direction at 1.35× speed for parallax.
    /// `z` = 0.0 disables the layer when no CNAM texture is available.
    pub cloud_params_1: [f32; 4],
    /// Cloud layer 2 parameters (WTHR ANAM). Same packing as cloud_params (M33.1).
    /// Drifts in the same direction as layer 0 for layered parallax.
    /// `z` = 0.0 disables the layer when no ANAM texture is available.
    pub cloud_params_2: [f32; 4],
    /// Cloud layer 3 parameters (WTHR BNAM). Same packing as cloud_params (M33.1).
    /// Drifts in the opposite U direction (mirrors layer 1).
    /// `z` = 0.0 disables the layer when no BNAM texture is available.
    pub cloud_params_3: [f32; 4],
    /// Current WTHR precipitation and thunder state: x = rain, y = snow,
    /// z = thunder frequency, w = monotonic session time in seconds.
    pub weather_params: [f32; 4],
    /// Current horizontal wind direction/speed: x/z are the direction,
    /// y is normalized WTHR speed, w the cloud deck's wind drift along X in
    /// metres (`SkyWeatherParams::cloud_drift`, #6939).
    pub weather_wind: [f32; 4],
    /// Lightning RGB and moon-glare multiplier.
    pub weather_lightning: [f32; 4],
    /// Stars RGB and sun-glare multiplier.
    pub weather_sky: [f32; 4],
    /// Aurora intensity, follows-sun flag, procedural cloud coverage, reserved.
    pub weather_aurora: [f32; 4],
    /// Current PNAM/JNAM cloud tints and alpha multipliers.
    pub cloud_tint_0: [f32; 4],
    pub cloud_tint_1: [f32; 4],
    pub cloud_tint_2: [f32; 4],
    pub cloud_tint_3: [f32; 4],
    /// `xyz` = camera world position, render-origin-relative. Needed for
    /// per-pixel world-space fog distance in composite (#428). Before this
    /// field landed, fog was computed in `triangle.frag` and baked into
    /// the G-buffer indirect-light attachment — which leaked into SVGF
    /// history and produced multi-frame ghosting on fog transitions.
    /// `w` = height-fog reference altitude (REN-D16-01 / #2225), same
    /// relative space as `xyz` — a downward ray-cast ground height near
    /// the camera, or the camera's own Y as a fallback. Consumed by
    /// `heightFogOpticalDepth`'s `baseHeight` parameter.
    pub camera_pos: [f32; 4],
    /// Inverse view-projection matrix for reconstructing world-space ray direction
    /// (and, with `camera_pos`, world-space fragment positions for fog) from
    /// screen UV in the composite shader.
    pub inv_view_proj: [[f32; 4]; 4],
    /// Underwater tint + authored extinction. `xyz` = the water material's
    /// `deep_color` (linear RGB) the scene should blend toward when
    /// the camera is submerged; `w` = Beer-Lambert extinction (0..1).
    ///
    /// Composite uses this for bounded sun-aligned underwater shafts;
    /// presentation applies the final underwater tint/grade from the same
    /// packed values.
    pub underwater: [f32; 4],
    /// `x` = water-side caustic accumulator (binding 8, `waterCausticTex`)
    /// is genuinely live this frame (`1.0`) vs. absent and fallback-bound
    /// to the glass/MultiLayerParallax accumulator's own view (`0.0`) —
    /// `water_caustic_accum` failed to allocate at init or a resize (VRAM
    /// pressure). In the fallback case binding 8 aliases binding 5
    /// (`causticTex`), so summing both would double-count the glass
    /// contribution instead of contributing zero; `composite.frag` gates
    /// the sum on this flag. #2508. `y` = the direct-shadow spatial filter
    /// ran this frame, so binding 11 (`shadowCorrectionTex`) holds this
    /// frame's `U * (filtered - raw)`; `0.0` = binding 11 is a fallback view
    /// composite must not read. `zw` reserved.
    pub caustic_flags: [f32; 4],
    /// SKYAL — xyz = the directional light above the clouds
    /// (`SkyParams::sun_illuminance`), w unused. Lights the volumetric cloud
    /// body. Appended last, so every pre-existing offset is unchanged.
    pub sun_illuminance: [f32; 4],
    /// SKYAL — xyz = the camera's world position in metres, w the cloud deck's
    /// wind drift along Z in metres (#6939). The cloud field and the upper
    /// plane are anchored to the world through it (`SkyDome::cloud_origin`).
    /// Absolute, unlike `camera_pos`.
    pub cloud_origin: [f32; 4],
    /// x = populated box-aperture count. y = the camera column's cloud-shadow
    /// transmittance (`0.0..=1.0`, `1.0` = clear sky) as `f32` bits, which the
    /// underwater god rays scale the sun by (#6415); read with `uintBitsToFloat`.
    /// zw reserved.
    pub sky_aperture_count: [u32; 4],
    /// Authored window planes in render-origin-relative coordinates.
    pub sky_apertures: [CompositeSkyAperture; MAX_SKY_APERTURES],
    /// The forward view-projection `inv_view_proj` inverts (#6486), appended last so
    /// every earlier offset is unchanged. The underwater god-ray march projects its
    /// sun-visibility taps through it; `composite.frag` used to `inverse()` the
    /// inverse per submerged pixel (~150 flops x every pixel under water). Derived
    /// from `inv_view_proj` on the CPU, once per frame, in `build_composite_params`.
    pub view_proj: [[f32; 4]; 4],
    /// #7566 — how far the screen precipitation overlay has moved, integrated
    /// on the host (`SkyWeatherParams::precipitation_motion`): xy = rain grid
    /// offset in cells, z = snow sideways offset, w = lightning bursts
    /// elapsed. Appended last, so every earlier offset is unchanged.
    pub precipitation_motion: [f32; 4],
    /// The cloud state's lanes with no other home (`SkyDome::cloud_state`):
    /// x = the cloud type, 0 stratus to 1 cumulus (`SkyWeatherParams::cloud_type`),
    /// yzw reserved. Appended last, so every earlier offset is unchanged.
    pub cloud_state: [f32; 4],
}

// SAFETY: every field is a 16-byte lane. `sky_aperture_count` is `[u32; 4]`;
// all other fields are `[f32; 4]` or `[[f32; 4]; 4]`. The arrays tile the
// declared size with no implicit padding (#3761).
unsafe impl crate::vulkan::buffer::NoUninit for CompositeParams {}

/// HDR color format. RGBA16F = 8 bytes/pixel, sufficient dynamic range
/// for all real-world scene brightness, supports alpha for glass blending.
pub const HDR_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;

/// Render-extent VRAM this pipeline holds, per pixel, across all frames in
/// flight (#3993).
///
/// `CompositePipeline` owns **two** independent screen-sized image families —
/// `hdr_images` and `scene_images` — each `MAX_FRAMES_IN_FLIGHT` deep, each
/// created at `extents.render`, both `HDR_FORMAT` (8 B/px) and both
/// unconditional. Four images in total.
///
/// Published as a constant for the same reason `SVGF_BYTES_PER_PIXEL` and
/// `FROXEL_BYTES_PER_SLOT` are: `memory-budget.md` is pinned against it and
/// `screen_scaled_reservation_bytes` reads it, so adding a third family moves
/// both the ledger and the BLAS reservation instead of silently drifting from
/// them. Before #3993 neither counted these images at all — the G-buffer
/// roll-up row's "not counting the separate HDR colour" clause pointed at a
/// row that did not exist.
pub const COMPOSITE_BYTES_PER_PIXEL: u32 = 2 /* hdr_images + scene_images */ * 8 /* R16G16B16A16_SFLOAT */
        * super::sync::MAX_FRAMES_IN_FLIGHT as u32;
pub const FAR_SUN_BYTES_PER_PIXEL: u32 = 8 * MAX_FRAMES_IN_FLIGHT as u32;

/// Owns the HDR intermediates + composite pipeline + composite render pass.
pub struct CompositePipeline {
    /// HDR color images (one per frame-in-flight slot).
    /// #3860 — was six parallel `Vec`s (`hdr_images` / `hdr_image_views` /
    /// `hdr_allocations` and the same three for `scene`), whose indices had to
    /// be kept in step by hand. Two `Vec<GpuImage>` make that structural.
    pub hdr: Vec<GpuImage>,
    /// The fully composited scene, written after `record_composite_pass` and
    /// read by bloom and by the FSR upscaler.
    pub scene: Vec<GpuImage>,
    far_sun_occlusion: Vec<GpuImage>,
    far_sun_pipeline: vk::Pipeline,

    /// Dedicated render pass for the composite step. Single color attachment
    /// = RGBA16F scene output, no depth.
    pub composite_render_pass: vk::RenderPass,
    /// Per-frame composite framebuffer (binds that frame's scene view).
    composite_framebuffers: Vec<vk::Framebuffer>,

    /// Graphics pipeline: fullscreen triangle + linear scene composition.
    pipeline: vk::Pipeline,
    /// The same pipeline specialised for a frame with live boxes and no sun.
    pipeline_sunless: vk::Pipeline,
    /// The same composite without a local-fire march.
    pipeline_no_fire: vk::Pipeline,
    pipeline_layout: vk::PipelineLayout,
    descriptor_set_layout: vk::DescriptorSetLayout,
    descriptor_pool: vk::DescriptorPool,
    /// One descriptor set per frame-in-flight. Each references that frame's
    /// HDR + raw_indirect + albedo views + the per-frame params UBO.
    descriptor_sets: Vec<vk::DescriptorSet>,
    vert_module: vk::ShaderModule,
    frag_module: vk::ShaderModule,
    /// Sampler for reading all the input textures (HDR, indirect, albedo).
    hdr_sampler: vk::Sampler,
    /// NEAREST sampler used for bindings that must NOT apply bilinear
    /// interpolation across pixel boundaries:
    ///   - Binding 1 (`indirectTex`, SVGF denoised RGBA16F): NEAREST
    ///     preserves the per-pixel denoised values; LINEAR would add
    ///     a second spatial-blur pass not part of the Schied 2017 model.
    ///   - Binding 5 (`causticTex`, three-layer R32_UINT): NEAREST is required
    ///     because integer formats don't expose FILTER_LINEAR, and binding
    ///     a LINEAR sampler trips VUID-vkCmdDraw-magFilter-04553.
    nearest_sampler: vk::Sampler,
    /// Per-frame parameter UBOs.
    param_buffers: Vec<GpuBuffer>,

    /// Extent of the HDR scene inputs owned by this pipeline.
    pub render_extent: vk::Extent2D,
}

pub(super) fn composite_layout_bindings() -> Vec<vk::DescriptorSetLayoutBinding<'static>> {
    vec![
        layout_binding(
            0,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        layout_binding(
            1,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        layout_binding(
            2,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        layout_binding(
            3,
            vk::DescriptorType::UNIFORM_BUFFER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        layout_binding(
            4,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT | vk::ShaderStageFlags::COMPUTE,
        ),
        // 5: caustic accumulator as usampler2D — R32_UINT sampled view.
        layout_binding(
            5,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        // 6: volumetric froxel volume as sampler3D (M55 Phase 4).
        // Shader ray-marches this volume per fragment to add
        // inscattered light + extinction modulation.
        layout_binding(
            6,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        // 7: bloom output mip 0 (M58). #2796 / REN-D16-01 — no longer
        // read by composite.frag (bloom now dispatches AFTER this
        // pass and adds itself via `bloom.rs::apply_to_scene`
        // instead); kept declared here, unread, so `bloom_views`
        // stays wired through the existing descriptor-set plumbing
        // rather than renumbering every binding after it.
        layout_binding(
            7,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        // 8: water-side caustic accumulator (#1257 / Phase E of
        // #1210). R32_UINT sampled view, NEAREST filter required
        // per the existing integer-format-sampling rule (binding 5
        // sibling). Composite sums this alongside binding 5 so
        // both caustic writers (caustic_splat.comp + water.frag)
        // contribute to the same direct-light caustic term.
        layout_binding(
            8,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        // 9, 10: SKYAL cloud density volumes (sampler3D), for the
        // volumetric cloud body `sky_radiance` marches per clear-depth
        // pixel. Owned by `CloudNoiseVolumes`, not by this pipeline:
        // they are resolution-independent and shared with the sky-cube
        // bake, and this pipeline is rebuilt on every resize.
        layout_binding(
            9,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        layout_binding(
            10,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        // 11: direct-shadow spatial filter correction, U * (filtered -
        // raw), read only when `caustic_flags.y` says it ran this frame.
        layout_binding(
            11,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        // 12..=17: the world-space combustion local grid's close-range fire
        // (#6533) — the `LocalGridParams` table (12), this frame's state and
        // optical atlas and the irradiance field that lights them (13..=15),
        // the occupancy bricks (16) and the baked species phase table (17).
        layout_binding(
            12,
            vk::DescriptorType::UNIFORM_BUFFER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        layout_binding(
            13,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        layout_binding(
            14,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        layout_binding(
            15,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        // 16: the local grid's occupancy bricks (SSBO) — empty bricks are jumped over.
        layout_binding(
            16,
            vk::DescriptorType::STORAGE_BUFFER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        // 17: the baked species phase table the march reads its lobes from.
        layout_binding(
            17,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
        layout_binding(
            18,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::COMPUTE,
        ),
        layout_binding(
            19,
            vk::DescriptorType::STORAGE_IMAGE,
            vk::ShaderStageFlags::COMPUTE,
        ),
        layout_binding(
            20,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::ShaderStageFlags::FRAGMENT,
        ),
    ]
}

/// The vertex + fragment stages of a composite pipeline, the fragment stage
/// carrying `spec` (the `LOCAL_FIRE_SUNLIT` specialization constant).
fn composite_stages<'a>(
    vert_module: vk::ShaderModule,
    frag_module: vk::ShaderModule,
    entry_point: &'a std::ffi::CStr,
    spec: &'a vk::SpecializationInfo<'a>,
) -> [vk::PipelineShaderStageCreateInfo<'a>; 2] {
    [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vert_module)
            .name(entry_point),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(frag_module)
            .name(entry_point)
            .specialization_info(spec),
    ]
}

/// Which byte ranges of a [`CompositeParams`] reach the per-frame UBO (#4805,
/// #6836); `upload_params` writes exactly these, in order.
///
/// The shader reads only the first `sky_aperture_count.x` entries of
/// `sky_apertures`, so the unused tail of the 12 KB aperture array is not
/// copied or flushed on ordinary frames: the first range carries everything up
/// to and including the populated apertures. Everything after the array
/// (`view_proj`, `precipitation_motion`, `cloud_state`) is the second range, from `view_proj`
/// to the end of the struct, which is always written -- a prefix alone never
/// reaches it, not even with all `MAX_SKY_APERTURES` populated (the prefix then
/// ends exactly at `view_proj`'s offset).
fn composite_upload_ranges(aperture_count: usize) -> [std::ops::Range<usize>; 2] {
    let aperture_count = aperture_count.min(MAX_SKY_APERTURES);
    let prefix = std::mem::offset_of!(CompositeParams, sky_apertures)
        + aperture_count * std::mem::size_of::<CompositeSkyAperture>();
    [
        0..prefix,
        std::mem::offset_of!(CompositeParams, view_proj)..std::mem::size_of::<CompositeParams>(),
    ]
}

/// The handles a failed `vkCreateGraphicsPipelines` returned for the
/// sunlit, sunless, and march-free variants: the entries that
/// built, and `VK_NULL_HANDLE` for the ones that failed or were not returned
/// (#6834).
fn surviving_composite_pipelines(built: &[vk::Pipeline]) -> [vk::Pipeline; 3] {
    std::array::from_fn(|i| built.get(i).copied().unwrap_or_else(vk::Pipeline::null))
}

/// The local-fire work the composite shader needs for this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LocalFireMode {
    Disabled,
    Sunless,
    Sunlit,
}

impl CompositePipeline {
    /// Create all HDR intermediate images, the composite render pass +
    /// pipeline, and the per-frame scene-composition framebuffers.
    ///
    /// `indirect_views` comes from the SVGF denoiser (Phase 3+) in layout
    /// GENERAL, or from the raw G-buffer output (Phase 2) in layout
    /// SHADER_READ_ONLY_OPTIMAL. `albedo_views` comes from the G-buffer.
    /// Which layout the indirect is in is baked into the descriptor sets
    /// at write time — callers must pass `indirect_is_general=true` when
    /// wiring up the SVGF output.
    pub fn new(
        device: &ash::Device,
        allocator: &SharedAllocator,
        pipeline_cache: vk::PipelineCache,
        inputs: CompositeInputs,
        bindless_layout: vk::DescriptorSetLayout,
        extents: FrameExtentSet,
    ) -> Result<Self> {
        let result = Self::new_inner(
            device,
            allocator,
            pipeline_cache,
            inputs,
            bindless_layout,
            extents,
        );
        if let Err(ref e) = result {
            log::debug!("Composite pipeline creation failed at: {e}");
        }
        result
    }

    fn new_inner(
        device: &ash::Device,
        allocator: &SharedAllocator,
        pipeline_cache: vk::PipelineCache,
        inputs: CompositeInputs,
        bindless_layout: vk::DescriptorSetLayout,
        extents: FrameExtentSet,
    ) -> Result<Self> {
        let CompositeInputs {
            indirect_views,
            albedo_views,
            caustic_views,
            water_caustic_views,
            volumetric_views,
            local_fire,
            bloom_views,
            reactive_views,
            transparency_views,
            ..
        } = inputs;
        debug_assert_eq!(indirect_views.len(), MAX_FRAMES_IN_FLIGHT);
        debug_assert_eq!(albedo_views.len(), MAX_FRAMES_IN_FLIGHT);
        debug_assert_eq!(caustic_views.len(), MAX_FRAMES_IN_FLIGHT);
        debug_assert_eq!(water_caustic_views.len(), MAX_FRAMES_IN_FLIGHT);
        debug_assert_eq!(volumetric_views.len(), MAX_FRAMES_IN_FLIGHT);
        debug_assert_eq!(local_fire.params.len(), MAX_FRAMES_IN_FLIGHT);
        debug_assert_eq!(bloom_views.len(), MAX_FRAMES_IN_FLIGHT);
        debug_assert_eq!(reactive_views.len(), MAX_FRAMES_IN_FLIGHT);
        debug_assert_eq!(transparency_views.len(), MAX_FRAMES_IN_FLIGHT);
        let mut partial = Self::empty(extents.render);
        Self::create_hdr_targets(&mut partial, device, allocator, extents)?;
        Self::create_render_pass_and_framebuffers(&mut partial, device, allocator, reactive_views, transparency_views, extents)?;
        Self::create_params_and_descriptors(&mut partial, device, allocator, inputs, bindless_layout)?;
        partial.far_sun_pipeline = try_or_cleanup!(
            partial, device, allocator,
            super::pipeline::create_compute_pipeline(
                device, pipeline_cache, FAR_SUN_COMP_SPV, partial.pipeline_layout, "far sun shadows",
            )
        );
        Self::build_pipelines(&mut partial, device, allocator, pipeline_cache, extents)?;

        Ok(partial)
    }

    /// Handles remain null until created so destroy also handles partial initialization.
    fn empty(render_extent: vk::Extent2D) -> Self {
        Self {
            hdr: Vec::new(),
            scene: Vec::new(),
            far_sun_occlusion: Vec::new(),
            far_sun_pipeline: vk::Pipeline::null(),
            composite_render_pass: vk::RenderPass::null(),
            composite_framebuffers: Vec::new(),
            pipeline: vk::Pipeline::null(),
            pipeline_sunless: vk::Pipeline::null(),
            pipeline_no_fire: vk::Pipeline::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            descriptor_set_layout: vk::DescriptorSetLayout::null(),
            descriptor_pool: vk::DescriptorPool::null(),
            descriptor_sets: Vec::new(),
            vert_module: vk::ShaderModule::null(),
            frag_module: vk::ShaderModule::null(),
            hdr_sampler: vk::Sampler::null(),
            nearest_sampler: vk::Sampler::null(),
            param_buffers: Vec::new(),
            render_extent,
        }
    }

    /// Stages 1-2: the per-frame HDR images and their sampler. Builds into `partial`; on a failure `try_or_cleanup!` has already
    /// torn `partial` down, so the caller only propagates the error.
    fn create_hdr_targets(
        partial: &mut Self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        extents: FrameExtentSet,
    ) -> Result<()> {
        // ── 1. Create HDR images (one per frame-in-flight) ───────────
        for i in 0..MAX_FRAMES_IN_FLIGHT {
            // #3860 — was ~85 lines of create → allocate → bind → view with a
            // three-arm cleanup, times two (the scene loop below was the same
            // body again).
            let image = try_or_cleanup!(
                partial,
                device,
                allocator,
                GpuImage::create(
                    device,
                    allocator,
                    &GpuImageDesc::color_2d(
                        &format!("composite hdr {i}"),
                        extents.render.width,
                        extents.render.height,
                        HDR_FORMAT,
                        vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                    ),
                )
            );
            partial.hdr.push(image);
        }

        // The main HDR attachment above is deliberately still a distinct
        // resource: TAA may replace it before this pass. Scene composition
        // resolves every render-resolution contribution into the single image
        // that either FSR or the native bridge consumes.
        for i in 0..MAX_FRAMES_IN_FLIGHT {
            // #2796 / REN-D16-01 — `STORAGE` lets `BloomPipeline::apply_to_scene`
            // read-modify-write this image in place (imageLoad current scene +
            // imageStore scene + bloom*intensity) once bloom's pyramid has been
            // built FROM this same image, so the sky/GI/caustics composite adds
            // actually receive bloom instead of the pre-composite raw HDR that
            // never contained them. `TRANSFER_SRC` is the native-bridge blit.
            let image = try_or_cleanup!(
                partial,
                device,
                allocator,
                GpuImage::create(
                    device,
                    allocator,
                    &GpuImageDesc::color_2d(
                        &format!("composite scene {i}"),
                        extents.render.width,
                        extents.render.height,
                        HDR_FORMAT,
                        vk::ImageUsageFlags::COLOR_ATTACHMENT
                            | vk::ImageUsageFlags::SAMPLED
                            | vk::ImageUsageFlags::TRANSFER_SRC
                            | vk::ImageUsageFlags::STORAGE,
                    ),
                )
            );
            partial.scene.push(image);
        }
        try_or_cleanup!(partial, device, allocator,
            partial.create_far_sun_targets(device, allocator));

        // ── 2. HDR sampler (linear filter for slight bilinear smoothing) ──
        // SAFETY: `device` is live for this call; the new sampler handle is
        // stored in `partial.hdr_sampler`, freed by `destroy` on later error.
        partial.hdr_sampler = try_or_cleanup!(partial, device, allocator, unsafe {
            clamp_sampler(device, vk::Filter::LINEAR, vk::SamplerMipmapMode::NEAREST)
                .context("HDR sampler")
        });

        // NEAREST sampler for bindings that must not bilinearly interpolate:
        // - indirect (binding 1, SVGF denoised RGBA16F): NEAREST preserves
        //   the per-pixel denoised output; LINEAR adds a second blur pass.
        // - caustic (binding 5, R32_UINT): NEAREST required — integer formats
        //   don't expose FILTER_LINEAR (VUID-vkCmdDraw-magFilter-04553).
        // SAFETY: `device` is live for this call; the new sampler handle is
        // stored in `partial.nearest_sampler`, freed by `destroy` on later error.
        partial.nearest_sampler = try_or_cleanup!(partial, device, allocator, unsafe {
            clamp_sampler(device, vk::Filter::NEAREST, vk::SamplerMipmapMode::NEAREST)
                .context("NEAREST sampler (indirect + caustic)")
        });
        Ok(())
    }

    fn create_far_sun_targets(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
    ) -> Result<()> {
        for i in 0..MAX_FRAMES_IN_FLIGHT {
            self.far_sun_occlusion.push(GpuImage::create(
                device,
                allocator,
                &GpuImageDesc::color_2d(
                    &format!("far sun occlusion {i}"),
                    self.render_extent.width,
                    self.render_extent.height,
                    HDR_FORMAT,
                    vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
                ),
            )?);
        }
        Ok(())
    }

    fn write_far_sun_descriptors(
        &self,
        device: &ash::Device,
        frame: usize,
        transparency: vk::ImageView,
    ) {
        let set = self.descriptor_sets[frame];
        let input = [sampled_image_info(self.nearest_sampler, transparency)];
        let occlusion = self.far_sun_occlusion[frame].view;
        let output = [image_info(vk::Sampler::null(), occlusion, vk::ImageLayout::GENERAL)];
        let sampled_output = [general_sampled_image_info(self.nearest_sampler, occlusion)];
        let writes = [
            write_combined_image_sampler(set, 18, &input),
            write_storage_image(set, 19, &output),
            write_combined_image_sampler(set, 20, &sampled_output),
        ];
        // SAFETY: the frame is unused at init or fenced at resize, and all
        // three descriptors name live views through the next resize.
        unsafe { device.update_descriptor_sets(&writes, &[]) };
    }
    /// Stages 3-4: the composite render pass and its per-frame framebuffers. Builds into `partial`; on a failure `try_or_cleanup!` has already
    /// torn `partial` down, so the caller only propagates the error.
    fn create_render_pass_and_framebuffers(
        partial: &mut Self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        reactive_views: &[vk::ImageView],
        transparency_views: &[vk::ImageView],
        extents: FrameExtentSet,
    ) -> Result<()> {
        // ── 3. Composite render pass ─────────────────────────────────
        // Attachment 0 is render-resolution linear HDR. Attachments 1/2 load
        // the main pass' FSR masks and MAX-blend fog coverage into them before
        // the SDK consumes the complete scene.
        let composite_color = vk::AttachmentDescription::default()
            .format(HDR_FORMAT)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::DONT_CARE)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        let fsr_mask = vk::AttachmentDescription::default()
            .format(FSR_MASK_FORMAT)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::LOAD)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .final_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);

        let composite_color_ref = vk::AttachmentReference {
            attachment: 0,
            layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        };
        let composite_reactive_ref = vk::AttachmentReference {
            attachment: 1,
            layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        };
        let composite_transparency_ref = vk::AttachmentReference {
            attachment: 2,
            layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        };
        let composite_color_refs = [
            composite_color_ref,
            composite_reactive_ref,
            composite_transparency_ref,
        ];

        let composite_subpass = vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&composite_color_refs);

        // Incoming dependency: wait for upstream producers to finish
        // writing the attachments / storage images that composite.frag
        // samples.
        //
        // Two producer stages feed this subpass:
        //   - the main render pass fragment-shader path writes the HDR
        //     color attachment (COLOR_ATTACHMENT_OUTPUT / COLOR_ATTACHMENT_WRITE).
        //   - several compute passes — SVGF temporal + spatial accumulation,
        //     TAA history, caustic splat, SSAO — write storage images
        //     sampled by composite.frag. In practice every one of these
        //     passes emits an explicit manual `vkCmdPipelineBarrier` after
        //     dispatch, so the execution dependency is already covered and
        //     validation layers don't fire. But if a future compute pass
        //     is added that relies on the render-pass-level dependency
        //     instead of its own barrier, it would race composite without
        //     the COMPUTE_SHADER bit here. See #572 / AUDIT_RENDERER
        //     2026-04-22 Dim 1 SY-1.
        let composite_dep_in = vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                    | vk::PipelineStageFlags::COMPUTE_SHADER,
            )
            .src_access_mask(
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::SHADER_WRITE,
            )
            // FRAGMENT_SHADER covers composite.frag's input sampling;
            // COLOR_ATTACHMENT_OUTPUT covers the attachment loadOp itself.
            // The colour attachment is `initial_layout = UNDEFINED` +
            // `LOAD_OP_DONT_CARE`, so this EXTERNAL→0 dependency is what
            // synchronizes `scene_image_views[i]`'s UNDEFINED→COLOR_ATTACHMENT
            // layout transition — an offscreen HDR_FORMAT image, not the
            // swapchain (presentation happens after the upscale boundary;
            // see the module doc above). A DONT_CARE loadOp is itself a
            // COLOR_ATTACHMENT_WRITE at COLOR_ATTACHMENT_OUTPUT; without that
            // stage/access in the dst scope, the loadOp write races the
            // layout transition this dependency drives — the sync-val
            // WRITE_AFTER_WRITE flagged on this composite HDR image.
            .dst_stage_mask(
                vk::PipelineStageFlags::FRAGMENT_SHADER
                    | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            )
            // #963 / REN-D10-NEW-06 — enumerate UNIFORM_READ alongside
            // SHADER_READ so the render-pass dep documents (and
            // independently covers) composite.frag's read of the
            // params UBO at set 0 binding 3. Today the HOST_WRITE →
            // UNIFORM_READ chain is fully handled by the bulk
            // pre-render barrier in `draw.rs::draw_frame` (#909 /
            // REN-D1-NEW-03); adding UNIFORM_READ here is
            // defence-in-depth so the dep accurately reflects the
            // consumer access pattern and a future #909
            // revert/restructure can't silently strand the
            // dependency. COLOR_ATTACHMENT_WRITE orders the DONT_CARE
            // loadOp after the layout transition. Purely additive —
            // widens the access mask, never narrows.
            .dst_access_mask(
                vk::AccessFlags::SHADER_READ
                    | vk::AccessFlags::UNIFORM_READ
                    | vk::AccessFlags::COLOR_ATTACHMENT_READ
                    | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            );

        // Outgoing dependency: make the completed scene visible to either the
        // compute SDK dispatch or the transfer-based native bridge.
        let composite_dep_out = vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_stage_mask(
                vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER,
            )
            .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::TRANSFER_READ);

        let attachments = [
            composite_color,
            fsr_mask,
            fsr_mask.format(TRANSPARENCY_SUN_FORMAT),
        ];
        let subpasses = [composite_subpass];
        let dependencies = [composite_dep_in, composite_dep_out];
        let rp_info = vk::RenderPassCreateInfo::default()
            .attachments(&attachments)
            .subpasses(&subpasses)
            .dependencies(&dependencies);
        // SAFETY: `rp_info` references local `attachments`/`subpasses`/`dependencies`
        // arrays that outlive the call; the new render-pass handle is stored in
        // `partial.composite_render_pass`, freed by `destroy` on later error.
        partial.composite_render_pass = try_or_cleanup!(partial, device, allocator, unsafe {
            device
                .create_render_pass(&rp_info, None)
                .context("composite render pass")
        });

        // ── 4. Composite framebuffers (one per frame slot) ──────────
        for i in 0..MAX_FRAMES_IN_FLIGHT {
            let attachments = [
                partial.scene[i].view,
                reactive_views[i],
                transparency_views[i],
            ];
            let fb_info = vk::FramebufferCreateInfo::default()
                .render_pass(partial.composite_render_pass)
                .attachments(&attachments)
                .width(extents.render.width)
                .height(extents.render.height)
                .layers(1);
            // SAFETY: `fb_info` references `partial.composite_render_pass` (live)
            // and the scene `view` owned by `partial`; the new framebuffer is
            // owned by `partial.composite_framebuffers`.
            let fb = try_or_cleanup!(partial, device, allocator, unsafe {
                device
                    .create_framebuffer(&fb_info, None)
                    .context("composite framebuffer")
            });
            partial.composite_framebuffers.push(fb);
        }
        Ok(())
    }
    /// Stages 5-7: the per-frame parameter UBOs, the descriptor set and pipeline layouts, the descriptor pool and the per-frame sets with their writes. Builds into `partial`; on a failure `try_or_cleanup!` has already
    /// torn `partial` down, so the caller only propagates the error.
    fn create_params_and_descriptors(
        partial: &mut Self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        inputs: CompositeInputs,
        bindless_layout: vk::DescriptorSetLayout,
    ) -> Result<()> {
        let CompositeInputs {
            indirect_views, indirect_is_general, albedo_views, depth_view, caustic_views,
            water_caustic_views, volumetric_views, local_fire, bloom_views, shadow_correction,
            cloud_noise, transparency_views, ..
        } = inputs;
        // ── 5. Per-frame parameter UBOs ──────────────────────────────
        let param_size = std::mem::size_of::<CompositeParams>() as vk::DeviceSize;
        partial.param_buffers = try_or_cleanup!(
            partial,
            device,
            allocator,
            GpuBuffer::create_per_frame_uniforms::<CompositeParams>(
                device,
                allocator,
                MAX_FRAMES_IN_FLIGHT
            )
        );

        // ── 6. Descriptor set layout + pipeline layout ───────────────
        // 11 bindings — HDR, indirect, albedo, params UBO, depth,
        // caustic, volumetric (M55 Phase 4), bloom (#2796), water-side
        // caustic accumulator (#1257), SKYAL cloud density base + detail
        // (9, 10) — see per-binding comments below.
        let ds_bindings = composite_layout_bindings();
        validate_set_layout(
            0,
            &ds_bindings,
            COMPOSITE_SHADERS,
            "composite",
            &[],
        )
        .expect("composite descriptor layout drifted against composite.vert/frag (see #427)");
        // SAFETY: the create-info references local `ds_bindings` (outlives the
        // call); the new layout handle is stored in `partial.descriptor_set_layout`,
        // freed by `destroy` on later error.
        partial.descriptor_set_layout = try_or_cleanup!(partial, device, allocator, unsafe {
            device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&ds_bindings),
                    None,
                )
                .context("composite descriptor set layout")
        });

        // Pipeline layout uses set 0 = composite's own bindings,
        // set 1 = bindless texture array from TextureRegistry. The composite
        // shader samples cloud textures through the bindless array at an
        // index provided in CompositeParams.cloud_params.w.
        let set_layouts = [partial.descriptor_set_layout, bindless_layout];
        let far_sun_push = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .size(std::mem::size_of::<FarSunProjection>() as u32);
        // SAFETY: the create-info references local `set_layouts` holding
        // `partial.descriptor_set_layout` (live) and caller-borrowed
        // `bindless_layout` (live); the new layout is stored in
        // `partial.pipeline_layout`.
        partial.pipeline_layout = try_or_cleanup!(partial, device, allocator, unsafe {
            device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(&set_layouts)
                        .push_constant_ranges(std::slice::from_ref(&far_sun_push)),
                    None,
                )
                .context("composite pipeline layout")
        });

        // ── 7. Descriptor pool + per-frame descriptor sets ───────────
        // Pool sizes derived from `ds_bindings` so adding a binding
        // to the layout above also lifts the pool size automatically
        // (#1030 / REN-D10-NEW-09). One set per frame-in-flight; the
        // descriptor counts inside each binding are 1, so the total
        // per type is `bindings.count(type) * MAX_FRAMES_IN_FLIGHT`.
        partial.descriptor_pool = try_or_cleanup!(
            partial,
            device,
            allocator,
            DescriptorPoolBuilder::from_layout_bindings(&ds_bindings, MAX_FRAMES_IN_FLIGHT as u32)
                .max_sets(MAX_FRAMES_IN_FLIGHT as u32)
                .build(device, "composite descriptor pool")
        );

        let set_layouts = vec![partial.descriptor_set_layout; MAX_FRAMES_IN_FLIGHT];
        // SAFETY: allocate-info references `partial.descriptor_pool` (live) and
        // local `set_layouts` (outlives the call); sets are owned by
        // `partial.descriptor_sets`, reclaimed when the pool is destroyed.
        partial.descriptor_sets = try_or_cleanup!(partial, device, allocator, unsafe {
            device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(partial.descriptor_pool)
                        .set_layouts(&set_layouts),
                )
                .context("composite descriptor sets")
        });

        // Write each descriptor set to sample its own frame's HDR + indirect +
        // albedo views, bind the param UBO, and the shared depth image.
        let indirect_layout = if indirect_is_general {
            vk::ImageLayout::GENERAL
        } else {
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
        };
        for i in 0..MAX_FRAMES_IN_FLIGHT {
            let hdr_info = [sampled_image_info(partial.hdr_sampler, partial.hdr[i].view)];
            // NEAREST: preserves per-pixel denoised values; LINEAR would add
            // a second spatial-blur pass on top of what SVGF already applied.
            let indirect_info = [image_info(partial.nearest_sampler, indirect_views[i], indirect_layout)];
            let albedo_info = [sampled_image_info(partial.hdr_sampler, albedo_views[i])];
            let params_info = [vk::DescriptorBufferInfo {
                buffer: partial.param_buffers[i].buffer,
                offset: 0,
                range: param_size,
            }];
            // Depth is shared (not per-frame-in-flight) — the main render pass
            // has finished and transitioned depth to SHADER_READ_ONLY by the
            // time the composite pass runs.
            let depth_info = [depth_read_only_image_info(partial.hdr_sampler, depth_view)];
            let caustic_info = [general_sampled_image_info(partial.nearest_sampler, caustic_views[i])];
            // #1257 / Phase E of #1210 — water-side caustic sibling.
            // Same R32_UINT sampler (NEAREST) as the binding-5 caustic.
            let water_caustic_info = [general_sampled_image_info(partial.nearest_sampler, water_caustic_views[i])];
            let volumetric_info = [general_sampled_image_info(partial.hdr_sampler, volumetric_views[i])];
            let bloom_info = [general_sampled_image_info(partial.hdr_sampler, bloom_views[i])];
            let local_fire_params_info = [vk::DescriptorBufferInfo {
                buffer: local_fire.params[i],
                offset: 0,
                range: vk::WHOLE_SIZE,
            }];
            let local_fire_state_info = [general_sampled_image_info(partial.hdr_sampler, local_fire.state[i])];
            let local_fire_optical_info = [general_sampled_image_info(partial.hdr_sampler, local_fire.optical[i])];
            let local_fire_irradiance_info = [general_sampled_image_info(partial.hdr_sampler, local_fire.irradiance[i])];
            let local_fire_bricks_info = [vk::DescriptorBufferInfo {
                buffer: local_fire.bricks[i],
                offset: 0,
                range: vk::WHOLE_SIZE,
            }];
            let phase_table_info = [general_sampled_image_info(partial.hdr_sampler, local_fire.phase_table)];
            let cloud_base_info = [sampled_image_info(cloud_noise.sampler, cloud_noise.base)];
            let cloud_detail_info = [sampled_image_info(cloud_noise.sampler, cloud_noise.detail)];
            let shadow_correction_info = [image_info(partial.nearest_sampler, shadow_correction.views[i], shadow_correction.layout)];
            let set = partial.descriptor_sets[i];
            let writes = [
                write_combined_image_sampler(set, 0, &hdr_info),
                write_combined_image_sampler(set, 1, &indirect_info),
                write_combined_image_sampler(set, 2, &albedo_info),
                write_uniform_buffer(set, 3, &params_info),
                write_combined_image_sampler(set, 4, &depth_info),
                write_combined_image_sampler(set, 5, &caustic_info),
                write_combined_image_sampler(set, 6, &volumetric_info),
                write_combined_image_sampler(set, 7, &bloom_info),
                write_combined_image_sampler(set, 8, &water_caustic_info), // #1257
                write_combined_image_sampler(set, 9, &cloud_base_info),
                write_combined_image_sampler(set, 10, &cloud_detail_info),
                write_combined_image_sampler(set, 11, &shadow_correction_info),
                write_uniform_buffer(set, 12, &local_fire_params_info),
                write_combined_image_sampler(set, 13, &local_fire_state_info),
                write_combined_image_sampler(set, 14, &local_fire_optical_info),
                write_combined_image_sampler(set, 15, &local_fire_irradiance_info),
                write_storage_buffer(set, 16, &local_fire_bricks_info),
                write_combined_image_sampler(set, 17, &phase_table_info),
            ];
            // SAFETY: descriptor sets owned by `partial`; writes reference
            // HDR / depth / indirect / albedo / caustic / volumetric /
            // bloom image views — all owned by `partial` or caller-borrowed
            // for the duration of this `new()` call.
            unsafe { device.update_descriptor_sets(&writes, &[]) };
            partial.write_far_sun_descriptors(device, i, transparency_views[i]);
        }
        Ok(())
    }
    /// Stages 8-9: the shader modules and composite graphics pipelines. Builds into `partial`; on a failure `try_or_cleanup!` has already
    /// torn `partial` down, so the caller only propagates the error.
    fn build_pipelines(
        partial: &mut Self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        pipeline_cache: vk::PipelineCache,
        extents: FrameExtentSet,
    ) -> Result<()> {
        // ── 8. Shader modules ────────────────────────────────────────
        partial.vert_module = try_or_cleanup!(
            partial,
            device,
            allocator,
            super::pipeline::load_shader_module(device, COMPOSITE_VERT_SPV)
        );
        partial.frag_module = try_or_cleanup!(
            partial,
            device,
            allocator,
            super::pipeline::load_shader_module(device, COMPOSITE_FRAG_SPV)
        );

        // ── 9. Graphics pipeline ─────────────────────────────────────
        let entry_point = c"main";
        // VkBool32 values for LOCAL_FIRE_SUNLIT (0) and LOCAL_FIRE_ENABLED (1).
        let spec_entries = [0, 1].map(|id| {
            vk::SpecializationMapEntry::default()
                .constant_id(id)
                .offset(id * std::mem::size_of::<u32>() as u32)
                .size(std::mem::size_of::<u32>())
        });
        // Order: sunlit, sunless, no local march.
        let spec_data = [[1u32, 1], [0, 1], [1, 0]].map(|flags| flags.map(u32::to_ne_bytes));
        let specs = spec_data.each_ref().map(|data| {
            vk::SpecializationInfo::default()
                .map_entries(&spec_entries)
                .data(data.as_flattened())
        });
        let stages = specs.each_ref().map(|spec| {
            composite_stages(partial.vert_module, partial.frag_module, entry_point, spec)
        });

        // No vertex input — the fullscreen triangle is generated in the
        // vertex shader from gl_VertexIndex.
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();

        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST)
            .primitive_restart_enable(false);

        // Both VIEWPORT and SCISSOR are declared dynamic below (and
        // the caller's `dispatch()` sets them every frame via
        // `cmd_set_viewport` / `cmd_set_scissor`), so the `viewports`
        // / `scissors` arrays in `PipelineViewportStateCreateInfo`
        // are ignored at pipeline-create time per the Vulkan spec.
        // Only the counts matter. See audit PIPE-1 / #578.
        let viewport_state = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);

        let rasterizer = vk::PipelineRasterizationStateCreateInfo::default()
            .depth_clamp_enable(false)
            .rasterizer_discard_enable(false)
            .polygon_mode(vk::PolygonMode::FILL)
            .line_width(1.0)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .depth_bias_enable(false);

        let multisampling = vk::PipelineMultisampleStateCreateInfo::default()
            .sample_shading_enable(false)
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);

        // No depth test/write — fullscreen triangle covers everything.
        let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(false)
            .depth_write_enable(false);

        let scene_blend = vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA)
            .blend_enable(false);
        let mask_blend = super::pipeline::fsr_mask_max_attachment();
        let color_blend_attachments = [scene_blend, mask_blend, mask_blend];
        let color_blending = vk::PipelineColorBlendStateCreateInfo::default()
            .logic_op_enable(false)
            .attachments(&color_blend_attachments);

        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic_state =
            vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

        let pipeline_info = vk::GraphicsPipelineCreateInfo::default()
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport_state)
            .rasterization_state(&rasterizer)
            .multisample_state(&multisampling)
            .depth_stencil_state(&depth_stencil)
            .color_blend_state(&color_blending)
            .dynamic_state(&dynamic_state)
            .layout(partial.pipeline_layout)
            .render_pass(partial.composite_render_pass)
            .subpass(0);
        let pipeline_infos = stages.each_ref().map(|stages| pipeline_info.stages(stages));

        // SAFETY: all infos reference partial.{vert_module,
        // frag_module, pipeline_layout, composite_render_pass} all
        // created above, and the specialization data outlives the call.
        // pipeline_cache is caller-provided.
        match unsafe {
            device.create_graphics_pipelines(pipeline_cache, &pipeline_infos, None)
        } {
            Ok(pipelines) => {
                partial.pipeline = pipelines[0];
                partial.pipeline_sunless = pipelines[1];
                partial.pipeline_no_fire = pipelines[2];
            }
            Err((built, e)) => {
                // #6834 — a multi-pipeline create can report an error and still
                // return valid handles for the entries that built (the failed
                // ones are VK_NULL_HANDLE). Hand them to `partial` so its
                // null-guarded `destroy` frees them instead of leaking.
                [partial.pipeline, partial.pipeline_sunless, partial.pipeline_no_fire] =
                    surviving_composite_pipelines(&built);
                // SAFETY: cleanup-on-error.
                unsafe { partial.destroy(device, allocator) };
                return Err(anyhow::anyhow!("composite graphics pipeline: {e}"));
            }
        }

        log::info!(
            "Scene-composition pipeline created at {}x{} (output {}x{} handled downstream)",
            extents.render.width,
            extents.render.height,
            extents.output.width,
            extents.output.height,
        );
        Ok(())
    }

    /// Record the exterior sun occlusion pass or establish the idle output layout.
    ///
    /// # Safety
    ///
    /// The main pass must have ended and the previous use of `frame` must be fenced.
    pub(super) unsafe fn dispatch_far_sun(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
        projection: Option<FarSunProjection>,
    ) {
        let image = self.far_sun_occlusion[frame].image;
        // SAFETY: this frame slot is fenced before recording. Discard the
        // old contents and establish the layout even when composite will
        // skip reading the inactive term. The main pass's outgoing
        // dependency covers the depth and transparency samples.
        unsafe {
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[image_barrier_undef_to_general(image)],
            );
            if let Some(projection) = projection {
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.far_sun_pipeline);
                device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::COMPUTE,
                    self.pipeline_layout,
                    0,
                    &[self.descriptor_sets[frame]],
                    &[],
                );
                device.cmd_push_constants(
                    cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    super::buffer::byte_view(std::slice::from_ref(&projection)),
                );
                device.cmd_dispatch(
                    cmd,
                    self.render_extent.width.div_ceil(crate::shader_constants::WORKGROUP_X),
                    self.render_extent.height.div_ceil(crate::shader_constants::WORKGROUP_Y),
                    1,
                );
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[image_barrier_general_write_to_read(image)],
                );
            }
        }
    }

    /// Compose the complete render-resolution linear-HDR scene, with the
    /// local-fire mode obtained from this frame's volumetrics pass.
    ///
    /// # Safety
    ///
    /// `cmd` must be recording outside a render pass and `frame` must be
    /// smaller than `MAX_FRAMES_IN_FLIGHT`. Use `Disabled` only when the
    /// frame has no local fire to composite.
    pub(crate) unsafe fn dispatch_local_fire(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
        bindless_set: vk::DescriptorSet,
        local_fire: LocalFireMode,
    ) {
        let clear_values = [
            vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.0, 0.0, 0.0, 1.0],
                },
            },
            vk::ClearValue {
                color: vk::ClearColorValue { float32: [0.0; 4] },
            },
            vk::ClearValue {
                color: vk::ClearColorValue { float32: [0.0; 4] },
            },
        ];
        let rp_begin = vk::RenderPassBeginInfo::default()
            .render_pass(self.composite_render_pass)
            .framebuffer(self.composite_framebuffers[frame])
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: self.render_extent,
            })
            .clear_values(&clear_values);
        // SAFETY: caller of `dispatch` (unsafe fn) guarantees `cmd` is a
        // recording command buffer and `frame < MAX_FRAMES_IN_FLIGHT`. The
        // render pass + pipeline + descriptor sets are owned by `self`.
        unsafe {
            device.cmd_begin_render_pass(cmd, &rp_begin, vk::SubpassContents::INLINE);
            device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                match local_fire {
                    LocalFireMode::Disabled => self.pipeline_no_fire,
                    LocalFireMode::Sunless => self.pipeline_sunless,
                    LocalFireMode::Sunlit => self.pipeline,
                },
            );

            let viewport = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: self.render_extent.width as f32,
                height: self.render_extent.height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            device.cmd_set_viewport(cmd, 0, &[viewport]);
            let scissor = vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: self.render_extent,
            };
            device.cmd_set_scissor(cmd, 0, &[scissor]);

            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[self.descriptor_sets[frame], bindless_set],
                &[],
            );

            // Fullscreen triangle: 3 vertices, no bound vertex buffer.
            device.cmd_draw(cmd, 3, 1, 0, 0);

            device.cmd_end_render_pass(cmd);
        }
    }

    /// Recreate render-resolution images and framebuffers on resize. Caller
    /// must also pass the new
    /// indirect + albedo views (SVGF/GBuffer just recreated them).
    ///
    /// **Signature parity with [`Self::new`]** (REN-D10-NEW-08, audit
    /// 2026-05-09): every view list the constructor takes —
    /// `indirect_views`, `albedo_views`, `caustic_views`,
    /// `volumetric_views`, `bloom_views` — must also appear here so a
    /// future descriptor set rewrite covers every binding the
    /// constructor wires. Pre-fix the audit flagged this as drift
    /// when the volumetrics + bloom views were missing from the
    /// recreate path; the parity is restored. The parameters
    /// [`Self::new`] takes but this method does NOT (pipeline_cache,
    /// bindless_layout) are device-owned immutable
    /// state that survives the swapchain resize, so re-passing them
    /// would be redundant.
    pub fn recreate_on_resize(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        inputs: CompositeInputs,
        extents: FrameExtentSet,
    ) -> Result<()> {
        let CompositeInputs {
            indirect_views,
            indirect_is_general,
            albedo_views,
            depth_view,
            caustic_views,
            water_caustic_views,
            volumetric_views,
            local_fire,
            bloom_views,
            reactive_views,
            transparency_views,
            shadow_correction,
            cloud_noise,
        } = inputs;
        // Destroy old framebuffers
        // SAFETY (the three destroy loops below): `recreate_on_resize`
        // runs from the fenced swapchain-resize path
        // (`VulkanContext::recreate_swapchain` waits both frames-in-flight
        // first). Old framebuffer / view / image handles are unreferenced
        // by any in-flight command.
        for &fb in &self.composite_framebuffers {
            // SAFETY: `fb` was created by this device and is destroyed here
            // at teardown, when the device is idle (frames-in-flight fenced /
            // device_wait_idle), so no in-flight command buffer references it.
            unsafe { device.destroy_framebuffer(fb, None) };
        }
        self.composite_framebuffers.clear();

        // Destroy old HDR images
        for mut image in self.hdr.drain(..).chain(self.scene.drain(..)).chain(self.far_sun_occlusion.drain(..)) {
            // #3860 — view, image and slab in one call, in that order.
            image.destroy(device, allocator);
        }

        self.render_extent = extents.render;

        // Recreate HDR images. On partial failure, clean up any
        // already-allocated new resources. See #283.
        let result = (|| -> Result<()> {
            for i in 0..MAX_FRAMES_IN_FLIGHT {
                // #3860 — the third copy of the chain in this file (init had
                // two, resize has this one).
                self.hdr.push(GpuImage::create(
                    device,
                    allocator,
                    &GpuImageDesc::color_2d(
                        &format!("composite hdr {i}"),
                        extents.render.width,
                        extents.render.height,
                        HDR_FORMAT,
                        vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                    ),
                )?);
            }

            for i in 0..MAX_FRAMES_IN_FLIGHT {
                // #3860 — the fourth copy; same usage set as the init path
                // (see the #2796 note there for why `STORAGE` is on it).
                self.scene.push(GpuImage::create(
                    device,
                    allocator,
                    &GpuImageDesc::color_2d(
                        &format!("composite scene {i}"),
                        extents.render.width,
                        extents.render.height,
                        HDR_FORMAT,
                        vk::ImageUsageFlags::COLOR_ATTACHMENT
                            | vk::ImageUsageFlags::SAMPLED
                            | vk::ImageUsageFlags::TRANSFER_SRC
                            | vk::ImageUsageFlags::STORAGE,
                    ),
                )?);
            }
            self.create_far_sun_targets(device, allocator)?;

            // Rewrite descriptor sets to point at the new HDR, indirect,
            // albedo views, and updated depth view. Params UBO buffers are unchanged.
            let param_size = std::mem::size_of::<CompositeParams>() as vk::DeviceSize;
            let indirect_layout = if indirect_is_general {
                vk::ImageLayout::GENERAL
            } else {
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
            };
            for i in 0..MAX_FRAMES_IN_FLIGHT {
                let hdr_info = [sampled_image_info(self.hdr_sampler, self.hdr[i].view)];
                // NEAREST: preserves per-pixel SVGF denoised values.
                let indirect_info = [image_info(self.nearest_sampler, indirect_views[i], indirect_layout)];
                let albedo_info = [sampled_image_info(self.hdr_sampler, albedo_views[i])];
                let params_info = [vk::DescriptorBufferInfo {
                    buffer: self.param_buffers[i].buffer,
                    offset: 0,
                    range: param_size,
                }];
                let depth_info = [depth_read_only_image_info(self.hdr_sampler, depth_view)];
                let caustic_info = [general_sampled_image_info(self.nearest_sampler, caustic_views[i])];
                // #1257 / Phase E of #1210 — water-side caustic sibling.
                let water_caustic_info = [general_sampled_image_info(self.nearest_sampler, water_caustic_views[i])];
                let volumetric_info = [general_sampled_image_info(self.hdr_sampler, volumetric_views[i])];
                let bloom_info = [general_sampled_image_info(self.hdr_sampler, bloom_views[i])];
                let local_fire_params_info = [vk::DescriptorBufferInfo {
                    buffer: local_fire.params[i],
                    offset: 0,
                    range: vk::WHOLE_SIZE,
                }];
                let local_fire_state_info = [general_sampled_image_info(self.hdr_sampler, local_fire.state[i])];
                let local_fire_optical_info = [general_sampled_image_info(self.hdr_sampler, local_fire.optical[i])];
                let local_fire_irradiance_info = [general_sampled_image_info(self.hdr_sampler, local_fire.irradiance[i])];
                let local_fire_bricks_info = [vk::DescriptorBufferInfo {
                    buffer: local_fire.bricks[i],
                    offset: 0,
                    range: vk::WHOLE_SIZE,
                }];
                let phase_table_info = [general_sampled_image_info(self.hdr_sampler, local_fire.phase_table)];
                // Typed [_; 18] array — compile catches divergence from the
                // 18-binding layout. Init path at the post-`new()` writer
                // above mirrors this exact shape.
                let cloud_base_info = [sampled_image_info(cloud_noise.sampler, cloud_noise.base)];
                let cloud_detail_info = [sampled_image_info(cloud_noise.sampler, cloud_noise.detail)];
                let shadow_correction_info = [image_info(self.nearest_sampler, shadow_correction.views[i], shadow_correction.layout)];
                let set = self.descriptor_sets[i];
                let writes: [vk::WriteDescriptorSet; 18] = [
                    write_combined_image_sampler(set, 0, &hdr_info),
                    write_combined_image_sampler(set, 1, &indirect_info),
                    write_combined_image_sampler(set, 2, &albedo_info),
                    write_uniform_buffer(set, 3, &params_info),
                    write_combined_image_sampler(set, 4, &depth_info),
                    write_combined_image_sampler(set, 5, &caustic_info),
                    write_combined_image_sampler(set, 6, &volumetric_info),
                    write_combined_image_sampler(set, 7, &bloom_info),
                    write_combined_image_sampler(set, 8, &water_caustic_info),
                    write_combined_image_sampler(set, 9, &cloud_base_info),
                    write_combined_image_sampler(set, 10, &cloud_detail_info),
                    write_combined_image_sampler(set, 11, &shadow_correction_info),
                    write_uniform_buffer(set, 12, &local_fire_params_info),
                    write_combined_image_sampler(set, 13, &local_fire_state_info),
                    write_combined_image_sampler(set, 14, &local_fire_optical_info),
                    write_combined_image_sampler(set, 15, &local_fire_irradiance_info),
                    write_storage_buffer(set, 16, &local_fire_bricks_info),
                    write_combined_image_sampler(set, 17, &phase_table_info),
                ];
                // SAFETY: descriptor sets owned by `self`; writes
                // reference freshly-recreated HDR views (owned by `self`)
                // and caller-borrowed indirect / albedo / depth /
                // caustic / volumetric / bloom views.
                unsafe { device.update_descriptor_sets(&writes, &[]) };
                self.write_far_sun_descriptors(device, i, transparency_views[i]);
            }

            // Recreate per-frame scene-composition framebuffers.
            for i in 0..MAX_FRAMES_IN_FLIGHT {
                let attachments = [self.scene[i].view, reactive_views[i], transparency_views[i]];
                let fb_info = vk::FramebufferCreateInfo::default()
                    .render_pass(self.composite_render_pass)
                    .attachments(&attachments)
                    .width(extents.render.width)
                    .height(extents.render.height)
                    .layers(1);
                // SAFETY: `fb_info` references `self.composite_render_pass`
                // (live) and `view` owned by this pipeline.
                let fb = unsafe { device.create_framebuffer(&fb_info, None)? };
                self.composite_framebuffers.push(fb);
            }

            Ok(())
        })(); // end of closure
        if let Err(ref e) = result {
            log::error!("Composite recreate partial failure: {e} — cleaning up");
            // Clean up only the recreatable resources (HDR images +
            // framebuffers), NOT the pipeline/render-pass/descriptors.
            // SAFETY (the destroy loops below): fenced-resize path —
            // `VulkanContext::recreate_swapchain` waits both
            // frames-in-flight before reaching this branch, so no
            // in-flight command references any of the partially-allocated
            // recreate state.
            for &fb in &self.composite_framebuffers {
                // SAFETY: `fb` was created by this device and is destroyed here
                // at teardown, when the device is idle (frames-in-flight fenced /
                // device_wait_idle), so no in-flight command buffer references it.
                unsafe { device.destroy_framebuffer(fb, None) };
            }
            self.composite_framebuffers.clear();
            for mut image in self.hdr.drain(..).chain(self.scene.drain(..)).chain(self.far_sun_occlusion.drain(..)) {
                // #3860 — the resize path's four teardown loops become one.
                // Device is idle here (fenced resize), so no in-flight command
                // references these handles.
                image.destroy(device, allocator);
            }
        }
        result
    }

    /// Upload per-frame composite parameters (fog state, etc.) to the
    /// frame's UBO. Call once per frame before `dispatch`.
    pub fn upload_params(
        &mut self,
        device: &ash::Device,
        frame: usize,
        params: &CompositeParams,
    ) -> Result<()> {
        // The shader only reads entries below `sky_aperture_count.x`. Keep
        // the fixed std140 block allocation/layout, but avoid copying and
        // flushing the unused 12 KB aperture tail on ordinary frames.
        //
        // #6836 — the aperture array is NOT the struct's tail: `view_proj`
        // follows it (appended last by #6486), so a prefix alone never reaches
        // it (not even with all `MAX_SKY_APERTURES` populated -- the prefix ends
        // exactly at its offset). The plan below always adds the trailing member.
        let bytes = crate::vulkan::buffer::byte_view(std::slice::from_ref(params));
        for range in composite_upload_ranges(params.sky_aperture_count[0] as usize) {
            self.param_buffers[frame].write_mapped_at(device, range.start, &bytes[range])?;
        }
        Ok(())
    }

    /// The HDR colour views, one per frame in flight.
    ///
    /// #3860 — replaces the `pub hdr_image_views` field. Three call sites
    /// cloned it as a `Vec`; they now ask for the Vec they wanted.
    pub fn hdr_views(&self) -> Vec<vk::ImageView> {
        self.hdr.iter().map(|image| image.view).collect()
    }

    /// The composited scene view for one frame in flight.
    pub fn scene_view(&self, frame: usize) -> vk::ImageView {
        self.scene[frame].view
    }

    /// All composited scene views, one per frame in flight (#3572 — the
    /// TAA resolve input at pipeline-construction time).
    pub fn scene_views(&self) -> Vec<vk::ImageView> {
        self.scene.iter().map(|image| image.view).collect()
    }

    pub fn scene_image(&self, frame: usize) -> vk::Image {
        self.scene[frame].image
    }

    /// Destroy all Vulkan objects. Must be called before the device/allocator
    /// are dropped. Safe to call on partially-initialized state.
    ///
    /// # Safety
    ///
    /// Caller must ensure `device` and `allocator` are valid and live, the
    /// device is not lost, and that no object owned by `self` is still in use
    /// by an in-flight command buffer.
    pub unsafe fn destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        // SAFETY (whole function): caller of `destroy` (unsafe fn)
        // guarantees no in-flight command buffer references any object
        // owned by `self`. Per-handle `if != null()` guards make this
        // safe to call on partially-initialised state from
        // `try_or_cleanup`.
        for buf in &mut self.param_buffers {
            buf.destroy(device, allocator);
        }
        self.param_buffers.clear();
        // SAFETY: the whole-function contract (the device is idle at teardown, so no in-flight
        // command buffer references these); `destroy_pass_object_sets` skips null handles and nulls
        // what it destroys (#6371).
        unsafe {
            super::descriptors::destroy_pass_object_sets(
                device,
                super::descriptors::PassHandleSets {
                    pipelines: &mut [
                        &mut self.pipeline,
                        &mut self.pipeline_sunless,
                        &mut self.pipeline_no_fire,
                        &mut self.far_sun_pipeline,
                    ],
                    layouts: &mut [&mut self.pipeline_layout],
                    pool: &mut self.descriptor_pool,
                    set_layouts: &mut [&mut self.descriptor_set_layout],
                },
            )
        };
        if self.vert_module != vk::ShaderModule::null() {
            // SAFETY: `vert_module` was created by this device and is destroyed here
            // at teardown, when the device is idle (frames-in-flight fenced /
            // device_wait_idle), so no in-flight command buffer references it.
            unsafe { device.destroy_shader_module(self.vert_module, None) };
        }
        if self.frag_module != vk::ShaderModule::null() {
            // SAFETY: `frag_module` was created by this device and is destroyed here
            // at teardown, when the device is idle (frames-in-flight fenced /
            // device_wait_idle), so no in-flight command buffer references it.
            unsafe { device.destroy_shader_module(self.frag_module, None) };
        }
        for &fb in &self.composite_framebuffers {
            // SAFETY: `fb` was created by this device and is destroyed here
            // at teardown, when the device is idle (frames-in-flight fenced /
            // device_wait_idle), so no in-flight command buffer references it.
            unsafe { device.destroy_framebuffer(fb, None) };
        }
        self.composite_framebuffers.clear();
        if self.composite_render_pass != vk::RenderPass::null() {
            // SAFETY: `composite_render_pass` was created by this device and is destroyed here
            // at teardown, when the device is idle (frames-in-flight fenced /
            // device_wait_idle), so no in-flight command buffer references it.
            unsafe { device.destroy_render_pass(self.composite_render_pass, None) };
        }
        if self.hdr_sampler != vk::Sampler::null() {
            // SAFETY: `hdr_sampler` was created by this device and is destroyed here
            // at teardown, when the device is idle (frames-in-flight fenced /
            // device_wait_idle), so no in-flight command buffer references it.
            unsafe { device.destroy_sampler(self.hdr_sampler, None) };
        }
        if self.nearest_sampler != vk::Sampler::null() {
            // SAFETY: `nearest_sampler` was created by this device and is destroyed here
            // at teardown, when the device is idle (frames-in-flight fenced /
            // device_wait_idle), so no in-flight command buffer references it.
            unsafe { device.destroy_sampler(self.nearest_sampler, None) };
        }
        for mut image in self.hdr.drain(..).chain(self.scene.drain(..)).chain(self.far_sun_occlusion.drain(..)) {
            // #3860 — the teardown path's four loops become one. Device is
            // idle here (frames-in-flight fenced / device_wait_idle), so no
            // in-flight command buffer references these handles.
            image.destroy(device, allocator);
        }
    }
}

#[cfg(test)]
mod composite_params_layout_tests {
    //! Guards against drift between the Rust `CompositeParams` struct and
    //! the `CompositeParams` block declared in `composite.frag`. The
    //! descriptor-set reflection from #427 cross-checks bindings at
    //! startup, but the field offsets inside the UBO block are invisible
    //! to Vulkan — a silent reorder would miscompute fog distance etc.
    //! until someone notices visually. Offsets follow std140 layout,
    //! which for an all-vec4/mat4 block is just the sum of the field
    //! sizes in declaration order.

    /// #3993 — `memory-budget.md` is the page every other subsystem's
    /// budgeting is derived from, and until now it counted neither of this
    /// pipeline's two screen-sized image families nor the depth pair. The
    /// G-buffer roll-up row even carried an exclusion clause pointing at a
    /// section that did not exist.
    ///
    /// Pins the ledger against the live constant so a third image family, or a
    /// format change, fails here instead of drifting off the page. Both halves
    /// are checked: the published colour constant and the section's 40 B/px
    /// total, which also covers the depth pair the constant does not.
    #[test]
    fn composite_bytes_per_pixel_matches_the_memory_budget_ledger() {
        const DOC: &str = include_str!("../../../../docs/engine/memory-budget.md");

        // Two families x 8 B/px x 2 frames in flight.
        assert_eq!(
            COMPOSITE_BYTES_PER_PIXEL, 32,
            "COMPOSITE_BYTES_PER_PIXEL no longer describes two HDR_FORMAT \
             families across MAX_FRAMES_IN_FLIGHT — update the ledger section \
             with it (#3993)"
        );
        assert_eq!(
            HDR_FORMAT,
            vk::Format::R16G16B16A16_SFLOAT,
            "the ledger's 8 B/px rows assume RGBA16F (#3993)"
        );

        let section = DOC
            .split_once("### Composite HDR intermediates + depth")
            .expect(
                "memory-budget.md must carry the composite/depth section — it is \
                 the row the G-buffer exclusion clause points at (#3993)",
            )
            .1;
        let section = section.split("\n### ").next().expect("section body");
        assert!(
            section.contains("| **Total** | | | | **40** |"),
            "the composite/depth section must still total 40 B/px — 32 for the \
             two HDR families plus 8 for depth + depth-history (#3993)"
        );
        for row in [
            "`hdr_images`",
            "`scene_images`",
            "`depth_image`",
            "`depth_history_image`",
        ] {
            assert!(
                section.contains(row),
                "the composite/depth ledger lost its {row} row (#3993)"
            );
        }

        // The exclusion clause that used to point nowhere.
        assert!(
            !DOC.contains("**not** counting the separate HDR colour"),
            "the G-buffer row still disclaims the HDR/depth attachments as \
             uncounted, but they have their own row now (#3993)"
        );
    }

    /// #3993 sibling — `ClusterCullPipeline`'s light-index buffers are fixed
    /// size rather than resolution-scaled, which is why they were missed. The
    /// arithmetic is pinned against the live constants, not the prose.
    #[test]
    fn cluster_light_index_ledger_matches_the_live_constants() {
        use crate::shader_constants::{MAX_LIGHTS_PER_CLUSTER, TOTAL_CLUSTERS};
        const DOC: &str = include_str!("../../../../docs/engine/memory-budget.md");

        let per_fif = TOTAL_CLUSTERS as u64 * MAX_LIGHTS_PER_CLUSTER as u64 * 4;
        let total_mb = (per_fif * super::super::sync::MAX_FRAMES_IN_FLIGHT as u64) as f64 / 1.0e6;
        assert!(
            (total_mb - 14.2).abs() < 0.2,
            "cluster light-index buffers are now {total_mb:.1} MB total, but \
             memory-budget.md still says ~14 MB (#3993)"
        );
        assert!(
            DOC.contains("### Cluster light-index buffers"),
            "memory-budget.md must still ledger the cluster light-index \
             buffers (#3993)"
        );
    }

    use super::*;
    use std::mem::{offset_of, size_of};

    fn rust_struct_fields(source: &str, name: &str) -> Vec<String> {
        let marker = format!("pub struct {name} {{");
        let body = source
            .split_once(&marker)
            .unwrap_or_else(|| panic!("Rust struct {name} must exist"))
            .1
            .split_once("\n}")
            .expect("Rust struct body must close")
            .0;
        body.lines()
            .filter_map(|line| {
                let line = line.trim();
                let field = line.strip_prefix("pub ")?.split_once(':')?.0.trim();
                Some(field.to_string())
            })
            .collect()
    }

    fn glsl_fields(source: &str, marker: &str) -> Vec<String> {
        let body = source
            .split_once(marker)
            .unwrap_or_else(|| panic!("GLSL declaration {marker} must exist"))
            .1
            .split_once('}')
            .expect("GLSL declaration must close")
            .0;
        let uncommented = body
            .lines()
            .map(|line| line.split("//").next().unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n");
        uncommented
            .split(';')
            .filter_map(|declaration| {
                let declaration = declaration.trim();
                if declaration.is_empty() {
                    return None;
                }
                let name = declaration.split_whitespace().last()?;
                Some(name.split('[').next().unwrap_or(name).to_string())
            })
            .collect()
    }

    /// #4848 / #4778 — size and Rust offsets alone cannot catch a GLSL-only
    /// transposition between same-typed vec4 members. Pin each UBO and struct
    /// declaration order against the corresponding host declaration.
    #[test]
    fn composite_and_volumetrics_uniforms_match_rust_field_order() {
        let composite_rs = crate::source_scan::production_text(include_str!("composite.rs"));
        let composite_glsl = include_str!("../../shaders/composite.frag");
        let volumetrics_rs = include_str!("volumetrics.rs");
        let volumetrics_glsl = crate::source_scan::volumetrics_inject_glsl();

        for (name, rust, glsl, marker) in [
            (
                "SkyAperture",
                rust_struct_fields(composite_rs, "CompositeSkyAperture"),
                glsl_fields(composite_glsl, "struct SkyAperture {"),
                "struct SkyAperture {",
            ),
            (
                "CompositeParams",
                rust_struct_fields(composite_rs, "CompositeParams"),
                glsl_fields(composite_glsl, "uniform CompositeParams {"),
                "uniform CompositeParams {",
            ),
            (
                "VolumetricsParams",
                rust_struct_fields(volumetrics_rs, "VolumetricsParams"),
                glsl_fields(volumetrics_glsl, "uniform VolumetricsParams {"),
                "uniform VolumetricsParams {",
            ),
        ] {
            assert_eq!(
                rust, glsl,
                "{name} Rust fields must match GLSL declaration order at {marker}"
            );
        }
    }

    #[test]
    fn aperture_projection_rejects_offscreen_and_behind_camera_planes() {
        use byroredux_core::math::camera::rh::proj::directx::perspective;
        use byroredux_core::math::Vec3;
        let projection = perspective(1.0, 1.5, 0.1, 1000.0);
        let mut volume = super::super::volumetrics::GpuFogVolume {
            inverse_rotation: [0.0, 0.0, 0.0, 1.0],
            half_extents_extinction: [1.0, 2.0, 0.5, 0.0],
            ..Default::default()
        };
        for center in [[100.0, 0.0, -10.0, 2.0], [0.0, 0.0, 10.0, 2.0]] {
            volume.center_shape = center;
            assert!(prepare_sky_aperture(&volume, Vec3::ZERO, Vec3::ZERO, projection).is_none());
        }
        volume.center_shape = [0.0, 0.0, -10.0, 2.0];
        let aperture = prepare_sky_aperture(&volume, Vec3::ZERO, Vec3::ZERO, projection).unwrap();
        assert!(
            aperture.half_extents[3] < 0.5,
            "visible plane needs a bounded screen region"
        );
        assert_eq!(aperture.camera_local_origin[..3], [0.0, 0.0, 10.0]);
    }

    #[test]
    fn aperture_screen_bounds_preserve_brute_force_ray_hits() {
        use byroredux_core::math::camera::rh::{proj::directx::perspective, view::look_at_mat4};
        use byroredux_core::math::{Quat, Vec2, Vec3};
        let camera = Vec3::new(4100.0, 20.0, 8190.0);
        let render_origin = Vec3::new(4096.0, 0.0, 8192.0);
        let relative_camera = camera - render_origin;
        let view = look_at_mat4(relative_camera, relative_camera - Vec3::Z, Vec3::Y);
        let mut hits = 0;
        for y_flip in [1.0, -1.0] {
            let mut projection = perspective(1.0, 1.5, 0.1, 1000.0);
            projection.y_axis.y *= y_flip;
            let vp = projection * view;
            let inverse_vp = vp.inverse();
            for angle in [0.0, 0.4, 1.45] {
                let rotation = Quat::from_rotation_y(angle);
                for x in [-30.0, 0.0, 12.0] {
                    for z in [-30.0, -0.01, 30.0] {
                        let center = camera + Vec3::new(x, 0.0, z);
                        let volume = super::super::volumetrics::GpuFogVolume {
                            center_shape: [center.x, center.y, center.z, 2.0],
                            half_extents_extinction: [8.0, 5.0, 1.0, 0.0],
                            inverse_rotation: rotation.conjugate().to_array(),
                            ..Default::default()
                        };
                        let aperture = prepare_sky_aperture(&volume, camera, render_origin, vp);
                        let local_origin = rotation.conjugate() * (camera - center);
                        for py in 0..37 {
                            for px in 0..65 {
                                let uv = Vec2::new(px as f32 / 64.0, py as f32 / 36.0);
                                let world =
                                    inverse_vp * (uv * 2.0 - Vec2::ONE).extend(1.0).extend(1.0);
                                let ray = (world.truncate() / world.w.abs().max(1.0e-6)
                                    - relative_camera)
                                    .normalize();
                                let local_ray = rotation.conjugate() * ray;
                                if local_ray.z.abs() <= 1.0e-5 {
                                    continue;
                                }
                                let reach = -local_origin.z / local_ray.z;
                                let hit = local_origin + reach * local_ray;
                                if reach <= 0.05
                                    || reach > 1000.0
                                    || hit.x.abs() > 8.0
                                    || hit.y.abs() > 5.0
                                {
                                    continue;
                                }
                                hits += 1;
                                let prepared =
                                    aperture.as_ref().expect("a visible ray hit was culled");
                                let screen_center = Vec2::new(
                                    prepared.camera_local_origin[3],
                                    prepared.half_extents[2],
                                );
                                assert!(
                                    (uv - screen_center).abs().max_element()
                                        <= prepared.half_extents[3],
                                    "screen bound lost hit at {uv:?}, angle={angle} center={center:?}"
                                );
                                assert!(
                                    (Vec3::from_slice(&prepared.camera_local_origin[..3])
                                        - local_origin)
                                        .length()
                                        < 1.0e-4
                                );
                            }
                        }
                    }
                }
            }
        }
        assert!(
            hits > 1000,
            "comparison needs substantial visible coverage: {hits}"
        );
    }

    #[test]
    fn aperture_screen_reject_precedes_shader_rotation() {
        let shader = include_str!("../../shaders/composite.frag");
        let body = shader
            .split("bool skyThroughAuthoredWindow(")
            .nth(1)
            .unwrap()
            .split("void main()")
            .next()
            .unwrap();
        let reject = body.find("greaterThan(abs(uv - screenCenter)").unwrap();
        let rotate = body.find("rotateByApertureQuaternion(").unwrap();
        assert!(reject < rotate);
        assert_eq!(body.matches("rotateByApertureQuaternion(").count(), 1);
        assert!(body.contains("vec3 localOrigin = aperture.camera_local_origin.xyz;"));
    }

    #[test]
    fn clear_depth_apertures_are_not_limited_by_authored_fog_far() {
        let shader = include_str!("../../shaders/composite.frag");
        let body = shader
            .split("bool skyThroughAuthoredWindow(")
            .nth(1)
            .unwrap()
            .split("void main()")
            .next()
            .unwrap();
        assert!(body.contains("surfaceDistance = hasSurface"));
        assert!(body.contains("uintBitsToFloat(0x7f800000u)"));
        assert!(body.contains("reach > surfaceDistance + FOG_APERTURE_RIM_PLANE_TOLERANCE_BU"));
    }

    #[test]
    fn composite_params_is_16_byte_aligned_std140_shape() {
        // Every field is vec4 (16 B) or mat4 (64 B = 4 × vec4). std140
        // requires vec4 alignment on both, so offsets are trivially
        // 16-byte-aligned sums.
        assert_eq!(offset_of!(CompositeParams, fog_color), 0);
        assert_eq!(offset_of!(CompositeParams, fog_params), 16);
        assert_eq!(offset_of!(CompositeParams, depth_params), 32);
        assert_eq!(offset_of!(CompositeParams, volume_params), 48);
        assert_eq!(offset_of!(CompositeParams, height_fog_params), 64);
        assert_eq!(offset_of!(CompositeParams, sky_zenith), 80);
        assert_eq!(offset_of!(CompositeParams, sky_horizon), 96);
        // #541 — `sky_lower` slotted between `sky_horizon` and
        // `sun_dir`. Every subsequent field shifts by 16 B; the GLSL
        // declaration in `composite.frag` is updated in lockstep.
        assert_eq!(offset_of!(CompositeParams, sky_lower), 112);
        assert_eq!(offset_of!(CompositeParams, sun_dir), 128);
        assert_eq!(offset_of!(CompositeParams, sun_color), 144);
        assert_eq!(offset_of!(CompositeParams, cloud_params), 160);
        assert_eq!(offset_of!(CompositeParams, cloud_params_1), 176);
        // M33.1 — cloud layers 2/3 inserted between cloud_params_1 and
        // camera_pos so the new vec4s slot in cleanly without disturbing
        // the trailing camera_pos + inv_view_proj layout shape.
        assert_eq!(offset_of!(CompositeParams, cloud_params_2), 192);
        assert_eq!(offset_of!(CompositeParams, cloud_params_3), 208);
        // Weather state and the four authored cloud tint vectors sit between
        // the cloud layers and camera pose. Keep these offsets explicit so a
        // future UBO reorder cannot silently corrupt fog or sky reconstruction.
        assert_eq!(offset_of!(CompositeParams, weather_params), 224);
        assert_eq!(offset_of!(CompositeParams, weather_wind), 240);
        assert_eq!(offset_of!(CompositeParams, weather_lightning), 256);
        assert_eq!(offset_of!(CompositeParams, weather_sky), 272);
        assert_eq!(offset_of!(CompositeParams, weather_aurora), 288);
        assert_eq!(offset_of!(CompositeParams, cloud_tint_0), 304);
        assert_eq!(offset_of!(CompositeParams, cloud_tint_1), 320);
        assert_eq!(offset_of!(CompositeParams, cloud_tint_2), 336);
        assert_eq!(offset_of!(CompositeParams, cloud_tint_3), 352);
        assert_eq!(offset_of!(CompositeParams, camera_pos), 368);
        assert_eq!(offset_of!(CompositeParams, inv_view_proj), 384);
        // Underwater post-FX field — appended after inv_view_proj.
        // Same lockstep contract as the cloud_params expansion above:
        // adding a new vec4 here bumps the asserted total by 16 and
        // adds a matching `vec4 underwater;` declaration in the
        // `composite.frag` UBO block. See `composite.frag` end-of-
        // shader underwater branch.
        assert_eq!(offset_of!(CompositeParams, underwater), 448);
        // caustic_flags — appended after underwater (#2508). Same
        // lockstep contract: adding a new vec4 here bumps the asserted
        // total by 16 and adds a matching `vec4 caustic_flags;`
        // declaration in the `composite.frag` UBO block.
        assert_eq!(offset_of!(CompositeParams, caustic_flags), 464);
        // SKYAL appended `sun_illuminance` after `caustic_flags`, so every
        // earlier offset above is unchanged and only the total grows.
        assert_eq!(offset_of!(CompositeParams, sun_illuminance), 480);
        assert_eq!(offset_of!(CompositeParams, cloud_origin), 496);
        assert_eq!(offset_of!(CompositeParams, sky_aperture_count), 512);
        assert_eq!(offset_of!(CompositeParams, sky_apertures), 528);
        assert_eq!(size_of::<CompositeSkyAperture>(), 48);
        assert_eq!(offset_of!(CompositeSkyAperture, camera_local_origin), 0);
        assert_eq!(offset_of!(CompositeSkyAperture, half_extents), 16);
        assert_eq!(offset_of!(CompositeSkyAperture, inverse_rotation), 32);
        // #6486 — `view_proj` follows the aperture array (appended last).
        assert_eq!(
            offset_of!(CompositeParams, view_proj),
            528 + MAX_SKY_APERTURES * 48
        );
        // #7566 — `precipitation_motion` follows `view_proj`.
        assert_eq!(
            offset_of!(CompositeParams, precipitation_motion),
            528 + MAX_SKY_APERTURES * 48 + 64
        );
        // `cloud_state` follows `precipitation_motion`.
        assert_eq!(
            offset_of!(CompositeParams, cloud_state),
            528 + MAX_SKY_APERTURES * 48 + 80
        );
        assert_eq!(
            size_of::<CompositeParams>(),
            528 + MAX_SKY_APERTURES * 48 + 96,
            "CompositeParams window-plane array + view_proj + precipitation motion must match the GLSL UBO"
        );
        assert!(size_of::<CompositeParams>() <= 16 * 1024);
    }

    /// #7566 — the precipitation overlay's wind- and thunder-driven motion
    /// comes from the host's integral; the shader may not rebuild it as a
    /// live rate times the session time.
    #[test]
    fn precipitation_motion_is_not_a_live_rate_times_the_session_time() {
        let shader = include_str!("../../shaders/composite.frag");
        let body = &shader[shader.find("vec3 weather_precipitation(").expect("the overlay")..];
        let body = &body[..body.find("\n}\n").expect("the function ends at a column-0 brace")];
        for retired in ["time * (", "time * burst_rate", "wind.x * time", "weather_wind.y", "weather_params.z * 2.2"] {
            assert!(!body.contains(retired), "weather_precipitation reads `{retired}` again");
        }
        for used in [
            "- params.precipitation_motion.xy;",
            "params.precipitation_motion.z, time * 0.075",
            "floor(params.precipitation_motion.w)",
            "fract(params.precipitation_motion.w)",
        ] {
            assert!(body.contains(used), "weather_precipitation lost `{used}`");
        }
    }

    /// #6486 — the god-ray march reads the forward matrix from the UBO. A shader-side
    /// `inverse()` of `inv_view_proj` recomputes a 4x4 inverse for every submerged
    /// pixel; it must not come back (the CPU already holds the matrix).
    #[test]
    fn composite_shader_never_inverts_a_matrix_per_pixel() {
        let shader = include_str!("../../shaders/composite.frag");
        let code: String = shader
            .lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !code.contains("inverse("),
            "composite.frag must read a matrix from CompositeParams, not invert one per pixel (#6486)"
        );
        assert!(code.contains("mat4 viewProj = params.view_proj;"));
    }

    #[test]
    fn integer_scene_inputs_are_addressed_in_render_space() {
        let shader = include_str!("../../shaders/composite.frag");
        assert!(shader.contains("ivec2 causticSize = textureSize(causticTex, 0).xy;"));
        assert!(shader.contains("texelFetch(causticTex, ivec3(causticPixel, 0), 0)"));
        assert!(!shader.contains("texelFetch(causticTex, ivec2(gl_FragCoord.xy), 0)"));
        assert!(!shader.contains("texelFetch(waterCausticTex, ivec2(gl_FragCoord.xy), 0)"));
    }

    /// Background is the *exact* clear value. A loose epsilon such as 0.9999
    /// is not a harmless float comparison with the engine's long 300k far
    /// plane: it classifies ordinary geometry beyond ~997 game units as
    /// background, bypassing its direct and indirect lighting in composite.
    ///
    /// #3308 moved the comparison itself into
    /// `include/depth_convention.glsl` so it flips with the depth mapping,
    /// which splits this pin in two: composite must use the exact
    /// `depthIsSurface`, and must *not* use the slack `depthIsBackgroundEps`
    /// that SSAO deliberately does. That second half is stronger than the
    /// literal check it replaces — it rejects every epsilon rather than the
    /// two spellings that were enumerated here.
    #[test]
    fn background_classification_uses_exact_clear_depth() {
        let shader = include_str!("../../shaders/composite.frag");

        assert!(shader.contains("float depth = texelFetch(depthTex, ivec2(gl_FragCoord.xy), 0).r;"));
        assert!(shader.contains(r#"#include "include/depth_convention.glsl""#));
        assert!(shader.contains("bool has_surface = depthIsSurface(depth);"));
        assert!(
            !shader.contains("depthIsBackgroundEps"),
            "composite must classify background against the exact clear value, \
             not the slack epsilon variant"
        );
        assert!(shader.contains("bool is_sky = authored_sky || (!has_surface"));
        assert!(shader.contains("bool has_surface = depthIsSurface(depth);"));
        // #2233 — the volumetric/height-fog block used to be gated on
        // `has_surface` alone (sky pixels never got fog, REN-D16-02). It now
        // also runs for `is_sky` so fog extends to the horizon instead of
        // stopping dead at the geometry silhouette; the exact-clear-depth
        // classification this test pins is otherwise unchanged.
        assert!(shader.contains("if (has_surface || is_sky) {"));
        // `0.9999` still appears in this shader as a volume-fraction clamp and
        // in the comment recording why it is not a depth sentinel, so this
        // stays scoped to the comparison forms rather than the bare literal.
        assert!(
            !shader.contains("depth >= 0.9999") && !shader.contains("depth < 0.9999"),
            "composite depth classification must reserve only the exact clear value for background"
        );
    }

    #[test]
    fn cloud_layers_composite_far_to_near_over_the_celestial_sky() {
        // The sky moved out of `composite.frag` into the shared
        // `include/sky.glsl` so the background pass and the cubemap bake
        // run one implementation. The composition this test pins is the
        // sky's own, so it follows the code rather than staying pointed at
        // a file that no longer contains it — which would have left every
        // `contains` below vacuously unfalsifiable.
        let shader = include_str!("../../shaders/include/sky.glsl");

        // SKYAL — far to near: the celestial sky (disc, stars, moon, aurora),
        // then the authored WTHR textures on the 9 km upper shell, then the
        // 1.5-5 km volumetric deck. Each cloud layer composites by its own
        // transmittance and is faded into the clear sky by the air in front.
        let needles = [
            "sky += disc_rgb * disc;",
            "sky = weather_sky_details(dome, sky, dir, elevation);",
            "vec4 upper_plane = sky_upper_cloud_plane(dome, dir, clear_sky);",
            "sky = sky * (1.0 - upper_plane.a) + upper_plane.rgb;",
            "vec4 volumetric_cloud = cloud_march(",
            "sky = sky * (1.0 - volumetric_cloud.a) + volumetric_cloud.rgb;",
        ];
        let mut previous = 0;
        for needle in needles {
            let at = shader
                .find(needle)
                .unwrap_or_else(|| panic!("sky composition must retain `{needle}`"));
            assert!(
                at > previous,
                "`{needle}` is out of order — the sky composites far to near: \
                 celestials, upper plane, volumetric deck"
            );
            previous = at;
        }
        for needle in [
            // The authored plane fades only by the air beyond its zenith path:
            // the games' cloud art already carries the air overhead.
            "sky_air_terms(1.0, CLOUD_UPPER_PLANE_ALTITUDE, zenith_transmittance, zenith_in_front);",
            "volumetric_cloud, clear_sky, dir.y, deck_distance);",
            "float distance = cloud_shell_distance(dir, 0.0, CLOUD_UPPER_PLANE_ALTITUDE);",
        ] {
            assert!(
                shader.contains(needle),
                "both cloud layers must sit at their altitudes behind the air (`{needle}`)"
            );
        }
        // The fixed occlusion fudges the far-to-near composite replaced: the
        // disc, glow and night sky used to be dimmed by a hand-picked share of
        // an accumulated cloud alpha instead of sitting behind the layers.
        for gone in ["sun_visibility", "glow_visibility", "sky_visibility", "cloud_occlusion"] {
            assert!(
                !shader.contains(gone),
                "`{gone}` is back — celestials must be occluded by the cloud \
                 layers' own transmittance, not a fixed factor"
            );
        }
        assert!(
            !shader.contains("weather_procedural_cloud") && !shader.contains("weather_cloud_fbm"),
            "the 2D cloud body must be gone, not drawn alongside the volumetric one — \
             both together double the cloud body"
        );
        assert!(
            !shader.contains("dir.xz / max(elevation, 0.05)"),
            "the flat-plane projection must not return — the upper plane is a shell"
        );
    }

    #[test]
    fn underwater_composite_marches_refracted_sun_shafts_through_the_water() {
        let shader = include_str!("../../shaders/composite.frag");
        for needle in [
            "if (params.depth_params.x > 0.5\n        && params.underwater.w > 0.0 && params.sun_dir.w > 0.0)",
            "vec3 travel = refract(-sunDirection, vec3(0.0, 1.0, 0.0), 1.0 / WATER_CLEAN_IOR);",
            "float surfaceY = params.camera_pos.y + depthBelowSurface;",
            "vec2 entry = p.xz - travel.xz * sunPath;",
            "* underwaterGodRays(viewDir, sunDirection, rayLength, blueNoiseRank());",
        ] {
            assert!(
                shader.contains(needle),
                "composite underwater shaft term must retain `{needle}`"
            );
        }
        // #6418 — the index is the core default that `WaterMaterial` and the caustic ray read,
        // not a literal retyped in the march.
        assert!(!shader.contains("1.333"), "the god-ray march retypes the water IOR");
        // #6526 — the march's budgets and tuning come from `shader_constants_data.rs`, not
        // inline literals, so a perf retune (or a CPU mirror of the occlusion) has one home.
        for inline in [
            "const int steps = 24;",
            "i < 6;",
            "const float g = 0.6;",
            "min(sunPath, 900.0)",
            "behind > 6.0 + 0.01 * clip.w && behind < 160.0",
            "span * 1.5",
            "sunDirection.y < 0.05",
            "travel.y > -0.05",
        ] {
            assert!(
                !shader.contains(inline),
                "the god-ray march retypes a shared constant inline: `{inline}`"
            );
        }
        for named in [
            "int(UNDERWATER_GODRAY_STEPS)",
            "UNDERWATER_GODRAY_OCCLUDER_TAPS_BELOW",
            "UNDERWATER_GODRAY_OCCLUDER_TAPS_ABOVE",
            "UNDERWATER_GODRAY_PHASE_G",
            "UNDERWATER_GODRAY_OCCLUDER_REACH",
            "UNDERWATER_GODRAY_SLAB_MAX",
            "UNDERWATER_GODRAY_SPAN_REACH",
            "UNDERWATER_GODRAY_MIN_SUN_ELEVATION",
        ] {
            assert!(shader.contains(named), "the god-ray march lost `{named}`");
        }
        // #6486 — project each ray direction with w=0 and place its taps in homogeneous
        // clip space. The visibility loop no longer multiplies every tap by a matrix.
        for projection in [
            "viewProj * vec4(params.camera_pos.xyz, 1.0)",
            "viewProj * vec4(viewDir, 0.0)",
            "viewProj * vec4(-travel, 0.0)",
            "viewProj * vec4(sunDirection, 0.0)",
            "vec4 pointClip = cameraClip + viewDirectionClip * t;",
            "vec4 surfaceClip = pointClip + toSunClip * sunPath;",
        ] {
            assert!(
                shader.contains(projection),
                "the god-ray march lost `{projection}`"
            );
        }
        // The placement tables hold one entry per tap (three fractions below the surface, three
        // distances above it); the counts are constants so the cost has one home, but the tables
        // are literals, so pin the counts to their length.
        assert_eq!(
            (
                crate::shader_constants::UNDERWATER_GODRAY_OCCLUDER_TAPS_BELOW,
                crate::shader_constants::UNDERWATER_GODRAY_OCCLUDER_TAPS_ABOVE
            ),
            (3, 3),
            "changing a tap count needs the shader's placement table resized with it"
        );
        assert_eq!(
            crate::shader_constants::UNDERWATER_GODRAY_STEPS
                * (crate::shader_constants::UNDERWATER_GODRAY_OCCLUDER_TAPS_BELOW
                    + crate::shader_constants::UNDERWATER_GODRAY_OCCLUDER_TAPS_ABOVE),
            144,
            "PERF-2026-10-27-D5-01's measured 144 depth taps per submerged pixel"
        );
        assert_eq!(
            crate::shader_constants::WATER_CLEAN_IOR,
            byroredux_core::ecs::components::water::WaterMaterial::default().ior
        );
    }

    /// #6495 — the focus pattern is sampled at a render-origin-relative `entry`, and the
    /// origin moves in whole `RENDER_ORIGIN_SNAP` steps. Both focus lattices must tile with
    /// exactly that period (wrapped cell indices, cell counts per tile), or every shaft
    /// re-seeds on the frame an underwater camera crosses a cell-grid line.
    #[test]
    fn underwater_focus_pattern_tiles_with_the_render_origin_snap() {
        use crate::shader_constants::{
            UNDERWATER_GODRAY_FOCUS_CELLS_A, UNDERWATER_GODRAY_FOCUS_CELLS_B,
            UNDERWATER_GODRAY_FOCUS_TILE,
        };
        use crate::vulkan::scene_buffer::{snap_render_origin, RENDER_ORIGIN_SNAP};
        assert_eq!(UNDERWATER_GODRAY_FOCUS_TILE, RENDER_ORIGIN_SNAP);
        // Every origin the renderer can produce is a whole number of tiles, so the
        // relative-to-absolute shift is a whole number of lattice periods.
        for camera in [
            [0.0, 0.0, 0.0],
            [4095.9, 10.0, -0.1],
            [-176_000.0, 300.0, 251_904.5],
            [1_000_003.0, -2000.0, -999_999.0],
        ] {
            let origin = snap_render_origin(byroredux_core::math::Vec3::from_array(camera));
            for axis in [origin.x, origin.z] {
                assert_eq!(
                    (axis / UNDERWATER_GODRAY_FOCUS_TILE).fract(),
                    0.0,
                    "render origin {axis} is not a whole number of focus tiles"
                );
            }
        }
        // The cell counts keep the pre-#6495 look (70 and 37 units per cell) within 1.5%.
        for (cells, look) in [(UNDERWATER_GODRAY_FOCUS_CELLS_A, 70.0), (UNDERWATER_GODRAY_FOCUS_CELLS_B, 37.0)] {
            let scale = UNDERWATER_GODRAY_FOCUS_TILE / cells as f32;
            assert!((scale / look - 1.0).abs() < 0.015, "focus scale {scale} drifted from {look}");
        }

        let shader = include_str!("../../shaders/composite.frag");
        for needle in [
            "ivec2 c0 = underwaterFocusWrap(ivec2(cell), n);",
            "ivec2 c1 = underwaterFocusWrap(ivec2(cell) + 1, n);",
            "vec2 tiles = entry / UNDERWATER_GODRAY_FOCUS_TILE;",
            "underwaterFocusNoise(tiles * float(cellsA) + vec2(seconds * 0.35, seconds * 0.20), cellsA);",
            "underwaterFocusNoise(tiles * float(cellsB) + vec2(-seconds * 0.27, seconds * 0.31), cellsB);",
        ] {
            assert!(shader.contains(needle), "the focus lattice lost its snap tiling: `{needle}`");
        }
        for gone in ["entry / 70.0", "entry / 37.0", "underwaterFocusHash(c + ivec2("] {
            assert!(!shader.contains(gone), "an untiled focus lattice is back: `{gone}`");
        }
    }

    /// #6496 — binding 4 pairs the depth view with the LINEAR `hdr_sampler`, so a filtered
    /// read of `depthTex` averages near and far depth across a silhouette (a phantom slab
    /// hit in the god-ray contact test), and LINEAR on `D32_SFLOAT` needs
    /// `SAMPLED_IMAGE_FILTER_LINEAR`, which Vulkan does not mandate for depth formats.
    /// Every read must be a `texelFetch`, which ignores the sampler.
    #[test]
    fn composite_reads_depth_only_through_texel_fetch() {
        let shader = include_str!("../../shaders/composite.frag");
        let mut fetches = 0;
        for (at, _) in shader.match_indices("(depthTex,") {
            let head = &shader[..at];
            let callee_start = head
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .map_or(0, |i| i + 1);
            match &head[callee_start..] {
                "texelFetch" => fetches += 1,
                "textureSize" => {}
                other => panic!("`{other}(depthTex, …)` reads depth through the LINEAR hdr_sampler"),
            }
        }
        assert!(fetches >= 7, "expected every depth tap to be found ({fetches} texelFetch reads)");
        assert!(shader.contains("linearViewDepth(uv, texelFetch(depthTex, px, 0).r)"));
    }

    /// Compact local media often cover only a handful of froxel columns.
    /// Nearest-column reconstruction exposed those columns as square blocks;
    /// unconstrained trilinear reconstruction fixed the blocks by restoring
    /// wall leaks. Pin the bilateral contract that is required to do both.
    #[test]
    fn volumetric_reconstruction_is_bilinear_and_depth_aware() {
        let shader = include_str!("../../shaders/composite.frag");

        assert!(shader.contains("float froxelColumnDepthWeight("));
        assert!(shader.contains("referenceIsSurface != candidateIsSurface"));
        assert!(shader.contains("float tolerance = max(2.0, referenceDistance * 0.01);"));
        assert!(shader.contains("for (int y = 0; y < 2; ++y)"));
        assert!(shader.contains("for (int x = 0; x < 2; ++x)"));
        assert!(shader.contains("accumulated / accumulatedWeight"));
        assert!(shader.contains("sampleVolumetricColumn(fragUV, sliceTexel, depth)"));
    }

    /// #2217 — the caustic term is semantically fragile in a way the
    /// SPIR-V reflection test cannot see. That test pins structural and
    /// branch properties; it passes just as happily when the combined
    /// decode is replaced by a constant. A one-line `causticRadiance = vec3(0.0)`
    /// debug stub shipped inside a docs-titled commit (`0a3e0da5`) and
    /// survived 473 renderer tests — only `scripts/check-shader-artifacts.sh`
    /// caught it, and only because the committed `.spv` had not been
    /// rebuilt to match. Pin the expression itself.
    ///
    /// Three properties, each of which a plausible regression breaks:
    ///
    /// 1. BOTH accumulators are read. Dropping `waterCausticRaw` silently
    ///    reverts Phase E of #1210 — glass caustics keep working, so the
    ///    loss is invisible except on water.
    /// 2. Each is promoted to `float` BEFORE the add (#1575). Summing the
    ///    raw `uint`s wraps mod 2^32 to ~0 on a bright focal cusp — a
    ///    BLACK pixel the post-divide firefly cap cannot recover.
    /// 3. The sum is divided by `CAUSTIC_FIXED_SCALE`. Both writers
    ///    (`caustic_splat.comp`, `water.frag`) deposit in that fixed-point
    ///    convention; without the divide the term is ~1e6× too large and
    ///    the firefly clamp pins every caustic pixel to its ceiling.
    #[test]
    fn caustic_radiance_combines_glass_rgb_and_water_in_float_fixed_point() {
        let shader = include_str!("../../shaders/composite.frag");

        assert!(
            shader.contains(
                "vec3 causticRadiance = (glassCausticRaw + vec3(float(waterCausticRaw)))"
            ) && shader.contains("/ CAUSTIC_FIXED_SCALE;"),
            "composite.frag must decode the combined RGB glass + water caustic \
             accumulators as float-promoted fixed point; a constant or \
             single-accumulator expression silently disables caustics"
        );
        for layer in 0..3 {
            assert!(shader.contains(&format!(
                "texelFetch(causticTex, ivec3(causticPixel, {layer}), 0).r"
            )));
        }

        // Property 2 restated as a prohibition: the uint-domain add is the
        // specific wrap bug #1575 fixed, so it must never reappear.
        assert!(
            !shader.contains("waterCausticRaw +"),
            "the two accumulators must be promoted to float individually \
             before the add — a uint-domain sum wraps mod 2^32 (#1575)"
        );
    }

    /// Regression for #2920 (REN-D8-01) — both arms of composite's
    /// sky/geometry split must reassemble the SAME set of lighting terms.
    ///
    /// A blend pipeline runs `depth_write_enable(false)`, so an
    /// alpha-blended fragment with nothing opaque behind it leaves depth at
    /// the cleared 1.0 and lands in the `is_sky` arm. #2466 restored
    /// `direct` for those fragments; the demodulated GI term was left
    /// behind, so the identical surface one pixel to the side — over opaque
    /// geometry — got `indirect * albedo` while this one did not. The
    /// symptom is a brightness discontinuity along the silhouette wherever
    /// LIT alpha-blended geometry crosses the horizon.
    ///
    /// Pinned as "the sky arm reads both aux MRTs and adds their product",
    /// not as an exact expression, so the arm can be reformatted without
    /// tripping the guard — but not silently reverted to sky+direct only.
    #[test]
    fn composite_sky_arm_reassembles_indirect_like_the_geometry_arm() {
        let shader = include_str!("../../shaders/composite.frag");

        // Comment-strip first: the #2466 commentary above the branch quotes
        // `if (is_sky) { ...; return; }` verbatim, so a naive split lands in
        // prose instead of code.
        let executable: String = shader
            .lines()
            .map(str::trim_start)
            .filter(|l| !l.starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let sky_arm = executable
            .split("if (is_sky) {")
            .nth(1)
            .and_then(|rest| rest.split("} else {").next())
            .expect("composite.frag must retain the is_sky / geometry branch split")
            .to_string();
        let sky_arm = sky_arm.as_str();

        assert!(
            sky_arm.contains("indirectTex") && sky_arm.contains("albedoTex"),
            "the is_sky arm must sample both aux MRTs — dropping either one \
             discards the albedo-demodulated GI for alpha-blended fragments \
             silhouetted against sky (#2920)"
        );
        assert!(
            sky_arm.contains("skyIndirect * skyAlbedo"),
            "the is_sky arm must add `indirect * albedo` the way the geometry \
             arm does; sky + direct alone is the #2920 discontinuity"
        );
        assert!(
            sky_arm.contains(
                "sky_radiance(build_sky_dome(), dir, cloudBaseNoise, cloudDetailNoise, blueNoiseRank()) * (1.0 - coverage)"
            )
                && sky_arm.contains("roofBehindWindow ? vec3(0.0) : direct"),
            "#2466's coverage-weighted sky and direct terms must survive \
             alongside the #2920 indirect term"
        );
    }
}

#[cfg(test)]
mod composite_frag_doc_tests {
    /// #6748 (a) — the shadow filter is decided on the CPU and consumed in two
    /// places that must agree: `record_shadow_filter` (does the dispatch run)
    /// and composite's `caustic_flags.y` (does composite add its correction).
    /// Both go through `shadow_filter_active()`; a second predicate on either
    /// side makes composite read a correction image nobody wrote, or skip one
    /// that was. Pin that neither re-derives it from `shadow_filter_enabled`.
    #[test]
    fn the_shadow_filter_dispatch_and_the_composite_flag_share_one_predicate() {
        let post = crate::source_scan::production_text(include_str!(
            "context/post_passes.rs"
        ));
        let record = post
            .split("fn record_shadow_filter(")
            .nth(1)
            .expect("record_shadow_filter must exist")
            .split("\n    }\n")
            .next()
            .unwrap();
        assert!(
            record.contains("self.shadow_filter_active()"),
            "the dispatch must be gated on shadow_filter_active() (#6748)"
        );
        assert!(
            !record.contains("shadow_filter_enabled"),
            "the dispatch must not re-derive the predicate from shadow_filter_enabled (#6748)"
        );
        let upload = crate::source_scan::production_text(include_str!(
            "context/build_and_upload_instances.rs"
        ));
        assert!(
            upload.contains("shadow_filter_active: self.shadow_filter_active().is_some()"),
            "composite's flag must come from the same shadow_filter_active() (#6748)"
        );
        assert!(
            !upload.contains("shadow_filter_enabled"),
            "composite's flag must not re-derive the predicate (#6748)"
        );
    }

    /// #6748 / #6838 — all three variants specialize the same shader. Pin the
    /// flag values, selection and teardown that the raw SPIR-V check cannot see.
    #[test]
    fn composite_specializes_for_the_frame_local_fire_mode() {
        let shader = include_str!("../../shaders/composite.frag");
        for needle in [
            "layout(constant_id = 0) const bool LOCAL_FIRE_SUNLIT = true;",
            "layout(constant_id = 1) const bool LOCAL_FIRE_ENABLED = true;",
            "if (LOCAL_FIRE_ENABLED && localGrid.info.z != 0u",
        ] {
            assert!(shader.contains(needle), "composite shader lost `{needle}`");
        }
        let host = crate::source_scan::production_text(include_str!("composite.rs"));
        for needle in [
            "let spec_entries = [0, 1].map(",
            "[[1u32, 1], [0, 1], [1, 0]]",
            "device.create_graphics_pipelines(pipeline_cache, &pipeline_infos, None)",
            "partial.pipeline = pipelines[0];",
            "partial.pipeline_sunless = pipelines[1];",
            "partial.pipeline_no_fire = pipelines[2];",
            "LocalFireMode::Disabled => self.pipeline_no_fire,",
            "LocalFireMode::Sunless => self.pipeline_sunless,",
            "LocalFireMode::Sunlit => self.pipeline,",
            "&mut self.pipeline_sunless,",
            "&mut self.pipeline_no_fire,",
        ] {
            assert!(host.contains(needle), "composite host lost `{needle}`");
        }
        let post = crate::source_scan::production_text(include_str!(
            "context/post_passes.rs"
        ));
        assert!(
            post.contains("return Some(vol.local_fire_mode());")
                && post.contains("let local_fire = self.record_volume_lighting_pass(cmd, frame, pending_fire);")
                && post.contains("composite.dispatch_local_fire(&self.device, cmd, frame, bindless_set, local_fire)"),
            "composite must use the mode of this frame's recorded volumetric pass (#6838)"
        );
    }

    /// #6836 — `view_proj` sits after the aperture array, so the prefix upload
    /// of #4805 dropped it: the underwater god-ray occlusion taps projected
    /// through a matrix the host never wrote. Apply the very ranges
    /// `upload_params` writes to a byte image of a sentinel-filled struct, for
    /// every aperture count that matters, and require that every byte the
    /// shader can read arrives while the unused apertures stay skipped.
    #[test]
    fn the_composite_upload_reaches_every_byte_the_shader_reads() {
        use super::{composite_upload_ranges, CompositeParams, CompositeSkyAperture, MAX_SKY_APERTURES};
        use crate::vulkan::buffer::byte_view;
        let size = std::mem::size_of::<CompositeParams>();
        // A struct whose every byte is non-zero, so "never written" (zero in
        // the destination) is visible anywhere.
        let params: CompositeParams = {
            let bytes = vec![0xA5u8; size];
            // SAFETY: CompositeParams is `repr(C)` plain data (u32/f32 lanes);
            // every bit pattern is valid.
            unsafe { std::ptr::read_unaligned(bytes.as_ptr() as *const CompositeParams) }
        };
        let src = byte_view(std::slice::from_ref(&params));
        let view_proj = std::mem::offset_of!(CompositeParams, view_proj);
        for count in [0usize, 1, 7, MAX_SKY_APERTURES, MAX_SKY_APERTURES + 100] {
            let mut dst = vec![0u8; size];
            for range in composite_upload_ranges(count) {
                dst[range.clone()].copy_from_slice(&src[range]);
            }
            let used = count.min(MAX_SKY_APERTURES);
            let apertures_end = std::mem::offset_of!(CompositeParams, sky_apertures)
                + used * std::mem::size_of::<CompositeSkyAperture>();
            assert!(dst[..apertures_end].iter().all(|&b| b == 0xA5), "count {count}: header/apertures");
            assert!(
                dst[view_proj..].iter().all(|&b| b == 0xA5),
                "count {count}: view_proj never uploaded (#6836)"
            );
            // The unused apertures are still skipped (the point of #4805).
            assert!(
                dst[apertures_end..view_proj].iter().all(|&b| b == 0),
                "count {count}: the unused aperture tail is being copied again"
            );
        }
        // The trailing range starts right after the aperture array and runs to
        // the end of the struct (checked byte by byte above), so a member
        // appended later is uploaded too. One placed between the array and
        // `view_proj` would fall in neither range.
        assert_eq!(
            std::mem::offset_of!(CompositeParams, sky_apertures)
                + MAX_SKY_APERTURES * std::mem::size_of::<CompositeSkyAperture>(),
            view_proj,
            "a field sits between sky_apertures and view_proj; extend composite_upload_ranges"
        );
        // And the real upload goes through those ranges.
        let host = crate::source_scan::production_text(include_str!("composite.rs"));
        assert!(host.contains("for range in composite_upload_ranges("));
        assert!(!host.contains("write_mapped_prefix"), "upload_params is prefix-only again (#6836)");
    }

    /// #6834 / #6838 — a failed batch create must not drop the handle that
    /// built: the error arm adopts every returned handle so `destroy` frees it.
    #[test]
    fn a_failed_composite_pipeline_create_keeps_every_pipeline_that_built() {
        use super::surviving_composite_pipelines;
        use ash::vk::{self, Handle};
        let built = vk::Pipeline::from_raw(0xB017);
        let no_fire = vk::Pipeline::from_raw(0xB018);
        assert_eq!(
            surviving_composite_pipelines(&[built, vk::Pipeline::null(), no_fire]),
            [built, vk::Pipeline::null(), no_fire],
            "sunlit and march-free built, sunless failed"
        );
        assert_eq!(
            surviving_composite_pipelines(&[vk::Pipeline::null(), built]),
            [vk::Pipeline::null(), built, vk::Pipeline::null()],
            "a short result keeps the sunless handle and pads the missing variant"
        );
        let host = crate::source_scan::production_text(include_str!("composite.rs"));
        assert!(
            !host.contains("Err((_, e))"),
            "the batch error arm must retain the handles that built (#6834)"
        );
        assert!(host.contains(
            "[partial.pipeline, partial.pipeline_sunless, partial.pipeline_no_fire] =\n                    surviving_composite_pipelines(&built);"
        ));
    }

    /// #4306 — composite.frag's binding comments once described a 32-step
    /// froxel march, a pre-ACES bloom add and a tone map. None of the three
    /// happens here: the froxel read is `sampleVolumetricColumn`, bloom is
    /// added afterwards by `bloom_apply.comp`, and tone mapping lives in
    /// `presentation.frag`. Pin both the prose and the facts behind it.
    #[test]
    fn composite_frag_comments_match_what_the_shader_does() {
        let shader = include_str!("../../shaders/composite.frag");
        for stale in ["32-step", "before ACES", "and tone map"] {
            assert!(
                !shader.contains(stale),
                "stale composite.frag claim {stale:?}"
            );
        }
        let code: String = shader
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            code.contains("sampleVolumetricColumn("),
            "the froxel read must still go through the column tap"
        );
        assert!(
            !code.contains("(bloomTex"),
            "binding 7 is documented as declared-but-unused (#2796)"
        );
        assert!(
            !code.contains("aces("),
            "tone mapping is documented as presentation.frag's job"
        );
        assert!(include_str!("../../shaders/presentation.frag").contains("vec3 aces(vec3 x)"));
    }
}
