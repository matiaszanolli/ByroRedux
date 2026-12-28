//! Water surface graphics pipeline.
//!
//! Owns the `vk::Pipeline` + `vk::PipelineLayout` for the water draw
//! variant of the main scene render pass. Structurally close to the
//! lazily-cached blend pipeline in [`pipeline::create_blend_pipeline`]:
//!
//! - shares the main render pass (subpass 0) so it draws into the
//!   same HDR + G-buffer attachments as the rest of the scene;
//! - reuses the bindless-texture descriptor set (set 0) and the
//!   scene descriptor set (set 1, with CameraUBO + TLAS + InstanceBuffer)
//!   for descriptor-set compatibility with bound state;
//! - reuses the engine [`Vertex`] attribute layout so water meshes
//!   travel through the same global vertex/index SSBOs.
//!
//! Unique to this pipeline:
//!
//! - `water.vert` + `water.frag` shaders;
//! - a growable per-frame [`GpuWaterParams`] SSBO carrying the full authored material
//!   payload, selected by a compact 16-byte [`WaterPush`] draw index;
//! - SRC_ALPHA / ONE_MINUS_SRC_ALPHA blend on HDR attachment 0;
//!   attachments 1..=3 (normal, motion, mesh_id) and 5 (albedo) are masked
//!   off (`color_write_mask = 0`) so water never pollutes the G-buffer
//!   feeding SVGF / motion-vector reprojection. Attachment 4 (raw_indirect)
//!   is coverage-blended (`auxiliary_blend_attachment`, #3821 /
//!   REN-WD-D8-01) so the opaque receiver's demodulated GI is attenuated
//!   by water's own coverage instead of composite adding it back at 100%
//!   underneath an alpha-blended water surface; `water.frag` declares the
//!   matching `layout(location = 4) out` and writes coverage into its alpha
//!   lane (#3977 — #3821 enabled the blend on 4 AND 5 without adding either
//!   output, and an enabled attachment the fragment interface omits takes
//!   UNDEFINED values). Albedo stays masked because composite reassembles
//!   `direct + indirect * albedo`: attenuating both factors would apply
//!   water's coverage twice. Attachments 6 and 7 — the
//!   FSR reactive and transparency-and-composition masks — ARE written,
//!   MAX-blended at full strength: water's surface colour comes from
//!   reflection and refraction that neither depth nor motion describes, so
//!   the upscaler has to be told. The blend table in
//!   `create_water_pipeline` is the authority here, and
//!   `attachment_doc_pin_tests` holds this list to it — before #3604 the
//!   two disagreed and this one claimed water wrote no FSR mask at all;
//! - depth test on, depth write **off** (transparent surface);
//! - cull NONE (water seen from both above + below).
//!
//! Per-frame flow expected by the caller (`context::geometry_pass`):
//!
//! 1. After all opaque + alpha-blend draws have submitted to the main
//!    render pass but before `vkCmdEndRenderPass`, set the transparent
//!    dynamic state (depth test on, depth write off, cull NONE) and call
//!    [`WaterPipeline::bind_pass`] **once**. That binds the pipeline and
//!    all three descriptor sets for the whole pass (#2175).
//! 2. Descriptor state does *not* survive the pipeline bind: this
//!    pipeline's fragment push-constant range makes its layout
//!    incompatible with the triangle pipeline's for every set, so
//!    `bind_pass` rebinds sets 0 and 1 explicitly rather than inheriting
//!    them (#1258 — see its doc comment). Dynamic state does survive, per
//!    `pipeline.rs::UI_PIPELINE_DYNAMIC_STATES`.
//! 3. For each `WaterPlane` entity, bind its `MeshHandle` vertex/index
//!    buffers, then [`WaterPipeline::record_draw`] for the push constants
//!    + `cmd_draw_indexed` with its instance index. The instance SSBO
//!      entry must already be populated (water planes are real instances —
//!      they reuse the same per-instance model matrix the rest of the scene
//!      uses). Neither step disturbs the bindings from step 1.

use crate::vulkan::descriptors::layout_binding;
use super::allocator::SharedAllocator;
use super::buffer::GpuBuffer;
use super::descriptors::{write_storage_buffer, write_storage_image, DescriptorPoolBuilder};
use super::pipeline::{
    auxiliary_blend_attachment, coverage_alpha_factors, fsr_mask_max_attachment, load_shader_module,
};
use super::reflect::{validate_set_layout, ReflectedShader};
use crate::vertex::Vertex;
use anyhow::{Context, Result};
use ash::vk;
use crate::vulkan::descriptors::{storage_image_info};

// `pub(crate)` so the scene-descriptor validation in `scene_buffer::buffers`
// can pin the water shaders against the shared set=1 layout (#1561 STARTUP-
// VALIDATION — water reuses set 1 with TLAS at binding 2 as optional).
pub(crate) const WATER_VERT_SPV: &[u8] = include_bytes!("../../shaders/water.vert.spv");
pub(crate) const WATER_FRAG_SPV: &[u8] = include_bytes!("../../shaders/water.frag.spv");

/// Canonical GPU material payload for one water draw. Layout matches
/// `WaterParams` (`include/water_params.glsl`) exactly (25 std430 vec4 slots).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GpuWaterParams {
    /// x = time (seconds since cell load), y = `WaterKind` as f32,
    /// z = foam_strength (0..1), w = ior.
    pub timing: [f32; 4],
    /// xyz = flow direction (unit vector), w = flow speed (wu/s).
    pub flow: [f32; 4],
    /// rgb = shallow_color (linear), a = fog_near — the near plane of the
    /// absorption ramp. Consumed by `absorbWaterColumn` since #2785; it
    /// travelled the whole EXAL water arm unread before that, so every
    /// water body in every game shared one hard-coded curve. Wiring it up
    /// cost no payload space (the value was already uploaded here).
    /// `misc.w` is consumed by authored sun-specular power; new material
    /// fields should extend this SSBO record rather than the draw selector.
    pub shallow: [f32; 4],
    /// rgb = deep_color (linear), a = fog_far — the far plane of that same
    /// ramp.
    pub deep: [f32; 4],
    /// xy = scroll_a, zw = scroll_b (wu/s).
    pub scroll: [f32; 4],
    /// xy = scroll_c (wu/s), zw = underwater fog near/far.
    pub scroll_c: [f32; 4],
    /// x = uv_scale_a, y = uv_scale_b, z = shoreline_width,
    /// w = wave_amplitude (WATR `DATA` wave_amplitude, `#2240` — was
    /// reserved; reflectivity moved to `tint_reflect.w` in #1069).
    pub tune: [f32; 4],
    /// x = fresnel_f0, y = wave_frequency (WATR `DATA` wave_frequency,
    /// Hz, `#2240` — the vertex ripple's rate, read by `water.vert` only,
    /// #7567), z = normal_map_index bit-cast to
    /// f32 (shader does `floatBitsToUint`), w = WATR `Sun Specular Power`
    /// (Blinn-Phong exponent for the direct-sun glint).
    pub misc: [f32; 4],
    /// xyz = reflection_tint (WATR `reflection_color`, including legacy HDR
    /// multiplier; tints the geometry-hit colour in `traceWaterRay`). w = reflectivity
    /// (0..1 — fresnel multiplier; moved here from `tune.w` in #1069).
    pub tint_reflect: [f32; 4],
    /// xyz = bindless indices for authored NAM2/NAM3/NAM4 noise layers;
    /// w = WATR.ANAM opacity packed as f32 bits.
    pub noise_indices: [u32; 4],
    /// x = authored NAM4 UV scale; yzw = authored NAM2/3/4 amplitude
    /// scales, keeping this extension vec4-aligned.
    pub detail: [f32; 4],
    /// x = authored Skyrim noise-falloff distance; y = Blend Normals gate;
    /// z = Starfield surface roughness; w = Skyrim Specular Radius.
    pub noise_falloff: [f32; 4],
    /// x/y/z = shallow/deep/surface-effect normal falloff multipliers;
    /// w = packed legacy rain velocity/falloff/dampener controls.
    /// A zero triplet preserves the legacy always-on normal response.
    pub normal_falloff: [f32; 4],
    /// x = displacement starting size, y = radial falloff, z = dampener,
    /// w = legacy rain-simulator starting ripple size.
    pub displacement: [f32; 4],
    /// Authored depth-response weights: reflections, refraction, normals,
    /// and specular lighting.
    pub depth: [f32; 4],
    /// Authored effect controls: refraction magnitude, local specular power,
    /// reflection magnitude, and sun-specular magnitude.
    pub effects: [f32; 4],
    /// xyz = Starfield per-channel extinction coefficients;
    /// zero triplet is the legacy scalar-fog sentinel. w = precipitation ×
    /// authored rain-response (0..4), driving rain-surface response. Not a
    /// free slot — same trap as `VolumetricsParams.render_origin.w` (#1928)
    /// and `GpuCamera.render_origin.w` (#2164). The lane is live even though
    /// the growable SSBO removes the old fixed-capacity pressure.
    pub absorption: [f32; 4],
    /// Starfield water-column concentrations: phytoplankton, sediment,
    /// yellow matter, and oceanness.
    pub concentration: [f32; 4],
    /// xy = transient ripple center in world XZ, z = intensity, w = radius.
    /// A zero intensity disables the event-driven normal disturbance.
    pub ripple: [f32; 4],
    /// rgb = underwater post-process tint, a = authored underwater fog
    /// amount. The near/far ramp is packed in `scroll_c.zw`.
    pub underwater: [f32; 4],
    /// x/y = shallow/deep alpha, z/w = shallow/deep distance thresholds.
    /// All zero is the legacy constant-opacity sentinel.
    pub alpha: [f32; 4],
    /// xy = authored mesh-water UV offset; z carries the optional
    /// mesh-water flow-map bindless index as integer bits (`u32::MAX` =
    /// none); w carries its authored tile scale. Cell WATR surfaces upload
    /// the `u32::MAX` index and a neutral scale, not zero. Not a free slot —
    /// same trap as `VolumetricsParams.render_origin.w` (#1928) and
    /// `GpuCamera.render_origin.w` (#2164).
    pub uv_offset: [f32; 4],
    /// x = FO4+/Creation-2 WATR `Depth Amount`; y = `WaterNormalEncoding`
    /// (0 unit tangent normal, 1 FO3/FNV offset noise); z = the wind-driven
    /// swell's open-water crest height (world units, 0 = none) and w its
    /// heading in radians. `x`
    /// remains separate from `shallow.a`/`deep.a`, which are actual fog
    /// distances.
    pub optical: [f32; 4],
    /// xy = how far normal layer A has drifted, zw = layer B, in each
    /// layer's UV units (`WaterMaterial::wave_offsets`). `water.frag` samples
    /// at `uv - drift`; `scroll` is only the velocity now (#7563).
    pub drift_ab: [f32; 4],
    /// xy = layer C's drift; zw = the wind-free UV/s speeds of layers A and B
    /// (`WaterMaterial::ripple_scroll_speeds`), which `water.vert` takes the
    /// ripple rate from.
    pub drift_c: [f32; 4],
}

// SAFETY: every field is `[f32; 4]` or `[u32; 4]` — homogeneous scalar
// arrays tile the struct's declared size with no implicit padding (#3761).
unsafe impl crate::vulkan::buffer::NoUninit for GpuWaterParams {}

impl GpuWaterParams {
    /// Pack `normal_map_index` as a float bit-pattern. The shader
    /// recovers the integer via `floatBitsToUint(push.misc.z)`.
    /// `u32::MAX` denotes "no normal map — use procedural noise."
    #[inline]
    pub fn pack_normal_index(idx: u32) -> f32 {
        f32::from_bits(idx)
    }
}

const _: () = assert!(
    std::mem::size_of::<GpuWaterParams>() == 400,
    "GpuWaterParams must remain 25 std430 vec4 slots"
);

/// Pack three non-negative legacy rain controls into the reserved fourth
/// `GpuWaterParams::normal_falloff` lane. Each channel uses a
/// `WATER_RAIN_LANE_BITS`-bit reciprocal (`v / (v + 1)`) encoding so small
/// authored values retain useful precision while large malformed values
/// remain bounded; zero is the compatibility sentinel. Decoded by
/// `water.frag` and mirrored by [`unpack_rain_controls`].
#[inline]
pub fn pack_rain_controls(velocity: f32, falloff: f32, dampener: f32) -> f32 {
    use crate::shader_constants::{
        WATER_RAIN_ENCODED_MAX, WATER_RAIN_LANE_BITS, WATER_RAIN_LANE_SCALE,
    };
    let quantize = |value: f32| {
        let value = if value.is_finite() {
            value.max(0.0)
        } else {
            0.0
        };
        ((value / (value + 1.0)).clamp(0.0, WATER_RAIN_ENCODED_MAX) * WATER_RAIN_LANE_SCALE).round()
            as u32
    };
    let packed = quantize(velocity)
        | (quantize(falloff) << WATER_RAIN_LANE_BITS)
        | (quantize(dampener) << (2 * WATER_RAIN_LANE_BITS));
    f32::from_bits(packed)
}

/// CPU mirror of `water.frag`'s rain-control decode — the other half of the
/// round trip `pack_rain_controls` is tested against.
pub fn unpack_rain_controls(packed: f32) -> [f32; 3] {
    use crate::shader_constants::{
        WATER_RAIN_DECODE_EPSILON, WATER_RAIN_LANE_BITS, WATER_RAIN_LANE_MASK,
        WATER_RAIN_LANE_SCALE,
    };
    let bits = packed.to_bits();
    let lane = |index: u32| {
        let normalised =
            ((bits >> (index * WATER_RAIN_LANE_BITS)) & WATER_RAIN_LANE_MASK) as f32
                / WATER_RAIN_LANE_SCALE;
        normalised / (1.0 - normalised).max(WATER_RAIN_DECODE_EPSILON)
    };
    [lane(0), lane(1), lane(2)]
}

/// Per-draw selector for the material array uploaded once per frame.
///
/// The GLSL `WaterDrawPush` blocks (water.vert / water.frag) declare only
/// the 4-byte `water_index` selector; these trailing words exist so
/// [`WaterPipeline::record_draw`] fills the pipeline layout's declared
/// 16 B `VkPushConstantRange`. The shader must not declare them — a
/// trailing `uvec3` std430-pads the block to 28 B, past the declared
/// range (#4510 / VUID-layout-10069).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WaterPush {
    pub water_index: u32,
    /// Host-side padding only; never read by either shader stage.
    pub _reserved: [u32; 3],
}

// SAFETY: `#[repr(C)]`, `u32` + `[u32; 3]`, no padding.
unsafe impl super::buffer::NoUninit for WaterPush {}

// 16 B is the range `WaterPipeline::new` declares and `record_draw` pushes;
// it upper-bounds the shaders' 4-byte selector block rather than mirroring
// it (`push_constant_block_tests` pins the compiled block against this).
const _: () = assert!(
    std::mem::size_of::<WaterPush>() == 16,
    "WaterPush must stay the 16-byte push range; the GLSL block declares \
     only the 4-byte waterIndex selector"
);

/// Small initial allocation; each frame slot grows geometrically when a cell
/// exposes more water surfaces. This is a capacity hint, never a draw limit.
const INITIAL_WATER_DRAW_CAPACITY: usize = 8;

/// One water surface to draw in the current frame.
///
/// Built by the app's per-frame render code from `WaterPlane` ECS
/// entities and passed alongside [`DrawCommand`] to
/// [`VulkanContext::draw_frame`]. Kept separate from `DrawCommand` so the
/// water-only material payload doesn't bloat every regular draw.
///
/// The water entity must also appear as a regular `DrawCommand` so its
/// `GpuInstance` slot (`instance_index`) is uploaded with the correct
/// model matrix — the regular path is what fills the instance SSBO.
/// The duplicate emit is gated on `is_water_skip` (a bit on
/// `DrawCommand`, added when water plumbing lands) so the regular
/// triangle pipeline doesn't double-draw the surface.
///
/// [`DrawCommand`]: crate::vulkan::context::DrawCommand
/// [`VulkanContext::draw_frame`]: crate::vulkan::context::VulkanContext::draw_frame
pub struct WaterDrawCommand {
    /// Mesh registry handle for the flat water quad (or per-cell
    /// shoreline-fit mesh — both work).
    pub mesh_handle: u32,
    /// Position of this water entity's regular draw command in
    /// `draw_commands`. NOT an instance-buffer slot: the SSBO compacts out
    /// draws whose mesh is not resident (and anything past `MAX_INSTANCES`),
    /// so the slot must be resolved through the frame's `instance_map` with
    /// [`water_instance_slot`] before it is used as `gl_InstanceIndex`.
    pub instance_index: u32,
    /// Material payload uploaded into this frame's compact water SSBO.
    pub params: GpuWaterParams,
}

