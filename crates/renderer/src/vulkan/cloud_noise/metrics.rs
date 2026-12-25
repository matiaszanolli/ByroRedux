//! Cloud Styles PRD §8 (#7939): the deck's own numbers, measured on a headless
//! device with the shipping shaders, the shipping noise volumes and the
//! shipping `SkyDome` layout.
//!
//! * **Opaque and cloudy fraction** — `cloud_shadow.comp` with the sun at the
//!   zenith, so each texel is one vertical column; the bake's uniform overcast
//!   term is divided back out to leave the deck alone.
//! * **Direct sun** — the same bake with the sun 60° up, averaged as it is.
//! * **Edge width** — `view_alpha.comp`: pixels between nearly clear and nearly
//!   opaque along each row and column of a 1280x720 view.
//!
//! * **Motion** (CLD-MOT-002) — two views of one sky a few seconds of noise
//!   rise apart, drift stopped: how far fine detail and coarse bodies each
//!   decorrelate. See [`motion_table`].
//!
//! * **Consistency** (CLD-PERF-003) — the view march straight up against the
//!   shadow bake over the same columns, with one cloud-state lane changed in the
//!   bake only as a control. See [`consistency_table`].
//!
//! * **Section** (#7940) — the deck's density on plan views and vertical sections,
//!   to see how a type's clouds stand and how steeply their edges rise, with
//!   controls compiled from patched includes. See [`section_table`].
//!
//! * **Cost** (#7940) — the march and the bake timed on the GPU with the opening
//!   a sheet had before the fix and as shipped, alternating in one command
//!   buffer, with a same-shader pair for the noise floor. See [`cost_table`].
//!
//! * **Shading** (#7940) — the colour the march gives a view of a sheet, how much structure
//!   it holds at three scales, and the same with one part of the shading taken away or the
//!   shading fix taken out, which its gates hold to. See [`shade_table`].
//!
//! * **Repeat** (CLD-SHAPE-009, #7940) — how far apart the deck's density at one altitude
//!   correlates with itself, for the sheet types and a cumulus. See [`repeat_table`].
//!
//! Run:
//! `cargo test -p byroredux-renderer --lib cloud_deck_metrics -- --ignored --nocapture`
//! `cargo test -p byroredux-renderer --lib cloud_deck_motion -- --ignored --nocapture`
//! `cargo test -p byroredux-renderer --lib cloud_deck_consistency -- --ignored --nocapture`
//! `CLOUD_SECTION_DIR=<folder> cargo test -p byroredux-renderer --lib cloud_deck_section -- --ignored --nocapture`
//! `cargo test -p byroredux-renderer --lib cloud_deck_cost -- --ignored --nocapture`
//! `CLOUD_SECTION_DIR=<folder> cargo test -p byroredux-renderer --lib cloud_deck_shade -- --ignored --nocapture`
//! `cargo test -p byroredux-renderer --lib cloud_deck_repeat -- --ignored --nocapture`

use super::CloudNoiseVolumes;
use crate::shader_constants::{
    CLOUD_LAYER_BOTTOM, CLOUD_LAYER_TOP, CLOUD_OVERCAST_ONSET, CLOUD_OVERCAST_OPTICAL_DEPTH, CLOUD_SHADOW_EDGE_FADE,
    CLOUD_SHADOW_MAP_EXTENT, CLOUD_SHADOW_MAP_SIZE, CLOUD_STRATIFORM_FULL, CLOUD_STRATIFORM_START, WORKGROUP_X, WORKGROUP_Y,
};
use crate::vulkan::allocator::SharedAllocator;
use crate::vulkan::buffer::GpuBuffer;
use crate::vulkan::descriptors::{
    color_subresource_single_mip, compute_binding, image_barrier_undef_to_general, memory_barrier,
    sampled_image_info, storage_image_info, whole_buffer, write_combined_image_sampler,
    write_storage_buffer, write_storage_image, write_uniform_buffer,
};
use crate::vulkan::image::{GpuImage, GpuImageDesc};
use crate::vulkan::sky_cube::SkyCubeParams;
use super::generate::cloud_column_threshold;
use anyhow::{Result, ensure};
use ash::vk;

const CLEAR: f32 = 0.1;
const OPAQUE: f32 = 0.9;
/// CLD-WX-003: how far a type 0 deck's opaque share may stand from its coverage, and how far its rise
/// from one coverage to the next may stand from the coverage's own.
const OPAQUE_SLACK: f64 = 0.1;
const VIEW: [u32; 2] = [1280, 720];
const HORIZONTAL_FOV_DEG: f32 = 75.0;
/// High enough that no pixel falls in the march's horizon fade.
const PITCH_DEG: f32 = 35.0;
const AZIMUTHS_DEG: [f32; 4] = [0.0, 90.0, 180.0, 270.0];
/// Camera positions in the cloud field, metres.
const ORIGINS: [[f32; 2]; 4] = [
    [0.0, 0.0],
    [13_700.0, 5_100.0],
    [31_200.0, 22_800.0],
    [44_900.0, 37_300.0],
];

/// A sky as `env_translate` packs it today: name, coverage
/// (`fog_coverage_from_weather`), rain, snow, thunder.
const CASES: [(&str, f32, f32, f32, f32); 6] = [
    ("pleasant", 0.40, 0.0, 0.0, 0.0),
    ("unclassified", 0.55, 0.0, 0.0, 0.0),
    ("cloudy", 0.70, 0.0, 0.0, 0.0),
    ("snow", 0.80, 0.0, 1.0, 0.0),
    ("rain", 0.86, 1.0, 0.0, 0.0),
    ("thunder", 0.86, 1.0, 0.0, 0.5),
];

/// The type axis at two coverages, to measure the axis as its own input
/// (CLD-SHAPE-005): coverage, then the types drawn. The pleasant and cloudy
/// weathers' coverages, with no precipitation, so only the type differs.
/// The coverages run past the two weathers' own, to read the opaque fraction of a sheet across
/// coverage (CLD-WX-003).
const TYPE_SWEEP: [(f32, [f32; 3]); 11] = [
    (0.20, [0.0, 0.5, 1.0]),
    (0.40, [0.0, 0.5, 1.0]),
    (0.55, [0.0, 0.5, 1.0]),
    (0.70, [0.0, 0.5, 1.0]),
    (0.75, [0.0, 0.5, 1.0]),
    (0.80, [0.0, 0.5, 1.0]),
    (0.86, [0.0, 0.5, 1.0]),
    (0.90, [0.0, 0.5, 1.0]),
    (0.95, [0.0, 0.5, 1.0]),
    (0.98, [0.0, 0.5, 1.0]),
    (1.00, [0.0, 0.5, 1.0]),
];

/// The cloud type `env_translate::cloud_type_from_weather` chooses for a sky:
/// 1 minus the storm amount the deck used to derive in the shader. The harness
/// measures the sky as the application packs it, and the renderer no longer
/// derives the type itself.
fn cloud_type(coverage: f32, rain: f32, snow: f32, thunder: f32) -> f32 {
    let t = ((coverage.clamp(0.0, 1.0) - CLOUD_STRATIFORM_START)
        / (CLOUD_STRATIFORM_FULL - CLOUD_STRATIFORM_START))
        .clamp(0.0, 1.0);
    let stratiform = t * t * (3.0 - 2.0 * t);
    1.0 - rain.max(snow).max(thunder).max(stratiform).clamp(0.0, 1.0)
}

fn dome(
    coverage: f32,
    rain: f32,
    snow: f32,
    thunder: f32,
    cloud_type: f32,
    origin: [f32; 2],
    sun_up: f32,
) -> SkyCubeParams {
    let elevation = sun_up.to_radians();
    SkyCubeParams {
        sun_dir: [elevation.cos(), elevation.sin(), 0.0, 1.0],
        // Opaque authored layers: the march scales its opacity by their alpha.
        cloud_tint_0: [1.0; 4],
        cloud_tint_1: [1.0; 4],
        cloud_tint_2: [1.0; 4],
        cloud_tint_3: [1.0; 4],
        weather_params: [rain, snow, thunder, 0.0],
        weather_wind: [1.0, 0.0, 0.0, 0.0],
        weather_aurora: [0.0, 0.0, coverage, cloud_column_threshold(coverage)],
        sun_illuminance: [1.0, 1.0, 1.0, 0.0],
        cloud_origin: [origin[0], 0.0, origin[1], 0.0],
        cloud_state: [cloud_type, 0.0, 0.0, 0.0],
        ..Default::default()
    }
}

/// The passes a table may dispatch. `view_even` is `view` compiled with the
/// edge erosion rising at the body's rate instead of three times it: the
/// control that separates what the 3x does from what fine scales do anyway.
struct Passes {
    shadow: Pass,
    view: Pass,
    view_even: Pass,
    /// `view` with the height fraction measured up from the flat plane, as the shadow bake does,
    /// instead of by radial altitude: the control that says how much of the bake's gap at a low
    /// sun is that convention.
    view_flat: Pass,
    /// `shadow` compiled with eighty samples a column instead of `CLOUD_SHADOW_STEPS`: the control
    /// that says how much of the bake's gap at a low sun is its sampling.
    shadow_fine: Pass,
    /// The deck read on a plane, once for each of [`PROBES`].
    probes: Vec<Probe>,
    costs: Costs,
    /// The view of the colour the march gives, once for each of [`SHADES`].
    shades: Vec<Pass>,
}

/// What [`cost_table`] times besides `Passes::shadow`: the march as the engine pays it, and the
/// bake, each as shipped (`march`, `shadow`), as before the #7940 opening fix, as before its shading
/// fix, as before its coverage cliff fix, and as shipped again, for the noise floor.
struct Costs {
    march: Pass,
    march_before: Pass,
    march_null: Pass,
    bake_before: Pass,
    bake_null: Pass,
    /// The march and the bake with the sheet's sky light as it was before the shading fix.
    march_unshaded: Pass,
    bake_unshaded: Pass,
    /// The march and the bake with the sheet's opening as it was before the coverage cliff fix.
    march_blended: Pass,
    bake_blended: Pass,
}

/// The deck's density and its parts on a plan view and on a vertical section
/// (`section.comp`), built from the shipping includes or from a control's patches.
struct Probe {
    name: &'static str,
    plan: Pass,
    section: Pass,
}

/// The opening a sheet had before #7940: the steep column coverage read through a break of 1.7.
const BEFORE_THE_FIX: Patch = (
    "clouds.glsl",
    SHIPPED_OPENING,
    "        float gap = (1.0 - coverage) * 1.7;",
);

/// The opening a sheet has as shipped: the weather map's excess over the host's threshold.
const SHIPPED_OPENING: &str = "        float gap = CLOUD_SHEET_OPENING - CLOUD_SHEET_OPENING_SLOPE * column.excess;";

/// The opening a sheet had before the coverage cliff was fixed (#7940): the weather map's, blended
/// toward the steep column coverage by the stratiform share, a function of coverage. At full share
/// the deck was whole, and the share is full from coverage 0.80.
const BEFORE_THE_CLIFF_FIX: Patch = (
    "clouds.glsl",
    SHIPPED_OPENING,
    "        float gap = mix(\n            CLOUD_SHEET_OPENING - CLOUD_SHEET_OPENING_SLOPE * column.excess,\n            (1.0 - coverage) * 1.7,\n            morphology.w);",
);

/// The probes, each a label and the patches that make its control: none for the deck as shipped.
const PROBES: [(&str, &[Patch]); 6] = [
    ("shipping", &[]),
    ("before the fix", &[BEFORE_THE_FIX]),
    ("before the cliff fix", &[BEFORE_THE_CLIFF_FIX]),
    // Other openings tried: a higher opening and a gentler or a steeper slope.
    (
        "opening 0.65, slope 2",
        &[
            ("shader_constants.glsl", "#define CLOUD_SHEET_OPENING 0.5", "#define CLOUD_SHEET_OPENING 0.65"),
            ("shader_constants.glsl", "#define CLOUD_SHEET_OPENING_SLOPE 3.0", "#define CLOUD_SHEET_OPENING_SLOPE 2.0"),
        ],
    ),
    (
        "opening 0.65, slope 4",
        &[
            ("shader_constants.glsl", "#define CLOUD_SHEET_OPENING 0.5", "#define CLOUD_SHEET_OPENING 0.65"),
            ("shader_constants.glsl", "#define CLOUD_SHEET_OPENING_SLOPE 3.0", "#define CLOUD_SHEET_OPENING_SLOPE 4.0"),
        ],
    ),
    (
        "opening 0.8, slope 3",
        &[("shader_constants.glsl", "#define CLOUD_SHEET_OPENING 0.5", "#define CLOUD_SHEET_OPENING 0.8")],
    ),
];
/// How [`shade_table`] reads the march: the shader as shipped, then controls that each take one
/// part of the shading away or give the sheet one thing a cumulus has.
const SHADES: [(&str, &[Patch]); 8] = [
    ("shipping", &[]),
    (
        "sky light even",
        &[("clouds.glsl", "vec3 sky_light = ambient * sky_share;", "vec3 sky_light = ambient;")],
    ),
    (
        "no sky light",
        &[("clouds.glsl", "vec3 sky_light = ambient * sky_share;", "vec3 sky_light = vec3(0.0);")],
    ),
    (
        "no sun",
        &[(
            "clouds.glsl",
            "vec3 sun_radiance = sun_illuminance * (sun_gain * sheet_sun);",
            "vec3 sun_radiance = vec3(0.0);",
        )],
    ),
    (
        "sun at full strength",
        &[(
            "clouds.glsl",
            "float sheet_sun = mix(CLOUD_SHEET_SUN, 1.0, cloud_cumulus_share(morphology));",
            "float sheet_sun = 1.0;",
        )],
    ),
    ("erosion as cumulus", &[("clouds.glsl", "mix(0.4, 1.0, cumulus)", "1.0")]),
    // The sky light a cumulus takes, which follows the cloud's own depth, for a sheet too.
    (
        "sky light as cumulus",
        &[(
            "clouds.glsl",
            "    sky_share = mix(\n        sheet_share,\n        mix(1.0, sqrt(max(1.0 - depth, 0.0)), CLOUD_AMBIENT_OCCLUSION),\n        cumulus);",
            "    sky_share = mix(1.0, sqrt(max(1.0 - depth, 0.0)), CLOUD_AMBIENT_OCCLUSION);",
        )],
    ),
    // The sheet's sky light as it was before #7940's shading fix.
    ("before the shading fix", &BEFORE_THE_SHADING_FIX),
];

