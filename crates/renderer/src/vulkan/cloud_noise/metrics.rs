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
//! Run:
//! `cargo test -p byroredux-renderer --lib cloud_deck_metrics -- --ignored --nocapture`
//! `cargo test -p byroredux-renderer --lib cloud_deck_motion -- --ignored --nocapture`

use super::CloudNoiseVolumes;
use crate::shader_constants::{
    CLOUD_OVERCAST_ONSET, CLOUD_OVERCAST_OPTICAL_DEPTH, CLOUD_SHADOW_EDGE_FADE,
    CLOUD_SHADOW_MAP_SIZE, CLOUD_STRATIFORM_FULL, CLOUD_STRATIFORM_START, WORKGROUP_X, WORKGROUP_Y,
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
const TYPE_SWEEP: [(f32, [f32; 3]); 2] = [(0.40, [0.0, 0.5, 1.0]), (0.70, [0.0, 0.5, 1.0])];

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
}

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
    // The last pixel that was decidedly clear or decidedly opaque.
    let mut last: Option<(usize, bool)> = None;
    for (i, alpha) in line.enumerate() {
        let opaque = alpha >= OPAQUE;
        if opaque || alpha <= CLEAR {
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
    let (a, p) = (azimuth.to_radians(), PITCH_DEG.to_radians());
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

/// `include/` copied to `to`, with the erosion's three-times rise made the
/// body's own, for the control pass.
fn write_even_rate_includes(from: &std::path::Path, to: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))?;
        }
    }
    let clouds = to.join("clouds.glsl");
    let source = std::fs::read_to_string(&clouds)?;
    ensure!(
        source.matches("(position.y - 3.0 * evolution)").count() == 1,
        "clouds.glsl no longer raises the erosion at three times the body's rate in one place"
    );
    std::fs::write(
        clouds,
        source.replace("(position.y - 3.0 * evolution)", "(position.y - evolution)"),
    )?;
    Ok(())
}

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
        let result = measure(&device, &allocator, family, table);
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
        let set_layouts = [set_layout, set_layout, set_layout, texture_layout];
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
                descriptor_count: 4,
            })
            .collect();
        let descriptors = device.create_descriptor_pool(
            &vk::DescriptorPoolCreateInfo::default()
                .max_sets(4)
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
        let compile_view = |include_root: &std::path::Path| -> Result<Vec<u8>> {
            let spv_path =
                std::env::temp_dir().join(format!("byro-view-alpha-{}.spv", std::process::id()));
            let status = std::process::Command::new("glslangValidator")
                .arg("-V")
                .arg(format!("-I{}", include_root.display()))
                .arg(manifest.join("src/vulkan/cloud_noise/view_alpha.comp"))
                .arg("-o")
                .arg(&spv_path)
                .status()?;
            ensure!(status.success(), "view_alpha.comp did not compile");
            let spv = std::fs::read(&spv_path)?;
            std::fs::remove_file(&spv_path)?;
            Ok(spv)
        };
        let view_spv = compile_view(&manifest.join("shaders"))?;
        let even_root = std::env::temp_dir().join(format!("byro-even-rate-{}", std::process::id()));
        write_even_rate_includes(&manifest.join("shaders/include"), &even_root.join("include"))?;
        let even_spv = compile_view(&even_root)?;
        std::fs::remove_dir_all(&even_root)?;

        let shadow = make(
            "cloud shadow",
            sets[0],
            include_bytes!("../../../shaders/cloud_shadow.comp.spv"),
            [CLOUD_SHADOW_MAP_SIZE; 2],
        )?;
        let view = make("view alpha", sets[1], &view_spv, VIEW)?;
        let view_even = make("view alpha, even rate", sets[2], &even_spv, VIEW)?;
        let mut passes = Passes {
            shadow,
            view,
            view_even,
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
            texture_set: sets[3],
            params,
            readback,
        };

        table(&mut rig, &passes)?;

        device.destroy_fence(rig.fence, None);
        rig.params.destroy(device, allocator);
        rig.readback.destroy(device, allocator);
        camera_column.destroy(device, allocator);
        for pass in [&mut passes.shadow, &mut passes.view, &mut passes.view_even] {
            device.destroy_pipeline(pass.pipeline, None);
            pass.image.destroy(device, allocator);
        }
        device.destroy_descriptor_pool(descriptors, None);
        device.destroy_pipeline_layout(layout, None);
        device.destroy_descriptor_set_layout(set_layout, None);
        device.destroy_descriptor_set_layout(texture_layout, None);
        noise.destroy(device, allocator);
        device.destroy_command_pool(pool, None);
    }
    Ok(())
}