/// Contract check (#1026 / F-WAT-05): every entry in `water_commands`
/// must point at a `DrawCommand` slot whose `is_water` flag is set
/// and whose `mesh_handle` matches. This pins the no-resort contract
/// the app's per-frame render code relies on — `WaterDrawCommand`
/// records `instance_index` as the position in `draw_commands` at
/// emit time, so any code path that re-sorts `draw_commands` after
/// the water emit would silently desync the recorded
/// `instance_index` from the actual SSBO slot the renderer assigns.
/// (The SSBO is built by iterating `draw_commands` in order with
/// frustum-culled entries reserving their slot per #516, so the
/// vec position is the slot.)
///
/// Pure function so the regression test can pin the contract
/// without a live Vulkan device. The hot path calls it inside a
/// `debug_assert!` in `draw_frame` immediately before the
/// water-pipeline loop consumes `wc.instance_index`.
pub fn water_commands_match_draw_slots(
    water_commands: &[WaterDrawCommand],
    draw_commands: &[crate::vulkan::context::DrawCommand],
) -> bool {
    water_commands
        .iter()
        .all(|wc| match draw_commands.get(wc.instance_index as usize) {
            Some(dc) => dc.is_water && dc.mesh_handle == wc.mesh_handle,
            None => false,
        })
}

/// The instance-buffer slot the water pipeline must draw `wc` with, or
/// `None` when its draw command has no slot this frame.
///
/// `instance_map[i]` is the single source of truth for draw `i`'s SSBO
/// position (`acceleration::build_instance_map`, #419 / #2913): the SSBO
/// skips every draw whose mesh is not in the registry. Using the raw
/// `draw_commands` position instead made every water plane after such a
/// skip read a later draw's `GpuInstance` — the wrong model matrix and
/// material. At Riverwood (Tamriel 4,-11) the cell's own river plane
/// vanished from its footprint while small water squares appeared on the
/// mill props whose transforms it had borrowed, leaving the riverbed bare.
pub fn water_instance_slot(wc: &WaterDrawCommand, instance_map: &[Option<u32>]) -> Option<u32> {
    instance_map
        .get(wc.instance_index as usize)
        .copied()
        .flatten()
}

/// Owns the water graphics pipeline + its layout.
///
/// The graphics pipeline is recreated with the swapchain render pass, while
/// its screen-sized per-FIF `WaterCausticAccum` is recreated separately and
/// set 2 rebound to the new views (or its storage fallback) by the resize
/// path. `water_caustic_rebind_is_not_gated_on_accumulator_presence` and
/// `init_path_water_set_2_falls_back_and_drops_the_stale_comment` pin that
/// split lifecycle (#3126).
pub struct WaterPipeline {
    pub pipeline: vk::Pipeline,
    pub pipeline_layout: vk::PipelineLayout,
    /// Set 2 descriptor layout — water-caustic STORAGE_IMAGE plus the
    /// per-frame water-parameter SSBO. Bound at
    /// `record_draw` time from the per-FIF `descriptor_sets[frame]`.
    pub(super) water_caustic_set_layout: vk::DescriptorSetLayout,
    /// Pool that allocates the per-FIF descriptor sets above.
    pub(super) water_caustic_descriptor_pool: vk::DescriptorPool,
    /// Per-FIF descriptor sets pointing at the matching slot of
    /// `WaterCausticAccum`. Populated by `update_water_caustic_descriptors`
    /// at swapchain init / recreate time so the per-frame draw can bind
    /// them directly without re-writing.
    pub(super) water_caustic_descriptor_sets: Vec<vk::DescriptorSet>,
    /// One host-visible, geometrically growable SSBO per frame-in-flight.
    param_buffers: Vec<GpuBuffer>,
    /// Element capacity of each per-FIF buffer.
    param_capacities: Vec<usize>,
    /// Tracks whether the current slot received a successful upload.
    params_ready: Vec<bool>,
    /// Reused packing storage so the per-frame upload does not allocate.
    param_scratch: Vec<GpuWaterParams>,
    /// Retained so the allocator-independent context teardown can still
    /// release these buffers before the allocator is unwrapped.
    allocator: Option<SharedAllocator>,
}

/// Dynamic states declared on the water graphics pipeline. Extracted
/// to a module-level `const` (#1129) so the contents are inspectable
/// from unit tests without spinning up a Vulkan device.
///
/// Every value the static rasterizer / depth-stencil sets and that
/// the code comments label a "no-op baseline" must also appear here —
/// otherwise the static value silently wins at runtime.
///
/// Current "no-op baseline" → dynamic-state pairings:
///   * `rasterizer.cull_mode(NONE)`          → `CULL_MODE`
///   * `depth_stencil.depth_test_enable`     → `DEPTH_TEST_ENABLE`
///   * `depth_stencil.depth_write_enable`    → `DEPTH_WRITE_ENABLE`
///   * `depth_stencil.depth_compare_op`      → `DEPTH_COMPARE_OP`
pub(super) const WATER_PIPELINE_DYNAMIC_STATES: [vk::DynamicState; 6] = [
    vk::DynamicState::VIEWPORT,
    vk::DynamicState::SCISSOR,
    vk::DynamicState::DEPTH_TEST_ENABLE,
    vk::DynamicState::DEPTH_WRITE_ENABLE,
    vk::DynamicState::DEPTH_COMPARE_OP,
    // #1071 / F-WAT-11 — caller emits cmd_set_cull_mode(NONE) before
    // the water draw.
    vk::DynamicState::CULL_MODE,
];

/// Set 2 of the water pipeline: the water-caustic `STORAGE_IMAGE`
/// accumulator (#1255 / Phase C of #1210) and the `GpuWaterParams[]` SSBO.
/// `water.frag` writes the accumulator (`layout(set = 2, binding = 0, r32ui)
/// uniform uimage2D waterCausticAccum`) and `composite.frag` reads it;
/// both water stages read the params.
fn water_set_2_bindings() -> [vk::DescriptorSetLayoutBinding<'static>; 2] {
    [
        layout_binding(0, vk::DescriptorType::STORAGE_IMAGE, vk::ShaderStageFlags::FRAGMENT),
        layout_binding(
            1,
            vk::DescriptorType::STORAGE_BUFFER,
            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
        ),
    ]
}

/// The two stages [`water_set_2_bindings`] is validated against.
fn water_shaders() -> [ReflectedShader<'static>; 2] {
    [
        ReflectedShader {
            name: "water.vert",
            spirv: WATER_VERT_SPV,
        },
        ReflectedShader {
            name: "water.frag",
            spirv: WATER_FRAG_SPV,
        },
    ]
}