/// The sheet's sky light before the shading fix of #7940: a stratus at 0.35 of the contrast, the
/// lights and darks at 1.6 and 0.65, and no mottling.
const BEFORE_THE_SHADING_FIX: [Patch; 4] = [
    (
        "clouds.glsl",
        "mix(CLOUD_SHEET_STRATUS_CONTRAST, 1.0, clamp(cloud_type * 2.0, 0.0, 1.0))",
        "mix(0.35, 1.0, clamp(cloud_type * 2.0, 0.0, 1.0))",
    ),
    ("shader_constants.glsl", "#define CLOUD_SHEET_BRIGHT 2.0", "#define CLOUD_SHEET_BRIGHT 1.6"),
    ("shader_constants.glsl", "#define CLOUD_SHEET_DARK 0.5", "#define CLOUD_SHEET_DARK 0.65"),
    (
        "clouds.glsl",
        "    sky_share *= 1.0 + CLOUD_SHEET_MOTTLE * (2.0 * detail - 1.0) * (1.0 - cumulus);\n",
        "",
    ),
];

/// A plan view's pixels and metres a pixel, and a vertical section's: the same scale on both axes.
const PLAN: [u32; 2] = [768, 768];
const PLAN_M: f32 = 20.0;
const SECTION: [u32; 2] = [1024, 192];
const SECTION_M: f32 = 5.0;

/// One report over the rig, printed as a Markdown table.
type Table = unsafe fn(&mut Rig<'_>, &Passes) -> Result<()>;

struct Pass {
    pipeline: vk::Pipeline,
    set: vk::DescriptorSet,
    image: GpuImage,
    size: [u32; 2],
}

struct Rig<'a> {
    device: &'a ash::Device,
    queue: vk::Queue,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    layout: vk::PipelineLayout,
    texture_set: vk::DescriptorSet,
    params: GpuBuffer,
    readback: GpuBuffer,
    /// Timestamp queries for [`Rig::time`], and what a tick is worth: milliseconds, and the bits
    /// of a tick the queue writes.
    queries: vk::QueryPool,
    tick_ms: f64,
    tick_mask: u64,
}

impl Rig<'_> {
    /// Dispatch one pass for `dome` and return its image as floats.
    unsafe fn run(&mut self, pass: &Pass, dome: SkyCubeParams, push: &[f32]) -> Result<Vec<f32>> {
        let device = self.device;
        self.params.write_mapped(device, &[dome])?;
        let [width, height] = pass.size;
        // SAFETY: the one command buffer is idle (every run waits its fence),
        // and all bound objects outlive the submission.
        unsafe {
            device.begin_command_buffer(self.cmd, &vk::CommandBufferBeginInfo::default())?;
            device.cmd_pipeline_barrier(
                self.cmd,
                vk::PipelineStageFlags::NONE,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[image_barrier_undef_to_general(pass.image.image)],
            );
            device.cmd_bind_pipeline(self.cmd, vk::PipelineBindPoint::COMPUTE, pass.pipeline);
            device.cmd_bind_descriptor_sets(
                self.cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.layout,
                0,
                &[pass.set, self.texture_set],
                &[],
            );
            if !push.is_empty() {
                let bytes: Vec<u8> = push.iter().flat_map(|v| v.to_ne_bytes()).collect();
                device.cmd_push_constants(
                    self.cmd,
                    self.layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    &bytes,
                );
            }
            device.cmd_dispatch(
                self.cmd,
                width.div_ceil(WORKGROUP_X),
                height.div_ceil(WORKGROUP_Y),
                1,
            );
            device.cmd_pipeline_barrier(
                self.cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[vk::ImageMemoryBarrier::default()
                    .image(pass.image.image)
                    .subresource_range(color_subresource_single_mip())
                    .old_layout(vk::ImageLayout::GENERAL)
                    .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_READ)],
            );
            device.cmd_copy_image_to_buffer(
                self.cmd,
                pass.image.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                self.readback.buffer,
                &[vk::BufferImageCopy::default()
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    })],
            );
            memory_barrier(
                device,
                self.cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::AccessFlags::TRANSFER_WRITE,
                vk::PipelineStageFlags::HOST,
                vk::AccessFlags::HOST_READ,
            );
            device.end_command_buffer(self.cmd)?;
            device.reset_fences(&[self.fence])?;
            let cmds = [self.cmd];
            device.queue_submit(
                self.queue,
                &[vk::SubmitInfo::default().command_buffers(&cmds)],
                self.fence,
            )?;
            device.wait_for_fences(&[self.fence], true, u64::MAX)?;
        }
        self.readback.invalidate_if_needed(device)?;
        let count = (width * height) as usize;
        Ok(self.readback.mapped_slice_mut()?[..count * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| half::f16::from_ne_bytes(*b).to_f32())
            .collect())
    }
}

/// Timestamp queries in [`Rig::time`]'s pool: a pair a job.
const TIMED_QUERIES: u32 = 64;

impl Rig<'_> {
    /// GPU milliseconds of each of `jobs` (a pass and its push constants), dispatched in order in
    /// one command buffer for `dome`. Execution barriers stand either side of each timestamp and
    /// each dispatch, so no job overlaps another.
    unsafe fn time(&mut self, dome: SkyCubeParams, jobs: &[(&Pass, &[f32])]) -> Result<Vec<f64>> {
        ensure!(jobs.len() * 2 <= TIMED_QUERIES as usize, "{} jobs do not fit the query pool", jobs.len());
        let device = self.device;
        self.params.write_mapped(device, &[dome])?;
        let mut images: Vec<vk::Image> = jobs.iter().map(|(pass, _)| pass.image.image).collect();
        images.sort_unstable_by_key(|image| ash::vk::Handle::as_raw(*image));
        images.dedup();
        let barriers: Vec<_> = images.into_iter().map(image_barrier_undef_to_general).collect();
        // SAFETY: the one command buffer is idle (every call waits its fence), and all bound
        // objects outlive the submission.
        unsafe {
            let order = |cmd| {
                memory_barrier(
                    device,
                    cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::AccessFlags::SHADER_WRITE,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE,
                )
            };
            device.begin_command_buffer(self.cmd, &vk::CommandBufferBeginInfo::default())?;
            device.cmd_reset_query_pool(self.cmd, self.queries, 0, 2 * jobs.len() as u32);
            device.cmd_pipeline_barrier(
                self.cmd,
                vk::PipelineStageFlags::NONE,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &barriers,
            );
            for (i, (pass, push)) in jobs.iter().enumerate() {
                order(self.cmd);
                device.cmd_write_timestamp(
                    self.cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    self.queries,
                    2 * i as u32,
                );
                order(self.cmd);
                device.cmd_bind_pipeline(self.cmd, vk::PipelineBindPoint::COMPUTE, pass.pipeline);
                device.cmd_bind_descriptor_sets(
                    self.cmd,
                    vk::PipelineBindPoint::COMPUTE,
                    self.layout,
                    0,
                    &[pass.set, self.texture_set],
                    &[],
                );
                if !push.is_empty() {
                    let bytes: Vec<u8> = push.iter().flat_map(|v| v.to_ne_bytes()).collect();
                    device.cmd_push_constants(
                        self.cmd,
                        self.layout,
                        vk::ShaderStageFlags::COMPUTE,
                        0,
                        &bytes,
                    );
                }
                device.cmd_dispatch(
                    self.cmd,
                    pass.size[0].div_ceil(WORKGROUP_X),
                    pass.size[1].div_ceil(WORKGROUP_Y),
                    1,
                );
                order(self.cmd);
                device.cmd_write_timestamp(
                    self.cmd,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    self.queries,
                    2 * i as u32 + 1,
                );
            }
            device.end_command_buffer(self.cmd)?;
            device.reset_fences(&[self.fence])?;
            let cmds = [self.cmd];
            device.queue_submit(
                self.queue,
                &[vk::SubmitInfo::default().command_buffers(&cmds)],
                self.fence,
            )?;
            device.wait_for_fences(&[self.fence], true, u64::MAX)?;
            let mut ticks = vec![0u64; 2 * jobs.len()];
            device.get_query_pool_results(
                self.queries,
                0,
                &mut ticks,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT,
            )?;
            Ok(ticks
                .as_chunks::<2>()
                .0
                .iter()
                .map(|t| (t[1].wrapping_sub(t[0]) & self.tick_mask) as f64 * self.tick_ms)
                .collect())
        }
    }
}

/// The map without its edge fade, where the bake mixes in the uniform term.
fn inner(map: &[f32]) -> impl Iterator<Item = f32> + '_ {
    let size = CLOUD_SHADOW_MAP_SIZE as usize;
    let margin = (CLOUD_SHADOW_EDGE_FADE * size as f32).ceil() as usize + 1;
    (margin..size - margin).flat_map(move |y| {
        map[y * size + margin..y * size + size - margin]
            .iter()
            .copied()
    })
}

/// Widths of every clear↔opaque crossing along one scan line.
fn crossings(line: impl Iterator<Item = f32>, widths: &mut Vec<u32>) {
    crossings_between(line, CLEAR, OPAQUE, widths);
}

/// [`crossings`] with the levels that count as clear and as opaque given.
fn crossings_between(line: impl Iterator<Item = f32>, clear: f32, opaque_at: f32, widths: &mut Vec<u32>) {
    // The last pixel that was decidedly clear or decidedly opaque.
    let mut last: Option<(usize, bool)> = None;
    for (i, alpha) in line.enumerate() {
        let opaque = alpha >= opaque_at;
        if opaque || alpha <= clear {
            if let Some((from, was_opaque)) = last
                && was_opaque != opaque
            {
                widths.push((i - from) as u32);
            }
            last = Some((i, opaque));
        }
    }
}

#[derive(Default)]
struct Edges {
    widths: Vec<u32>,
    cloudy: u64,
    soft: u64,
    pixels: u64,
}

impl Edges {
    fn add(&mut self, alpha: &[f32]) {
        let [w, h] = VIEW.map(|v| v as usize);
        for row in alpha.chunks_exact(w) {
            crossings(row.iter().copied(), &mut self.widths);
        }
        for x in 0..w {
            crossings((0..h).map(|y| alpha[y * w + x]), &mut self.widths);
        }
        self.pixels += alpha.len() as u64;
        self.cloudy += alpha.iter().filter(|a| **a > CLEAR).count() as u64;
        self.soft += alpha.iter().filter(|a| **a > CLEAR && **a < OPAQUE).count() as u64;
    }
}

fn view_push(azimuth: f32) -> [f32; 12] {
    view_push_at(azimuth, PITCH_DEG)
}

fn view_push_at(azimuth: f32, pitch: f32) -> [f32; 12] {
    let (a, p) = (azimuth.to_radians(), pitch.to_radians());
    let tan_x = (HORIZONTAL_FOV_DEG.to_radians() / 2.0).tan();
    let tan_y = tan_x * VIEW[1] as f32 / VIEW[0] as f32;
    let forward = [a.cos() * p.cos(), p.sin(), a.sin() * p.cos()];
    let right = [-a.sin() * tan_x, 0.0, a.cos() * tan_x];
    let up = [
        -a.cos() * p.sin() * tan_y,
        p.cos() * tan_y,
        -a.sin() * p.sin() * tan_y,
    ];
    [
        forward[0], forward[1], forward[2], 0.0, right[0], right[1], right[2], 0.0, up[0], up[1],
        up[2], 0.0,
    ]
}

/// CLD-WX-003: a type 0 deck renders opaque within `OPAQUE_SLACK` of its coverage and, down the rows
/// in order of coverage, the opaque share rises with the coverage and does not step (the cliff of
/// #7940: 68% at 0.70, 100% at 0.75). Rows are coverage, opaque share and a name.
fn opaque_follows_coverage(rows: &[(f32, f64, String)]) -> Result<()> {
    for (coverage, opaque, name) in rows {
        ensure!(
            (opaque - f64::from(*coverage)).abs() <= OPAQUE_SLACK,
            "{name}: a type 0 deck is {opaque:.3} opaque at coverage {coverage}, not within {OPAQUE_SLACK}"
        );
    }
    for pair in rows.windows(2) {
        let (rise, coverage) = (pair[1].1 - pair[0].1, f64::from(pair[1].0 - pair[0].0));
        ensure!(
            (rise - coverage).abs() <= OPAQUE_SLACK,
            "a type 0 deck's opaque share steps {rise:.3} from coverage {} ({}) to {} ({})",
            pair[0].0,
            pair[0].2,
            pair[1].0,
            pair[1].2
        );
    }
    Ok(())
}

/// The deck's own numbers (§8 of the PRD): one row per sky.
unsafe fn deck_table(rig: &mut Rig<'_>, passes: &Passes) -> Result<()> {
    // SAFETY: the whole body of the `unsafe fn`, under the caller's contract.
    unsafe {
        // Control: no coverage means no cloud anywhere.
        let empty = dome(0.0, 0.0, 0.0, 0.0, 1.0, ORIGINS[0], 90.0);
        ensure!(
            rig.run(&passes.shadow, empty, &[])?.iter().all(|t| *t == 1.0),
            "an empty sky cast a shadow"
        );
        ensure!(
            rig.run(&passes.view, empty, &view_push(0.0))?
                .iter()
                .all(|a| *a == 0.0),
            "an empty sky drew a cloud"
        );

        println!(
            "| Sky | Type | Coverage | Cloudy columns | Opaque columns | Direct sun | Cloud pixels | Soft share | Median edge px | Edges |\n|---|---|---|---|---|---|---|---|---|---|"
        );
        let mut rows: Vec<(String, f32, f32, f32, f32, f32)> = CASES
            .iter()
            .map(|&(name, coverage, rain, snow, thunder)| {
                let chosen = cloud_type(coverage, rain, snow, thunder);
                (name.to_string(), coverage, rain, snow, thunder, chosen)
            })
            .collect();
        for (coverage, types) in TYPE_SWEEP {
            for forced in types {
                rows.push((format!("{coverage:.2} forced"), coverage, 0.0, 0.0, 0.0, forced));
            }
        }
        // The opaque share of every type 0 row, with its coverage: what CLD-WX-003 gates.
        let mut sheets: Vec<(f32, f64, String)> = Vec::new();
        for (name, coverage, rain, snow, thunder, cloud_type) in rows {
            let overcast = (-CLOUD_OVERCAST_OPTICAL_DEPTH
                * (coverage - CLOUD_OVERCAST_ONSET).max(0.0)
                / (1.0 - CLOUD_OVERCAST_ONSET))
                .exp();
            let (mut cloudy, mut opaque, mut columns, mut sun, mut sun_count) =
                (0u64, 0u64, 0u64, 0.0f64, 0u64);
            let mut edges = Edges::default();
            for origin in ORIGINS {
                let sky = |sun_up| dome(coverage, rain, snow, thunder, cloud_type, origin, sun_up);
                for t in inner(&rig.run(&passes.shadow, sky(90.0), &[])?) {
                    let deck = t / overcast;
                    columns += 1;
                    cloudy += u64::from(deck <= OPAQUE);
                    opaque += u64::from(deck <= CLEAR);
                }
                for t in inner(&rig.run(&passes.shadow, sky(60.0), &[])?) {
                    sun += f64::from(t);
                    sun_count += 1;
                }
                for azimuth in AZIMUTHS_DEG {
                    edges.add(&rig.run(&passes.view, sky(60.0), &view_push(azimuth))?);
                }
            }
            edges.widths.sort_unstable();
            let percent = |n: u64, d: u64| 100.0 * n as f64 / d.max(1) as f64;
            if cloud_type == 0.0 {
                sheets.push((coverage, opaque as f64 / columns.max(1) as f64, name.clone()));
            }
            println!(
                "| {name} | {cloud_type:.3} | {coverage:.2} | {:.1}% | {:.1}% | {:.3} | {:.1}% | {:.1}% | {} | {} |",
                percent(cloudy, columns),
                percent(opaque, columns),
                sun / sun_count as f64,
                percent(edges.cloudy, edges.pixels),
                percent(edges.soft, edges.cloudy),
                edges
                    .widths
                    .get(edges.widths.len() / 2)
                    .map_or("-".into(), u32::to_string),
                edges.widths.len(),
            );
        }
        // CLD-WX-003, over every type 0 row, in order of coverage.
        sheets.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        opaque_follows_coverage(&sheets)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// CLD-MOT-002: edge detail changes faster than cloud bodies.
//
// The PRD gives no measurement, so this one is defined here. Two views of one
// sky, with the drift stopped and the noise risen `gap` seconds apart
// (`EVOLUTION_M_PER_S` metres a second at the base; the erosion rises at three
// times that). Each view is split by a box blur of radius `split` into a body
// (the blur) and a detail band (the view minus the blur). A band's change is
// one minus the Pearson correlation of its two frames, over the pixels whose
// neighbourhood holds cloud. 0 is no change; 1 is no resemblance.
//
// Fine scales decorrelate sooner than coarse ones for a field that moves at one
// rate, so "detail changes faster" would hold with no 3x at all. The control
// pass compiles the same shader with the erosion at the body's rate; the 3x
// earns its place only where the detail band's change beats that control's.
// ---------------------------------------------------------------------------

/// `CLOUD_DECK_EVOLUTION_M_PER_S` in `byroredux/src/systems/weather.rs`.
const EVOLUTION_M_PER_S: f32 = 2.0;
/// Where the pair starts, an arbitrary spot in the field's period.
const MOTION_START_M: f32 = 1_234.5;
const MOTION_GAPS_S: [f32; 5] = [1.0, 2.0, 5.0, 15.0, 60.0];
/// Box-blur radii that split body from detail, in pixels. Median cumulus edges
/// are 10 to 17 px wide, so both radii sit at or above an edge's width.
const MOTION_SPLITS_PX: [usize; 2] = [8, 16];
/// A pixel counts when its blurred opacity, in either frame, exceeds this.
const MOTION_MASK: f32 = 0.02;
/// The skies measured: name, coverage, cloud type. Precipitating skies are
/// opaque in every column and have no structure to move.
const MOTION_SKIES: [(&str, f32, f32); 5] = [
    ("pleasant", 0.40, 1.0),
    ("unclassified", 0.55, 1.0),
    ("cloudy", 0.70, 0.352),
    ("0.40 stratus", 0.40, 0.0),
    ("0.40 stratocumulus", 0.40, 0.5),
];

/// `include/` copied to `to`, with the one occurrence of each patch's `old` in
/// its `file` replaced by its `new`, for a control pass.
fn write_patched_includes(
    from: &std::path::Path,
    to: &std::path::Path,
    patches: &[Patch],
) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))?;
        }
    }
    for (file, old, new) in patches {
        let patched = to.join(file);
        let source = std::fs::read_to_string(&patched)?;
        ensure!(
            source.matches(old).count() == 1,
            "{file} no longer has `{old}` exactly once"
        );
        std::fs::write(patched, source.replace(old, new))?;
    }
    Ok(())
}