impl WaterPipeline {
    /// Create the water pipeline.
    ///
    /// `descriptor_set_layout` is the bindless-texture set 0 layout
    /// (same one the triangle pipeline uses). `scene_set_layout` is
    /// the scene set 1 layout (CameraUBO + TLAS + InstanceBuffer +
    /// the rest of the per-frame bindings — water only reads camera,
    /// TLAS, and instance buffer, but compatibility requires the
    /// full layout).
    pub fn new(
        device: &ash::Device,
        allocator: &SharedAllocator,
        render_pass: vk::RenderPass,
        pipeline_cache: vk::PipelineCache,
        descriptor_set_layout: vk::DescriptorSetLayout,
        scene_set_layout: vk::DescriptorSetLayout,
    ) -> Result<Self> {
        // ── Set 2 layout: water-caustic STORAGE_IMAGE + water params SSBO
        // accumulator (#1255 / Phase C of #1210). water.frag binding
        // matches: `layout(set = 2, binding = 0, r32ui)
        //          uniform uimage2D waterCausticAccum;`. water.frag
        // writes it and composite.frag reads it (Phase D/E, live).
        let water_caustic_bindings = water_set_2_bindings();
        validate_set_layout(2, &water_caustic_bindings, &water_shaders(), "water set 2", &[])
            .expect("water set-2 layout drifted against water.vert/water.frag (#4110)");
        let water_caustic_set_layout = unsafe {
            // SAFETY: `device` is live; both bindings (validated above against
            // the water shaders) are a stack array valid for this call; the
            // returned layout is owned by `WaterPipeline`.
            device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&water_caustic_bindings),
                    None,
                )
                .context("water-caustic set layout")?
        };

        // Descriptor pool — one STORAGE_IMAGE + one SSBO per FIF slot. Built through
        // the shared DescriptorPoolBuilder for consistency with every other
        // render pass (#1318 / TD3-NEW-C); equivalent to the prior raw
        // create_descriptor_pool (same sizes / max_sets / empty flags).
        let water_caustic_descriptor_pool = match DescriptorPoolBuilder::new()
            .pool(
                vk::DescriptorType::STORAGE_IMAGE,
                super::sync::MAX_FRAMES_IN_FLIGHT as u32,
            )
            .pool(
                vk::DescriptorType::STORAGE_BUFFER,
                super::sync::MAX_FRAMES_IN_FLIGHT as u32,
            )
            .max_sets(super::sync::MAX_FRAMES_IN_FLIGHT as u32)
            .build(device, "water-caustic descriptor pool")
        {
            Ok(p) => p,
            Err(e) => {
                // SAFETY: layout was just created; no descriptor sets
                // allocated from it yet; safe to destroy.
                unsafe { device.destroy_descriptor_set_layout(water_caustic_set_layout, None) };
                return Err(e);
            }
        };

        // Allocate per-FIF descriptor sets up-front. Caller wires the
        // image views via `update_water_caustic_descriptors` once the
        // WaterCausticAccum is created (typically at the same scope as
        // WaterPipeline::new — see context::new). Until then the sets
        // are uninitialised; record_draw should NOT bind them until
        // after the first descriptor write.
        let layouts = vec![water_caustic_set_layout; super::sync::MAX_FRAMES_IN_FLIGHT];
        let water_caustic_descriptor_sets = match unsafe {
            // SAFETY: `device` is live; `water_caustic_descriptor_pool` was just created and sized for MAX_FRAMES_IN_FLIGHT sets of `water_caustic_set_layout`; the AllocateInfo borrows both live handles (via `layouts`) only for the call.
            device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(water_caustic_descriptor_pool)
                        .set_layouts(&layouts),
                )
                .context("water-caustic descriptor sets")
        } {
            Ok(s) => s,
            Err(e) => {
                // SAFETY: pool just created, no sets in flight; safe to destroy.
                unsafe {
                    device.destroy_descriptor_pool(water_caustic_descriptor_pool, None);
                    device.destroy_descriptor_set_layout(water_caustic_set_layout, None);
                }
                return Err(e);
            }
        };

        // ── Pipeline layout: set 0 + set 1 (compat) + set 2 (water-caustic) + push constants ──
        let set_layouts = [
            descriptor_set_layout,
            scene_set_layout,
            water_caustic_set_layout,
        ];
        let push_range = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
            .offset(0)
            .size(std::mem::size_of::<WaterPush>() as u32);
        let push_ranges = [push_range];
        let layout_info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&set_layouts)
            .push_constant_ranges(&push_ranges);

        let pipeline_layout = match unsafe {
            // SAFETY: `device` is live; `layout_info` borrows `set_layouts` (three live descriptor-set-layout handles) and `push_ranges`, all stack temporaries valid for the call; the returned layout is owned by `self` and freed in `destroy()`.
            device
                .create_pipeline_layout(&layout_info, None)
                .context("water pipeline layout")
        } {
            Ok(l) => l,
            Err(e) => {
                // SAFETY: sets / pool / layout above all just created;
                // destroy in reverse order to avoid leaking on partial init.
                unsafe {
                    device.destroy_descriptor_pool(water_caustic_descriptor_pool, None);
                    device.destroy_descriptor_set_layout(water_caustic_set_layout, None);
                }
                return Err(e);
            }
        };

        // ── Pipeline ──
        let pipeline = match build_pipeline(device, render_pass, pipeline_cache, pipeline_layout) {
            Ok(p) => p,
            Err(e) => {
                // Clean up the layout on failure so we don't leak.
                unsafe {
                    // SAFETY: `pipeline_layout`, `water_caustic_descriptor_pool`, and `water_caustic_set_layout` were all just created above by this `device` and are unreferenced by any command buffer; destroyed in reverse dependency order on this partial-init failure.
                    device.destroy_pipeline_layout(pipeline_layout, None);
                    device.destroy_descriptor_pool(water_caustic_descriptor_pool, None);
                    device.destroy_descriptor_set_layout(water_caustic_set_layout, None);
                }
                return Err(e);
            }
        };

        let param_buffer_size =
            (INITIAL_WATER_DRAW_CAPACITY * std::mem::size_of::<GpuWaterParams>()) as vk::DeviceSize;
        let mut param_buffers = Vec::with_capacity(super::sync::MAX_FRAMES_IN_FLIGHT);
        for _ in 0..super::sync::MAX_FRAMES_IN_FLIGHT {
            match GpuBuffer::create_host_visible(
                device,
                allocator,
                param_buffer_size,
                vk::BufferUsageFlags::STORAGE_BUFFER,
            ) {
                Ok(buffer) => param_buffers.push(buffer),
                Err(error) => {
                    for buffer in &mut param_buffers {
                        buffer.destroy(device, allocator);
                    }
                    // SAFETY: all handles were created by `device`; pipeline
                    // construction has not exposed them to a command buffer.
                    unsafe {
                        device.destroy_pipeline(pipeline, None);
                        device.destroy_pipeline_layout(pipeline_layout, None);
                        device.destroy_descriptor_pool(water_caustic_descriptor_pool, None);
                        device.destroy_descriptor_set_layout(water_caustic_set_layout, None);
                    }
                    return Err(error.context("water parameter SSBOs"));
                }
            }
        }

        for (frame, buffer) in param_buffers.iter().enumerate() {
            let info = [vk::DescriptorBufferInfo {
                buffer: buffer.buffer,
                offset: 0,
                range: param_buffer_size,
            }];
            let write = write_storage_buffer(water_caustic_descriptor_sets[frame], 1, &info);
            // SAFETY: binding 1 is a single STORAGE_BUFFER descriptor in the
            // matching live set; `info` names the just-created live buffer.
            unsafe { device.update_descriptor_sets(&[write], &[]) };
        }

        log::info!("Water pipeline created (water.vert + water.frag, SRC_ALPHA blend on HDR, cull NONE, depth-write off, 16B push selector, set 2 = caustic image + growable water params SSBO)");

        Ok(Self {
            pipeline,
            pipeline_layout,
            water_caustic_set_layout,
            water_caustic_descriptor_pool,
            water_caustic_descriptor_sets,
            param_buffers,
            param_capacities: vec![INITIAL_WATER_DRAW_CAPACITY; super::sync::MAX_FRAMES_IN_FLIGHT],
            params_ready: vec![false; super::sync::MAX_FRAMES_IN_FLIGHT],
            param_scratch: Vec::with_capacity(8),
            allocator: Some(allocator.clone()),
        })
    }

    /// Point the per-FIF descriptor sets at the given accumulator's
    /// storage views. Call once after construction AND after every
    /// `WaterCausticAccum::recreate_on_resize` (the view handles
    /// change on resize). Safe to call multiple times — descriptor
    /// updates are idempotent for the same image view.
    ///
    /// `accum_views` must have length `MAX_FRAMES_IN_FLIGHT`, indexed
    /// by frame.
    pub fn update_water_caustic_descriptors(
        &self,
        device: &ash::Device,
        accum_views: &[vk::ImageView],
    ) {
        debug_assert_eq!(
            accum_views.len(),
            super::sync::MAX_FRAMES_IN_FLIGHT,
            "accum_views must be per-FIF",
        );
        for (frame, &view) in accum_views.iter().enumerate() {
            let img_info = [storage_image_info(view)];
            let write =
                write_storage_image(self.water_caustic_descriptor_sets[frame], 0, &img_info);
            // SAFETY: descriptor set / binding / type all match the
            // layout declared above; image_info length == 1 ==
            // descriptor_count.
            unsafe { device.update_descriptor_sets(&[write], &[]) };
        }
    }

    /// Upload all per-water material records before the frame's bulk
    /// HOST→shader barrier. The caller has already waited for this frame
    /// slot's fence, so growing its buffer and rewriting its descriptor cannot
    /// race an in-flight command buffer.
    pub fn upload_params(
        &mut self,
        device: &ash::Device,
        frame: usize,
        commands: &[WaterDrawCommand],
    ) -> Result<()> {
        self.params_ready[frame] = false;
        if commands.is_empty() {
            return Ok(());
        }
        if commands.len() > self.param_capacities[frame] {
            let new_capacity = commands.len().next_power_of_two();
            let new_size = (new_capacity * std::mem::size_of::<GpuWaterParams>()) as vk::DeviceSize;
            let allocator = self
                .allocator
                .as_ref()
                .expect("water allocator missing before teardown")
                .clone();
            let new_buffer = GpuBuffer::create_host_visible(
                device,
                &allocator,
                new_size,
                vk::BufferUsageFlags::STORAGE_BUFFER,
            )
            .context("grow water parameter SSBO")?;
            let info = [vk::DescriptorBufferInfo {
                buffer: new_buffer.buffer,
                offset: 0,
                range: new_size,
            }];
            let write = write_storage_buffer(self.water_caustic_descriptor_sets[frame], 1, &info);
            // SAFETY: the frame-slot fence was waited before upload; binding 1
            // is a live STORAGE_BUFFER descriptor and `new_buffer` outlives it.
            unsafe { device.update_descriptor_sets(&[write], &[]) };
            let mut old_buffer = std::mem::replace(&mut self.param_buffers[frame], new_buffer);
            old_buffer.destroy(device, &allocator);
            self.param_capacities[frame] = new_capacity;
        }
        self.param_scratch.clear();
        self.param_scratch
            .extend(commands.iter().map(|command| command.params));
        self.param_buffers[frame].write_mapped(device, &self.param_scratch)?;
        self.params_ready[frame] = true;
        Ok(())
    }

    #[inline]
    pub fn params_ready(&self, frame: usize) -> bool {
        self.params_ready[frame]
    }

    /// CPU-side water-parameter packing scratch — `(len, capacity)`.
    /// Element size is `size_of::<GpuWaterParams>()`. Surfaced for the
    /// `ctx.scratch` console command (#3693 — same pattern as
    /// `AccelerationManager::tlas_instances_scratch_telemetry`).
    pub fn param_scratch_telemetry(&self) -> (usize, usize) {
        (self.param_scratch.len(), self.param_scratch.capacity())
    }

    /// Bind the water pipeline and all three descriptor sets — **once per
    /// pass**, before the first [`record_draw`](Self::record_draw).
    ///
    /// #2175 / D2-04 — this used to live inside `record_draw`, so a scene
    /// with N water planes issued N pipeline binds and 3N descriptor-set
    /// binds for state that is identical across every plane. All three
    /// sets are per-frame, not per-plane: sets 0 and 1 are the caller's
    /// bindless-texture and scene sets, and set 2 is indexed by `frame`
    /// alone. Only the push selector, index count, and instance index
    /// vary per plane, and the per-mesh vertex/index binds the caller
    /// interleaves between draws do not disturb pipeline or descriptor
    /// state.
    ///
    /// Why sets 0 and 1 are rebound here at all, rather than inherited
    /// from the triangle path: pre-#1258, `WaterPipeline` assumed the
    /// prior triangle-pipeline's set 0 + set 1 bindings stayed live across
    /// `cmd_bind_pipeline`. That holds only when both pipelines' layouts
    /// are "compatible for set N" per the Vulkan spec, which requires
    /// identical push-constant ranges as well as identical set-layout
    /// handles. Triangle has no push constants; water has a 16 B `WaterPush`
    /// at FRAGMENT. The push-range mismatch un-binds *all*
    /// descriptor sets when `cmd_bind_pipeline(WaterPipeline)` runs, so
    /// every water draw fired without sets 0 + 1 — spammy
    /// `VUID-vkCmdDrawIndexed-None-08600` on Riverwood, the first cell with
    /// real water draws to surface the latent bug. The descriptor handles
    /// are the same ones the triangle path uses; only the pipeline layout
    /// differs. Hoisting the binds out of the per-plane loop does not
    /// weaken that fix — the invalidation happens on the pipeline bind,
    /// which is now also hoisted, so the rebinds still follow it.
    ///
    /// # Safety
    ///
    /// `cmd` must be a valid command buffer in the recording state, inside
    /// the main render pass. All Vulkan handles passed in must outlive the
    /// GPU's consumption of this command buffer.
    pub unsafe fn bind_pass(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
        bindless_texture_set: vk::DescriptorSet, // set 0 — passed in by caller
        scene_set: vk::DescriptorSet,            // set 1 — passed in by caller
    ) {
        // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
        // covered by the caller contract documented on the function.
        unsafe {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);

            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[bindless_texture_set],
                &[],
            );
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                1,
                &[scene_set],
                &[],
            );

            // #1255 / Phase C of #1210 — bind set 2 (water-caustic
            // accumulator storage image). The descriptor view itself is
            // wired by `update_water_caustic_descriptors` at swapchain
            // init / recreate time.
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                2,
                &[self.water_caustic_descriptor_sets[frame]],
                &[],
            );
        }
    }

    /// Record a single water draw into a command buffer that is
    /// already inside the main render pass with dynamic viewport /
    /// scissor / depth state set to valid transparent-draw values.
    ///
    /// Caller is responsible for:
    ///
    /// - calling [`bind_pass`](Self::bind_pass) once before the first
    ///   draw of the pass (#2175 — this function no longer binds the
    ///   pipeline or any descriptor set);
    /// - binding the per-mesh vertex + index buffers before this
    ///   call (water meshes are not in the global SSBO — they're
    ///   freshly registered per cell, same as terrain tile meshes);
    /// - issuing `cmd_set_depth_write_enable(false)`,
    ///   `cmd_set_depth_test_enable(true)`,
    ///   `cmd_set_cull_mode(vk::CullModeFlags::NONE)` before the
    ///   first water draw of the frame;
    /// - having uploaded the `GpuInstance` entry at `instance_index`
    ///   with the water plane's model matrix.
    ///
    /// # Safety
    ///
    /// `cmd` must be a valid command buffer in the recording state.
    /// All Vulkan handles passed in must outlive the GPU's
    /// consumption of this command buffer. This is the same
    /// contract every other `record_*` helper in the renderer
    /// honours.
    pub unsafe fn record_draw(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        water_index: u32,
        index_count: u32,
        instance_index: u32,
    ) {
        // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
        // covered by the caller contract documented on the function.
        unsafe {
            let push = WaterPush {
                water_index,
                _reserved: [0; 3],
            };
            let bytes = super::buffer::byte_view(std::slice::from_ref(&push));
            device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytes,
            );

            // gl_InstanceIndex resolves to instance_index in the bound
            // SSBO — same pattern the triangle path uses, just with a
            // single draw per water plane rather than batched.
            device.cmd_draw_indexed(cmd, index_count, 1, 0, 0, instance_index);
        }
    }

    /// Tear down — call only after `vkDeviceWaitIdle` to make sure
    /// no in-flight command buffer still references the pipeline.
    ///
    /// # Safety
    ///
    /// Caller must ensure the device is idle. The pipeline + layout
    /// must not have been destroyed previously (destructor is not
    /// idempotent — same policy as every other `destroy` in the
    /// renderer).
    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: the caller's contract (no in-flight work references the pass's pipeline or pool);
        // `destroy_pass_objects` skips null handles and nulls what it destroys (#6371).
        unsafe {
            super::descriptors::destroy_pass_objects(
                device,
                super::descriptors::PassHandles {
                    pipeline: &mut self.pipeline,
                    layout: &mut self.pipeline_layout,
                    pool: &mut self.water_caustic_descriptor_pool,
                    set_layout: &mut self.water_caustic_set_layout,
                },
            )
        };
        // #1255 — the per-FIF set-2 descriptor sets freed with their pool.
        self.water_caustic_descriptor_sets.clear();
        if let Some(allocator) = self.allocator.as_ref() {
            for buffer in &mut self.param_buffers {
                buffer.destroy(device, allocator);
            }
        }
        self.param_buffers.clear();
        self.param_capacities.clear();
        self.params_ready.clear();
        self.param_scratch.clear();
        self.allocator = None;
    }
}

fn build_pipeline(
    device: &ash::Device,
    render_pass: vk::RenderPass,
    pipeline_cache: vk::PipelineCache,
    pipeline_layout: vk::PipelineLayout,
) -> Result<vk::Pipeline> {
    let vert = load_shader_module(device, WATER_VERT_SPV)?;
    let frag = load_shader_module(device, WATER_FRAG_SPV)?;

    let entry = c"main";
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vert)
            .name(entry),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(frag)
            .name(entry),
    ];

    // Same vertex layout as the triangle pipeline — water meshes
    // travel through the engine Vertex format so they can share
    // the global vertex / index SSBOs.
    let bindings = [Vertex::binding_description()];
    let attrs = Vertex::attribute_descriptions();
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attrs);

    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST)
        .primitive_restart_enable(false);

    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);

    // Cull NONE — water is rendered from above and from below
    // (player swims under and looks up at the underside; rapids
    // boats see the surface from above). Front/back are both
    // valid view sides for a water plane.
    //
    // #1071 / F-WAT-11 — declare CULL_MODE dynamic to match every other
    // pipeline in the main render pass (#930). The `cull_mode` value
    // here is a no-op at runtime because the dynamic-state override
    // takes precedence; we keep `NONE` as the "intended baseline" for
    // pipeline introspection / debug-layer reads. The caller in
    // `draw_frame` is now required to emit `cmd_set_cull_mode(NONE)`
    // before the water draw (mirrors the triangle/blend pipelines'
    // contract — the per-batch coalescing helper handles this when
    // `last_cull_mode != Some(NONE)`).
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

    // SRC_ALPHA / ONE_MINUS_SRC_ALPHA blend on HDR (attachment 0).
    // Attachments 1..=3 (normal, motion, mesh_id) are write-masked off:
    // water never updates those slots, so SVGF and motion-vector
    // reprojection see only the opaque pass behind the water. Attachment
    // 4 (raw_indirect) is coverage-blended (#3821 / REN-WD-D8-01, see
    // `auxiliary_blend` below) so the opaque receiver's demodulated GI is
    // attenuated by water's own coverage rather than left untouched for
    // composite to add back at 100%.
    // #3977 (REN-2026-09-06-D11-01) — attachment 5 (albedo) is BACK to
    // `masked_off`. #3821 gave 4 and 5 an RGBA write mask and a live blend
    // without adding either fragment output to `water.frag`; per the
    // Vulkan fragment-output-interface rules an enabled attachment the
    // shader's interface omits receives UNDEFINED values, and with
    // blending on the undefined source colour *and* alpha both feed the
    // blend equation, destroying the receiver's demodulated GI and albedo
    // by an undefined amount rather than attenuating them. Attachment 4
    // now has a real `layout(location = 4) out vec4 outRawIndirect` (RGB
    // zero — water's light is all in `outColor` — alpha = the surface's
    // blend coverage). Attachment 5 stays masked because composite
    // reassembles `direct + indirect * albedo` and additionally scales
    // caustics by albedo: attenuating both factors would apply water's
    // coverage twice, so the single attenuation lives on 4 alone.
    // Attachments 6 and 7 (the FSR masks) are written — see below.
    // #3826 (REN-WD-D8-02) — the alpha lane routes through the same
    // `coverage_alpha_factors` accumulated-coverage convention every other
    // transparent writer uses (#2466), rather than hardcoding `(ONE, ZERO)`
    // ("replace" — the destination's already-accumulated coverage is
    // discarded outright). With a classic `ONE_MINUS_SRC_ALPHA` color dst
    // factor this resolves to `(ONE, ONE_MINUS_SRC_ALPHA)`, the over-
    // operator: water drawn over an already-blended transparent (spray,
    // fog cards, particles) against open sky attenuates the existing
    // coverage instead of overwriting it, so composite's sky arm doesn't
    // re-admit sky a prior layer had already covered.
    let (hdr_src_alpha_factor, hdr_dst_alpha_factor) =
        coverage_alpha_factors(vk::BlendFactor::ONE_MINUS_SRC_ALPHA);
    let hdr_blend = vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(hdr_src_alpha_factor)
        .dst_alpha_blend_factor(hdr_dst_alpha_factor)
        .alpha_blend_op(vk::BlendOp::ADD);
    let masked_off = vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::empty())
        .blend_enable(false);
    // #3821 (REN-WD-D8-01) — same coverage-blend shape the ordinary
    // alpha-blend pipeline uses on its non-`preserve_opaque_gbuffer` arm
    // (`pipeline::blend_gbuffer_attachments`). Shared via
    // `auxiliary_blend_attachment` rather than duplicated so the two
    // pipelines' coverage semantics cannot drift apart.
    let auxiliary_blend = auxiliary_blend_attachment();
    // Water is the canonical transparency-and-composition case: its surface
    // colour comes from reflection and refraction that neither depth nor
    // motion describes, so it writes both FSR masks at full strength with
    // the same MAX accumulation the alpha-blend pipeline uses.
    let fsr_mask_max = fsr_mask_max_attachment();
    // Eight entries to match the main render pass's eight color attachments
    // (0 HDR + 1..5 G-buffer + 6/7 FSR masks). The array length sets
    // `attachmentCount`; it must equal the subpass color-attachment count
    // exactly, or the driver reads missing entries out of bounds / the
    // pipeline fails creation with a count mismatch
    // (VUID-VkGraphicsPipelineCreateInfo-renderPass-07609). See #647 / RP-1;
    // the reservoir attachment was removed under #1583.
    let attachments = [
        hdr_blend,
        masked_off,
        masked_off,
        masked_off,
        auxiliary_blend,
        masked_off,
        fsr_mask_max,
        fsr_mask_max,
    ];
    let color_blending = vk::PipelineColorBlendStateCreateInfo::default()
        .logic_op_enable(false)
        .attachments(&attachments);

    // Depth test on, depth write off — same as the blend pipeline
    // (transparent surfaces never write depth). `LESS_OR_EQUAL`
    // matches the engine-wide convention; both compare-op and
    // depth-test/write are declared dynamic for inheritance from
    // the surrounding triangle / blend draws.
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(false)
        .depth_compare_op(crate::vulkan::pipeline::default_depth_compare_op())
        .depth_bounds_test_enable(false)
        .stencil_test_enable(false);

    // #1129 — extracted to a module-level `const` so the contents are
    // inspectable from unit tests without needing a Vulkan device.
    // Forward-compat trap: every static rasterizer / depth-stencil
    // value documented as a "no-op baseline" MUST also appear in this
    // list (or `water_pipeline_dynamic_states_cover_documented_no_ops`
    // below fires).
    let dynamic_states = WATER_PIPELINE_DYNAMIC_STATES;
    let dynamic_state =
        vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

    let infos = [vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&rasterizer)
        .multisample_state(&multisampling)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blending)
        .dynamic_state(&dynamic_state)
        .layout(pipeline_layout)
        .render_pass(render_pass)
        .subpass(0)];

    let pipelines = unsafe {
        // SAFETY: `device` is live; `infos` is a stack slice whose GraphicsPipelineCreateInfo references live `stages` (the `vert`/`frag` modules), `pipeline_layout`, and `render_pass`, all valid for the call; the returned pipeline is owned by the caller.
        device
            .create_graphics_pipelines(pipeline_cache, &infos, None)
            .map_err(|(_, err)| err)
            .context("water graphics pipeline")?
    };

    unsafe {
        // SAFETY: `vert`/`frag` were created by this `device` earlier in this fn; their code is now baked into the built pipeline, so neither is referenced by any live pipeline or command buffer.
        device.destroy_shader_module(vert, None);
        device.destroy_shader_module(frag, None);
    }

    Ok(pipelines[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vulkan::context::DrawCommand;

    /// #4110 — the set-2 layout is validated against the SPIR-V under
    /// `cargo test`, not only when a device builds the pipeline.
    #[test]
    fn water_set_2_layout_matches_the_water_shaders() {
        validate_set_layout(2, &water_set_2_bindings(), &water_shaders(), "water set 2", &[])
            .expect("water set 2 drifted");
    }

    #[test]
    fn water_gpu_contract_layouts_are_stable() {
        assert_eq!(std::mem::size_of::<GpuWaterParams>(), 400);
        assert_eq!(std::mem::align_of::<GpuWaterParams>(), 4);
        assert_eq!(std::mem::size_of::<WaterPush>(), 16);
        assert_eq!(std::mem::align_of::<WaterPush>(), 4);
        assert_eq!(INITIAL_WATER_DRAW_CAPACITY, 8);
    }

    /// #3826 (REN-WD-D8-02) — the HDR attachment's alpha lane must route
    /// through `coverage_alpha_factors` (the shared accumulated-coverage
    /// convention, #2466), not a hardcoded `(ONE, ZERO)` "replace" pair.
    /// The old pair overwrote an already-blended transparent's accumulated
    /// sky coverage instead of attenuating it — see the module-level
    /// comment above `hdr_blend` for the failure this caused.
    #[test]
    fn water_hdr_alpha_lane_uses_coverage_alpha_factors_not_a_hardcoded_replace() {
        let src = crate::source_scan::production_text(include_str!("water.rs"));
        assert!(
            src.contains("coverage_alpha_factors(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)"),
            "hdr_blend's alpha lane must derive from coverage_alpha_factors, matching every \
             other transparent writer's coverage convention"
        );
        assert!(
            !src.contains(
                ".src_alpha_blend_factor(vk::BlendFactor::ONE)\n        .dst_alpha_blend_factor(vk::BlendFactor::ZERO)"
            ),
            "the old hardcoded replace-style alpha factors on hdr_blend must not come back"
        );
    }

    #[test]
    fn water_vertex_shader_keeps_the_full_material_array_stride() {
        // The vertex stage selects a material by index, so it has to read the
        // same 400-byte record as Rust and water.frag. Sharing the declaration
        // is what guarantees it; `gpu_water_params_rust_and_glsl_copies_stay_in_lockstep`
        // pins that declaration to Rust.
        let src = include_str!("../../shaders/water.vert");
        assert!(
            src.contains("#include \"include/water_params.glsl\""),
            "water.vert must read WaterParams from the shared header so indexed \
             elements retain the 400-byte std430 stride used by Rust and water.frag"
        );
    }

    /// #5582 — `water.vert`'s two-wave tuning comes from the generated
    /// header (owned by core beside the CPU crest sampler that mirrors it),
    /// never from shader-local literals: before, the physics mirror re-typed
    /// every one of these numbers and a retune of either copy split the
    /// visible crest from the buoyancy/submersion crest.
    #[test]
    fn water_vertex_wave_tuning_comes_from_the_shared_header() {
        let src = include_str!("../../shaders/water.vert");
        for name in [
            "WATER_WAVE_DEFAULT_SCROLL_A",
            "WATER_WAVE_DEFAULT_SCROLL_B",
            "WATER_WAVE_RATE_MIN",
            "WATER_WAVE_RATE_MAX",
            "WATER_WAVE_MIX_A",
            "WATER_WAVE_MIX_B",
            "WATER_WAVE_PHASE_B_RATE",
            "WATER_WAVE_AMPLITUDE_MAX",
            "WATER_WAVE_SPATIAL_FLOOR_A",
            "WATER_WAVE_SPATIAL_FLOOR_B",
            "WATER_WAVE_FALLBACK_DIR_A",
            "WATER_WAVE_FALLBACK_DIR_B",
        ] {
            assert!(src.contains(name), "water.vert must read {name} from the header");
        }
        for literal in [
            "0.0228254",
            "0.0286531",
            "4.7123890",
            "* 0.60",
            "* 0.40",
            "1.0 / 2048.0",
            "1.0 / 4096.0",
            "vec2(1.0, 0.35)",
            "vec2(-0.4, 1.0)",
            "0.25, 4.0",
            "0.0, 32.0",
        ] {
            assert!(
                !src.contains(literal),
                "water.vert re-typed a shared wave constant: {literal:?}"
            );
        }
    }

    /// #4728 — the flat-water pattern must travel along its velocity, not
    /// against it: `sampleScrollingNormal` samples at `uv - drift` in BOTH
    /// branches (textured and procedural), and `water.vert`'s `carrierWave`
    /// subtracts the time phase both ripples hand it, so their crests travel
    /// along their scroll-derived directions. Pre-fix the flat branches added the motion
    /// and wave A used `+t`, so every flowing surface's visible motion ran
    /// upstream against the physics current and the rapids foam streaks.
    /// A waterfall's +V-only drift is built on the host
    /// (`a_waterfall_sheet_runs_straight_down_at_its_own_speed_whatever_the_wind_does`
    /// in core).
    #[test]
    fn water_pattern_moves_along_scroll_not_against_it() {
        let frag = include_str!("../../shaders/water.frag");
        assert!(
            frag.matches("+ uvOffset - drift;").count() == 2
                && frag.contains("- o + uvOffset - drift;")
                && !frag.contains("+ drift"),
            "sampleScrollingNormal must sample at uv - drift in both \
             branches so features travel along the layer's velocity (#4728)"
        );
        let vert = include_str!("../../shaders/water.vert");
        assert!(
            vert.contains("float phase0 = dot(p, dir0) * k - timePhase;")
                && vert.contains("float phase1 = dot(p, dir1) * k - timePhase;")
                && vert.contains("water.timing.x * frequency * waveRateA")
                && vert.contains("water.timing.x * frequency * waveRateB")
                && !vert.contains("-water.timing.x"),
            "water.vert's ripples must travel along their directions, not \
             against them (#4728)"
        );
    }

    /// #7567 — a textured or procedural normal layer tiles by its own UV scale
    /// and moves by its drift, so its world speed is `drift / scale` whatever
    /// the record's `wave_frequency` is, and a zero one cannot collapse the
    /// sample to a single texel.
    #[test]
    fn normal_layers_tile_by_their_own_uv_scale_alone() {
        let frag = include_str!("../../shaders/water.frag");
        assert!(frag.contains("vec2 o = floor(originOffset * scale);"));
        assert!(frag.contains("vec2 uv = uvBase * scale - o + uvOffset - drift;"));
        assert!(frag.contains("vec2 uv = (uvBase - originOffset) * scale + uvOffset - drift;"));
        assert!(!frag.contains("freqScale") && !frag.contains("push.misc.y"));
    }

    /// #7563 — nothing in either water stage may multiply a wind-dependent
    /// rate by the uptime: normal layers move by the host's drift, and the
    /// vertex ripple takes its rate from the wind-free speeds.
    #[test]
    fn no_water_stage_multiplies_the_live_scroll_by_the_uptime() {
        let frag = include_str!("../../shaders/water.frag");
        for retired in ["scroll * time", "Scroll * time", "drift * time"] {
            assert!(!frag.contains(retired), "water.frag multiplies `{retired}`");
        }
        for layer in ["push.drift_ab.xy", "push.drift_ab.zw", "vec2 thirdDrift = push.drift_c.xy;"] {
            assert!(frag.contains(layer), "water.frag must sample with `{layer}`");
        }
        let vert = include_str!("../../shaders/water.vert");
        assert!(
            vert.contains("clamp(water.drift_c.z / WATER_WAVE_DEFAULT_SCROLL_A")
                && vert.contains("clamp(water.drift_c.w / WATER_WAVE_DEFAULT_SCROLL_B")
                && !vert.contains("length(water.scroll.xy) / WATER_WAVE_DEFAULT_SCROLL_A")
                && !vert.contains("length(water.scroll.zw) / WATER_WAVE_DEFAULT_SCROLL_B"),
            "water.vert's ripple rate must come from the wind-free speeds"
        );
    }

    /// #4930 — the BGSM flow-map offset follows the #4728 convention and
    /// stays bounded. Pre-fix it was ADDED to the normal UVs (features ran
    /// against the authored flow) as `flowDirection * time * rate`, which
    /// grows without bound with uptime. Now both dual-phase offsets are
    /// subtracted and each saw-tooths over `WATER_FLOW_MAP_CYCLE_SECONDS`.
    #[test]
    fn flow_map_offset_is_subtracted_and_bounded() {
        let frag = include_str!("../../shaders/water.frag");
        assert!(
            frag.contains("uvOffset - flowOffset0") && frag.contains("uvOffset - flowOffset1"),
            "both flow-map phases must be subtracted so features travel along +flow"
        );
        assert!(
            !frag.contains("+ flowOffset"),
            "an added flow-map offset runs the pattern upstream (pre-#4930)"
        );
        assert!(
            !frag.contains("flowDirection * time"),
            "a flow offset linear in uptime grows without bound (pre-#4930)"
        );
        assert!(
            frag.contains("fract(time / WATER_FLOW_MAP_CYCLE_SECONDS)")
                && frag.contains("fract(phase0 + 0.5)"),
            "the two flow phases must restart every cycle, half a cycle apart"
        );
        assert!(
            frag.contains("abs(1.0 - 2.0 * phase0)"),
            "the cross-fade must hide each phase at its own reset"
        );
        for call in ["sampleFlowAdvectedNormal(noiseMapA", "sampleFlowAdvectedNormal(noiseMapB"] {
            assert!(frag.contains(call), "{call} must sample through the flow-map blend");
        }
        let header = include_str!("../../shaders/include/shader_constants.glsl");
        assert!(header.contains(&format!(
            "#define WATER_FLOW_MAP_CYCLE_SECONDS {:?}",
            crate::shader_constants::WATER_FLOW_MAP_CYCLE_SECONDS
        )));
    }

    /// The procedural water noise's lattice hash must be integer-exact. The
    /// float `fract(p * 443.897)` form lost its fractional bits once the finer
    /// octaves' lattice coordinates reached the thousands, quantising the
    /// hash to a few levels: Oblivion's procedural normal then showed a grid
    /// of flat diamond tiles in the cloud reflection. And the river plane
    /// carries no flow-streak foam: that term banded every calm river.
    #[test]
    fn water_noise_hash_is_integer_exact_and_rivers_have_no_streak_foam() {
        let src = include_str!("../../shaders/water.frag");
        let hash = src
            .split_once("float hash21(")
            .expect("hash21 is declared")
            .1
            .split_once("\n}\n")
            .expect("hash21 has a body")
            .0;
        assert!(hash.contains("pcgHash("), "hash21 must go through the integer hash");
        assert!(!hash.contains("fract("), "hash21 must not use float fract() mixing");
        let river = src
            .split_once("kind == WATER_RIVER) {")
            .expect("the foam composite has a River arm")
            .1
            .split_once("} else if (kind == WATER_WATERFALL)")
            .expect("the River arm ends before the waterfall arm")
            .0;
        assert!(
            !river.contains("foamFlowStreaks("),
            "river water must not call the procedural streak foam"
        );
    }

    /// The swell, shore and river contract between the cell loader's baked
    /// vertex colour, `water.vert`, `water.frag` and the CPU crest sampler.
    #[test]
    fn swell_shore_and_river_shaders_keep_their_contract() {
        use crate::shader_constants::{WATER_BED_VALID_ALPHA, WATER_BED_VALID_ALPHA_TOL};
        // The sentinel alpha must not be reachable by any 8-bit authored alpha
        // (k/255), or a placed water mesh's vertex colour could be read as bed.
        let nearest = (WATER_BED_VALID_ALPHA * 255.0).round() / 255.0;
        assert!(
            (WATER_BED_VALID_ALPHA - nearest).abs() > 4.0 * WATER_BED_VALID_ALPHA_TOL,
            "the bed sentinel {WATER_BED_VALID_ALPHA} sits within reach of the 8-bit alpha {nearest}"
        );

        let vert = include_str!("../../shaders/water.vert");
        // Bed data is trusted only on the exact sentinel.
        assert!(vert.contains(
            "abs(inColor.a - WATER_BED_VALID_ALPHA) < WATER_BED_VALID_ALPHA_TOL"
        ));
        // The swell law mirrors `WaterSwell` in core: k = 2 pi / wavelength,
        // w = sqrt(g k), the crest travelling along +heading (the -t sign),
        // Green's-law shoaling then the breaking cap.
        for needle in [
            "float swellK = 6.2831853 / WATER_SWELL_WAVELENGTH_BU;",
            "float swellW = sqrt(WATER_SWELL_GRAVITY_BU_PER_S2 * swellK);",
            // #7807 — the heading varies, so it reaches the phase only through
            // the fixed carriers, and shore waves are timed by the bed depth.
            "carrierWave(absolutePos.xz, swellDir, swellK, water.timing.x * swellW)",
            "float shorePhase = -bedDepth * depthK - water.timing.x * swellW;",
            "pow(WATER_SWELL_SHOAL_REF_DEPTH_BU / max(bedDepth, 1.0), 0.25)",
            "min(water.optical.z * shoal, WATER_SWELL_BREAK_RATIO * bedDepth)",
            "amplitude = min(amplitude, WATER_SWELL_BREAK_RATIO * bedDepth);",
            "vec2(cos(water.optical.w), sin(water.optical.w))",
            // #6419 — the shore-refraction shape parameters are owned in core and
            // read by name here and in the CPU crest sampler, never retyped.
            "uphillLen > WATER_SHORE_MIN_UPHILL_LEN",
            "smoothstep(0.0, WATER_SWELL_SHORE_TOWARD_RAMP, dot(swellDir, shoreDir))",
            "refraction * WATER_SHORE_RIPPLE_TURN_SHARE",
        ] {
            assert!(vert.contains(needle), "water.vert lost `{needle}`");
        }
        for scrambling in ["dot(absolutePos.xz, swellDir)", "dot(absolutePos.xz, dirA)", "dot(absolutePos.xz, dirB)"] {
            assert!(!vert.contains(scrambling), "water.vert multiplies a position by a varying heading: `{scrambling}`");
        }
        for retyped in ["uphillLen > 0.1", "smoothstep(0.0, 0.5, dot(swellDir", "refraction * 0.6"] {
            assert!(!vert.contains(retyped), "water.vert retypes a shore constant: `{retyped}`");
        }
        let cpu = crate::source_scan::production_text(include_str!(
            "../../../physics/src/water.rs"
        ));
        for retyped in ["shore_len > 0.1", "cosine / 0.5", "refraction * 0.6"] {
            assert!(!cpu.contains(retyped), "the CPU crest sampler retypes a shore constant: `{retyped}`");
        }
        let frag = include_str!("../../shaders/water.frag");
        for needle in [
            "layout(location = 5) in vec4 vShore;",
            "(kind == WATER_RIVER || kind == WATER_RAPIDS) && vShore.w > 0.5",
            "mix(WATER_RIVER_SPEED_MIN, 1.0,",
            "vShore.w > 0.5 && push.optical.z > 0.0 && kind == WATER_CALM",
            // The shore merges with the land: coverage fades out over the last
            // WATER_SHORE_FADE_DEPTH_BU of depth, and shore foam is lacy and capped.
            "alpha *= smoothstep(0.0, WATER_SHORE_FADE_DEPTH_BU, vShore.x);",
            "alpha *= smoothstep(0.0, WATER_SHORE_FADE_DEPTH_BU, refrDist);",
            "shoreFoam *= smoothstep(0.4, 0.72, lace) * WATER_SHORE_FOAM_MAX;",
            // The caustic deposit builds up with depth; at the waterline it
            // would only double the sun the bed already receives.
            "* NdotSun * travelFall * shallowFade * floorFacing;",
            // A floor face the camera sees edge-on piles many deposits into
            // a few screen pixels (the Skyrim shore streak); it counts only
            // as far as it is as foreshortened as the water plane.
            "WATER_CAUSTIC_FACING_MIN, WATER_CAUSTIC_FACING_FULL,",
        ] {
            assert!(frag.contains(needle), "water.frag lost `{needle}`");
        }
    }

    #[test]
    fn water_fragment_shader_uses_authored_underwater_response() {
        let src = include_str!("../../shaders/water.frag");
        let params = include_str!("../../shaders/include/water_params.glsl");
        assert!(params.contains("vec4 underwater;"));
        assert!(src.contains("cameraUnderwater"));
        assert!(src.contains("dot(cameraPos.xyz - vWorldPos, Nsurface) < 0.0"));
        assert!(src.contains("push.scroll_c.z"));
        assert!(src.contains("push.underwater.rgb"));
    }

    /// #4589 — the #4545 camera-visibility ray must mask to the
    /// opaque-only layers, not 0xFF: glass and effect cards must not
    /// occlude (the compute twin shows caustics through glass; spray and
    /// mist cards sit exactly in the viewing path). Source-shape pin,
    /// same family as the neighbours above.
    #[test]
    fn caustic_visibility_ray_masks_to_opaque_layers() {
        let src = include_str!("../../shaders/water.frag");
        let ray = src
            .split_once("rayQueryInitializeEXT(")
            .and_then(|(_, rest)| rest.split_once("VISIBILITY_MASK_ALL_OPAQUE"))
            .expect("the #4545 occlusion ray must initialize with a named mask");
        // The mask argument sits in the same call as the first-hit flags.
        assert!(
            src.contains("gl_RayFlagsOpaqueEXT | gl_RayFlagsTerminateOnFirstHitEXT,\n                        VISIBILITY_MASK_ALL_OPAQUE,"),
            "the occlusion ray must combine terminate-on-first-hit with \
             VISIBILITY_MASK_ALL_OPAQUE (excludes GLASS and EFFECT, #4589)"
        );
        assert!(
            !src.contains("gl_RayFlagsOpaqueEXT | gl_RayFlagsTerminateOnFirstHitEXT,\n                        0xFF,"),
            "the 0xFF full-layers mask reappeared on a visibility ray (#4589)"
        );
        let _ = ray;
    }

    #[test]
    fn waterfall_uv_motion_uses_downward_water_flow_not_mesh_tangent() {
        let src = include_str!("../../shaders/water.frag");
        assert!(src.contains("vec3 fallAxis = length(push.flow.xyz) > 1.0e-5"));
        assert!(src.contains("uvWorld = vec2(dot(vWorldPos, sheetAcross), dot(vWorldPos, fallAxis));"));
        // The sheet's +V-only motion (fallAxis is downward, #4728) comes from
        // the host drift (#7563). Rebuilding it here from the live velocity
        // would put the gusting wind back into the sheet's speed.
        assert!(!src.contains("normalScrollA = vec2(0.0,"));
        // #4930 — both flow-map phases and their blend are zeroed on the
        // waterfall sheet; the canonical WaterFlow owns its motion.
        assert!(src.contains("flowOffset0 = vec2(0.0);\n        flowOffset1 = vec2(0.0);\n        flowPhaseBlend = 0.0;"));
    }

    #[test]
    fn water_fragment_shader_honors_authored_noise_falloff() {
        let src = include_str!("../../shaders/water.frag");
        assert!(src.contains("float noiseFalloff = push.noise_falloff.x"));
        assert!(src.contains("distance(vWorldPos, cameraPos.xyz) / noiseFalloff"));
        assert!(src.contains("mix(vec3(0.0, 0.0, 1.0), nMix, normalFade)"));
        assert!(src.contains("push.normal_falloff.x"));
        assert!(src.contains("shallowNormalScale"));
        assert!(src.contains("surfaceNormalScale"));
        assert!(src.contains("float authoredStart = max(push.displacement.x, 0.0)"));
        assert!(src.contains("exp(-distanceToCenter / authoredDampener)"));
        assert!(src.contains("float rainScale = 1.7"));
        assert!(src.contains("1.7 / max(push.displacement.w, 0.25)"));
        assert!(src.contains("uint rainPacked = floatBitsToUint(push.normal_falloff.w)"));
        assert!(src.contains("rainControls.z / 4.0"));
    }

    #[test]
    fn water_fragment_shader_decodes_rain_lanes_from_shared_constants() {
        let src = include_str!("../../shaders/water.frag");
        for token in [
            "WATER_RAIN_LANE_MASK",
            "WATER_RAIN_LANE_BITS",
            "WATER_RAIN_LANE_SCALE",
            "WATER_RAIN_DECODE_EPSILON",
        ] {
            assert!(src.contains(token), "water.frag must read {token}");
        }
        // The bare literals this contract used to be spelled with.
        assert!(!src.contains("& 1023u") && !src.contains("/ 1023.0"));
    }

    #[test]
    fn rain_controls_zero_is_the_compat_sentinel() {
        assert_eq!(pack_rain_controls(0.0, 0.0, 0.0).to_bits(), 0);
        assert_eq!(unpack_rain_controls(pack_rain_controls(0.0, 0.0, 0.0)), [0.0; 3]);
        // Negative and non-finite authored values collapse to the sentinel.
        for bad in [-3.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(pack_rain_controls(bad, bad, bad).to_bits(), 0, "{bad}");
        }
    }

    #[test]
    fn rain_controls_round_trip_keeps_each_lane_independent() {
        let decoded = unpack_rain_controls(pack_rain_controls(1.0, 2.0, 4.0));
        for (got, want) in decoded.iter().zip([1.0f32, 2.0, 4.0]) {
            assert!((got - want).abs() / want < 0.01, "{got} vs {want}");
        }
        // A lane set alone must not leak into its neighbours.
        let only_mid = unpack_rain_controls(pack_rain_controls(0.0, 3.0, 0.0));
        assert_eq!(only_mid[0], 0.0);
        assert_eq!(only_mid[2], 0.0);
        assert!((only_mid[1] - 3.0).abs() < 0.05);
    }

    #[test]
    fn rain_controls_clamp_bounds_a_huge_authored_value() {
        use crate::shader_constants::{
            WATER_RAIN_DECODE_EPSILON, WATER_RAIN_ENCODED_MAX, WATER_RAIN_LANE_SCALE,
        };
        let [v, ..] = unpack_rain_controls(pack_rain_controls(1.0e9, 0.0, 0.0));
        // The 0.999 clamp quantises to the top code (1022 of 1023), and the
        // decoder's denominator floor then bounds the control at ~999 — it
        // must never run toward infinity.
        let top = (WATER_RAIN_ENCODED_MAX * WATER_RAIN_LANE_SCALE).round() / WATER_RAIN_LANE_SCALE;
        let expected = top / (1.0 - top).max(WATER_RAIN_DECODE_EPSILON);
        assert!((v - expected).abs() < 1e-2, "{v} vs {expected}");
        assert!((998.0..1000.0).contains(&v), "{v}");
    }

    #[test]
    fn water_fragment_shader_uses_skyrim_blend_bit_only_for_third_layer() {
        let src = include_str!("../../shaders/water.frag");
        assert!(src.contains("push.noise_falloff.y > 0.5"));
        assert!(src.contains(
            "if (blendAuthoredNormals && (kind == WATER_RAPIDS || hasAuthoredThirdLayer))"
        ));
        assert!(!src.contains("if (!blendAuthoredNormals)"));
    }

    #[test]
    fn water_fragment_shader_skips_authored_disabled_mesh_refraction() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            src.contains("kind != WATER_WATERFALL && kind != WATER_LAVA && push.effects.x >= 0.0")
        );
        assert!(src.contains("float refractionNormalWeight = push.effects.x > 0.0"));
    }

    #[test]
    fn water_fragment_shader_keeps_two_layers_when_skyrim_blend_bit_is_clear() {
        let src = include_str!("../../shaders/water.frag");
        assert!(src.contains("nMix = normalize(nA + nB);"));
        assert!(!src.contains("if (!blendAuthoredNormals)"));
    }

    #[test]
    fn authored_lava_bypasses_water_refraction_underwater_and_foam_paths() {
        let src = include_str!("../../shaders/water.frag");
        assert!(src.contains("kind != WATER_WATERFALL && kind != WATER_LAVA"));
        assert!(
            src.contains("bool cameraUnderwater = kind != WATER_WATERFALL && kind != WATER_LAVA")
        );
    }

    #[test]
    fn water_fragment_shader_preserves_zero_authored_opacity() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            src.contains(
                "float authoredOpacity = clamp(uintBitsToFloat(push.noise_indices.w), 0.0, 1.0)"
            ),
            "ANAM=0 must remain a valid transparent-water value"
        );
        assert!(
            src.contains("float alpha = baseAlpha <= 0.0") && src.contains("? 0.0"),
            "opacity zero must bypass grazing and foam alpha boosts"
        );
    }

    #[test]
    fn water_fragment_shader_counts_fresnel_reflection_as_surface_coverage() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            src.contains("float reflectedCoverage = 1.0 - (1.0 - baseAlpha) * (1.0 - fresnel);")
        );
        // #3822 (REN-WD-D15-01) widened this clamp to union in a second,
        // independent `refractionCoverage` term — `reflectedCoverage` must
        // still feed it via `max(...)`, not have been dropped or replaced.
        assert!(src.contains("clamp(max(reflectedCoverage, refractionCoverage) + foamMask * 0.1"));
        assert!(!src.contains("float grazingBoost"));
    }

    #[test]
    fn water_fragment_shader_uses_authored_depth_alpha_ramp() {
        let src = include_str!("../../shaders/water.frag");
        assert!(src.contains("push.alpha.x > 0.0 || push.alpha.y > 0.0"));
        assert!(src.contains("float alphaT = clamp((refrDist - push.alpha.z)"));
        assert!(src.contains("mix(clamp(push.alpha.x, 0.0, 1.0)"));
        assert!(src.contains("baseAlpha = mix(clamp(push.alpha.x, 0.0, 1.0)"));
        assert!(!src.contains("baseAlpha *= mix(clamp(push.alpha.x, 0.0, 1.0)"));
    }

    #[test]
    fn water_rapids_third_layer_uses_world_xz_flow() {
        let src = include_str!("../../shaders/water.frag");
        // #4929 superseded the raw-speed arm this test used to pin: the
        // Rapids third layer now consumes the CPU-baked layer C motion
        // (authored rate, flow-biased at the translate boundary). What
        // still needs pinning is that no arm re-derives a scroll from the
        // Y-up flow vector in the wrong plane — world XY instead of XZ —
        // or from the raw BU/s magnitude.
        assert!(
            !src.contains("push.flow.xy * push.flow.w"),
            "rapids must not use world XY, whose Y component is zero for horizontal water"
        );
        assert!(
            !src.contains("push.flow.w * 2.0"),
            "no layer may read the flow's BU/s magnitude as a UV/s scroll rate (#4929)"
        );
        assert!(
            src.contains("vec2 thirdDrift = push.drift_c.xy;"),
            "the Rapids third layer consumes the translate's flow-biased authored rate"
        );
    }

    #[test]
    fn water_foam_flow_has_a_degenerate_tangent_fallback() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            src.contains("vec3 perpRaw = cross(vWorldNormal, flowDir)")
                && src.contains("length(perpRaw) > 1.0e-5"),
            "parallel flow and surface vectors must not normalize a zero tangent"
        );
    }

    #[test]
    fn water_shader_builds_a_finite_basis_for_degenerate_mesh_tangents() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            src.contains("vec3 NsurfaceRaw = vWorldNormal")
                && src.contains(
                    "vec3 tangentProjected = tangentRaw - Nsurface * dot(tangentRaw, Nsurface)"
                )
                && src.contains("vec3 fallbackAxis = abs(Nsurface.y) < 0.9"),
            "legacy water meshes need a deterministic tangent-frame fallback"
        );
    }

    #[test]
    fn water_shader_preserves_a_valid_bitangent_when_tangent_handedness_is_missing() {
        let vert = include_str!("../../shaders/water.vert");
        let frag = include_str!("../../shaders/water.frag");
        assert!(
            vert.contains("vWorldBitangentSign = abs(inTangent.w) > 0.5")
                && frag.contains("float bitangentSign = abs(vWorldBitangentSign) > 0.5")
                && frag.contains("normalize(bitangentRaw) * bitangentSign"),
            "zero/invalid tangent handedness must retain a usable bitangent"
        );
    }

    #[test]
    fn water_shader_uses_ordered_smoothstep_for_crest_foam() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            src.contains("return 1.0 - smoothstep(0.78, 0.92, n);")
                && !src.contains("smoothstep(0.92, 0.78, n)"),
            "crest foam must invert an ordered smoothstep; reversed edges are undefined"
        );
    }

    #[test]
    fn water_shader_procedural_normals_use_consistent_gradient_weights() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            src.contains("float hx = valueNoise(uv * 4.0 + vec2(eps, 0.0)) * 0.38")
                && src.contains("float hy = valueNoise(uv * 4.0 + vec2(0.0, eps)) * 0.38")
                && src.contains("The old 0.45/0.30/0.15 prefix"),
            "procedural water gradients must differentiate the same weighted height field"
        );
    }

    #[test]
    fn water_shader_constrains_direct_sun_glint_to_a_dielectric_lobe() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            src.contains("float sunNdotL = max(dot(Nperturbed, sunDir), 0.0);")
                && src.contains("* (sunSpecularPower + 2.0) * 0.15915494")
                && src.contains("float sunSpecular = sunLobe * fresnel"),
            "water sun glint must be front-face and Fresnel constrained"
        );
    }

    #[test]
    fn water_caustics_keep_the_top_side_wave_normal_below_the_surface() {
        let src = include_str!("../../shaders/water.frag");
        let normal_decl = src
            .find("vec3 causticNormal = Nperturbed;")
            .expect("water.frag must preserve the pre-view-flip wave normal");
        let orientation = src
            .find("if (!viewFromPositiveSide)")
            .expect("water.frag must retain the camera-side orientation branch");
        let caustic_refract = src
            .find("refract(-sunDir, causticNormal")
            .expect("water caustic transport must use the top-side normal");
        assert!(
            normal_decl < orientation && orientation < caustic_refract,
            "camera-side normal flipping must not feed water caustic Snell transport"
        );
        assert!(
            src.contains("dot(causticNormal, Nsurface)"),
            "water caustic normal needs a top-side stability clamp"
        );
    }

    /// #3820 (REN-WD-D2-01) — the water-side caustic splat must bound its
    /// `imageAtomicAdd` against the actual bound accumulator image, not
    /// `screen.xy` (the render extent). `resize.rs` deliberately rebinds
    /// this image to the 1x1 `placeholder_caustic_sink` when the real
    /// accumulator fails to (re)create, and an out-of-range image atomic —
    /// unlike a plain store — is not covered by Vulkan's out-of-range-write
    /// discard guarantee, so a `screen.xy` bound stays wrong exactly when
    /// the fallback needs it to be right.
    #[test]
    fn water_caustic_splat_bounds_against_the_accumulator_image_not_screen_extent() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            src.contains("ivec2 causticSize = imageSize(waterCausticAccum);"),
            "water.frag's caustic-splat causticSize must be imageSize(waterCausticAccum), \
             not derived from screen.xy — an out-of-range imageAtomicAdd against the 1x1 \
             placeholder_caustic_sink fallback is not covered by Vulkan's discard-on-OOB-store \
             guarantee"
        );
        assert!(
            !src.contains("ivec2 causticSize = ivec2(screen.xy);"),
            "the old screen.xy-derived caustic bound must not be reintroduced"
        );
    }

    /// #4010 (REN-2026-09-06-D15-01) — the caustic refraction ray must
    /// refract at the SAME index as the primary refraction ray of the same
    /// surface. `WaterMaterial::ior` reaches the shader as `push.timing.w`
    /// and exists precisely to be authored away from the 1.33 clean-water
    /// default; the caustic block used to hardcode `1.0 / 1.33`, so any
    /// authored or tuned index sent the caustic pattern to a different
    /// place on the lake bed than the geometry seen through the surface.
    /// The glass-side sibling (`caustic_splat.comp`) already reads its
    /// per-draw `instances[instIdx].ior` — this is the same doctrine
    /// `86976f56` / #3912 swept the glass defaults for.
    #[test]
    fn water_caustic_refraction_uses_the_authored_ior_not_the_1_33_default() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            src.contains("float ior  = push.timing.w;"),
            "the authored WaterMaterial::ior must still reach main() as push.timing.w — \
             the caustic assertion below is only meaningful while it does"
        );
        assert!(
            src.contains("refract(-sunDir, causticNormal, 1.0 / max(ior, 1.0))"),
            "water.frag's caustic refraction must use the authored `ior`, matching the \
             primary refraction ray's `1.0 / max(ior, 1.0)` eta"
        );
        assert!(
            !src.contains("1.0 / 1.33"),
            "the hardcoded clean-water index must not come back: it silently diverges \
             from the primary refraction the moment a WATR record or a tuning pass \
             authors WaterMaterial::ior"
        );
    }

    /// REN-D8-2026-09-20-03 / #4534 — `traceWaterRay`'s header must not
    /// quantify the refraction miss term. 7996edf61 normalized the
    /// absorption ramp, so a miss shades at `fog_far` where transmission is
    /// exactly 0% and the old `exp(-2t)` shape's ~14% residue the header
    /// quoted no longer exists — any percentage there rots with the next
    /// ramp tweak. The header's miss-fallback contract sentence must stay.
    #[test]
    fn trace_water_ray_header_keeps_the_contract_without_a_stale_miss_percentage() {
        let src = include_str!("../../shaders/water.frag");
        assert!(
            !src.contains("~14%"),
            "traceWaterRay's header still quantifies the miss term as ~14% — the ramp \
             it described was normalized in 7996edf61 and now transmits 0% at fog_far; \
             delete the number rather than let it rot (#4534)"
        );
        assert!(
            src.contains("`missFallback` is the colour returned on a TLAS miss."),
            "the traceWaterRay header must keep its missFallback contract sentence"
        );
    }

    /// #3822 (REN-WD-D15-01) — the refraction half of water's alpha must
    /// stop competing with an RT refraction it already resolved. `refrHit`
    /// is hoisted out of the refraction `if` block and feeds a third,
    /// independent `refractionCoverage` term that unions with the existing
    /// `reflectedCoverage` term — mirroring the shape of the reflection-half
    /// fix `b15b0527` already landed, so the two don't diverge in style.
    #[test]
    fn water_fragment_shader_lets_resolved_refraction_fully_cover_the_surface() {
        let src = include_str!("../../shaders/water.frag");
        let refr_hit_decl = src
            .find("bool refrHit = false;")
            .expect("refrHit must be hoisted to outer scope, defaulting false, so the alpha \
                     block below can read whether RT refraction actually resolved");
        // A traced miss is as resolved as a hit (the column is shaded at
        // `fog_far`), so coverage follows whether the ray was traced.
        let traced_decl = src
            .find("bool refrTraced = false;")
            .expect("water.frag must track whether a refraction ray was traced");
        assert!(
            // #7261 — the gate also drops helper lanes, whose coverage is discarded.
            src.contains("refrTraced = waterRaysEnabled();"),
            "only a live-RT, non-TIR refraction counts as traced"
        );
        let refraction_coverage = src
            .find("float refractionCoverage = refrTraced ? 1.0 : 0.0;")
            .expect("water.frag must gate a coverage term on whether the RT refraction \
                     resolved, not just on the authored ANAM/Fresnel terms");
        assert!(traced_decl < refraction_coverage);
        assert!(
            refr_hit_decl < refraction_coverage,
            "refrHit must be declared before the alpha block reads it"
        );
        assert!(
            src.contains("clamp(max(reflectedCoverage, refractionCoverage) + foamMask * 0.1, 0.0, 1.0)"),
            "the refraction coverage term must union with reflectedCoverage (max), not add — \
             the result must stay bounded and monotonic the same way the existing reflection \
             term already is"
        );
        // The old bare declaration inside the refraction `if` block (no
        // initializer, no outer visibility) must not come back — that was
        // the shape that made `refrHit` invisible to the alpha computation.
        assert!(
            !src.contains("        bool refrHit;\n"),
            "refrHit must not be re-declared uninitialized inside the refraction if-block"
        );
    }

    /// #1129 — forward-compat trap. Every "no-op baseline" the water
    /// rasterizer / depth-stencil sets statically MUST also appear in
    /// `WATER_PIPELINE_DYNAMIC_STATES` — otherwise the static value
    /// silently wins at runtime and the comment lies.
    #[test]
    fn water_pipeline_dynamic_states_cover_documented_no_ops() {
        let states: &[vk::DynamicState] = &WATER_PIPELINE_DYNAMIC_STATES;
        // The documented no-op pairings:
        for required in [
            vk::DynamicState::CULL_MODE,
            vk::DynamicState::DEPTH_TEST_ENABLE,
            vk::DynamicState::DEPTH_WRITE_ENABLE,
            vk::DynamicState::DEPTH_COMPARE_OP,
        ] {
            assert!(
                states.contains(&required),
                "WATER_PIPELINE_DYNAMIC_STATES missing {required:?} — \
                 a static value documented as a no-op baseline is no longer \
                 overridden by the dynamic state. Either drop the static \
                 value or add the dynamic-state declaration."
            );
        }
        // VIEWPORT / SCISSOR are also required by every pipeline in the
        // main render pass.
        assert!(states.contains(&vk::DynamicState::VIEWPORT));
        assert!(states.contains(&vk::DynamicState::SCISSOR));
    }

    #[test]
    fn pack_normal_index_roundtrips() {
        for v in [0u32, 1, 42, 0xDEADBEEF, u32::MAX] {
            let packed = GpuWaterParams::pack_normal_index(v);
            assert_eq!(packed.to_bits(), v);
        }
    }

    // ── #1026 / F-WAT-05 — water-instance-index contract ──────────

    fn make_draw_command(mesh_handle: u32, is_water: bool) -> DrawCommand {
        DrawCommand {
            mesh_handle,
            texture_handle: 0,
            model_matrix: [0.0; 16],
            alpha_blend: false,
            src_blend: 6,
            dst_blend: 7,
            two_sided: false,
            no_sorter: false,
            wireframe: false,
            flat_shading: false,
            is_lod: false,
            is_decal: false,
            render_layer: byroredux_core::ecs::components::RenderLayer::Architecture,
            bone_offset: 0,
            normal_map_index: 0,
            dark_map_index: 0,
            glow_map_index: 0,
            detail_map_index: 0,
            detail_neutral: 0.5,
            gloss_map_index: 0,
            parallax_map_index: 0,
            parallax_height_scale: 0.0,
            parallax_max_passes: 0.0,
            env_map_index: 0,
            env_mask_index: 0,
            alpha_threshold: 0.0,
            alpha_test_func: 0,
            roughness: 0.5,
            metalness: 0.0,
            ior: 1.5, // #1248 — test fixture; default dielectric.
            glass_fresnel_color: [1.0; 3],
            glass_refraction_scale:
                byroredux_core::ecs::components::material::DEFAULT_GLASS_REFRACTION_SCALE,
            glass_blur_scale: byroredux_core::ecs::components::material::DEFAULT_GLASS_BLUR_SCALE,
            glass_blur_scale_factor: 1.0,
            lighting_effect_1: 0.0,
            lighting_effect_2: 0.0,
            subsurface_rolloff: 0.0,
            rimlight_power: 0.0,
            backlight_power: 0.0,
            fresnel_power: 5.0,
            grayscale_to_palette_scale: 1.0,
            subsurface: 0.0, // #1249 — Disney diffuse off in test fixture.
            sheen: 0.0,
            sheen_tint: 0.0,
            anisotropic: 0.0, // #1250
            emissive_mult: 0.0,
            emissive_color: [0.0; 3],
            specular_strength: 0.0,
            specular_color: [0.0; 3],
            diffuse_color: [1.0; 3],
            ambient_color: [1.0; 3],
            vertex_offset: 0,
            index_offset: 0,
            vertex_count: 0,
            sort_depth: 0,
            in_tlas: true,
            in_raster: true,
            avg_albedo: [0.0; 3],
            material_kind: 0,
            z_test: true,
            z_write: true,
            z_function: 3,
            terrain_tile_index: None,
            entity_id: 0,
            uv_offset: [0.0; 2],
            uv_scale: [1.0; 2],
            material_alpha: 1.0,
            skin_tint_rgba: [0.0; 4],
            hair_tint_rgb: [0.0; 3],
            multi_layer_envmap_strength: 0.0,
            eye_left_center: [0.0; 3],
            eye_cubemap_scale: 0.0,
            eye_right_center: [0.0; 3],
            multi_layer_inner_thickness: 0.0,
            multi_layer_refraction_scale: 0.0,
            multi_layer_inner_scale: [0.0; 2],
            sparkle_rgba: [0.0; 4],
            effect_falloff: [0.0; 5],
            material_id: 0,
            vertex_color_emissive: false,
            effect_shader_flags: 0,
            greyscale_lut_index: 0,
            supplemental_texture_indices: [0; 20],
            translucency_subsurface_color: [0.0; 3],
            translucency_transmissive_scale: 0.0,
            translucency_turbulence: 0.0,
            shader_color: [0.0; 3],
            shader_float: 0.0,
            is_water,
            hair_pass: Default::default(),
        }
    }

    fn water_cmd(mesh_handle: u32, instance_index: u32) -> WaterDrawCommand {
        WaterDrawCommand {
            mesh_handle,
            instance_index,
            params: GpuWaterParams {
                timing: [0.0; 4],
                flow: [0.0; 4],
                shallow: [0.0; 4],
                deep: [0.0; 4],
                scroll: [0.0; 4],
                scroll_c: [0.0; 4],
                tune: [0.0; 4],
                misc: [0.0; 4],
                tint_reflect: [0.0; 4],
                noise_indices: [u32::MAX; 4],
                detail: [0.0; 4],
                noise_falloff: [0.0; 4],
                normal_falloff: [0.0; 4],
                displacement: [0.0; 4],
                depth: [1.0; 4],
                effects: [0.0, 0.0, 1.0, 1.0],
                absorption: [0.0; 4],
                concentration: [0.0; 4],
                ripple: [0.0; 4],
                underwater: [0.0; 4],
                alpha: [0.0; 4],
                uv_offset: [0.0; 4],
                optical: [0.0; 4],
                drift_ab: [0.0; 4],
                drift_c: [0.0; 4],
            },
        }
    }

    /// Happy path: water command's `instance_index` points at the
    /// draw whose `mesh_handle` matches and whose `is_water` is set.
    /// Mirrors the post-emit, pre-upload state when no re-sort has
    /// run.
    #[test]
    fn matching_slot_passes_contract() {
        let draws = vec![
            make_draw_command(7, false),  // opaque rock
            make_draw_command(42, true),  // the water entity at idx 1
            make_draw_command(99, false), // another opaque draw
        ];
        let water = vec![water_cmd(42, 1)];
        assert!(water_commands_match_draw_slots(&water, &draws));
    }

    /// The trap: a re-sort moved the water draw to a different slot
    /// AFTER the WaterDrawCommand was emitted, so the recorded
    /// `instance_index` now points at an opaque draw with the wrong
    /// `mesh_handle` AND `is_water=false`. The predicate must reject
    /// both signals.
    #[test]
    fn resort_after_emit_breaks_contract() {
        // Original layout — water authored at idx 1.
        let original = vec![
            make_draw_command(7, false),
            make_draw_command(42, true),
            make_draw_command(99, false),
        ];
        let water = vec![water_cmd(42, 1)];
        assert!(
            water_commands_match_draw_slots(&water, &original),
            "sanity: pre-resort layout must satisfy the contract"
        );

        // Synthetic re-sort: rotate so the water draw lands at idx 0
        // and the opaque entries shift. `DrawCommand` isn't `Clone`
        // (it owns vk handle fields in production), so we rebuild
        // the rotated layout from scratch.
        let resorted = vec![
            make_draw_command(42, true),  // was at idx 1, now at idx 0
            make_draw_command(99, false), // was at idx 2, now at idx 1
            make_draw_command(7, false),  // was at idx 0, now at idx 2
        ];
        // Index 1 in `resorted` is now mesh 99, is_water=false — the
        // predicate catches it on BOTH signals (mesh mismatch AND
        // is_water=false).
        assert!(
            !water_commands_match_draw_slots(&water, &resorted),
            "predicate must reject the post-resort layout"
        );
    }

    /// `is_water == false` on the indexed slot is the strongest
    /// failure signal — even when the mesh_handle still matches
    /// (mesh-sharing case), the predicate must reject because
    /// `WaterDrawCommand` only exists for slots the water-emit
    /// flipped to `is_water=true`.
    #[test]
    fn mesh_match_but_is_water_false_fails_contract() {
        let draws = vec![
            make_draw_command(42, false), // same mesh_handle but is_water cleared
        ];
        let water = vec![water_cmd(42, 0)];
        assert!(!water_commands_match_draw_slots(&water, &draws));
    }

    /// `mesh_handle` mismatch fails even when `is_water=true` —
    /// covers the case where someone replaces the WaterPlane's
    /// MeshHandle between emit and upload (re-upload during cell
    /// transition, hypothetical mod hot-reload).
    #[test]
    fn mesh_handle_mismatch_fails_contract() {
        let draws = vec![make_draw_command(7, true)];
        let water = vec![water_cmd(42, 0)];
        assert!(!water_commands_match_draw_slots(&water, &draws));
    }

    /// Out-of-bounds `instance_index` (the vec was truncated after
    /// the emit — extreme case) is rejected rather than panicking.
    #[test]
    fn out_of_bounds_index_fails_contract() {
        let draws = vec![make_draw_command(42, true)];
        let water = vec![water_cmd(42, 5)]; // index past the end
        assert!(!water_commands_match_draw_slots(&water, &draws));
    }

    /// Empty water_commands trivially passes — no draws to validate.
    #[test]
    fn empty_water_commands_passes() {
        let draws = vec![make_draw_command(7, false)];
        assert!(water_commands_match_draw_slots(&[], &draws));
    }

    /// The SSBO compacts out a draw whose mesh is not resident, so a water
    /// plane recorded after it at `draw_commands[3]` lives in slot 2. The
    /// draw-position contract above still holds for this layout — which is
    /// exactly why it could not catch the water pass drawing with slot 3
    /// (the next draw's `GpuInstance`).
    #[test]
    fn water_slot_resolves_through_the_compacted_instance_map() {
        let draws = vec![
            make_draw_command(7, false),
            make_draw_command(8, false), // mesh not resident → no slot
            make_draw_command(9, false),
            make_draw_command(42, true),
            make_draw_command(10, false),
        ];
        let instance_map = [Some(0), None, Some(1), Some(2), Some(3)];
        let water = water_cmd(42, 3);
        assert!(water_commands_match_draw_slots(
            std::slice::from_ref(&water),
            &draws
        ));
        assert_eq!(water_instance_slot(&water, &instance_map), Some(2));
    }

    /// A water draw that received no slot (non-resident mesh, or past the
    /// `MAX_INSTANCES` cap) and an index past the map both resolve to
    /// `None` instead of borrowing a neighbour's instance.
    #[test]
    fn water_slot_is_none_without_an_instance_entry() {
        let instance_map = [Some(0), None];
        assert_eq!(water_instance_slot(&water_cmd(42, 1), &instance_map), None);
        assert_eq!(water_instance_slot(&water_cmd(42, 5), &instance_map), None);
    }
}