/// One replacement in an include for a control pass: file, the text, what it becomes.
type Patch = (&'static str, &'static str, &'static str);

/// A `w` by `h` image averaged over a square window of `radius` either side of
/// each pixel, the window shrinking at the borders.
fn box_blur(image: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    // One axis at a time, through prefix sums.
    fn pass(src: &[f32], out: &mut [f32], len: usize, lines: usize, stride: usize, step: usize, radius: usize) {
        let mut prefix = vec![0.0f64; len + 1];
        for line in 0..lines {
            let base = line * stride;
            for i in 0..len {
                prefix[i + 1] = prefix[i] + f64::from(src[base + i * step]);
            }
            for i in 0..len {
                let (lo, hi) = (i.saturating_sub(radius), (i + radius + 1).min(len));
                out[base + i * step] = ((prefix[hi] - prefix[lo]) / (hi - lo) as f64) as f32;
            }
        }
    }
    let mut across = vec![0.0; image.len()];
    pass(image, &mut across, w, h, w, 1, radius);
    let mut out = vec![0.0; image.len()];
    pass(&across, &mut out, h, w, 1, w, radius);
    out
}

/// Running sums of two series, enough for their correlation.
#[derive(Default, Clone, Copy)]
struct Moments {
    n: f64,
    x: f64,
    y: f64,
    xx: f64,
    yy: f64,
    xy: f64,
}

impl Moments {
    fn add(&mut self, x: f32, y: f32) {
        let (x, y) = (f64::from(x), f64::from(y));
        self.n += 1.0;
        self.x += x;
        self.y += y;
        self.xx += x * x;
        self.yy += y * y;
        self.xy += x * y;
    }

    /// One minus the Pearson correlation; `None` when a series is constant or empty.
    fn decorrelation(&self) -> Option<f64> {
        let covariance = self.xy - self.x * self.y / self.n;
        let (vx, vy) = (self.xx - self.x * self.x / self.n, self.yy - self.y * self.y / self.n);
        (self.n > 1.0 && vx > 1.0e-12 && vy > 1.0e-12).then(|| 1.0 - covariance / (vx * vy).sqrt())
    }
}

/// The frame pair `before`/`after` split at `radius`: add its masked pixels to
/// `[body, detail]`.
fn add_bands(before: &[f32], after: &[f32], radius: usize, into: &mut [Moments; 2]) {
    let [w, h] = VIEW.map(|v| v as usize);
    let (low_before, low_after) = (box_blur(before, w, h, radius), box_blur(after, w, h, radius));
    for i in 0..before.len() {
        if low_before[i].max(low_after[i]) > MOTION_MASK {
            into[0].add(low_before[i], low_after[i]);
            into[1].add(before[i] - low_before[i], after[i] - low_after[i]);
        }
    }
}

/// CLD-MOT-002: one row per sky, edge rate, gap and split.
unsafe fn motion_table(rig: &mut Rig<'_>, passes: &Passes) -> Result<()> {
    // SAFETY: the whole body of the `unsafe fn`, under the caller's contract.
    unsafe {
        let sky_at = |coverage: f32, cloud_type: f32, origin, evolution: f32| {
            let mut sky = dome(coverage, 0.0, 0.0, 0.0, cloud_type, origin, 60.0);
            sky.sun_illuminance[3] = evolution;
            sky
        };
        // Control: the same inputs draw the same image, so any change below is the rise.
        let first = rig.run(&passes.view, sky_at(0.4, 1.0, ORIGINS[0], MOTION_START_M), &view_push(0.0))?;
        let again = rig.run(&passes.view, sky_at(0.4, 1.0, ORIGINS[0], MOTION_START_M), &view_push(0.0))?;
        ensure!(first == again, "two renders of identical inputs differ");

        println!(
            "| Sky | Type | Edge rise | Gap s | Split px | Body change | Detail change | Detail / body | Pixels |\n|---|---|---|---|---|---|---|---|---|"
        );
        for (name, coverage, cloud_type) in MOTION_SKIES {
            for (rate, pass) in [("3x", &passes.view), ("1x", &passes.view_even)] {
                // [gap][split] -> [body, detail]
                let mut moments = [[[Moments::default(); 2]; MOTION_SPLITS_PX.len()]; MOTION_GAPS_S.len()];
                for origin in ORIGINS {
                    for azimuth in AZIMUTHS_DEG {
                        let push = view_push(azimuth);
                        let before = rig.run(pass, sky_at(coverage, cloud_type, origin, MOTION_START_M), &push)?;
                        for (g, gap) in MOTION_GAPS_S.into_iter().enumerate() {
                            let evolution = MOTION_START_M + EVOLUTION_M_PER_S * gap;
                            let after = rig.run(pass, sky_at(coverage, cloud_type, origin, evolution), &push)?;
                            for (s, radius) in MOTION_SPLITS_PX.into_iter().enumerate() {
                                add_bands(&before, &after, radius, &mut moments[g][s]);
                            }
                        }
                    }
                }
                for (g, gap) in MOTION_GAPS_S.into_iter().enumerate() {
                    for (s, radius) in MOTION_SPLITS_PX.into_iter().enumerate() {
                        let [body, detail] = moments[g][s];
                        let change = |m: Moments| m.decorrelation().map_or("-".into(), |d| format!("{d:.3}"));
                        let ratio = body
                            .decorrelation()
                            .zip(detail.decorrelation())
                            .map_or("-".into(), |(b, d)| format!("{:.2}", d / b));
                        println!(
                            "| {name} | {cloud_type:.3} | {rate} | {gap} | {radius} | {} | {} | {ratio} | {} |",
                            change(body),
                            change(detail),
                            body.n as u64,
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// CLD-PERF-003: the visible deck, the sky probe and the shadow bake use one
// density function and one cloud state.
//
// The density function is one declaration in `clouds.glsl`; the audit of its
// callers is in SKYAL §2.6.6. This is the numeric half: the view march
// (`cloud_march`, which the composite pass and the sky probe both call) straight
// up from a column, against the shadow bake's texel for the same column. Both
// are the deck's opacity there, 1 - exp(-optical depth), so they agree where they
// read the same density and the same state. Each control changes one cloud-state
// lane in the bake only: if the measure sees that, it would see a lane the two
// had stopped sharing.
// ---------------------------------------------------------------------------

/// Columns per axis, every `CONSISTENCY_STRIDE` shadow texels either side of the map's centre.
const CONSISTENCY_COLUMNS: usize = 32;
/// Columns of the 1024 the bake at the engine's ten samples may miss by more than a quarter at a thin
/// edge of a sheet's opening.
const CONSISTENCY_EDGE_COLUMNS: usize = 2;
const CONSISTENCY_STRIDE: usize = 8;
/// The state both passes share: wind lean, drift, and the noise's rise, none of which is zero.
const CONSISTENCY_WIND_SPEED: f32 = 0.5;
const CONSISTENCY_DRIFT_M: [f32; 2] = [3_000.0, 1_700.0];
const CONSISTENCY_EVOLUTION_M: f32 = 777.0;
const CONSISTENCY_SKIES: [(&str, f32, f32); 3] = [
    ("pleasant", 0.40, 1.0),
    ("unclassified", 0.55, 1.0),
    ("cloudy", 0.70, 0.352),
];

/// What the bake is given that the view is not.
#[derive(Clone, Copy)]
enum Change {
    None,
    Evolution,
    Type,
    Drift,
    Lean,
    Coverage,
}

impl Change {
    const ALL: [(&'static str, Change); 6] = [
        ("none", Change::None),
        ("noise risen 120 m more", Change::Evolution),
        ("type flipped", Change::Type),
        ("drift 250 m more", Change::Drift),
        ("lean removed", Change::Lean),
        ("coverage +0.1", Change::Coverage),
    ];
}

/// The shared state at `origin`, drift and rise included, with `change` applied.
fn consistency_dome(
    coverage: f32,
    cloud_type: f32,
    origin: [f32; 2],
    sun_up: f32,
    change: Change,
) -> SkyCubeParams {
    let (mut coverage, mut cloud_type) = (coverage, cloud_type);
    let (mut speed, mut drift, mut evolution) =
        (CONSISTENCY_WIND_SPEED, CONSISTENCY_DRIFT_M, CONSISTENCY_EVOLUTION_M);
    match change {
        Change::None => {}
        Change::Evolution => evolution += 120.0,
        Change::Type => cloud_type = if cloud_type > 0.5 { 0.0 } else { 1.0 },
        Change::Drift => drift[0] += 250.0,
        Change::Lean => speed = 0.0,
        Change::Coverage => coverage += 0.1,
    }
    let mut sky = dome(coverage, 0.0, 0.0, 0.0, cloud_type, origin, sun_up);
    sky.weather_wind = [1.0, speed, 0.0, drift[0]];
    sky.cloud_origin[3] = drift[1];
    sky.sun_illuminance[3] = evolution;
    sky
}

/// Sun elevations measured, degrees. The bake's texel is the shadow of a receiver at the viewer's
/// altitude, so the view march toward the sun runs the same ray: through the deck's base at the texel.
const CONSISTENCY_SUN_UP_DEG: [f32; 4] = [90.0, 30.0, 10.0, 5.0];

/// What `cloud_march` does to the deck's opacity after the march, which the bake's does not: the
/// horizon fade (`smoothstep(0.015, 0.16, dir.y)`) and the 0.96 cap. Applied to the bake's opacity so
/// the comparison is of density and state alone.
fn as_marched(opacity: f32, sun_up_deg: f32) -> f32 {
    let t = ((sun_up_deg.to_radians().sin() - 0.015) / (0.16 - 0.015)).clamp(0.0, 1.0);
    (opacity * t * t * (3.0 - 2.0 * t)).min(0.96)
}

/// CLD-PERF-003: one row per sky, sun elevation and bake change.
unsafe fn consistency_table(rig: &mut Rig<'_>, passes: &Passes) -> Result<()> {
    // SAFETY: the whole body of the `unsafe fn`, under the caller's contract.
    unsafe {
        let size = CLOUD_SHADOW_MAP_SIZE as usize;
        let texel = CLOUD_SHADOW_MAP_EXTENT / CLOUD_SHADOW_MAP_SIZE as f32;
        // The bake's map is centred on the origin 0, so texel i is at (i - 255.5) texels.
        let at = |n: usize| {
            let half = (CONSISTENCY_COLUMNS / 2) as isize;
            (size as isize / 2 + (n as isize - half) * CONSISTENCY_STRIDE as isize) as usize
        };
        let columns: Vec<(usize, usize)> = (0..CONSISTENCY_COLUMNS)
            .flat_map(|j| (0..CONSISTENCY_COLUMNS).map(move |i| (i, j)))
            .map(|(i, j)| (at(i), at(j)))
            .collect();
        let centre = |x: usize| (x as f32 - (size as f32 / 2.0 - 0.5)) * texel;
        println!(
            "| Sky | Sun up | Bake differs by | Columns | Mean opacity | Mean abs diff | Columns off by > 0.25 | Correlation |\n|---|---|---|---|---|---|---|---|"
        );
        for (name, coverage, cloud_type) in CONSISTENCY_SKIES {
          for sun_up in CONSISTENCY_SUN_UP_DEG {
            // Slanted, the camera stands back along the sun's ground track from the texel.
            let stand_back = 1500.0 / sun_up.to_radians().tan();
            let overcast = (-CLOUD_OVERCAST_OPTICAL_DEPTH
                * (coverage - CLOUD_OVERCAST_ONSET).max(0.0)
                / (1.0 - CLOUD_OVERCAST_ONSET))
                .exp();
            // The view march toward the sun from each column: its centre pixel.
            let mut seen = Vec::with_capacity(columns.len());
            for &(x, y) in &columns {
                let origin = [centre(x) - stand_back, centre(y)];
                let alpha = rig.run(
                    &passes.view,
                    consistency_dome(coverage, cloud_type, origin, sun_up, Change::None),
                    &view_push_at(0.0, sun_up),
                )?;
                seen.push(alpha[(VIEW[1] as usize / 2) * VIEW[0] as usize + VIEW[0] as usize / 2]);
            }
            // The same march with the bake's flat height fraction, at the slanted suns only.
            let mut flat = Vec::with_capacity(columns.len());
            if sun_up < 90.0 {
                for &(x, y) in &columns {
                    let origin = [centre(x) - stand_back, centre(y)];
                    let alpha = rig.run(
                        &passes.view_flat,
                        consistency_dome(coverage, cloud_type, origin, sun_up, Change::None),
                        &view_push_at(0.0, sun_up),
                    )?;
                    flat.push(alpha[(VIEW[1] as usize / 2) * VIEW[0] as usize + VIEW[0] as usize / 2]);
                }
            }
            let slanted = [
                ("none, view height flat", Change::None),
                ("none, bake 80 samples", Change::None),
            ];
            for (label, change) in Change::ALL
                .into_iter()
                .chain(slanted.into_iter().filter(|(l, _)| sun_up < 90.0 || l.ends_with("samples")))
            {
                if sun_up < 90.0 && !matches!(change, Change::None) {
                    continue;
                }
                let seen = if label.ends_with("flat") { &flat } else { &seen };
                let shadow = if label.ends_with("samples") { &passes.shadow_fine } else { &passes.shadow };
                let bake = rig.run(
                    shadow,
                    consistency_dome(coverage, cloud_type, [0.0, 0.0], sun_up, change),
                    &[],
                )?;
                // The bake's coverage also moves its overcast term; divide out the one it used.
                let overcast = match change {
                    Change::Coverage => {
                        (-CLOUD_OVERCAST_OPTICAL_DEPTH
                            * (coverage + 0.1 - CLOUD_OVERCAST_ONSET).max(0.0)
                            / (1.0 - CLOUD_OVERCAST_ONSET))
                            .exp()
                    }
                    _ => overcast,
                };
                let (mut moments, mut abs_diff, mut off) = (Moments::default(), 0.0f64, 0usize);
                for (&(x, y), view) in columns.iter().zip(seen.iter()) {
                    let baked = as_marched(1.0 - (bake[y * size + x] / overcast).min(1.0), sun_up);
                    moments.add(*view, baked);
                    abs_diff += f64::from((view - baked).abs());
                    off += usize::from((view - baked).abs() > 0.25);
                }
                let n = columns.len() as f64;
                // The gate when this is run: at the zenith, the same state agrees to a few thousandths
                // (measured 0.002-0.003) and each lane that is changed in the bake only is seen
                // (measured 0.018 and up). Lean is too weak a lane at the zenith to gate.
                //
                // A sheet's openings are crisp, and at one the bake's ten samples a column can
                // miss a thin edge the march finds: the cloudy sky has one column of 1024 off by more
                // than a quarter (view 0.703, bake 0.387), and the bake at 80 samples has none.
                if sun_up == 90.0 && label.ends_with("samples") {
                    ensure!(
                        abs_diff / n < 0.005 && off == 0,
                        "{name}: the bake at 80 samples and the march disagree on one state ({:.4}, {off} columns)",
                        abs_diff / n
                    );
                }
                if sun_up == 90.0 && std::ptr::eq(shadow, &passes.shadow) {
                    let mean = abs_diff / n;
                    match change {
                        Change::None => ensure!(
                            mean < 0.005 && off <= CONSISTENCY_EDGE_COLUMNS,
                            "{name}: the bake and the march disagree on one state ({mean:.4}, {off} columns)"
                        ),
                        Change::Lean => {}
                        _ => ensure!(mean > 0.010, "{name}, {label}: the measure no longer sees the change ({mean:.4})"),
                    }
                }
                println!(
                    "| {name} | {sun_up} | {label} | {} | {:.3} | {:.3} | {off} | {} |",
                    columns.len(),
                    moments.x / n,
                    abs_diff / n,
                    moments
                        .decorrelation()
                        .map_or("-".into(), |d| format!("{:.3}", 1.0 - d)),
                );
            }
          }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// #7940: why a sheet type at a fair sky's coverage stood up in pillars, and the
// gates that keep the fix.
//
// The deck read straight from its own functions on planes (`section.comp`): the
// footprint at a ladder of heights, how fast coverage and density rise across an
// edge, and how fast a column's depth does on a vertical section. A deck of
// vertical walls keeps its footprint from the base to the top and rises in a
// pixel or two; a taper loses footprint with height and rises over many.
// `PROBES` holds the deck as shipped, the controls that restore the opening a
// sheet had before the fix and before the coverage cliff fix, and the other
// openings tried.
// ---------------------------------------------------------------------------

/// Skies read: a key for file names, a label, coverage and the type forced.
const SECTION_SKIES: [(&str, &str, f32, f32); 5] = [
    ("pl0", "pleasant, type 0", 0.40, 0.0),
    ("pl5", "pleasant, type 0.5", 0.40, 0.5),
    ("pl1", "pleasant, type 1", 0.40, 1.0),
    ("cl0", "cloudy, type 0", 0.70, 0.0),
    ("cl3", "cloudy, type 0.352", 0.70, 0.352),
];
/// Heights of the plan views, as a share of the cloud layer.
const PLAN_HEIGHTS: [f32; 6] = [0.02, 0.06, 0.10, 0.14, 0.18, 0.22];
/// The plan height edges are read at: the middle of a sheet's depth.
const EDGE_HEIGHT: usize = 2;
/// The plan heights a cloud's footprint is followed between, and what counts as a small cloud, metres.
const BASE_HEIGHT: usize = 1;
const TOP_HEIGHT: usize = 4;
const SMALL_CLOUD_M: f32 = 1_000.0;
/// Density from which a cloud is there at all, and from which it is thick.
const PRESENT: f32 = 0.05;
const THICK: f32 = 0.5;
/// The gates on the shipped sheet types at a fair sky: an edge at least this wide, metres, and a
/// footprint within this of the coverage.
const SHEET_EDGE_MIN_M: f32 = 300.0;
const SHEET_FOOTPRINT_SLACK: f32 = 0.1;

/// What `section.comp` writes.
#[derive(Clone, Copy)]
enum Reads {
    Density = 0,
    Column = 1,
}

/// The push constants of a plane: its corner, then the metres a pixel steps along each image axis.
fn plane_push(reads: Reads, corner: [f32; 3], across: [f32; 3], down: [f32; 3]) -> [f32; 12] {
    [
        corner[0], corner[1], corner[2], reads as u32 as f32, across[0], across[1], across[2], 0.0,
        down[0], down[1], down[2], 0.0,
    ]
}

fn altitude(fraction: f32) -> f32 {
    CLOUD_LAYER_BOTTOM + fraction * (CLOUD_LAYER_TOP - CLOUD_LAYER_BOTTOM)
}

/// An image as 8-bit greyscale, where `CLOUD_SECTION_DIR` names a folder to put it in.
fn dump_grey(name: &str, size: [u32; 2], image: &[f32]) -> Result<()> {
    let Some(dir) = std::env::var_os("CLOUD_SECTION_DIR") else {
        return Ok(());
    };
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir)?;
    let mut bytes = format!("P5\n{} {}\n255\n", size[0], size[1]).into_bytes();
    bytes.extend(image.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
    std::fs::write(dir.join(format!("{name}.pgm")), bytes)?;
    Ok(())
}

/// Widths of every `clear` to `thick` crossing along each row and each column of a `w` by `h` image.
fn plane_crossings(image: &[f32], [w, h]: [usize; 2], clear: f32, thick: f32) -> Vec<u32> {
    let mut widths = Vec::new();
    for row in image.chunks_exact(w) {
        crossings_between(row.iter().copied(), clear, thick, &mut widths);
    }
    for x in 0..w {
        crossings_between((0..h).map(|y| image[y * w + x]), clear, thick, &mut widths);
    }
    widths.sort_unstable();
    widths
}

/// Each connected cloud (four neighbours) of a plan view's present pixels, as its pixel indices,
/// leaving out any that touches the border: those are cut, and their size is not theirs.
fn clouds_in(plan: &[f32], [w, h]: [usize; 2]) -> Vec<Vec<usize>> {
    let mut seen = vec![false; plan.len()];
    let mut clouds = Vec::new();
    for first in 0..plan.len() {
        if seen[first] || plan[first] <= PRESENT {
            continue;
        }
        let (mut cloud, mut stack, mut cut) = (Vec::new(), vec![first], false);
        seen[first] = true;
        while let Some(i) = stack.pop() {
            cloud.push(i);
            let (x, y) = (i % w, i / w);
            cut |= x == 0 || y == 0 || x == w - 1 || y == h - 1;
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                if nx < w && ny < h && !seen[ny * w + nx] && plan[ny * w + nx] > PRESENT {
                    seen[ny * w + nx] = true;
                    stack.push(ny * w + nx);
                }
            }
        }
        if !cut {
            clouds.push(cloud);
        }
    }
    clouds
}

/// The median of sorted widths in metres, and how many there are.
fn median_m(widths: &[u32], metres: f32) -> String {
    widths.get(widths.len() / 2).map_or("-".into(), |w| format!("{:.0} ({})", *w as f32 * metres, widths.len()))
}

unsafe fn section_table(rig: &mut Rig<'_>, passes: &Passes) -> Result<()> {
    // SAFETY: the whole body of the `unsafe fn`, under the caller's contract.
    unsafe {
        let [pw, ph] = PLAN.map(|v| v as usize);
        let [sw, sh] = SECTION.map(|v| v as usize);
        let corner = -(pw as f32) * PLAN_M / 2.0;
        println!(
            "| Probe | Sky | Footprint % at {} of the layer | Columns with any / full coverage % | Coverage 0.1 to 0.9, m (n) | Density {PRESENT} to {THICK}, m (n) | Section: depth 10% to 90%, m (n) | Deepest column, m | Clouds under / over {SMALL_CLOUD_M} m wide (n), share of footprint kept at {} against {} |\n|---|---|---|---|---|---|---|---|---|",
            PLAN_HEIGHTS.map(|h| format!("{h}")).join(" / "),
            PLAN_HEIGHTS[TOP_HEIGHT],
            PLAN_HEIGHTS[BASE_HEIGHT],
        );
        // What the gates below read: each probe's sky, its footprint at the base and its median
        // edge, and the pleasant cumulus planes of each probe.
        let mut gates: Vec<(&str, &str, f32, f32, Option<f32>)> = Vec::new();
        let mut cumulus: Vec<(&str, Vec<Vec<f32>>)> = Vec::new();
        for probe in &passes.probes {
            for (key, label, coverage, cloud_type) in SECTION_SKIES {
                let sky = dome(coverage, 0.0, 0.0, 0.0, cloud_type, [0.0, 0.0], 90.0);
                let plan = |reads, height: f32| -> [f32; 12] {
                    plane_push(
                        reads,
                        [corner, altitude(height), corner],
                        [PLAN_M, 0.0, 0.0],
                        [0.0, 0.0, PLAN_M],
                    )
                };
                let mut footprints = Vec::new();
                let mut edge_plan = Vec::new();
                let mut planes: Vec<Vec<f32>> = Vec::new();
                for (i, height) in PLAN_HEIGHTS.into_iter().enumerate() {
                    let density = rig.run(&probe.plan, sky, &plan(Reads::Density, height))?;
                    let present = density.iter().filter(|d| **d > PRESENT).count();
                    footprints.push(format!("{:.1}", 100.0 * present as f64 / density.len() as f64));
                    dump_grey(&format!("{}_{key}_plan{height}", probe.name), PLAN, &density)?;
                    if i == EDGE_HEIGHT {
                        edge_plan = density.clone();
                    }
                    planes.push(density);
                }
                // Does a cloud's footprint hold from the base to the top as it gets smaller?
                let mut kept = [(0usize, 0usize, 0usize); 2];
                for cloud in clouds_in(&planes[BASE_HEIGHT], [pw, ph]) {
                    let diameter = 2.0 * (cloud.len() as f32 / std::f32::consts::PI).sqrt() * PLAN_M;
                    let small = usize::from(diameter >= SMALL_CLOUD_M);
                    let top = cloud.iter().filter(|i| planes[TOP_HEIGHT][**i] > PRESENT).count();
                    kept[small].0 += 1;
                    kept[small].1 += cloud.len();
                    kept[small].2 += top;
                }
                let share = |(n, base, top): (usize, usize, usize)| {
                    format!("{n}, {}", if base == 0 { "-".into() } else { format!("{:.0}%", 100.0 * top as f64 / base as f64) })
                };
                let column = rig.run(&probe.plan, sky, &plan(Reads::Column, 0.0))?;
                dump_grey(&format!("{}_{key}_column", probe.name), PLAN, &column)?;
                let any = column.iter().filter(|c| **c > 0.0).count();
                let full = column.iter().filter(|c| **c >= 1.0).count();
                let ramp = plane_crossings(&column, [pw, ph], CLEAR, OPAQUE);
                let edges = plane_crossings(&edge_plan, [pw, ph], PRESENT, THICK);

                // Three rows of the middle plan view, each at the 5 km where cloud and clear are
                // nearest an even split, so that every section holds an edge.
                let window = (sw as f32 * SECTION_M / PLAN_M) as usize;
                let top = altitude(sh as f32 * SECTION_M / (CLOUD_LAYER_TOP - CLOUD_LAYER_BOTTOM));
                let mut walls = Vec::new();
                let mut deepest = 0.0f32;
                for (n, row) in [ph / 4, ph / 2, ph * 3 / 4].into_iter().enumerate() {
                    let (start, _) = (0..=pw - window)
                        .step_by(8)
                        .map(|x| {
                            let cloud = (x..x + window).filter(|i| edge_plan[row * pw + i] > PRESENT).count();
                            (x, cloud.min(window - cloud))
                        })
                        .max_by_key(|(_, balance)| *balance)
                        .expect("a plan view");
                    let section = rig.run(
                        &probe.section,
                        sky,
                        &plane_push(
                            Reads::Density,
                            [corner + start as f32 * PLAN_M, top, corner + (row as f32 + 0.5) * PLAN_M],
                            [SECTION_M, 0.0, 0.0],
                            [0.0, -SECTION_M, 0.0],
                        ),
                    )?;
                    if n == 0 {
                        dump_grey(&format!("{}_{key}_section", probe.name), SECTION, &section)?;
                    }
                    let depth: Vec<f32> = (0..sw)
                        .map(|x| (0..sh).filter(|y| section[y * sw + x] > PRESENT).count() as f32 * SECTION_M)
                        .collect();
                    let tallest = depth.iter().copied().fold(0.0, f32::max);
                    deepest = deepest.max(tallest);
                    let normal: Vec<f32> = depth.iter().map(|d| d / tallest.max(1.0)).collect();
                    crossings(normal.iter().copied(), &mut walls);
                }
                walls.sort_unstable();
                let base_footprint = planes[BASE_HEIGHT].iter().filter(|d| **d > PRESENT).count() as f32
                    / planes[BASE_HEIGHT].len() as f32;
                let wall = walls.get(walls.len() / 2).map(|w| *w as f32 * SECTION_M);
                gates.push((probe.name, key, coverage, base_footprint, wall));
                println!(
                    "| {} | {label} | {} | {:.1} / {:.1} | {} | {} | {} | {deepest:.0} | {} / {} |",
                    probe.name,
                    footprints.join(" / "),
                    100.0 * any as f64 / column.len() as f64,
                    100.0 * full as f64 / column.len() as f64,
                    median_m(&ramp, PLAN_M),
                    median_m(&edges, PLAN_M),
                    median_m(&walls, SECTION_M),
                    share(kept[0]),
                    share(kept[1]),
                );
                if key == "pl1" {
                    cumulus.push((probe.name, planes));
                }
            }
        }
        // The sheet types' edges and footprint, on the deck as shipped (#7940): an edge that rises
        // over a few tens of metres is the wall this was written to remove, and a sheet fills about
        // the coverage it was given, in a fair sky and a cloudy one.
        for (name, key, coverage, footprint, wall) in &gates {
            if *name != "shipping" || !matches!(*key, "pl0" | "pl5" | "cl0" | "cl3") {
                continue;
            }
            ensure!(
                wall.is_some_and(|w| w >= SHEET_EDGE_MIN_M),
                "{key}: the sheet's edge rises over {wall:?} m, under {SHEET_EDGE_MIN_M} m"
            );
            ensure!(
                (footprint - coverage).abs() <= SHEET_FOOTPRINT_SLACK,
                "{key}: the sheet's footprint {footprint:.3} is not within {SHEET_FOOTPRINT_SLACK} of coverage {coverage}"
            );
        }
        // Cumulus does not read the sheet's opening, so neither fix may touch it.
        let planes_of = |name: &str| cumulus.iter().find(|(n, _)| *n == name).map(|(_, p)| p);
        for control in ["before the fix", "before the cliff fix"] {
            if let (Some(fixed), Some(before)) = (planes_of("shipping"), planes_of(control)) {
                let worst = fixed
                    .iter()
                    .zip(before)
                    .flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs()))
                    .fold(0.0f32, f32::max);
                ensure!(worst < 1.0e-3, "the fix changed the cumulus deck by {worst} against {control}");
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// #7940: what the sheet fix costs on the GPU.
//
// The march (`march_cost.comp`, which keeps the scattered light so the light march
// stays) and the bake, each as shipped and with the opening a sheet had before the
// fix, dispatched alternately in one command buffer with timestamps either side
// of each dispatch. Engine brackets cannot do this: the headless clock swings
// with the load (SKYAL §2.6.2). A third pass of the shipped shader runs in the
// same rotation, so its ratio to the shipped one is the noise floor. Each cell
// is the mean over `COST_POSITIONS` field positions, the median of
// `COST_REPEATS` repeats.
// ---------------------------------------------------------------------------

/// Skies timed: name, coverage, rain, snow, thunder and the cloud type. The sheet types the
/// weather does not choose at a fair sky stand beside the weathers the engine draws.
const COST_SKIES: [(&str, f32, f32, f32, f32, f32); 7] = [
    ("pleasant (type 1)", 0.40, 0.0, 0.0, 0.0, 1.0),
    ("pleasant, type 0", 0.40, 0.0, 0.0, 0.0, 0.0),
    ("pleasant, type 0.5", 0.40, 0.0, 0.0, 0.0, 0.5),
    ("unclassified (type 1)", 0.55, 0.0, 0.0, 0.0, 1.0),
    ("cloudy (type 0.352)", 0.70, 0.0, 0.0, 0.0, 0.352),
    ("cloudy, type 0", 0.70, 0.0, 0.0, 0.0, 0.0),
    ("rain (type 0)", 0.86, 1.0, 0.0, 0.0, 0.0),
];
const COST_PITCHES_DEG: [f32; 3] = [10.0, 35.0, 75.0];
const COST_POSITIONS: usize = 32;
const COST_REPEATS: usize = 5;
const COST_SUN_UP_DEG: f32 = 60.0;
/// How far the null pair's ratio may stray from 1 before a cell is marked noisy.
const COST_NOISE: f64 = 0.05;

/// The `i`th field position: spread over the deck's 50 km wrap, the same every run.
fn cost_position(i: usize) -> [f32; 2] {
    [(i * 6_113 % 50_000) as f32, (i * 9_091 % 50_000 + 17) as f32]
}

/// Mean GPU milliseconds of each of three passes, the median over repeats, alternating in one
/// command buffer per field position with the order rotating, each twice.
unsafe fn cost_of(
    rig: &mut Rig<'_>,
    passes: [&Pass; 3],
    push: &[f32],
    sky: &dyn Fn([f32; 2]) -> SkyCubeParams,
) -> Result<[f64; 3]> {
    // SAFETY: the whole body of the `unsafe fn`, under the caller's contract.
    unsafe {
        // Wake the clock before anything counts.
        rig.time(sky(cost_position(0)), &[(passes[1], push); 12])?;
        let mut means = [[0.0f64; COST_REPEATS]; 3];
        for repeat in 0..COST_REPEATS {
            let mut total = [0.0f64; 3];
            for position in 0..COST_POSITIONS {
                let rotation = (repeat + position) % 3;
                let order: Vec<usize> = (0..6).map(|k| (k + rotation) % 3).collect();
                let jobs: Vec<(&Pass, &[f32])> = order.iter().map(|o| (passes[*o], push)).collect();
                let ms = rig.time(sky(cost_position(position)), &jobs)?;
                for (o, t) in order.iter().zip(ms) {
                    total[*o] += t;
                }
            }
            for (mean, total) in means.iter_mut().zip(total) {
                mean[repeat] = total / (2 * COST_POSITIONS) as f64;
            }
        }
        Ok(means.map(|mut m| {
            m.sort_by(f64::total_cmp);
            m[COST_REPEATS / 2]
        }))
    }
}

unsafe fn cost_table(rig: &mut Rig<'_>, passes: &Passes) -> Result<()> {
    // SAFETY: the whole body of the `unsafe fn`, under the caller's contract.
    unsafe {
        let costs = &passes.costs;
        // One report for each fix: the shipped shaders against the shipped shaders with that fix taken out.
        for (fix, march_before, bake_before) in [
            ("the sheet's opening", &costs.march_before, &costs.bake_before),
            ("the sheet's shading", &costs.march_unshaded, &costs.bake_unshaded),
            ("the sheet's coverage cliff", &costs.march_blended, &costs.bake_blended),
        ] {
            println!(
                "\nMilliseconds, before {fix} -> as shipped (shipped over before; the shipped shader again over it)\n"
            );
            println!("| Sky | {} | Shadow bake |\n|---|---|---|---|---|", COST_PITCHES_DEG.map(|p| format!("View {p}° up")).join(" | "));
            // The dearest view before and after, over skies and pitches, and the same with the sky's bake added.
            let mut worst_march = [0.0f64; 2];
            let mut worst_both = [0.0f64; 2];
            for (name, coverage, rain, snow, thunder, cloud_type) in COST_SKIES {
                let sky = |origin| dome(coverage, rain, snow, thunder, cloud_type, origin, COST_SUN_UP_DEG);
                let cell = |[before, after, again]: [f64; 3]| {
                    let noise = again / after;
                    format!(
                        "{before:.3} -> {after:.3} ({:.2}x, null {noise:.2}x{})",
                        after / before,
                        if (noise - 1.0).abs() > COST_NOISE { ", noisy" } else { "" }
                    )
                };
                let bake = cost_of(rig, [bake_before, &passes.shadow, &costs.bake_null], &[], &sky)?;
                let mut cells = Vec::new();
                for pitch in COST_PITCHES_DEG {
                    let march = cost_of(
                        rig,
                        [march_before, &costs.march, &costs.march_null],
                        &view_push_at(0.0, pitch),
                        &sky,
                    )?;
                    for k in 0..2 {
                        worst_march[k] = worst_march[k].max(march[k]);
                        worst_both[k] = worst_both[k].max(march[k] + bake[k]);
                    }
                    cells.push(cell(march));
                }
                println!("| {name} | {} | {} |", cells.join(" | "), cell(bake));
            }
            println!(
                "\nDearest view: march {:.3} -> {:.3} ms ({:.2}x); march plus the sky's bake {:.3} -> {:.3} ms ({:.2}x)",
                worst_march[0],
                worst_march[1],
                worst_march[1] / worst_march[0],
                worst_both[0],
                worst_both[1],
                worst_both[1] / worst_both[0],
            );
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// CLD-SHAPE-009: does the deck repeat?
//
// The deck's density on a plan view at one altitude, against the same view with its corner moved
// along the field by a shift. Where the field repeats at the shift the two are the same, and the
// correlation is 1; at a shift that is no period of anything (the controls) it is not. Over the
// pixels both views hold cloud in, with the share of the view they are in brackets. The sheet's
// masses are read at `CLOUD_SHEET_FREQUENCY`, a period of 5 km, stretched by the storm scale
// (`cloud_morphology`'s `x`, 1 to 0.58); the base volume's is 12.5 km and the weather map's 50 km.
// ---------------------------------------------------------------------------

/// Skies read: name, coverage, rain, cloud type.
const REPEAT_SKIES: [(&str, f32, f32, f32); 6] = [
    ("pleasant, type 0", 0.40, 0.0, 0.0),
    ("pleasant, type 0.5", 0.40, 0.0, 0.5),
    ("pleasant, type 1", 0.40, 0.0, 1.0),
    ("cloudy, as chosen (0.352)", 0.70, 0.0, 0.352),
    ("cloudy, type 1", 0.70, 0.0, 1.0),
    ("rain, type 0", 0.86, 1.0, 0.0),
];
/// Shifts along the field, metres: two that are periods of nothing, the sheet's 5 km and its
/// multiple, the storm scale's 8.6 km (5 km over 0.58), the cloudy sky's 6.9 km (5 km over the
/// 0.728 its coverage of 0.70 gives the scale) and its double, the base volume's 12.5 km, the
/// second weather lookup's 16.7 km and the 25 km both tile at.
const REPEAT_SHIFTS_M: [f32; 10] =
    [3_700.0, 5_000.0, 6_300.0, 6_870.0, 8_621.0, 10_000.0, 12_500.0, 13_740.0, 16_667.0, 25_000.0];

/// The correlation of two planes over the pixels both hold cloud in (over those either holds cloud in,
/// every pixel one has and the other has not pulls it below zero, whatever the shape), and the share
/// of the pixels that is; `None` when fewer than two pixels are.
fn plan_correlation(a: &[f32], b: &[f32]) -> Option<(f64, f64)> {
    let mut moments = Moments::default();
    for (x, y) in a.iter().zip(b) {
        if *x > PRESENT && *y > PRESENT {
            moments.add(*x, *y);
        }
    }
    moments.decorrelation().map(|d| (1.0 - d, moments.n / a.len() as f64))
}

unsafe fn repeat_table(rig: &mut Rig<'_>, passes: &Passes) -> Result<()> {
    // SAFETY: the whole body of the `unsafe fn`, under the caller's contract.
    unsafe {
        let probe = &passes.probes[0];
        ensure!(probe.name == "shipping", "the first probe is not the shipping deck");
        let corner = -(PLAN[0] as f32) * PLAN_M / 2.0;
        println!(
            "Correlation of the density at {} of the layer with itself, the plan moved along x by:\n",
            PLAN_HEIGHTS[BASE_HEIGHT]
        );
        println!(
            "| Sky | {} |\n|---|{}",
            REPEAT_SHIFTS_M.map(|m| format!("{m:.0} m")).join(" | "),
            "---|".repeat(REPEAT_SHIFTS_M.len())
        );
        for (name, coverage, rain, cloud_type) in REPEAT_SKIES {
            let sky = dome(coverage, rain, 0.0, 0.0, cloud_type, [0.0, 0.0], 90.0);
            let plan = |shift: f32| {
                plane_push(
                    Reads::Density,
                    [corner + shift, altitude(PLAN_HEIGHTS[BASE_HEIGHT]), corner],
                    [PLAN_M, 0.0, 0.0],
                    [0.0, 0.0, PLAN_M],
                )
            };
            let home = rig.run(&probe.plan, sky, &plan(0.0))?;
            let mut cells = Vec::new();
            for shift in REPEAT_SHIFTS_M {
                let moved = rig.run(&probe.plan, sky, &plan(shift))?;
                cells.push(
                    plan_correlation(&home, &moved)
                        .map_or("-".into(), |(r, share)| format!("{r:.3} ({:.0}%)", 100.0 * share)),
                );
            }
            println!("| {name} | {} |", cells.join(" | "));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// #7940: why the cloudy sheet types look flat
//
// The march's colour for a view 14° up, as `shade.comp` writes it, for the sky the
// capture sheet drew. Over the pixels the cloud covers (opacity 0.9 or more): the
// mean luminance, how far the dark and the light of the cloud lie apart (the 90th
// percentile over the 10th), how much structure the shading holds at three scales
// (the root-mean-square of the luminance's difference from the cloud-only mean over a
// window, over the mean) and how many neighbouring pixels differ by a step. The same
// at three scales for the distance to the scattering. Rows follow each of
// [`SHADES`]: the shipped shader, then a control each that takes one part of the
// shading away or gives the sheet one thing a cumulus has.
// ---------------------------------------------------------------------------

/// The light a weather gives its clouds: the dome's radiance at zenith, horizon and below, the
/// sun's illuminance and its elevation, as the engine's `sky.dump` printed them for the capture
/// sheet's weathers at 16:30. The other tables read opacity and need none of it; the colour the
/// march gives is mostly sky light, which an empty dome would drop.
struct SkyLight {
    zenith: [f32; 3],
    horizon: [f32; 3],
    lower: [f32; 3],
    illuminance: [f32; 3],
    sun_up_deg: f32,
}

/// Weather `0000015E`, the cloudy sky: sun direction y 0.574.
const CLOUDY_LIGHT: SkyLight = SkyLight {
    zenith: [0.126, 0.209, 0.250],
    horizon: [0.361, 0.408, 0.291],
    lower: [0.461, 0.556, 0.464],
    illuminance: [0.940, 0.878, 0.587],
    sun_up_deg: 35.0,
};

/// Weather `001237D7`, the pleasant sky: sun direction y 0.625.
const PLEASANT_LIGHT: SkyLight = SkyLight {
    zenith: [0.047, 0.065, 0.219],
    horizon: [0.716, 0.669, 0.621],
    lower: [0.109, 0.167, 0.353],
    illuminance: [1.000, 0.790, 0.505],
    sun_up_deg: 38.7,
};

/// A sky read by [`shade_table`]: name, coverage, the precipitation (rain, snow, thunder), cloud
/// type and the light.
type ShadeSky = (&'static str, f32, [f32; 3], f32, &'static SkyLight);

/// Skies read. The cloudy weather's own choice (0.352) stands between the types forced on it. The
/// precipitating skies are lit as the cloudy one, as no capture of their own light was taken: their
/// absolute luminance means little, and the change from the fix is what they are here for.
const SHADE_SKIES: [ShadeSky; 10] = [
    ("cloudy, type 0", 0.70, [0.0; 3], 0.0, &CLOUDY_LIGHT),
    ("cloudy, type 0.5", 0.70, [0.0; 3], 0.5, &CLOUDY_LIGHT),
    ("cloudy, as chosen (0.352)", 0.70, [0.0; 3], 0.352, &CLOUDY_LIGHT),
    ("cloudy, type 1", 0.70, [0.0; 3], 1.0, &CLOUDY_LIGHT),
    ("pleasant, type 0", 0.40, [0.0; 3], 0.0, &PLEASANT_LIGHT),
    ("pleasant, type 0.5", 0.40, [0.0; 3], 0.5, &PLEASANT_LIGHT),
    ("pleasant, type 1", 0.40, [0.0; 3], 1.0, &PLEASANT_LIGHT),
    ("rain, type 0", 0.86, [1.0, 0.0, 0.0], 0.0, &CLOUDY_LIGHT),
    ("snow, type 0", 0.80, [0.0, 1.0, 0.0], 0.0, &CLOUDY_LIGHT),
    ("thunder, type 0", 0.86, [1.0, 0.0, 0.5], 0.0, &CLOUDY_LIGHT),
];
const SHADE_PITCH_DEG: f32 = 14.0;

/// A sky for [`shade_table`]: the deck's own state, lit by `light`.
fn shade_sky(coverage: f32, [rain, snow, thunder]: [f32; 3], cloud_type: f32, origin: [f32; 2], light: &SkyLight) -> SkyCubeParams {
    let mut sky = dome(coverage, rain, snow, thunder, cloud_type, origin, light.sun_up_deg);
    let vec4 = |[r, g, b]: [f32; 3]| [r, g, b, 0.0];
    sky.sky_zenith = vec4(light.zenith);
    sky.sky_horizon = vec4(light.horizon);
    sky.sky_lower = vec4(light.lower);
    sky.sun_illuminance = vec4(light.illuminance);
    sky
}
/// Window radii, pixels, for the structure at fine, middle and coarse scales.
const SHADE_RADII_PX: [usize; 3] = [3, 12, 48];
/// Two neighbours differ by a step when their luminances differ by more than this share.
const SHADE_STEP: f32 = 0.05;
/// Every this many cloud pixels go into the percentiles.
const SHADE_PERCENTILE_STRIDE: usize = 7;

/// The mean of `values` over the pixels `mask` covers within `radius` of each, `0` where none is.
fn masked_blur(values: &[f32], mask: &[f32], [w, h]: [usize; 2], radius: usize) -> Vec<f32> {
    let weighted: Vec<f32> = values.iter().zip(mask).map(|(v, m)| v * m).collect();
    let (num, den) = (box_blur(&weighted, w, h, radius), box_blur(mask, w, h, radius));
    num.iter().zip(&den).map(|(n, d)| if *d > 0.0 { n / d } else { 0.0 }).collect()
}

/// What one sky and shading give over every view: sums to be divided out at the end.
#[derive(Default)]
struct Shading {
    pixels: u64,
    cloud: u64,
    luma: f64,
    lumas: Vec<f32>,
    residual: [f64; 3],
    depth_residual: [f64; 3],
    pairs: u64,
    steps: u64,
}

/// One row of [`shade_table`], kept for its gates.
struct ShadeRow {
    sky: &'static str,
    variant: &'static str,
    mean: f64,
    structure: [f64; 3],
    ratio: f64,
}

/// How much more structure a sheet's shading holds at every scale than it did before the shading
/// fix, at the least; and how far its lights may lie past a cumulus's of the same sky.
const SHADE_GAIN_MIN: f64 = 1.5;
const SHADE_RATIO_OVER_CUMULUS_MAX: f64 = 1.25;
/// How far the fix may move the cloud's mean luminance, and how far it may move a cumulus's at all.
const SHADE_MEAN_SHIFT_MAX: f64 = 0.10;
const SHADE_CUMULUS_SLACK: f64 = 1.0e-3;

unsafe fn shade_table(rig: &mut Rig<'_>, passes: &Passes) -> Result<()> {
    // SAFETY: the whole body of the `unsafe fn`, under the caller's contract.
    unsafe {
        let mut rows: Vec<ShadeRow> = Vec::new();
        let size = VIEW.map(|v| v as usize);
        let [w, h] = size;
        println!(
            "| Sky | Shading | Cloud px | Mean luma | p90/p10 | Structure {} px | {} px | {} px | Steps | Depth structure {} px (m) | {} px | {} px |\n|---|---|---|---|---|---|---|---|---|---|---|---|",
            SHADE_RADII_PX[0], SHADE_RADII_PX[1], SHADE_RADII_PX[2], SHADE_RADII_PX[0], SHADE_RADII_PX[1], SHADE_RADII_PX[2]
        );
        for (sky_name, coverage, precipitation, cloud_type, light) in SHADE_SKIES {
            for (pass, (variant, _)) in passes.shades.iter().zip(SHADES) {
                let mut sum = Shading::default();
                for (o, origin) in ORIGINS.into_iter().enumerate() {
                    for (a, azimuth) in AZIMUTHS_DEG.into_iter().enumerate() {
                        let sky = || shade_sky(coverage, precipitation, cloud_type, origin, light);
                        let read = |rig: &mut Rig<'_>, channel: f32| -> Result<Vec<f32>> {
                            let mut push = view_push_at(azimuth, SHADE_PITCH_DEG);
                            push[3] = channel;
                            rig.run(pass, sky(), &push)
                        };
                        let alpha = read(rig, 0.0)?;
                        let luma = read(rig, 1.0)?;
                        let depth: Vec<f32> = read(rig, 2.0)?.iter().map(|d| d * 16_384.0).collect();
                        let mask: Vec<f32> = alpha.iter().map(|a| f32::from(*a >= OPAQUE)).collect();
                        sum.pixels += mask.len() as u64;
                        let covered = mask.iter().filter(|m| **m > 0.0).count();
                        sum.cloud += covered as u64;
                        let view_luma: f64 = luma.iter().zip(&mask).map(|(l, m)| f64::from(l * m)).sum();
                        sum.luma += view_luma;
                        for i in (0..mask.len()).step_by(SHADE_PERCENTILE_STRIDE) {
                            if mask[i] > 0.0 {
                                sum.lumas.push(luma[i]);
                            }
                        }
                        for (k, radius) in SHADE_RADII_PX.into_iter().enumerate() {
                            let (near, far) = (masked_blur(&luma, &mask, size, radius), masked_blur(&depth, &mask, size, radius));
                            for i in 0..mask.len() {
                                if mask[i] > 0.0 {
                                    sum.residual[k] += f64::from((luma[i] - near[i]).powi(2));
                                    sum.depth_residual[k] += f64::from((depth[i] - far[i]).powi(2));
                                }
                            }
                        }
                        for y in 0..h {
                            for x in 0..w {
                                let i = y * w + x;
                                if mask[i] == 0.0 {
                                    continue;
                                }
                                for j in [if x + 1 < w { Some(i + 1) } else { None }, if y + 1 < h { Some(i + w) } else { None }]
                                    .into_iter()
                                    .flatten()
                                {
                                    if mask[j] > 0.0 {
                                        sum.pairs += 1;
                                        sum.steps += u64::from((luma[j] - luma[i]).abs() > SHADE_STEP * luma[i].max(1.0e-4));
                                    }
                                }
                            }
                        }
                        // The first view of each sky and shading, for the eye: the luminance over
                        // twice the view's mean, and the distance over its far end.
                        if o == 0 && a == 3 && covered > 0 {
                            let scale = 2.0 * (view_luma / covered as f64) as f32;
                            let name = |what: &str| format!("shade_{what}_{sky_name}_{variant}").replace([' ', ',', '(', ')'], "_");
                            dump_grey(&name("luma"), VIEW, &luma.iter().zip(&mask).map(|(l, m)| l * m / scale).collect::<Vec<_>>())?;
                            if variant == "shipping" {
                                dump_grey(&name("depth"), VIEW, &depth.iter().zip(&mask).map(|(d, m)| (d - 4_000.0) / 8_000.0 * m).collect::<Vec<_>>())?;
                            }
                        }
                    }
                }
                if sum.cloud == 0 {
                    println!("| {sky_name} | {variant} | 0% | - | - | - | - | - | - | - | - | - |");
                    continue;
                }
                let covered = sum.cloud as f64;
                let mean = sum.luma / covered;
                sum.lumas.sort_unstable_by(f32::total_cmp);
                let percentile = |p: usize| sum.lumas[(sum.lumas.len() * p / 100).min(sum.lumas.len() - 1)];
                rows.push(ShadeRow {
                    sky: sky_name,
                    variant,
                    mean,
                    structure: sum.residual.map(|r| (r / covered).sqrt() / mean),
                    ratio: f64::from(percentile(90) / percentile(10).max(1.0e-6)),
                });
                let structure: Vec<String> =
                    sum.residual.iter().map(|r| format!("{:.3}", (r / covered).sqrt() / mean)).collect();
                let depth: Vec<String> =
                    sum.depth_residual.iter().map(|r| format!("{:.0}", (r / covered).sqrt())).collect();
                println!(
                    "| {sky_name} | {variant} | {:.1}% | {mean:.4} | {:.2} | {} | {:.1}% | {} |",
                    100.0 * covered / sum.pixels as f64,
                    percentile(90) / percentile(10).max(1.0e-6),
                    structure.join(" | "),
                    100.0 * sum.steps as f64 / sum.pairs.max(1) as f64,
                    depth.join(" | "),
                );
            }
        }
        // Gates for the shading fix. Each sky's shipped row against its row before the fix.
        let row = |sky: &str, variant: &str| {
            rows.iter().find(|r| r.sky == sky && r.variant == variant).expect("a row for every sky and shading")
        };
        for (sky, _, _, cloud_type, light) in SHADE_SKIES {
            let (now, before) = (row(sky, "shipping"), row(sky, "before the shading fix"));
            if cloud_type >= 1.0 {
                // A cumulus takes none of it.
                ensure!(
                    now.structure.iter().zip(before.structure).all(|(a, b)| (a - b).abs() < SHADE_CUMULUS_SLACK)
                        && (now.ratio - before.ratio).abs() < 1.0e-2,
                    "the shading fix moved the cumulus of {sky}"
                );
                continue;
            }
            for k in 0..3 {
                ensure!(
                    now.structure[k] >= SHADE_GAIN_MIN * before.structure[k],
                    "{sky}: structure at {} px is {:.3}, not {SHADE_GAIN_MIN}x the {:.3} it was",
                    SHADE_RADII_PX[k],
                    now.structure[k],
                    before.structure[k]
                );
            }
            ensure!(
                (now.mean / before.mean - 1.0).abs() < SHADE_MEAN_SHIFT_MAX,
                "{sky}: the fix moved the cloud's mean luminance from {:.4} to {:.4}",
                before.mean,
                now.mean
            );
            // Not past the cumulus of the same weather, whose lights and darks are the most the engine draws.
            let cumulus = SHADE_SKIES
                .iter()
                .find(|(_, _, _, t, other)| *t >= 1.0 && std::ptr::eq(*other, light))
                .map(|(name, ..)| row(name, "shipping"));
            if let Some(cumulus) = cumulus {
                ensure!(
                    now.ratio <= SHADE_RATIO_OVER_CUMULUS_MAX * cumulus.ratio,
                    "{sky}: lights over darks {:.2}, past {SHADE_RATIO_OVER_CUMULUS_MAX}x the cumulus's {:.2}",
                    now.ratio,
                    cumulus.ratio
                );
            }
        }
        // A stratus keeps its more even base: less structure than the stratocumulus of its sky.
        for (stratus, stratocumulus) in [("cloudy, type 0", "cloudy, type 0.5"), ("pleasant, type 0", "pleasant, type 0.5")] {
            ensure!(
                row(stratus, "shipping").structure[2] < row(stratocumulus, "shipping").structure[2],
                "{stratus} is no more even than {stratocumulus}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_box_blur_averages_its_window_and_shrinks_it_at_the_borders() {
    let image = [0.0, 0.0, 6.0, 0.0, 0.0, 0.0];
    // A 6x1 image, radius 1: the window is three wide, two at the ends.
    let blurred = box_blur(&image, 6, 1, 1);
    assert_eq!(blurred, [0.0, 2.0, 2.0, 2.0, 0.0, 0.0]);
    // Down the columns of a 1x3 image the same way.
    assert_eq!(box_blur(&[3.0, 0.0, 0.0], 1, 3, 1), [1.5, 1.0, 0.0]);
}

#[test]
fn decorrelation_is_zero_for_a_copy_one_for_noise_and_two_for_an_inversion() {
    let series = [0.1, 0.9, 0.4, 0.7, 0.2, 0.8];
    let measure = |map: fn(f32) -> f32| {
        let mut m = Moments::default();
        for v in series {
            m.add(v, map(v));
        }
        m.decorrelation().unwrap()
    };
    assert!(measure(|v| v * 3.0 + 1.0).abs() < 1.0e-9, "a rescaled copy is the same series");
    assert!((measure(|v| -v) - 2.0).abs() < 1.0e-9);
    let mut constant = Moments::default();
    for v in series {
        constant.add(v, 0.5);
    }
    assert_eq!(constant.decorrelation(), None, "a constant series has no correlation");
}

#[test]
fn the_opaque_gate_passes_a_deck_that_follows_its_coverage_and_fails_the_cliff() {
    let rows = |points: &[(f32, f64)]| -> Vec<(f32, f64, String)> {
        points.iter().map(|&(c, o)| (c, o, format!("{c:.2}"))).collect()
    };
    // The sheet as shipped: opaque a little over coverage all the way to a full deck.
    let followed = [(0.20, 0.248), (0.40, 0.460), (0.55, 0.599), (0.70, 0.744), (0.75, 0.775), (0.86, 0.877), (1.0, 1.0)];
    assert!(opaque_follows_coverage(&rows(&followed)).is_ok());
    // The sheet before the fix: 68% at 0.70, then a full deck from 0.75.
    let cliff = [(0.55, 0.599), (0.70, 0.680), (0.75, 1.0), (0.86, 1.0)];
    let error = opaque_follows_coverage(&rows(&cliff)).unwrap_err().to_string();
    assert!(error.contains("0.75"), "{error}");
    // A deck that is within 0.1 of every coverage but steps between two of them also fails.
    let step = [(0.40, 0.31), (0.50, 0.59)];
    assert!(opaque_follows_coverage(&rows(&step)).unwrap_err().to_string().contains("steps"));
}

#[test]
fn a_crossing_is_measured_from_the_last_clear_to_the_first_opaque_pixel() {
    let mut widths = Vec::new();
    crossings(
        [0.0, 0.0, 0.5, 0.5, 0.95, 0.95, 0.5, 0.5, 0.05, 0.5, 0.05].into_iter(),
        &mut widths,
    );
    // Up over three pixels, down over three; the half-opaque bump is no edge.
    assert_eq!(widths, [3, 3]);
}

#[test]
#[ignore = "requires a Vulkan device; run with --ignored --nocapture"]
fn cloud_deck_metrics() -> Result<()> {
    run_on_device(deck_table)
}

#[test]
#[ignore = "requires a Vulkan device; run with --ignored --nocapture"]
fn cloud_deck_motion() -> Result<()> {
    run_on_device(motion_table)
}

#[test]
#[ignore = "requires a Vulkan device; run with --ignored --nocapture"]
fn cloud_deck_consistency() -> Result<()> {
    run_on_device(consistency_table)
}

#[test]
#[ignore = "requires a Vulkan device; run with --ignored --nocapture"]
fn cloud_deck_section() -> Result<()> {
    run_on_device(section_table)
}

#[test]
#[ignore = "requires a Vulkan device; run with --ignored --nocapture"]
fn cloud_deck_cost() -> Result<()> {
    run_on_device(cost_table)
}

#[test]
#[ignore = "requires a Vulkan device; run with --ignored --nocapture"]
fn cloud_deck_repeat() -> Result<()> {
    run_on_device(repeat_table)
}

#[test]
#[ignore = "requires a Vulkan device; run with --ignored --nocapture"]
fn cloud_deck_shade() -> Result<()> {
    run_on_device(shade_table)
}

fn run_on_device(table: Table) -> Result<()> {
    // SAFETY: this isolated function owns the instance and device; every
    // submission is waited before readback or destruction.
    unsafe {
        let entry = ash::Entry::load()?;
        let instance = entry.create_instance(
            &vk::InstanceCreateInfo::default()
                .application_info(&vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3)),
            None,
        )?;
        let (physical, family) = instance
            .enumerate_physical_devices()?
            .into_iter()
            .find_map(|p| {
                instance
                    .get_physical_device_queue_family_properties(p)
                    .iter()
                    .position(|q| {
                        q.queue_flags
                            .contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
                    })
                    .map(|i| (p, i as u32))
            })
            .expect("graphics+compute device");
        println!(
            "device: {:?}",
            instance
                .get_physical_device_properties(physical)
                .device_name_as_c_str()?
        );
        let features =
            vk::PhysicalDeviceFeatures::default().shader_storage_image_extended_formats(true);
        // The sky include declares the engine's bindless texture array, and the
        // noise upload records synchronization2 barriers.
        let mut indexing = vk::PhysicalDeviceVulkan12Features::default()
            .runtime_descriptor_array(true)
            .shader_sampled_image_array_non_uniform_indexing(true)
            .descriptor_binding_partially_bound(true);
        let mut core13 = vk::PhysicalDeviceVulkan13Features::default().synchronization2(true);
        let device = instance.create_device(
            physical,
            &vk::DeviceCreateInfo::default()
                .enabled_features(&features)
                .push_next(&mut indexing)
                .push_next(&mut core13)
                .queue_create_infos(&[vk::DeviceQueueCreateInfo::default()
                    .queue_family_index(family)
                    .queue_priorities(&[1.0])]),
            None,
        )?;
        let allocator =
            crate::vulkan::allocator::create_allocator(&instance, &device, physical, false)?;
        let tick_ns = instance.get_physical_device_properties(physical).limits.timestamp_period;
        let valid_bits = instance.get_physical_device_queue_family_properties(physical)[family as usize]
            .timestamp_valid_bits;
        let result = measure(&device, &allocator, family, (tick_ns, valid_bits), table);
        device.device_wait_idle()?;
        drop(allocator);
        device.destroy_device(None);
        instance.destroy_instance(None);
        result
    }
}

unsafe fn measure(
    device: &ash::Device,
    allocator: &SharedAllocator,
    family: u32,
    (tick_ns, valid_bits): (f32, u32),
    table: Table,
) -> Result<()> {
    // SAFETY: the whole body of the `unsafe fn`, under the caller's contract.
    unsafe {
        let raw_queue = device.get_device_queue(family, 0);
        let queue = std::sync::Mutex::new(raw_queue);
        let pool = device.create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .queue_family_index(family)
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
            None,
        )?;
        let mut noise = CloudNoiseVolumes::new(device, allocator, &queue, pool)?;
        let views = noise.views();

        let kinds = [
            vk::DescriptorType::STORAGE_IMAGE,
            vk::DescriptorType::UNIFORM_BUFFER,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            vk::DescriptorType::STORAGE_BUFFER,
        ];
        let bindings: Vec<_> = kinds
            .iter()
            .enumerate()
            .map(|(i, kind)| compute_binding(i as u32, *kind))
            .collect();
        let set_layout = device.create_descriptor_set_layout(
            &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
            None,
        )?;
        // Set 1 stays empty: no cloud layer is textured here, so it is bound
        // for validity and never sampled.
        let flags = [vk::DescriptorBindingFlags::PARTIALLY_BOUND];
        let mut binding_flags =
            vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
        let texture_binding = [compute_binding(
            0,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
        )];
        let texture_layout = device.create_descriptor_set_layout(
            &vk::DescriptorSetLayoutCreateInfo::default()
                .bindings(&texture_binding)
                .push_next(&mut binding_flags),
            None,
        )?;
        // Five passes, two a probe, seven of the cost table, one a shading, then the empty texture set.
        let set_layouts: Vec<_> = std::iter::repeat_n(set_layout, 5 + 2 * PROBES.len() + 9 + SHADES.len())
            .chain([texture_layout])
            .collect();
        let pipeline_sets = [set_layout, texture_layout];
        let layout = device.create_pipeline_layout(
            &vk::PipelineLayoutCreateInfo::default()
                .set_layouts(&pipeline_sets)
                .push_constant_ranges(&[vk::PushConstantRange::default()
                    .stage_flags(vk::ShaderStageFlags::COMPUTE)
                    .size(48)]),
            None,
        )?;
        let sizes: Vec<_> = kinds
            .iter()
            // One spare of each covers the empty texture set's sampler.
            .map(|kind| vk::DescriptorPoolSize {
                ty: *kind,
                descriptor_count: set_layouts.len() as u32,
            })
            .collect();
        let descriptors = device.create_descriptor_pool(
            &vk::DescriptorPoolCreateInfo::default()
                .max_sets(set_layouts.len() as u32)
                .pool_sizes(&sizes),
            None,
        )?;
        let sets = device.allocate_descriptor_sets(
            &vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(descriptors)
                .set_layouts(&set_layouts),
        )?;

        let params = GpuBuffer::create_host_visible(
            device,
            allocator,
            std::mem::size_of::<SkyCubeParams>() as vk::DeviceSize,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
        )?;
        let mut camera_column = GpuBuffer::create_host_visible(
            device,
            allocator,
            4,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let readback = GpuBuffer::create_host_readback(
            device,
            allocator,
            u64::from(VIEW[0] * VIEW[1]).max(u64::from(CLOUD_SHADOW_MAP_SIZE).pow(2)) * 2,
            vk::BufferUsageFlags::TRANSFER_DST,
        )?;

        let make =
            |name: &str, set: vk::DescriptorSet, spv: &[u8], size: [u32; 2]| -> Result<Pass> {
                let pipeline = crate::vulkan::pipeline::create_compute_pipeline(
                    device,
                    vk::PipelineCache::null(),
                    spv,
                    layout,
                    name,
                )?;
                let image = GpuImage::create(
                    device,
                    allocator,
                    &GpuImageDesc::color_2d(
                        name,
                        size[0],
                        size[1],
                        vk::Format::R16_SFLOAT,
                        vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_SRC,
                    ),
                )?;
                let output = [storage_image_info(image.view)];
                let uniform = [whole_buffer(params.buffer, vk::WHOLE_SIZE)];
                let sampled = [views.base, views.detail]
                    .map(|view| [sampled_image_info(views.sampler, view)]);
                let storage = [whole_buffer(camera_column.buffer, vk::WHOLE_SIZE)];
                device.update_descriptor_sets(
                    &[
                        write_storage_image(set, 0, &output),
                        write_uniform_buffer(set, 1, &uniform),
                        write_combined_image_sampler(set, 2, &sampled[0]),
                        write_combined_image_sampler(set, 3, &sampled[1]),
                        write_storage_buffer(set, 4, &storage),
                    ],
                    &[],
                );
                Ok(Pass {
                    pipeline,
                    set,
                    image,
                    size,
                })
            };

        // The view shader is compiled here, from the tree's own includes.
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let view_source = manifest.join("src/vulkan/cloud_noise/view_alpha.comp");
        let shadow_source = manifest.join("shaders/cloud_shadow.comp");
        let compile = |source: &std::path::Path, include_root: &std::path::Path| -> Result<Vec<u8>> {
            let spv_path =
                std::env::temp_dir().join(format!("byro-cloud-metrics-{}.spv", std::process::id()));
            let status = std::process::Command::new("glslangValidator")
                .arg("-V")
                .arg(format!("-I{}", include_root.display()))
                .arg(source)
                .arg("-o")
                .arg(&spv_path)
                .status()?;
            ensure!(status.success(), "{} did not compile", source.display());
            let spv = std::fs::read(&spv_path)?;
            std::fs::remove_file(&spv_path)?;
            Ok(spv)
        };
        let view_spv = compile(&view_source, &manifest.join("shaders"))?;
        // A control: `source` against a copy of the includes with `old` replaced by `new` in `file`.
        let compile_patched =
            |tag: &str, source: &std::path::Path, patches: &[Patch]| -> Result<Vec<u8>> {
                let root = std::env::temp_dir().join(format!("byro-{tag}-{}", std::process::id()));
                write_patched_includes(&manifest.join("shaders/include"), &root.join("include"), patches)?;
                // glslang resolves `#include "include/..."` beside the including file before it
                // looks in `-I`, so a shader that sits next to the real includes would never see
                // the copy. Compile it from the copy's root.
                let beside = root.join(source.file_name().expect("a shader file"));
                std::fs::copy(source, &beside)?;
                let spv = compile(&beside, &root)?;
                std::fs::remove_dir_all(&root)?;
                Ok(spv)
            };
        // The erosion's three-times rise made the body's own.
        let even_spv = compile_patched(
            "even-rate",
            &view_source,
            &[("clouds.glsl", "(position.y - 3.0 * evolution)", "(position.y - evolution)")],
        )?;
        let flat_spv = compile_patched(
            "flat-height",
            &view_source,
            &[(
                "clouds.glsl",
                "(cloud_altitude(position) - CLOUD_LAYER_BOTTOM)",
                "(position.y - CLOUD_LAYER_BOTTOM)",
            )],
        )?;
        let fine_spv = compile_patched(
            "fine-bake",
            &shadow_source,
            &[("shader_constants.glsl", "#define CLOUD_SHADOW_STEPS 10", "#define CLOUD_SHADOW_STEPS 80")],
        )?;

        let shadow = make(
            "cloud shadow",
            sets[0],
            include_bytes!("../../../shaders/cloud_shadow.comp.spv"),
            [CLOUD_SHADOW_MAP_SIZE; 2],
        )?;
        let view = make("view alpha", sets[1], &view_spv, VIEW)?;
        let view_even = make("view alpha, even rate", sets[2], &even_spv, VIEW)?;
        let view_flat = make("view alpha, flat height", sets[3], &flat_spv, VIEW)?;
        let shadow_fine = make("cloud shadow, fine", sets[4], &fine_spv, [CLOUD_SHADOW_MAP_SIZE; 2])?;
        ensure!(
            fine_spv != include_bytes!("../../../shaders/cloud_shadow.comp.spv"),
            "the 80-sample control compiled to the shipping bake"
        );
        ensure!(even_spv != view_spv && flat_spv != view_spv, "a view control compiled to the plain view");
        let section_source = manifest.join("src/vulkan/cloud_noise/section.comp");
        let mut probes = Vec::new();
        for (i, (name, patches)) in PROBES.iter().enumerate() {
            let spv = if patches.is_empty() {
                compile(&section_source, &manifest.join("shaders"))?
            } else {
                compile_patched(name, &section_source, patches)?
            };
            probes.push(Probe {
                name,
                plan: make("plan", sets[5 + 2 * i], &spv, PLAN)?,
                section: make("section", sets[6 + 2 * i], &spv, SECTION)?,
            });
        }
        // The cost table's passes: the march and the bake as shipped and as they were before the fix.
        let march_source = manifest.join("src/vulkan/cloud_noise/march_cost.comp");
        let march_spv = compile(&march_source, &manifest.join("shaders"))?;
        let march_before_spv = compile_patched("march-before", &march_source, &[BEFORE_THE_FIX])?;
        let bake_before_spv = compile_patched("bake-before", &shadow_source, &[BEFORE_THE_FIX])?;
        let shipped_bake = include_bytes!("../../../shaders/cloud_shadow.comp.spv");
        ensure!(
            march_before_spv != march_spv && bake_before_spv != shipped_bake,
            "a cost control compiled to the shipped shader"
        );
        let march_blended_spv = compile_patched("march-blended", &march_source, &[BEFORE_THE_CLIFF_FIX])?;
        let bake_blended_spv = compile_patched("bake-blended", &shadow_source, &[BEFORE_THE_CLIFF_FIX])?;
        ensure!(
            march_blended_spv != march_spv && bake_blended_spv != shipped_bake,
            "the cliff control compiled to the shipped shader"
        );
        let march_unshaded_spv = compile_patched("march-unshaded", &march_source, &BEFORE_THE_SHADING_FIX)?;
        let bake_unshaded_spv = compile_patched("bake-unshaded", &shadow_source, &BEFORE_THE_SHADING_FIX)?;
        ensure!(
            march_unshaded_spv != march_spv && bake_unshaded_spv != shipped_bake,
            "a shading control compiled to the shipped shader"
        );
        let first = 5 + 2 * PROBES.len();
        let costs = Costs {
            march: make("march cost", sets[first], &march_spv, VIEW)?,
            march_before: make("march cost, before the fix", sets[first + 1], &march_before_spv, VIEW)?,
            march_null: make("march cost, again", sets[first + 2], &march_spv, VIEW)?,
            bake_before: make(
                "cloud shadow, before the fix",
                sets[first + 3],
                &bake_before_spv,
                [CLOUD_SHADOW_MAP_SIZE; 2],
            )?,
            bake_null: make("cloud shadow, again", sets[first + 4], shipped_bake, [CLOUD_SHADOW_MAP_SIZE; 2])?,
            march_unshaded: make(
                "march cost, before the shading fix",
                sets[first + 5],
                &march_unshaded_spv,
                VIEW,
            )?,
            bake_unshaded: make(
                "cloud shadow, before the shading fix",
                sets[first + 6],
                &bake_unshaded_spv,
                [CLOUD_SHADOW_MAP_SIZE; 2],
            )?,
            march_blended: make(
                "march cost, before the cliff fix",
                sets[first + 7],
                &march_blended_spv,
                VIEW,
            )?,
            bake_blended: make(
                "cloud shadow, before the cliff fix",
                sets[first + 8],
                &bake_blended_spv,
                [CLOUD_SHADOW_MAP_SIZE; 2],
            )?,
        };
        // The shading table's views: the march with its colour written, as shipped and as each control.
        let shade_source = manifest.join("src/vulkan/cloud_noise/shade.comp");
        let shade_shipped = compile(&shade_source, &manifest.join("shaders"))?;
        let mut shades = Vec::new();
        for (i, (name, patches)) in SHADES.iter().enumerate() {
            let spv = if patches.is_empty() {
                shade_shipped.clone()
            } else {
                let spv = compile_patched(name, &shade_source, patches)?;
                ensure!(spv != shade_shipped, "the {name} control compiled to the shipped shading");
                spv
            };
            shades.push(make("shade", sets[first + 9 + i], &spv, VIEW)?);
        }
        let mut passes = Passes {
            shadow,
            view,
            view_even,
            view_flat,
            shadow_fine,
            probes,
            costs,
            shades,
        };

        let cmd = device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
                .command_buffer_count(1),
        )?[0];
        let mut rig = Rig {
            device,
            queue: raw_queue,
            cmd,
            fence: device.create_fence(&vk::FenceCreateInfo::default(), None)?,
            layout,
            texture_set: *sets.last().expect("the texture set"),
            params,
            readback,
            queries: device.create_query_pool(
                &vk::QueryPoolCreateInfo::default()
                    .query_type(vk::QueryType::TIMESTAMP)
                    .query_count(TIMED_QUERIES),
                None,
            )?,
            tick_ms: f64::from(tick_ns) * 1.0e-6,
            tick_mask: if valid_bits >= 64 { u64::MAX } else { (1u64 << valid_bits) - 1 },
        };
        ensure!(valid_bits > 0, "the queue family writes no timestamps");

        // A gate that fails still tears the rig down, so its message is the failure and not a leak.
        let result = table(&mut rig, &passes);

        device.destroy_query_pool(rig.queries, None);
        device.destroy_fence(rig.fence, None);
        rig.params.destroy(device, allocator);
        rig.readback.destroy(device, allocator);
        camera_column.destroy(device, allocator);
        let probe_passes = passes
            .probes
            .iter_mut()
            .flat_map(|probe| [&mut probe.plan, &mut probe.section]);
        for pass in [
            &mut passes.shadow,
            &mut passes.view,
            &mut passes.view_even,
            &mut passes.view_flat,
            &mut passes.shadow_fine,
            &mut passes.costs.march,
            &mut passes.costs.march_before,
            &mut passes.costs.march_null,
            &mut passes.costs.bake_before,
            &mut passes.costs.bake_null,
            &mut passes.costs.march_unshaded,
            &mut passes.costs.bake_unshaded,
            &mut passes.costs.march_blended,
            &mut passes.costs.bake_blended,
        ]
        .into_iter()
        .chain(probe_passes)
        .chain(passes.shades.iter_mut())
        {
            device.destroy_pipeline(pass.pipeline, None);
            pass.image.destroy(device, allocator);
        }
        device.destroy_descriptor_pool(descriptors, None);
        device.destroy_pipeline_layout(layout, None);
        device.destroy_descriptor_set_layout(set_layout, None);
        device.destroy_descriptor_set_layout(texture_layout, None);
        noise.destroy(device, allocator);
        device.destroy_command_pool(pool, None);
        result
    }
}