/// #2175 / D2-04 — the pipeline + descriptor binds are hoisted out of the
/// per-plane draw loop.
///
/// These are static source assertions because the failure mode is invisible
/// to `cargo test`: it needs a real device, a cell with water, and the
/// validation layer to observe. What *is* checkable without a device is the
/// structural property the fix rests on — `record_draw` binds nothing, and
/// the one caller binds once ahead of its loop. A future edit that pushes a
/// bind back inside the loop (or drops `bind_pass` entirely, which would
/// resurrect the #1258 unbound-descriptor-set crash) fails here.
#[cfg(test)]
mod pass_bind_hoist_tests {
    const GEOMETRY_PASS_RS: &str = include_str!("context/geometry_pass.rs");

    /// Everything before the test modules — needed so the needles below
    /// cannot match this file's own assertion strings.
    fn water_production_src() -> &'static str {
        crate::source_scan::production_text(include_str!("water.rs"))
    }

    /// Body of `record_draw`, from its signature to the closing brace at
    /// method indentation.
    fn record_draw_body() -> &'static str {
        let src = water_production_src();
        let start = src
            .find("pub unsafe fn record_draw(")
            .expect("record_draw disappeared from water.rs");
        let rest = &src[start..];
        let end = rest
            .find("\n    }")
            .expect("record_draw has no closing brace at method indentation");
        &rest[..end]
    }

    #[test]
    fn record_draw_binds_neither_pipeline_nor_descriptor_sets() {
        let body = record_draw_body();
        for needle in ["cmd_bind_pipeline", "cmd_bind_descriptor_sets"] {
            assert!(
                !body.contains(needle),
                "record_draw calls `{needle}` again — that is per-plane state \
                 the pass-level `bind_pass` already covers (#2175). If a new \
                 per-plane descriptor really is needed, bind only that set, \
                 not the pipeline and all three.",
            );
        }
        assert!(
            body.contains("cmd_draw_indexed"),
            "record_draw no longer issues a draw — the extraction above is \
             matching the wrong function",
        );
    }

    #[test]
    fn bind_pass_binds_the_pipeline_and_all_three_sets() {
        let src = water_production_src();
        let start = src.find("pub unsafe fn bind_pass(").expect(
            "bind_pass disappeared — record_draw would draw with no pipeline bound (#1258)",
        );
        let body = &src[start..];
        let end = body
            .find("\n    }")
            .expect("bind_pass has no closing brace at method indentation");
        let body = &body[..end];
        assert!(body.contains("cmd_bind_pipeline"));
        assert_eq!(
            body.matches("cmd_bind_descriptor_sets").count(),
            3,
            "bind_pass must bind all three sets (0 bindless, 1 scene, \
             2 water-caustic) — a missing rebind is the #1258 crash, since \
             water's push-constant range makes its layout incompatible with \
             the triangle pipeline's for every set",
        );
    }

    /// The bind must precede the loop, not sit inside it.
    #[test]
    fn geometry_pass_binds_once_before_the_per_plane_loop() {
        let bind = GEOMETRY_PASS_RS
            .find("water.bind_pass(")
            .expect("geometry_pass no longer calls bind_pass");
        let loop_head = GEOMETRY_PASS_RS
            .find("water_commands.iter().enumerate()")
            .expect("the per-plane water loop changed shape");
        assert!(
            bind < loop_head,
            "water.bind_pass (byte {bind}) must be hoisted above the \
             per-plane loop (byte {loop_head}) — binding inside it is the \
             regression #2175 removed",
        );
    }
}

/// #2785 (REN-D15-04) — the underwater absorption ramp, mirrored from
/// `water.frag`'s `absorbWaterColumn` so its shape can be pinned without a
/// GPU. GLSL is the source of truth; this exists to make "wiring `fog_near`
/// in does not change vanilla water" a checked claim rather than a hope.
#[cfg(test)]
mod absorption_ramp_tests {
    /// `t` as `absorbWaterColumn` computes it. Kept to the same three
    /// statements as the shader so a divergence is visible by inspection.
    fn ramp_t(hit_dist: f32, fog_near: f32, fog_far: f32) -> f32 {
        let span = (fog_far - fog_near).max(1.0);
        ((hit_dist - fog_near) / span).clamp(0.0, 1.0)
    }

    /// Transmission along the ramp, as `absorbWaterColumn` computes it from
    /// `t` and the authored depth weight × fog amount.
    fn transmission(t: f32, weight: f32) -> f32 {
        use crate::shader_constants::WATER_COLUMN_ABSORPTION_SHAPE as SHAPE;
        let optical_t = (t * weight.max(0.0)).clamp(0.0, 1.0);
        ((-SHAPE * optical_t).exp() - (-SHAPE).exp()) / (1.0 - (-SHAPE).exp())
    }

    /// The column is clear at the surface and fully the deep tint at the end
    /// of the ramp — so a refraction miss (shaded at `fog_far`) and a hit at
    /// or beyond `fog_far` produce the same colour. A zero weight is the
    /// no-absorption sentinel.
    #[test]
    fn the_column_saturates_at_the_end_of_the_ramp() {
        assert!((transmission(0.0, 1.0) - 1.0).abs() < 1e-6);
        assert!(transmission(1.0, 1.0).abs() < 1e-6, "no floor at fog_far");
        assert!(transmission(1.0, 2.0).abs() < 1e-6);
        assert!(transmission(0.5, 1.0) > 0.0 && transmission(0.5, 1.0) < 1.0);
        assert!(
            transmission(0.25, 1.0) > transmission(0.5, 1.0),
            "monotonic"
        );
        assert_eq!(transmission(1.0, 0.0), 1.0, "weight 0 absorbs nothing");
        // The pre-fix curve kept 13.5 % of the bed at any depth.
        assert!((-2.0f32).exp() > 0.13);
    }

    /// The pre-#2785 curve: `fog_near` unread, `t = hitDist / fog_far`.
    fn legacy_t(hit_dist: f32, fog_far: f32) -> f32 {
        (hit_dist / fog_far.max(1.0)).clamp(0.0, 1.0)
    }

    /// The compatibility claim that makes this change safe to ship without a
    /// capture: with `fog_near == 0` — which is what Skyrim, FNV and
    /// Oblivion author for nearly every water body — the new ramp is
    /// *identical* to the curve it replaces. Vanilla water cannot shift.
    #[test]
    fn a_zero_near_plane_reproduces_the_legacy_curve_exactly() {
        // fog_far values taken from real records: MarkarthWater 110,
        // BlackreachWater 290, NVMurkyWater2 94, Vault101eWaterType 1.
        for fog_far in [1.0f32, 94.0, 110.0, 290.0, 4710.0] {
            for hit in [0.0f32, 0.5, 7.0, 50.0, 110.0, 1000.0, 1.0e5] {
                assert_eq!(
                    ramp_t(hit, 0.0, fog_far),
                    legacy_t(hit, fog_far),
                    "fog_near=0 must be a no-op (fog_far={fog_far}, hit={hit})"
                );
            }
        }
    }

    /// And it does something for the records that DO author a near plane:
    /// clear water out to `fog_near`, then the same ramp compressed into
    /// the remaining span. `HorseTroughWater01` (220/4710) is the strongest
    /// vanilla case.
    #[test]
    fn an_authored_near_plane_keeps_the_column_clear_until_it() {
        let (near, far) = (220.0f32, 4710.0);
        assert_eq!(ramp_t(0.0, near, far), 0.0);
        assert_eq!(ramp_t(near, near, far), 0.0, "clear right up to fog_near");
        assert!(
            ramp_t(near + 1.0, near, far) > 0.0,
            "and absorbing immediately past it"
        );
        assert_eq!(ramp_t(far, near, far), 1.0, "fully deep by fog_far");
        // The legacy curve was already 4.7% absorbed at the near plane and
        // reached only 1.0 at fog_far by coincidence of the same clamp.
        assert!(
            legacy_t(near, far) > 0.0,
            "premise: the old curve did not honour the near plane"
        );
    }

    /// The Rust mirrors above are only worth anything if they still
    /// describe the GLSL. Pin the two expressions they model, and #2784's
    /// sibling guard in the same file: the caustic splat must reject on the
    /// INTEGER pixel against the image size — the way `caustic_splat.comp`
    /// does — rather than on `lessThanEqual(uv01, vec2(1.0))`, which admits
    /// `uv01 == 1.0` and writes one texel past the edge.
    #[test]
    fn the_shader_still_computes_what_these_tests_model() {
        let src = include_str!("../../shaders/water.frag");

        // #2782 — storage-image deposits must happen only after the depth
        // test accepts the water fragment.
        assert!(
            src.contains("layout(early_fragment_tests) in;"),
            "water.frag must request early fragment tests before its storage-image writes"
        );

        // Keep the checked-in SPIR-V in lockstep with the source declaration.
        // A source-only guard can pass while an old artifact is still loaded
        // by `include_bytes!`; that would re-open the overdraw/caustic race on
        // devices that execute the stale module.  OpExecutionMode is opcode
        // 16 and EarlyFragmentTests is execution-mode literal 9.
        let spirv = include_bytes!("../../shaders/water.frag.spv");
        assert_eq!(spirv.len() % 4, 0, "water.frag.spv must be word aligned");
        let words: Vec<u32> = spirv
            .as_chunks::<4>().0.iter()
            .map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
            .collect();
        assert_eq!(
            words.first().copied(),
            Some(0x0723_0203),
            "invalid SPIR-V magic"
        );
        let mut has_early_tests = false;
        let mut cursor = 5; // SPIR-V header is five words.
        while cursor < words.len() {
            let instruction = words[cursor];
            let word_count = (instruction >> 16) as usize;
            let opcode = instruction & 0xffff;
            if word_count == 3 && opcode == 16 && words.get(cursor + 2).copied() == Some(9) {
                has_early_tests = true;
                break;
            }
            if word_count == 0 {
                break;
            }
            cursor = cursor.saturating_add(word_count);
        }
        assert!(
            has_early_tests,
            "water.frag.spv must encode EarlyFragmentTests (regenerate it with glslangValidator)"
        );

        // #2789 — both caustic writers use one normalized spatial
        // footprint; water must not regress to a single-pixel atomic.
        assert!(
            src.contains("#include \"include/caustic_kernel.glsl\"")
                && src.contains("causticGauss5Weight(kx, ky)"),
            "water caustics must use the shared 5x5 Gaussian footprint"
        );

        // FO3/FNV noise maps are offsets on +Z, not unit normals; the
        // encoding rides `optical.y` and every textured layer honours it.
        assert!(
            src.contains("bool offsetNoise = push.optical.y > 0.5;")
                && src.contains("if (offsetNoise) {\n        n.z += 1.0;\n    }")
                // nA + nB call sites, plus the two phase samples inside
                // `sampleFlowAdvectedNormal` (#4930) that every layer —
                // nC included — routes through.
                && src.matches(", offsetNoise);").count() == 4
                && src.matches("drift, scale, ampScale, offsetNoise);").count() == 2,
            "water.frag must decode WaterNormalEncoding::OffsetNoise on every normal layer"
        );

        // The saturating transmission `transmission()` mirrors.
        assert!(
            src.contains(
                "float opticalT = clamp(t * max(push.depth.y * fogAmount, 0.0), 0.0, 1.0);"
            ) && src.contains("float absorption = (exp(-WATER_COLUMN_ABSORPTION_SHAPE * opticalT)"),
            "absorbWaterColumn no longer computes the saturating transmission \
             these tests mirror"
        );

        // #2785 — the ramp, not `hitDist / fog_far`.
        assert!(
            src.contains("float span = max(fogFar - fogNear, 1.0);")
                && src.contains("float t = clamp((hitDist - fogNear) / span, 0.0, 1.0);"),
            "absorbWaterColumn no longer computes the fog_near..fog_far ramp \
             these tests mirror"
        );
        assert!(
            src.contains(": push.shallow.a;")
                && src.contains("cameraUnderwater && hasUnderwaterRamp"),
            "fog_near must feed the above-water ramp while the underwater \
             variant may select its own authored near plane"
        );
        assert!(
            src.contains("vec3 authoredCoefficients = max(push.absorption.rgb, vec3(0.0));")
                && src.contains("float concentrationDensity = clamp(")
                && src.contains("clamp(push.concentration.a, 0.0, 1.0) * 0.25")
                && src.contains("float oceanScatter = 1.0 + clamp(push.concentration.a")
                && src.contains("-hitDist * authoredCoefficients * (1.0 + concentrationDensity)"),
            "Starfield extinction coefficients and canonical concentrations must feed the Beer-Lambert and scattering paths (#4285: the per-unit normalization lives at the WATAL boundary, not in the shader)"
        );
        assert!(
            src.contains("float surfaceRoughness = clamp(push.noise_falloff.z, 0.0, 1.0)")
                && src.contains("push.noise_falloff.w / (push.noise_falloff.w + 100.0)")
                && src.contains("reflColor = mix(reflColor, reflectionMiss, surfaceRoughness * surfaceRoughness)"),
            "authored water reflection-width controls must soften geometry-hit reflections"
        );
        assert!(
            src.contains("float h4 = valueNoise")
                && src.contains("float h5 = valueNoise")
                && src.contains("h5 * 0.04"),
            "procedural legacy water must retain the full six-octave chop fallback"
        );
        assert!(
            src.contains("if (push.ripple.z > 0.0)")
                && src.contains("distanceToCenter - radius")
                && src.contains("radial * ring * 0.28"),
            "water.frag must consume transient RippleEvent data as a bounded normal ring"
        );

        // WATAL Phase 1 — the last push-constant slot carries Bethesda's
        // authored sun-glint exponent and visibly contributes to the HDR
        // surface. The shadow result is shared with the caustic path so the
        // new highlight does not double water's per-fragment shadow query.
        assert!(
            src.contains("push.effects.y > 0.0 ? push.effects.y : push.misc.w")
                && src.contains("push.effects.w")
                && src.contains("surfaceColor += vec3(sunSpecular);"),
            "water.frag must consume authored local and sun specular controls"
        );
        assert!(
            src.contains("push.effects.x / 10.0") && src.contains("refractionNormalWeight"),
            "water.frag must apply the authored refraction magnitude to the ray normal"
        );
        assert_eq!(
            src.matches("vec3 sunTransmission = traceShadowTransmittance(")
                .count(),
            1,
            "surface glint and caustics must share one sun-visibility query"
        );

        // #2784 — the caustic splat bound.
        assert!(
            src.contains("&& all(lessThan(pixel, causticSize))"),
            "the caustic splat must reject the upper edge on the integer \
             pixel (mirrors caustic_splat.comp's `greaterThanEqual(pixel, size)`)"
        );
        // The active-code form, not the bare call: the shader comment
        // quotes the retired guard while explaining what replaced it, and a
        // looser needle would match that prose and fail a correct file.
        assert!(
            !src.contains("&& all(lessThanEqual(uv01, vec2(1.0)))"),
            "the inclusive float guard is the #2784 off-by-one: uv01 == 1.0 \
             maps to pixel == screen, one past the last texel"
        );
    }

    /// Degenerate spans cannot divide by zero or invert. The ESM parser
    /// clamps `fog_far >= fog_near + 1`, but a hand-built `GpuWaterParams` (the
    /// Cornell harness, a test fixture) is not bound by that.
    #[test]
    fn a_degenerate_span_stays_finite_and_clamped() {
        for (near, far) in [(100.0f32, 100.0f32), (100.0, 0.0), (0.0, 0.0)] {
            for hit in [0.0f32, 1.0, 1000.0] {
                let t = ramp_t(hit, near, far);
                assert!(t.is_finite(), "t must stay finite for {near}/{far}");
                assert!((0.0..=1.0).contains(&t), "t must stay in 0..=1");
            }
        }
    }
}

/// #3604 — the module doc and `create_water_pipeline`'s blend table must
/// agree about which color attachments water writes.
///
/// The doc said "attachments 1..6 (… reservoir) are masked off", i.e. that
/// water writes no FSR mask — the opposite of the transparency-and-
/// composition contract the builder implements, and it named a slot removed
/// under #1583. Extending the file's existing `include_str!` scan convention
/// so the pair cannot drift apart again silently.
#[cfg(test)]
mod attachment_doc_pin_tests {
    const WATER_RS: &str = include_str!("water.rs");
    const WATER_FRAG: &str = include_str!("../../shaders/water.frag");

    /// The 8-entry array literal `create_water_pipeline` hands to
    /// `PipelineColorBlendStateCreateInfo`, with whitespace collapsed.
    fn blend_table() -> String {
        let start = WATER_RS
            .find("let attachments = [")
            .expect("create_water_pipeline's blend table");
        let rest = &WATER_RS[start..];
        let end = rest.find("];").expect("blend table terminator") + 2;
        rest[..end].split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The `//!` block at the top of the file.
    fn module_doc() -> String {
        WATER_RS
            .lines()
            .take_while(|line| line.starts_with("//!") || line.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The eight blend-state identifiers, in attachment order, parsed out of
    /// the array literal `blend_table` returns.
    fn blend_states() -> Vec<String> {
        let table = blend_table();
        let inner = table
            .split_once('[')
            .and_then(|(_, rest)| rest.rsplit_once(']'))
            .expect("the blend table must still be an array literal")
            .0;
        let states: Vec<String> = inner
            .split(',')
            .map(|entry| entry.trim().to_string())
            .filter(|entry| !entry.is_empty())
            .collect();
        assert_eq!(
            states.len(),
            8,
            "the main render pass has eight color attachments; the blend \
             table must carry exactly one entry per attachment (#647 / RP-1)",
        );
        states
    }

    #[test]
    fn module_doc_matches_the_blend_table() {
        let table = blend_table();
        assert_eq!(
            table,
            "let attachments = [ hdr_blend, masked_off, masked_off, masked_off, \
             auxiliary_blend, masked_off, fsr_mask_max, fsr_mask_max, ];",
            "the water blend table changed — update the module doc's \
             attachment list in the same edit (#3604, #3821, #3977)",
        );

        let doc = module_doc();
        assert!(
            doc.contains("1..=3"),
            "the module doc must name the write-masked range as 1..=3, \
             matching the three `masked_off` entries in the blend table \
             (#3821 / REN-WD-D8-01 narrowed this from 1..=5 when \
             attachments 4/5 became coverage-blended)",
        );
        assert!(
            !doc.contains("1..=5") && !doc.contains("1..6"),
            "the module doc still claims attachments 1..=5 (or 1..6) are \
             masked off — the table masks only 1..=3, coverage-blends 4/5, \
             and WRITES 6 and 7 (#3821)",
        );
        assert!(
            doc.contains("coverage-blended") || doc.contains("auxiliary_blend"),
            "the module doc must state that attachments 4 and 5 are \
             coverage-blended, not masked off (#3821 / REN-WD-D8-01)",
        );
        assert!(
            !doc.contains("reservoir"),
            "the module doc still names the reservoir attachment, removed \
             under #1583 (#3604)",
        );
        assert!(
            doc.contains("FSR"),
            "the module doc must state that attachments 6 and 7 (the FSR \
             masks) are written, not masked off (#3604)",
        );
    }

    /// #3977 (REN-2026-09-06-D11-01) — the limb `module_doc_matches_the_blend_table`
    /// structurally cannot have: it pins the Rust-side table against the Rust-side
    /// prose, so #3821 could enable a live RGBA blend on attachments 4 and 5
    /// without adding either fragment output and still pass. Per the Vulkan
    /// fragment-output-interface rules a colour attachment enabled for writing
    /// that the fragment shader's interface does not include receives UNDEFINED
    /// values — and with `blend_enable`, the undefined source colour *and* source
    /// alpha both feed the blend equation, so the destination is destroyed by an
    /// undefined amount rather than attenuated. A zero write mask is what makes a
    /// non-declared attachment safe, which is exactly why the pre-#3821 shape was
    /// correct. This limb holds the two sides to each other in both directions.
    #[test]
    fn every_non_masked_attachment_has_a_matching_water_frag_output() {
        for (index, state) in blend_states().iter().enumerate() {
            let declared = WATER_FRAG.contains(&format!("layout(location = {index}) out "));
            if state == "masked_off" {
                assert!(
                    !declared,
                    "water.frag declares an output at location {index} but the blend \
                     table masks that attachment off — either drop the declaration or \
                     give the attachment a real blend state (#3977)",
                );
            } else {
                assert!(
                    declared,
                    "the blend table enables writes on attachment {index} (`{state}`) but \
                     water.frag declares no `layout(location = {index}) out` — an enabled \
                     attachment the fragment interface omits takes UNDEFINED values, and \
                     with blending on both its colour and its alpha feed the blend \
                     equation and destroy the destination (#3977 / REN-2026-09-06-D11-01)",
                );
            }
        }
    }

    /// The alpha lane of attachment 4 is the whole point of the coverage blend
    /// (`auxiliary_blend_attachment` uses SRC_ALPHA / ONE_MINUS_SRC_ALPHA), so
    /// `water.frag` must actually put water's blend coverage there rather than
    /// leaving the seeded zero — a zero alpha makes the blend a no-op and
    /// re-opens #3821. See #3977.
    #[test]
    fn water_frag_writes_coverage_into_the_raw_indirect_alpha_lane() {
        assert!(
            WATER_FRAG.contains("outRawIndirect = vec4(0.0);"),
            "outRawIndirect must be seeded at the top of main() alongside the FSR \
             masks so the attachment is never left undefined (#3977)",
        );
        assert!(
            WATER_FRAG.contains("outRawIndirect.a = alpha;"),
            "outRawIndirect's alpha lane must carry water's resolved blend coverage \
             — that alpha IS the SRC_ALPHA the coverage blend attenuates the \
             receiver's demodulated GI by (#3977 / #3821)",
        );
    }
}

/// REN-D4-2026-09-20-01 / #4510 — the compiled water push-constant block
/// must stay inside the pipeline layout's declared `WaterPush` range.
///
/// Both stages used to declare `uint waterIndex; uvec3 _reserved;`: under
/// std430 the uvec3 aligns to 16, so the block spanned [0, 28] against the
/// 16 B `VkPushConstantRange` — two VUID-layout-10069 validation errors at
/// every pipeline creation, tolerated only because `_reserved` was never
/// read. A Rust-side `size_of` assert cannot see the GLSL side, so this
/// reflects the committed `.spv` binaries directly (the same rspirv
/// `uniform_block_size_by_name` guard the #1447/#1493/#2464 UBO pins use)
/// and holds each stage's block against `size_of::<WaterPush>()`.
#[cfg(test)]
mod push_constant_block_tests {
    use super::super::reflect::uniform_block_size_by_name;
    use super::{WATER_FRAG_SPV, WATER_VERT_SPV, WaterPush};

    /// The shader blocks must fit the single VERTEX|FRAGMENT range
    /// `WaterPipeline::new` declares. `uniform_block_size_by_name` reports
    /// the block's span rounded up to 16 B — never smaller than the true
    /// std430 extent — so a result within the 16 B range guarantees the raw
    /// extent is too, while the pre-fix 28 B block reports 32 B and fails.
    #[test]
    fn water_push_constant_blocks_stay_inside_the_declared_16_byte_range() {
        let declared = std::mem::size_of::<WaterPush>() as u32;
        for (name, spv) in [("water.vert", WATER_VERT_SPV), ("water.frag", WATER_FRAG_SPV)] {
            let size = uniform_block_size_by_name(spv, "WaterDrawPush")
                .unwrap_or_else(|e| panic!("{name}: reflect WaterDrawPush failed: {e}"))
                .unwrap_or_else(|| {
                    panic!("{name}: declares no WaterDrawPush push-constant block")
                });
            assert!(
                size <= declared,
                "{name}.spv's WaterDrawPush block spans {size} B but the pipeline \
                 layout declares only {declared} B — VUID-layout-10069 fires on every \
                 pipeline creation. The GLSL block must stay at the bare waterIndex \
                 selector; grow the Rust WaterPush range (and both stages together) \
                 if a new word is genuinely needed. Recompile with glslangValidator -V \
                 {name} -o {name}.spv after any GLSL edit. See #4510."
            );
        }
    }
}

/// #4543 — the reflection intensity contract of `water.frag`.
///
/// The pre-#4543 shader serially multiplied FOUR authored scalars into the
/// reflected ray colour (reflection tint × the "Reflections" depth weight ×
/// Reflection Magnitude × Reflectivity Amount) before the Fresnel mix ran,
/// capping Skyrim's `RiverWaterFlowNE` mirror at ~1% of sky radiance. #4543
/// kept Reflection Magnitude as the intensity and Reflectivity as a Fresnel
/// scale, which still left that mirror at ~3% of the sky face-on. The
/// Creation Kit WaterType page defines both differently, and the contract
/// now follows it: Reflection Magnitude (DNAM[196]) is the normal-distortion
/// weight of the reflection ray; Reflectivity Amount (DNAM[20]) blends the
/// solid Reflection Color with the rendered reflection; the surface mix is
/// Fresnel alone. The "Reflections" depth weight (DNAM[208]) still gates the
/// geometry-hit arm (its semantics are undocumented). SPIR-V reflection
/// cannot see arithmetic, so this pins the GLSL source shape the same way
/// `mesh.rs` / `buffer.rs` pin their hot paths.
#[cfg(test)]
mod reflection_intensity_contract_tests {
    const WATER_FRAG_SRC: &str = include_str!("../../shaders/water.frag");

    /// #4929 — the Rapids third normal layer scrolls at the authored
    /// CPU-baked rate; the former arm read the current's BU/s directly as
    /// UV/s (44× the translate's intent), strobing the whitewater.
    #[test]
    fn rapids_third_layer_uses_the_authored_scroll_rate() {
        assert!(
            WATER_FRAG_SRC.contains("vec2 thirdDrift = push.drift_c.xy;"),
            "water.frag re-derived the Rapids third-layer scroll from the \
             raw flow speed (#4929 relapse) — the translate boundary owns \
             the flow-biased rate; the shader must consume it"
        );
        assert!(
            !WATER_FRAG_SRC.contains("push.flow.w * 2.0"),
            "water.frag re-introduced a BU/s-as-UV/s scroll arm (#4929) — \
             flow.w is world units per second, not UV per second"
        );
    }

    /// Reflection Magnitude (Skyrim DNAM[196]) is the reflection's
    /// normal-distortion weight per the Creation Kit WaterType page ("0%
    /// perfectly still reflections ... 100% the full effect of
    /// distortion"), the sibling of Refraction Magnitude — never a
    /// multiplier on the reflected colour.
    #[test]
    fn reflection_magnitude_bends_the_ray_and_never_scales_its_colour() {
        assert!(
            WATER_FRAG_SRC.contains(
                "float reflectionNormalWeight = clamp(push.effects.z, 0.0, 1.0);"
            ) && WATER_FRAG_SRC.contains("vec3 R = reflect(-V, reflectionNormal);"),
            "water.frag no longer bends the reflection ray by Reflection \
             Magnitude — the authored control is a distortion weight"
        );
        assert!(
            !WATER_FRAG_SRC.contains("reflColor *= max(push.effects.z"),
            "water.frag multiplies the reflected colour by Reflection \
             Magnitude again — the #4543 brightness reading the CK page \
             contradicts (RiverWaterFlowNE's 0.42 dimmed its mirror 58%)"
        );
    }

    /// Reflection Color is a solid fill blended with the rendered
    /// reflection by Reflectivity Amount (CK WaterType page); it is not a
    /// filter on geometry hits, and Reflectivity does not scale Fresnel.
    /// The "Reflections" depth weight still gates the geometry-hit arm.
    #[test]
    fn reflectivity_blends_the_reflection_colour_with_the_rendered_mirror() {
        let blend = "reflColor = mix(push.tint_reflect.rgb, reflColor, \
                     clamp(push.tint_reflect.w, 0.0, 1.0));";
        assert_eq!(
            WATER_FRAG_SRC.matches(blend).count(),
            1,
            "water.frag lost the Reflectivity colour/rendered blend"
        );
        assert!(
            !WATER_FRAG_SRC.contains("reflColor *= push.tint_reflect.rgb;"),
            "water.frag filters the reflection by Reflection Color again — \
             the colour is the fill Reflectivity blends in, not a tint"
        );
        assert!(
            !WATER_FRAG_SRC.contains("fresnel * clamp(push.tint_reflect.w"),
            "water.frag scales the Fresnel share by Reflectivity again — \
             Reflectivity already chose what the mirror shows"
        );
        assert!(
            WATER_FRAG_SRC.contains("float reflMix = tirReflection ? 1.0 : fresnel;"),
            "water.frag lost the Fresnel-only surface mix or its TIR \
             full-energy flag"
        );
        let hit_arm = WATER_FRAG_SRC
            .find("if (reflHit) {")
            .expect("water.frag lost its reflHit arm");
        let depth = WATER_FRAG_SRC
            .find("reflColor *= max(push.depth.x, 0.0);")
            .expect("water.frag lost the Reflections depth-weight gate");
        let blend_at = WATER_FRAG_SRC.find(blend).expect("guarded above");
        assert!(
            hit_arm < depth && depth < blend_at,
            "the Reflections depth weight must gate the geometry-hit arm, \
             before the Reflectivity blend"
        );
    }

    /// The river's bed-aware current varies per fragment, so it must advect
    /// through the bounded dual-phase offsets (#4930's flow-map scheme), never
    /// by rewriting the scroll vectors that ride the unbounded `scroll * time`
    /// term — that sheared the UVs by `Δscroll × uptime` into long zigzag
    /// streaks folding at every bed-field triangle edge (Riverwood bridge).
    #[test]
    fn river_bed_current_advects_through_bounded_phases() {
        for forbidden in [
            "normalScrollA = turn * normalScrollA;",
            "normalScrollA *= depthSpeed;",
            "normalScrollB *= depthSpeed;",
            "normalScrollC *= depthSpeed;",
        ] {
            assert!(
                !WATER_FRAG_SRC.contains(forbidden),
                "water.frag puts the per-fragment river current back on the \
                 unbounded scroll term: `{forbidden}`"
            );
        }
        for layer in ["A", "B", "C"] {
            for phase in ["0", "1"] {
                let offset = format!("flowOffset{phase} + riverAdvect{layer} * advectTime{phase}");
                assert!(
                    WATER_FRAG_SRC.contains(&offset),
                    "water.frag no longer advects river layer {layer} through phase {phase}"
                );
            }
        }
    }

    /// The `water_refl` oracle keeps a dead mirror measurable from a
    /// capture (`water_term` exposes only refraction/foam/coverage).
    #[test]
    fn water_refl_oracle_stays_wired() {
        assert!(
            WATER_FRAG_SRC.contains("RENDER_DEBUG_WATER_REFL"),
            "water.frag lost the RENDER_DEBUG_WATER_REFL oracle — the \
             reflection term needs its own measurable view (#4543 gate)"
        );
    }

    /// #4545 — every caustic deposit must pass the camera-visibility gate.
    ///
    /// The deposit lands at the floor hit's SCREEN projection, so without
    /// an occlusion test any surface between the camera and the riverbed
    /// (the Riverwood bridge's deck and beams) inherits the bed's caustic
    /// net. The gate is one terminate-on-first-hit ray from the hit back
    /// toward the camera; this pins that the deposit loop stays inside the
    /// `!causticOccluded` arm and that the gate actually traces.
    #[test]
    fn caustic_deposits_are_gated_on_camera_visibility() {
        let gate = WATER_FRAG_SRC
            .find("bool causticOccluded")
            .expect("water.frag lost the #4545 caustic occlusion gate");
        let deposit = WATER_FRAG_SRC
            .find("imageAtomicAdd(waterCausticAccum")
            .expect("water.frag lost its caustic deposit");
        let gate_close = WATER_FRAG_SRC[gate..]
            .find("} // !causticOccluded (#4545)")
            .map(|offset| gate + offset)
            .expect("water.frag lost the closing brace of the occlusion arm");
        assert!(
            gate < deposit && deposit < gate_close,
            "water.frag deposits caustics outside the camera-visibility \
             arm (#4545 relapse) — occluded riverbed hits must not write \
             the accumulator"
        );
        assert!(
            WATER_FRAG_SRC.contains("gl_RayFlagsTerminateOnFirstHitEXT"),
            "the #4545 occlusion query must stay a terminate-on-first-hit \
             boolean ray, not a full closest-hit trace"
        );
    }
}
