//! Scene-linear capture — copies composite's render-resolution scene image
//! to a staging buffer, averages a stated number of consecutive frames on
//! the CPU and writes a 32-bit-float RGB OpenEXR (M51 PTR-OUT-001, M-LIGHT
//! RLT-REF-007).
//!
//! Third sibling of [`super::screenshot`] and [`super::depth_capture`] and
//! shaped like them: a request the outside world sets, a copy recorded
//! inside the frame's command buffer, and a readback at the top of the
//! *next* frame once the all-slots fence wait proves the GPU is done.
//!
//! The copy is recorded between composite and bloom (`record_post_passes`),
//! so the image is scene-linear radiance before bloom, exposure, grading
//! and tone mapping. For the raw debug views (`direct_only`,
//! `indirect_only`, …) composite's `rawDebug` early return writes the raw
//! main-pass value into the same image, so the capture holds exactly the
//! quantity the view names. The presented PNG that `screenshot` writes is
//! untouched (PTR-OUT-005).
//!
//! A capture may instead tap TAA's resolved output ([`LinearCaptureTap::PostTaa`]):
//! post-bloom and post-reconstruction, the image the temporal gates measure
//! (M-LIGHT RLT-SHD-002, -006, -010), recorded right after the TAA dispatch.
//! It exists only when TAA ran that frame (a `final` view, no latched TAA
//! failure); otherwise the capture records nothing and its caller times out.
//!
//! Single consumer (the `--linear-capture` CLI), so like the depth capture it
//! carries no owner tag and no generation.

use super::VulkanContext;
use ash::vk;
use std::path::{Path, PathBuf};

/// Bytes per texel of the composite scene image (`HDR_FORMAT`,
/// `R16G16B16A16_SFLOAT`). The readback decode below hardcodes this layout;
/// `linear_capture_texel_layout_matches_hdr_format` pins it.
const SCENE_TEXEL_BYTES: usize = 8;
const DENOISER_CAPTURE_BYTES_PER_PIXEL: usize = 52;
const R0_CAPTURE_BYTES_PER_PIXEL: usize = 12;

/// `OverlayResources`' linear-capture group: the capture in progress, its
/// staging buffer (owns device memory; freed by
/// `destroy_linear_capture_staging`), the extent recorded at copy time (the
/// same REG-02 / #1448 reason as the twins) and the last outcome.
#[derive(Default)]
pub(super) struct LinearCaptureState {
    job: Option<LinearCaptureJob>,
    staging: Option<(
        vk::Buffer,
        gpu_allocator::vulkan::Allocation,
        vk::DeviceSize,
    )>,
    pending_readback: Option<vk::Extent2D>,
    /// The copy `linear_capture_record_copy*` just recorded into this frame's
    /// command buffer, staged until `queue_submit` returns `Ok` (#6811). A
    /// tail `Err` site discards the command buffer, so promoting at record
    /// time would arm a readback (and count a frame) for a copy the GPU never
    /// ran, averaging stale or uninitialised staging bytes into the EXR.
    pending_copy: Option<vk::Extent2D>,
    debug_flags_before_capture: Option<u32>,
    outcome: Option<Result<LinearCaptureReport, String>>,
}

/// Where a capture reads the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinearCaptureTap {
    /// Composite's output before bloom: scene-linear radiance with no
    /// temporal reconstruction (RLT-REF-007, RLT-REF-020).
    #[default]
    PreBloom,
    /// TAA's resolved output: after bloom and temporal reconstruction.
    PostTaa,
    /// SVGF feature inputs, moments and à-trous output before composite.
    Denoiser,
    /// Raw indirect average and validity mask outside the SVGF history.
    R0Target,
}

/// A capture in progress: the frames still owed and the running sum.
pub(super) struct LinearCaptureJob {
    path: PathBuf,
    tap: LinearCaptureTap,
    frames_target: u32,
    frames_recorded: u32,
    frames_read: u32,
    extent: Option<vk::Extent2D>,
    /// Per-pixel RGB sum over the frames read so far, in f64 so a long
    /// average does not lose the low bits of a dim pixel.
    sum: Vec<f64>,
    denoiser_layers: Option<Vec<LinearExrLayer>>,
    target: Option<LinearCaptureTarget>,
    r0_background: Vec<u8>,
    metadata: Vec<(String, String)>,
    nonfinite: u64,
}

/// R0 float-average and validity mask paired with a denoiser input capture.
#[derive(Debug, Clone, PartialEq)]
pub struct LinearCaptureTarget {
    pub width: u32,
    pub height: u32,
    pub target_tier: String,
    pub target_frames: u32,
    pub rgb: Vec<f32>,
    /// One byte per pixel. Zero excludes the pixel from R0 scoring.
    pub r0_valid: Vec<u8>,
    /// Header metadata exported by the R0 capture.
    pub metadata: Vec<(String, String)>,
}

/// What a finished capture wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct LinearCaptureReport {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    /// Consecutive frames averaged into the image.
    pub frames: u32,
    /// Channel samples that were NaN or infinite. They are counted here and
    /// contribute zero to the average, so one bad frame cannot poison the
    /// mean; any non-zero count is a finding, never noise.
    pub nonfinite_samples: u64,
    /// The exact key/value record embedded in the EXR and mirrored by the
    /// binary's renderer-evaluation sidecars.
    pub metadata: Vec<(String, String)>,
}

impl VulkanContext {
    /// Start a capture of the next `frames` consecutive frames into `path`, read
    /// at `tap`. Replaces any capture still in progress. `frames` is clamped to ≥ 1.
    pub fn request_linear_capture_at(
        &mut self,
        path: impl Into<PathBuf>,
        frames: u32,
        tap: LinearCaptureTap,
    ) {
        self.request_linear_capture_at_with_metadata(path, frames, tap, Vec::new());
    }

    /// Start a linear capture with string metadata written into the EXR header.
    pub fn request_linear_capture_at_with_metadata(
        &mut self,
        path: impl Into<PathBuf>,
        frames: u32,
        tap: LinearCaptureTap,
        metadata: Vec<(String, String)>,
    ) {
        self.request_capture(path.into(), frames, tap, None, metadata);
    }

    /// Start a single-frame denoiser capture paired with an R0 target.
    pub fn request_denoiser_capture_at(
        &mut self,
        path: impl Into<PathBuf>,
        target: LinearCaptureTarget,
        metadata: Vec<(String, String)>,
    ) {
        self.request_capture(
            path.into(),
            1,
            LinearCaptureTap::Denoiser,
            Some(target),
            metadata,
        );
    }

    fn request_capture(
        &mut self,
        path: PathBuf,
        frames: u32,
        tap: LinearCaptureTap,
        target: Option<LinearCaptureTarget>,
        metadata: Vec<(String, String)>,
    ) {
        if tap == LinearCaptureTap::R0Target {
            if self
                .overlay
                .linear_capture
                .debug_flags_before_capture
                .is_none()
            {
                self.overlay.linear_capture.debug_flags_before_capture =
                    Some(self.render_debug_flags);
            }
            self.render_debug_flags |= crate::shader_constants::DBG_DISABLE_SVGF;
        }
        self.overlay.linear_capture.outcome = None;
        self.overlay.linear_capture.job = Some(LinearCaptureJob {
            path,
            tap,
            frames_target: frames.max(1),
            frames_recorded: 0,
            frames_read: 0,
            extent: None,
            sum: Vec::new(),
            denoiser_layers: None,
            target,
            r0_background: Vec::new(),
            metadata,
            nonfinite: 0,
        });
    }

    /// The outcome of the last finished capture, once.
    pub fn take_linear_capture_outcome(&mut self) -> Option<Result<LinearCaptureReport, String>> {
        self.overlay.linear_capture.outcome.take()
    }

    /// Accumulate the copy recorded last frame and, once every requested
    /// frame is in, write the EXR. Called at the top of `draw_frame()` after
    /// the all-slots fence wait, beside the screenshot and depth readbacks.
    pub(super) fn linear_capture_finish_readback(&mut self) {
        let Some(extent) = self.overlay.linear_capture.pending_readback.take() else {
            return;
        };
        let texels = extent.width as usize * extent.height as usize;
        let tap = self.overlay.linear_capture.job.as_ref().map(|job| job.tap);
        let bytes_per_pixel = match tap {
            Some(LinearCaptureTap::Denoiser) => DENOISER_CAPTURE_BYTES_PER_PIXEL,
            Some(LinearCaptureTap::R0Target) => R0_CAPTURE_BYTES_PER_PIXEL,
            _ => SCENE_TEXEL_BYTES,
        };
        let expected = texels * bytes_per_pixel;
        // Disjoint field borrows only (staging, job, device): the failure
        // path below needs `&mut self`, so it runs after this block ends.
        let failure = {
            let Some((_, ref allocation, _)) = self.overlay.linear_capture.staging else {
                return;
            };
            let Some(job) = self.overlay.linear_capture.job.as_mut() else {
                return;
            };
            // #2740 / REN-D4-04 — the fence makes the copy complete, not
            // host-visible; `GpuToCpu` prefers `HOST_CACHED`. Same shared
            // helper as the screenshot and depth readbacks; no-op when
            // coherent.
            if let Err(e) = super::super::buffer::invalidate_allocation(&self.device, allocation) {
                log::warn!("Linear capture invalidate failed: {e} — samples may be stale");
            }
            match allocation.mapped_slice() {
                None => Some("staging buffer not mapped".to_string()),
                Some(slice) if slice.len() < expected => {
                    Some(format!("staging too small: {} < {expected}", slice.len()))
                }
                Some(_) if job.tap == LinearCaptureTap::Denoiser && job.frames_target != 1 => {
                    Some("denoiser captures must contain exactly one frame".to_owned())
                }
                Some(slice) if job.tap == LinearCaptureTap::Denoiser => {
                    match decode_denoiser_capture(&slice[..expected], extent) {
                        Ok((layers, nonfinite, history_age_mean)) => {
                            job.denoiser_layers = Some(layers);
                            job.nonfinite += nonfinite;
                            job.frames_read = 1;
                            job.metadata.push((
                                "svgf_history_age_mean".to_owned(),
                                format!("{history_age_mean:.6}"),
                            ));
                            None
                        }
                        Err(error) => Some(error),
                    }
                }
                Some(slice) if job.tap == LinearCaptureTap::R0Target => {
                    match decode_r0_target_capture(&slice[..expected], extent) {
                        Ok((rgb, background, nonfinite)) => {
                            if job.sum.is_empty() {
                                job.sum = vec![0.0; rgb.len()];
                                job.r0_background = background;
                            } else {
                                debug_assert_eq!(job.sum.len(), rgb.len());
                                debug_assert_eq!(job.r0_background.len(), background.len());
                                for (background, frame_background) in
                                    job.r0_background.iter_mut().zip(background)
                                {
                                    *background &= frame_background;
                                }
                            }
                            for (sum, value) in job.sum.iter_mut().zip(rgb) {
                                *sum += f64::from(value);
                            }
                            job.nonfinite += nonfinite;
                            job.frames_read += 1;
                            if job.frames_read < job.frames_target {
                                return;
                            }
                            None
                        }
                        Err(error) => Some(error),
                    }
                }
                Some(slice) => {
                    if job.sum.len() != texels * 3 {
                        job.sum = vec![0.0; texels * 3];
                    }
                    job.nonfinite += accumulate_rgba16f(&slice[..expected], &mut job.sum);
                    job.frames_read += 1;
                    if job.frames_read < job.frames_target {
                        return;
                    }
                    None
                }
            }
        };
        if let Some(reason) = failure {
            self.fail_linear_capture(reason);
            return;
        }

        let job = self
            .overlay
            .linear_capture
            .job
            .take()
            .expect("checked above");
        let outcome = finish_linear_capture(job, extent);
        match &outcome {
            Ok(report) => log::info!(
                "Linear capture: {}x{}, {} frames, {} non-finite → {}",
                report.width,
                report.height,
                report.frames,
                report.nonfinite_samples,
                report.path.display()
            ),
            Err(e) => log::warn!("Linear capture failed: {e}"),
        }
        self.overlay.linear_capture.outcome = Some(outcome);
        self.restore_capture_debug_flags();
    }

    fn fail_linear_capture(&mut self, reason: String) {
        log::warn!("Linear capture failed: {reason}");
        self.overlay.linear_capture.job = None;
        self.overlay.linear_capture.outcome = Some(Err(reason));
        self.restore_capture_debug_flags();
    }

    fn restore_capture_debug_flags(&mut self) {
        if let Some(flags) = self
            .overlay
            .linear_capture
            .debug_flags_before_capture
            .take()
        {
            self.render_debug_flags = flags;
        }
    }

    /// If a capture still owes frames, record the copy from composite's
    /// scene image for `frame` into the staging buffer.
    ///
    /// # Safety
    ///
    /// `cmd` must be recording and outside any render pass, after this
    /// frame's composite render pass and before bloom. Composite leaves the
    /// scene image in `SHADER_READ_ONLY_OPTIMAL`, with its outgoing subpass
    /// dependency making the colour writes visible to `TRANSFER` reads; this
    /// function restores that layout before returning, so bloom, the
    /// exposure meter, TAA and the native bridge see what they expect
    /// whether or not a capture ran.
    pub(super) unsafe fn linear_capture_record_copy(
        &mut self,
        cmd: vk::CommandBuffer,
        frame: usize,
    ) {
        let Some((extent, staging_buffer)) =
            self.linear_capture_copy_target(LinearCaptureTap::PreBloom)
        else {
            return;
        };
        let Some(scene_image) = self.post.composite.as_ref().map(|c| c.scene_image(frame)) else {
            self.fail_linear_capture("composite pipeline absent".to_string());
            return;
        };

        let range = super::super::descriptors::color_subresource_single_mip();
        let to_src = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
            .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(scene_image)
            .subresource_range(range);
        let restore = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_READ)
            .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::TRANSFER_READ)
            .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(scene_image)
            .subresource_range(range);
        let region = full_copy_region(extent);

        // SAFETY: `cmd` is recording outside any render pass (caller
        // contract). `scene_image` is this frame's live composite target in
        // `SHADER_READ_ONLY_OPTIMAL`; the barriers bracket the single copy
        // and restore that layout, and nothing else touches the image in
        // between. `staging_buffer` is `TRANSFER_DST`, at least
        // `buffer_size` bytes, and not read by the host until the next
        // frame's all-slots fence wait.
        unsafe {
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_src],
            );
            self.device.cmd_copy_image_to_buffer(
                cmd,
                scene_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                staging_buffer,
                &[region],
            );
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COMPUTE_SHADER
                    | vk::PipelineStageFlags::FRAGMENT_SHADER
                    | vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[restore],
            );
        }

        self.linear_capture_copy_recorded(extent);
    }

    /// The post-TAA tap: copy this frame's resolved TAA output. Call right
    /// after a recorded TAA dispatch.
    ///
    /// # Safety
    ///
    /// `cmd` must be recording outside any render pass, after this frame's
    /// TAA dispatch. TAA leaves its output in `GENERAL` behind a
    /// compute-write → shader-read barrier; the copy only reads it in that
    /// layout, so it changes nothing the upscale tap or next frame's TAA
    /// expect.
    pub(super) unsafe fn linear_capture_record_copy_post_taa(
        &mut self,
        cmd: vk::CommandBuffer,
        frame: usize,
    ) {
        let Some((extent, staging_buffer)) =
            self.linear_capture_copy_target(LinearCaptureTap::PostTaa)
        else {
            return;
        };
        let Some((image, taa_extent)) = self.post.taa.as_ref().map(|taa| {
            (
                taa.output_image(frame),
                vk::Extent2D {
                    width: taa.width,
                    height: taa.height,
                },
            )
        }) else {
            self.fail_linear_capture("TAA pipeline absent".to_string());
            return;
        };
        if taa_extent != extent {
            self.fail_linear_capture(format!(
                "TAA output {}x{} is not the render extent {}x{}",
                taa_extent.width, taa_extent.height, extent.width, extent.height
            ));
            return;
        }
        let to_transfer = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
            .old_layout(vk::ImageLayout::GENERAL)
            .new_layout(vk::ImageLayout::GENERAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(super::super::descriptors::color_subresource_single_mip());
        // SAFETY: caller contract above. `image` is this frame's TAA history
        // slot in `GENERAL`; the barrier orders the dispatch's writes before
        // the transfer read, and the copy is read-only, so no restore is
        // needed. `staging_buffer` is as in `linear_capture_record_copy`.
        unsafe {
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_transfer],
            );
            self.device.cmd_copy_image_to_buffer(
                cmd,
                image,
                vk::ImageLayout::GENERAL,
                staging_buffer,
                &[full_copy_region(extent)],
            );
        }
        self.linear_capture_copy_recorded(extent);
    }

    /// Copy all SVGF feature inputs, its moments and the à-trous output into
    /// one packed staging buffer for the one-frame denoiser quality capture.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass after temporal and spatial
    /// dispatch. The image transitions below restore the layouts required by
    /// the frame's subsequent composite and by next-frame history sampling.
    pub(super) unsafe fn linear_capture_record_copy_denoiser(
        &mut self,
        cmd: vk::CommandBuffer,
        frame: usize,
    ) {
        let Some((extent, staging_buffer)) =
            self.linear_capture_copy_target(LinearCaptureTap::Denoiser)
        else {
            return;
        };
        if self.swapchain.depth_format != vk::Format::D32_SFLOAT {
            self.fail_linear_capture(format!(
                "denoiser capture needs D32_SFLOAT depth, found {:?}",
                self.swapchain.depth_format
            ));
            return;
        }
        let Some(svgf) = self.post.svgf.as_ref() else {
            self.fail_linear_capture("SVGF pipeline is absent".to_owned());
            return;
        };
        let Some(gbuffer) = self.post.gbuffer.as_ref() else {
            self.fail_linear_capture("G-buffer is absent".to_owned());
            return;
        };
        let [color, moments, output] = svgf.linear_capture_images(frame);
        let range = super::super::descriptors::color_subresource_single_mip();
        let depth_range = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::DEPTH,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let sources = [
            (
                color,
                0,
                vk::ImageLayout::GENERAL,
                vk::AccessFlags::SHADER_WRITE,
                vk::ImageAspectFlags::COLOR,
            ),
            (
                moments,
                16,
                vk::ImageLayout::GENERAL,
                vk::AccessFlags::SHADER_WRITE,
                vk::ImageAspectFlags::COLOR,
            ),
            (
                gbuffer.normal_image(frame),
                24,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                vk::ImageAspectFlags::COLOR,
            ),
            (
                self.swapchain.depth_image,
                28,
                vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
                vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE | vk::AccessFlags::SHADER_READ,
                vk::ImageAspectFlags::DEPTH,
            ),
            (
                gbuffer.albedo_image(frame),
                32,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                vk::ImageAspectFlags::COLOR,
            ),
            (
                gbuffer.motion_image(frame),
                36,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                vk::ImageAspectFlags::COLOR,
            ),
            (
                gbuffer.mesh_id_image(frame),
                40,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                vk::ImageAspectFlags::COLOR,
            ),
            (
                output,
                44,
                vk::ImageLayout::GENERAL,
                vk::AccessFlags::SHADER_WRITE,
                vk::ImageAspectFlags::COLOR,
            ),
        ];
        let to_transfer: Vec<_> = sources
            .iter()
            .map(|(image, _, old_layout, src_access, aspect)| {
                vk::ImageMemoryBarrier::default()
                    .src_access_mask(*src_access)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                    .old_layout(*old_layout)
                    .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(*image)
                    .subresource_range(if *aspect == vk::ImageAspectFlags::DEPTH {
                        depth_range
                    } else {
                        range
                    })
            })
            .collect();
        let restore: Vec<_> = sources
            .iter()
            .map(|(image, _, old_layout, _, aspect)| {
                let (dst_access, layout) = match *old_layout {
                    vk::ImageLayout::GENERAL if *image == output => {
                        (vk::AccessFlags::SHADER_READ, vk::ImageLayout::GENERAL)
                    }
                    vk::ImageLayout::GENERAL => (
                        vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE,
                        vk::ImageLayout::GENERAL,
                    ),
                    other => (
                        if *aspect == vk::ImageAspectFlags::DEPTH {
                            vk::AccessFlags::SHADER_READ
                        } else {
                            vk::AccessFlags::SHADER_READ
                        },
                        other,
                    ),
                };
                vk::ImageMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::TRANSFER_READ)
                    .dst_access_mask(dst_access)
                    .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .new_layout(layout)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(*image)
                    .subresource_range(if *aspect == vk::ImageAspectFlags::DEPTH {
                        depth_range
                    } else {
                        range
                    })
            })
            .collect();
        let region = |offset, aspect_mask| {
            vk::BufferImageCopy::default()
                .buffer_offset(offset)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
                .image_extent(vk::Extent3D {
                    width: extent.width,
                    height: extent.height,
                    depth: 1,
                })
        };
        // SAFETY: each source is live at the render extent, has TRANSFER_SRC
        // usage, and is in the listed layout. Barriers make writes visible,
        // copies use the exact format byte offsets defined by the decoder, and
        // the restore barriers return every source to its original layout.
        unsafe {
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                    | vk::PipelineStageFlags::COMPUTE_SHADER
                    | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS
                    | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &to_transfer,
            );
            for (image, offset, _, _, aspect) in sources {
                self.device.cmd_copy_image_to_buffer(
                    cmd,
                    image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    staging_buffer,
                    &[region(
                        extent.width as u64 * extent.height as u64 * offset as u64,
                        aspect,
                    )],
                );
            }
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                    | vk::PipelineStageFlags::COMPUTE_SHADER
                    | vk::PipelineStageFlags::FRAGMENT_SHADER
                    | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS
                    | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &restore,
            );
        }
        self.linear_capture_copy_recorded(extent);
    }

    /// Copy raw indirect radiance, depth and mesh IDs for an R0 target sample.
    /// The request temporarily forces `DBG_DISABLE_SVGF` so no history can
    /// enter the target average.
    ///
    /// # Safety
    /// `cmd` is recording after the main render pass, outside a render pass.
    /// The images are in their render-pass final layouts and are restored after
    /// the transfer read.
    pub(super) unsafe fn linear_capture_record_copy_r0_target(
        &mut self,
        cmd: vk::CommandBuffer,
        frame: usize,
    ) {
        let Some((extent, staging_buffer)) =
            self.linear_capture_copy_target(LinearCaptureTap::R0Target)
        else {
            return;
        };
        if self.swapchain.depth_format != vk::Format::D32_SFLOAT {
            self.fail_linear_capture(format!(
                "R0 capture needs D32_SFLOAT depth, found {:?}",
                self.swapchain.depth_format
            ));
            return;
        }
        let Some(gbuffer) = self.post.gbuffer.as_ref() else {
            self.fail_linear_capture("G-buffer is absent".to_owned());
            return;
        };
        let sources = [
            (
                gbuffer.raw_indirect_image(frame),
                0usize,
                vk::ImageAspectFlags::COLOR,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            ),
            (
                self.swapchain.depth_image,
                4usize,
                vk::ImageAspectFlags::DEPTH,
                vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
                vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE | vk::AccessFlags::SHADER_READ,
            ),
            (
                gbuffer.mesh_id_image(frame),
                8usize,
                vk::ImageAspectFlags::COLOR,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            ),
        ];
        let range = |aspect_mask| vk::ImageSubresourceRange {
            aspect_mask,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let to_transfer: Vec<_> = sources
            .iter()
            .map(|(image, _, aspect, old_layout, src_access)| {
                vk::ImageMemoryBarrier::default()
                    .src_access_mask(*src_access)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                    .old_layout(*old_layout)
                    .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(*image)
                    .subresource_range(range(*aspect))
            })
            .collect();
        let restore: Vec<_> = sources
            .iter()
            .map(|(image, _, aspect, layout, _)| {
                vk::ImageMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::TRANSFER_READ)
                    .dst_access_mask(vk::AccessFlags::SHADER_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .new_layout(*layout)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(*image)
                    .subresource_range(range(*aspect))
            })
            .collect();
        // SAFETY: source images are live at the render extent with TRANSFER_SRC
        // usage; barriers use their current layouts and restore them afterward.
        unsafe {
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                    | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS
                    | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &to_transfer,
            );
            for (image, offset, aspect, _, _) in sources {
                self.device.cmd_copy_image_to_buffer(
                    cmd,
                    image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    staging_buffer,
                    &[vk::BufferImageCopy::default()
                        .buffer_offset(extent.width as u64 * extent.height as u64 * offset as u64)
                        .buffer_row_length(0)
                        .buffer_image_height(0)
                        .image_subresource(vk::ImageSubresourceLayers {
                            aspect_mask: aspect,
                            mip_level: 0,
                            base_array_layer: 0,
                            layer_count: 1,
                        })
                        .image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
                        .image_extent(vk::Extent3D {
                            width: extent.width,
                            height: extent.height,
                            depth: 1,
                        })],
                );
            }
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COMPUTE_SHADER
                    | vk::PipelineStageFlags::FRAGMENT_SHADER
                    | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS
                    | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &restore,
            );
        }
        self.linear_capture_copy_recorded(extent);
    }

    /// The extent and staging buffer for this frame's copy, if a capture
    /// from `tap` still owes frames. Fails the capture on an extent change.
    fn linear_capture_copy_target(
        &mut self,
        tap: LinearCaptureTap,
    ) -> Option<(vk::Extent2D, vk::Buffer)> {
        let job = self.overlay.linear_capture.job.as_ref()?;
        if job.tap != tap || job.frames_recorded >= job.frames_target {
            return None;
        }
        let extent = self.frame_extents.render;
        if let Some(first) = job.extent
            && first != extent
        {
            self.fail_linear_capture(format!(
                "render extent changed mid-capture: {}x{} → {}x{}",
                first.width, first.height, extent.width, extent.height
            ));
            return None;
        }
        let bytes_per_pixel = match tap {
            LinearCaptureTap::Denoiser => DENOISER_CAPTURE_BYTES_PER_PIXEL,
            LinearCaptureTap::R0Target => R0_CAPTURE_BYTES_PER_PIXEL,
            LinearCaptureTap::PreBloom | LinearCaptureTap::PostTaa => SCENE_TEXEL_BYTES,
        };
        let buffer_size = extent.width as vk::DeviceSize
            * extent.height as vk::DeviceSize
            * bytes_per_pixel as vk::DeviceSize;
        self.ensure_linear_capture_staging(buffer_size);
        let Some((staging_buffer, _, _)) = self.overlay.linear_capture.staging.as_ref() else {
            self.fail_linear_capture("staging buffer creation failed".to_string());
            return None;
        };
        Some((extent, *staging_buffer))
    }

    /// Stage the copy just recorded; `promote_linear_capture_copy` commits it
    /// once the submit succeeded (#6811).
    fn linear_capture_copy_recorded(&mut self, extent: vk::Extent2D) {
        self.overlay.linear_capture.pending_copy = Some(extent);
    }

    /// Drop a staged copy whose command buffer never reached the queue. Called
    /// at the top of `draw_frame`, beside `discard_pending_skip_clear_latches`,
    /// so a frame that bails or whose submit failed commits nothing (#6811).
    pub(super) fn discard_pending_linear_capture_copy(&mut self) {
        self.overlay.linear_capture.pending_copy = None;
    }

    /// Commit the staged copy: count the recorded frame and arm the readback
    /// the next frame's `linear_capture_finish_readback` consumes. Runs once
    /// `queue_submit` has returned `Ok` (#6811), beside `promote_skip_clear_latches`.
    pub(super) fn promote_linear_capture_copy(&mut self) {
        let Some(extent) = self.overlay.linear_capture.pending_copy.take() else {
            return;
        };
        if let Some(job) = self.overlay.linear_capture.job.as_mut() {
            job.frames_recorded += 1;
            job.extent = Some(extent);
        }
        self.overlay.linear_capture.pending_readback = Some(extent);
    }

    fn ensure_linear_capture_staging(&mut self, required_size: vk::DeviceSize) {
        if let Some((_, _, existing)) = &self.overlay.linear_capture.staging {
            if *existing >= required_size {
                return;
            }
            self.destroy_linear_capture_staging();
        }
        self.overlay.linear_capture.staging = super::helpers::create_staging_buffer(
            &self.device,
            self.allocator.as_ref(),
            required_size,
            "linear-capture-staging",
        );
    }

    /// Free the linear-capture staging buffer under the contract on
    /// [`super::helpers::destroy_staging_buffer`], shared with the
    /// screenshot and depth-capture twins.
    pub(super) fn destroy_linear_capture_staging(&mut self) {
        let staging = self.overlay.linear_capture.staging.take();
        super::helpers::destroy_staging_buffer(&self.device, self.allocator.as_ref(), staging);
    }
}

/// One whole-image, tightly packed colour copy of mip 0.
fn full_copy_region(extent: vk::Extent2D) -> vk::BufferImageCopy {
    vk::BufferImageCopy::default()
        .buffer_offset(0)
        .buffer_row_length(0)
        .buffer_image_height(0)
        .image_subresource(vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        })
        .image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
        .image_extent(vk::Extent3D {
            width: extent.width,
            height: extent.height,
            depth: 1,
        })
}

/// Add one RGBA16F frame's RGB to `sum` (three f64 per texel, alpha
/// dropped). Returns the number of non-finite channel samples, which add 0.
fn accumulate_rgba16f(bytes: &[u8], sum: &mut [f64]) -> u64 {
    let mut nonfinite = 0u64;
    for (texel, out) in bytes
        .as_chunks::<SCENE_TEXEL_BYTES>()
        .0
        .iter()
        .zip(sum.as_chunks_mut::<3>().0)
    {
        for (channel, slot) in out.iter_mut().enumerate() {
            let bits = u16::from_le_bytes([texel[channel * 2], texel[channel * 2 + 1]]);
            let value = half::f16::from_bits(bits).to_f32();
            if value.is_finite() {
                *slot += f64::from(value);
            } else {
                nonfinite += 1;
            }
        }
    }
    nonfinite
}

/// Decode the packed one-frame SVGF capture layout into named RGB layers.
/// The offsets follow `DENOISER_CAPTURE_BYTES_PER_PIXEL` in the copy recorder.
fn decode_denoiser_capture(
    bytes: &[u8],
    extent: vk::Extent2D,
) -> Result<(Vec<LinearExrLayer>, u64, f64), String> {
    let pixels = extent.width as usize * extent.height as usize;
    let expected = pixels * DENOISER_CAPTURE_BYTES_PER_PIXEL;
    if bytes.len() != expected {
        return Err(format!(
            "denoiser staging has {} bytes, expected {expected}",
            bytes.len()
        ));
    }

    const COLOR: usize = 0;
    const MOMENTS: usize = 16;
    const NORMAL: usize = 24;
    const DEPTH: usize = 28;
    const ALBEDO: usize = 32;
    const MOTION: usize = 36;
    const MESH_ID: usize = 40;
    const OUTPUT: usize = 44;
    let mut nonfinite = 0u64;
    let mut history_age_sum = 0.0f64;
    let mut layers = Vec::with_capacity(10);

    let mut color = Vec::with_capacity(pixels * 3);
    let mut variance = Vec::with_capacity(pixels * 3);
    let mut age = Vec::with_capacity(pixels * 3);
    let mut normal = Vec::with_capacity(pixels * 3);
    let mut depth = Vec::with_capacity(pixels * 3);
    let mut albedo = Vec::with_capacity(pixels * 3);
    let mut motion = Vec::with_capacity(pixels * 3);
    let mut meshid = Vec::with_capacity(pixels * 3);
    let mut alpha_blend = Vec::with_capacity(pixels * 3);
    let mut output = Vec::with_capacity(pixels * 3);

    for pixel in 0..pixels {
        let base = pixel * DENOISER_CAPTURE_BYTES_PER_PIXEL;
        let mut sample = |value: f32| {
            if value.is_finite() {
                value
            } else {
                nonfinite += 1;
                0.0
            }
        };
        for channel in 0..3 {
            color.push(sample(read_f32(bytes, base + COLOR + channel * 4)));
        }
        let mu1 = sample(read_f16(bytes, base + MOMENTS));
        let mu2 = sample(read_f16(bytes, base + MOMENTS + 2));
        let history_age = sample(read_f16(bytes, base + MOMENTS + 4));
        history_age_sum += f64::from(history_age);
        let variance_value = sample((mu2 - mu1 * mu1).max(0.0));
        variance.extend([variance_value; 3]);
        age.extend([history_age; 3]);

        let oct_x = i16::from_le_bytes([bytes[base + NORMAL], bytes[base + NORMAL + 1]]);
        let oct_y = i16::from_le_bytes([bytes[base + NORMAL + 2], bytes[base + NORMAL + 3]]);
        normal.extend([decode_snorm16(oct_x), decode_snorm16(oct_y), 0.0]);

        let z = sample(read_f32(bytes, base + DEPTH));
        depth.extend([z; 3]);
        let packed_albedo =
            u32::from_le_bytes(bytes[base + ALBEDO..base + ALBEDO + 4].try_into().unwrap());
        albedo.extend([
            sample(decode_ufloat(packed_albedo & 0x7ff, 6)),
            sample(decode_ufloat((packed_albedo >> 11) & 0x7ff, 6)),
            sample(decode_ufloat((packed_albedo >> 22) & 0x3ff, 5)),
        ]);
        motion.extend([
            sample(read_f16(bytes, base + MOTION)),
            sample(read_f16(bytes, base + MOTION + 2)),
            0.0,
        ]);
        let id = u32::from_le_bytes(
            bytes[base + MESH_ID..base + MESH_ID + 4]
                .try_into()
                .unwrap(),
        );
        meshid.extend([id as f32; 3]);
        let alpha_blend_value = if id & 0x8000_0000 != 0 { 1.0 } else { 0.0 };
        alpha_blend.extend([alpha_blend_value; 3]);
        for channel in 0..3 {
            output.push(sample(read_f16(bytes, base + OUTPUT + channel * 2)));
        }
    }

    for (name, rgb) in [
        ("color", color),
        ("variance", variance),
        ("age", age),
        ("normal", normal),
        ("depth", depth),
        ("albedo", albedo),
        ("motion", motion),
        ("meshid", meshid),
        ("alpha_blend", alpha_blend),
        ("output", output),
    ] {
        layers.push(LinearExrLayer::new(name, rgb));
    }
    Ok((layers, nonfinite, history_age_sum / pixels.max(1) as f64))
}

fn read_f32(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("four-byte sample"),
    )
}

fn read_f16(bytes: &[u8], offset: usize) -> f32 {
    let bits = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
    half::f16::from_bits(bits).to_f32()
}

fn decode_snorm16(value: i16) -> f32 {
    (value as f32 / i16::MAX as f32).max(-1.0)
}

/// Decode one unsigned floating-point channel used by B10G11R11_UFLOAT.
fn decode_ufloat(bits: u32, mantissa_bits: u32) -> f32 {
    let mantissa_mask = (1u32 << mantissa_bits) - 1;
    let mantissa = bits & mantissa_mask;
    let exponent = (bits >> mantissa_bits) & 0x1f;
    match exponent {
        0 if mantissa == 0 => 0.0,
        0 => (mantissa as f32 / (1u32 << mantissa_bits) as f32) * 2.0f32.powi(1 - 15),
        0x1f if mantissa == 0 => f32::INFINITY,
        0x1f => f32::NAN,
        _ => {
            (1.0 + mantissa as f32 / (1u32 << mantissa_bits) as f32)
                * 2.0f32.powi(exponent as i32 - 15)
        }
    }
}

/// Decode one raw-indirect/depth/mesh-ID R0 frame. The background layer is
/// kept separately so the paired material-eligibility capture can add only
/// primary surfaces that satisfy the RCG-VAL-002 predicate.
fn decode_r0_target_capture(
    bytes: &[u8],
    extent: vk::Extent2D,
) -> Result<(Vec<f32>, Vec<u8>, u64), String> {
    let pixels = extent.width as usize * extent.height as usize;
    let expected = pixels * R0_CAPTURE_BYTES_PER_PIXEL;
    if bytes.len() != expected {
        return Err(format!(
            "R0 staging has {} bytes, expected {expected}",
            bytes.len()
        ));
    }
    let mut rgb = Vec::with_capacity(pixels * 3);
    let mut background = Vec::with_capacity(pixels);
    let mut nonfinite = 0u64;
    for pixel in 0..pixels {
        let base = pixel * R0_CAPTURE_BYTES_PER_PIXEL;
        let packed = u32::from_le_bytes(bytes[base..base + 4].try_into().unwrap());
        for (bits, mantissa) in [
            (packed & 0x7ff, 6),
            ((packed >> 11) & 0x7ff, 6),
            ((packed >> 22) & 0x3ff, 5),
        ] {
            let value = decode_ufloat(bits, mantissa);
            if value.is_finite() {
                rgb.push(value);
            } else {
                nonfinite += 1;
                rgb.push(0.0);
            }
        }
        let depth = f32::from_le_bytes(bytes[base + 4..base + 8].try_into().unwrap());
        let mesh_id = u32::from_le_bytes(bytes[base + 8..base + 12].try_into().unwrap());
        let clear_background = mesh_id == 0 && depth.is_finite() && depth.abs() <= f32::EPSILON;
        background.push(u8::from(clear_background));
    }
    Ok((rgb, background, nonfinite))
}

fn exclude_alpha_blended_surfaces(r0_valid: &mut [u8], alpha_blend: &[f32]) -> Result<(), String> {
    if alpha_blend.len() != r0_valid.len() * 3 {
        return Err(format!(
            "alpha-blend feature has {} floats for {} R0 mask pixels",
            alpha_blend.len(),
            r0_valid.len()
        ));
    }
    for (valid, alpha_blend) in r0_valid.iter_mut().zip(alpha_blend.chunks_exact(3)) {
        let value = alpha_blend[0];
        if !value.is_finite() || value >= 0.5 || value < 0.0 {
            *valid = 0;
        }
    }
    Ok(())
}

fn finish_linear_capture(
    job: LinearCaptureJob,
    extent: vk::Extent2D,
) -> Result<LinearCaptureReport, String> {
    let mut metadata = job.metadata;
    metadata.push((
        "render_extent".to_owned(),
        format!("{}x{}", extent.width, extent.height),
    ));
    if job.tap == LinearCaptureTap::R0Target {
        let scale = 1.0 / f64::from(job.frames_read.max(1));
        let rgb: Vec<f32> = job.sum.iter().map(|value| (value * scale) as f32).collect();
        metadata.push(("target_tier".to_owned(), "R0".to_owned()));
        metadata.push(("target_frames".to_owned(), job.frames_read.to_string()));
        let background = job
            .r0_background
            .iter()
            .flat_map(|&background| {
                let value = if background != 0 { 1.0 } else { 0.0 };
                [value, value, value]
            })
            .collect();
        let layers = [
            LinearExrLayer::new("target", rgb),
            LinearExrLayer::new("r0_background", background),
        ];
        write_linear_exr_layers(&job.path, extent.width, extent.height, &layers, &metadata)?;
    } else if let Some(mut layers) = job.denoiser_layers {
        let mut target = job
            .target
            .ok_or_else(|| "denoiser capture is missing its R0 target".to_owned())?;
        validate_paired_capture_metadata(&metadata, &target.metadata)?;
        let expected = extent.width as usize * extent.height as usize * 3;
        if target.width != extent.width || target.height != extent.height {
            return Err(format!(
                "R0 target {}x{} does not match capture {}x{}",
                target.width, target.height, extent.width, extent.height
            ));
        }
        if target.rgb.len() != expected || target.r0_valid.len() != expected / 3 {
            return Err("R0 target or validity mask has the wrong sample count".to_owned());
        }
        if target.target_tier != "R0" || target.target_frames == 0 {
            return Err("denoiser quality target must be a positive-frame R0 average".to_owned());
        }
        let alpha_blend = layers
            .iter()
            .find(|layer| layer.name == "alpha_blend")
            .ok_or_else(|| "denoiser capture has no 'alpha_blend' feature layer".to_owned())?;
        exclude_alpha_blended_surfaces(&mut target.r0_valid, &alpha_blend.rgb)?;
        metadata.push(("target_tier".to_owned(), target.target_tier));
        metadata.push(("target_frames".to_owned(), target.target_frames.to_string()));
        let mask = target
            .r0_valid
            .iter()
            .flat_map(|&valid| {
                let value = if valid != 0 { 1.0 } else { 0.0 };
                [value, value, value]
            })
            .collect();
        layers.push(LinearExrLayer::new("target", target.rgb));
        layers.push(LinearExrLayer::new("r0_valid", mask));
        write_linear_exr_layers(&job.path, extent.width, extent.height, &layers, &metadata)?;
    } else {
        let scale = 1.0 / f64::from(job.frames_read.max(1));
        let mean: Vec<f32> = job.sum.iter().map(|v| (v * scale) as f32).collect();
        write_linear_exr_layers(
            &job.path,
            extent.width,
            extent.height,
            &[LinearExrLayer::new("color", mean)],
            &metadata,
        )?;
    }
    Ok(LinearCaptureReport {
        path: job.path,
        width: extent.width,
        height: extent.height,
        frames: job.frames_read,
        nonfinite_samples: job.nonfinite,
        metadata,
    })
}

fn validate_paired_capture_metadata(
    input: &[(String, String)],
    target: &[(String, String)],
) -> Result<(), String> {
    for key in [
        "scene_identity",
        "camera_path",
        "camera_hold_at",
        "camera_position",
        "camera_forward",
        "forced_discontinuity_frame",
        "frames_after_discontinuity",
        "ray_quality_tier",
        "upscaler",
        "jitter_setting",
    ] {
        let input_value = input
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value);
        let target_value = target
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value);
        if input_value.is_none() || input_value != target_value {
            return Err(format!(
                "R0 target metadata mismatch for {key}: input={input_value:?}, target={target_value:?}"
            ));
        }
    }
    Ok(())
}

/// One named 32-bit-float RGB layer for the project's OpenEXR writer.
/// `rgb` is row-major from the top row, three floats per pixel.
#[derive(Debug, Clone, PartialEq)]
pub struct LinearExrLayer {
    pub name: String,
    pub rgb: Vec<f32>,
}

impl LinearExrLayer {
    pub fn new(name: impl Into<String>, rgb: Vec<f32>) -> Self {
        Self {
            name: name.into(),
            rgb,
        }
    }
}

/// The project's OpenEXR writer (M51 PTR-OUT-001): one or more named
/// 32-bit-float RGB layers, scanline encoded in the units the caller hands it.
/// The encoder's output is deterministic, so identical inputs hash identically.
pub fn write_linear_exr(path: &Path, width: u32, height: u32, rgb: &[f32]) -> Result<(), String> {
    write_linear_exr_layers(
        path,
        width,
        height,
        &[LinearExrLayer::new("color", rgb.to_vec())],
        &[],
    )
}

/// Write several named linear RGB images and UTF-8 metadata attributes to one
/// OpenEXR file. Every layer shares the same render extent.
pub fn write_linear_exr_layers(
    path: &Path,
    width: u32,
    height: u32,
    layers: &[LinearExrLayer],
    metadata: &[(String, String)],
) -> Result<(), String> {
    let expected = width as usize * height as usize * 3;
    if layers.is_empty() {
        return Err("EXR needs at least one named layer".to_owned());
    }
    let mut names = std::collections::BTreeSet::new();
    for layer in layers {
        if layer.name.trim().is_empty() {
            return Err("EXR layer name cannot be empty".to_owned());
        }
        if !names.insert(layer.name.as_str()) {
            return Err(format!("duplicate EXR layer name '{}'", layer.name));
        }
        if layer.rgb.len() != expected {
            return Err(format!(
                "EXR layer '{}' has {} floats, expected {expected}",
                layer.name,
                layer.rgb.len()
            ));
        }
    }
    let size = (width as usize, height as usize);
    let exr_layers: Vec<_> = layers
        .iter()
        .map(|layer| {
            use exr::prelude::{
                AnyChannel, AnyChannels, Encoding, FlatSamples, Layer, LayerAttributes, SmallVec,
            };
            let mut channels = SmallVec::new();
            for (channel, name) in ["R", "G", "B"].into_iter().enumerate() {
                let samples = layer.rgb.iter().skip(channel).step_by(3).copied().collect();
                channels.push(AnyChannel::new(name, FlatSamples::F32(samples)));
            }
            Layer::new(
                size,
                LayerAttributes::named(layer.name.as_str()),
                Encoding::FAST_LOSSLESS,
                AnyChannels::sort(channels),
            )
        })
        .collect();
    let mut attributes =
        exr::prelude::ImageAttributes::new(exr::prelude::IntegerBounds::from_dimensions(size));
    for (key, value) in metadata {
        if key.trim().is_empty() {
            return Err("EXR metadata key cannot be empty".to_owned());
        }
        attributes.other.insert(
            exr::prelude::Text::from(key.as_str()),
            exr::prelude::AttributeValue::Text(exr::prelude::Text::from(value.as_str())),
        );
    }
    let image = exr::prelude::Image::from_layers(attributes, exr_layers);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    use exr::prelude::WritableImage;
    image
        .write()
        .to_file(path)
        .map_err(|e| format!("EXR encode/write {}: {e}", path.display()))
}

/// Read named 32-bit-float RGB layers and string metadata from an OpenEXR
/// written by [`write_linear_exr_layers`].
pub fn read_linear_exr_layers(
    path: &Path,
) -> Result<(u32, u32, Vec<LinearExrLayer>, Vec<(String, String)>), String> {
    use exr::prelude::{AttributeValue, read_all_flat_layers_from_file};
    let image = read_all_flat_layers_from_file(path)
        .map_err(|error| format!("read EXR {}: {error}", path.display()))?;
    let first = image
        .layer_data
        .first()
        .ok_or_else(|| format!("EXR {} has no layers", path.display()))?;
    let width = first.size.x() as u32;
    let height = first.size.y() as u32;
    let mut layers = Vec::with_capacity(image.layer_data.len());
    for layer in &image.layer_data {
        if layer.size.x() as u32 != width || layer.size.y() as u32 != height {
            return Err(format!(
                "EXR {} layers have different extents",
                path.display()
            ));
        }
        let name = layer
            .attributes
            .layer_name
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| "color".to_owned());
        let read_channel = |wanted: &str| -> Option<Vec<f32>> {
            layer
                .channel_data
                .list
                .iter()
                .find(|channel| channel.name.to_string() == wanted)
                .map(|channel| channel.sample_data.values_as_f32().collect())
        };
        let red =
            read_channel("R").ok_or_else(|| format!("EXR layer '{name}' has no R channel"))?;
        let green = read_channel("G").unwrap_or_else(|| red.clone());
        let blue = read_channel("B").unwrap_or_else(|| red.clone());
        let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
        for pixel in 0..width as usize * height as usize {
            rgb.extend([red[pixel], green[pixel], blue[pixel]]);
        }
        layers.push(LinearExrLayer::new(name, rgb));
    }
    let mut metadata = std::collections::BTreeMap::new();
    let mut add_attribute =
        |key: &exr::prelude::Text, value: &AttributeValue| -> Result<(), String> {
            let value = match value {
                AttributeValue::Text(text) => text.to_string(),
                other => format!("{other:?}"),
            };
            let key = key.to_string();
            if let Some(previous) = metadata.insert(key.clone(), value.clone())
                && previous != value
            {
                return Err(format!(
                    "EXR metadata attribute '{key}' differs between layers"
                ));
            }
            Ok(())
        };
    for (key, value) in &image.attributes.other {
        add_attribute(key, value)?;
    }
    for layer in &image.layer_data {
        for (key, value) in &layer.attributes.other {
            add_attribute(key, value)?;
        }
    }
    let metadata = metadata.into_iter().collect();
    Ok((width, height, layers, metadata))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vulkan::composite::HDR_FORMAT;

    #[test]
    fn linear_capture_texel_layout_matches_hdr_format() {
        assert_eq!(HDR_FORMAT, vk::Format::R16G16B16A16_SFLOAT);
        assert_eq!(SCENE_TEXEL_BYTES, 4 * 2);
    }

    #[test]
    fn accumulate_decodes_rgb_drops_alpha_and_counts_nonfinite() {
        let texel = |r: f32, g: f32, b: f32, a: f32| -> Vec<u8> {
            [r, g, b, a]
                .iter()
                .flat_map(|v| half::f16::from_f32(*v).to_bits().to_le_bytes())
                .collect()
        };
        let mut bytes = texel(0.5, 2.0, 1024.0, 0.25);
        bytes.extend(texel(f32::NAN, 1.0, f32::INFINITY, 1.0));
        let mut sum = vec![0.0; 6];
        let nonfinite = accumulate_rgba16f(&bytes, &mut sum);
        assert_eq!(nonfinite, 2);
        assert_eq!(sum, vec![0.5, 2.0, 1024.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn exr_writer_round_trips_bit_exact_and_is_deterministic() {
        let dir = std::env::temp_dir().join(format!("byro-exr-{}", std::process::id()));
        let path = dir.join("probe.exr");
        let rgb: Vec<f32> = (0..4 * 3 * 3).map(|i| i as f32 * 0.37 + 1e-4).collect();
        write_linear_exr(&path, 4, 3, &rgb).unwrap();
        let first = std::fs::read(&path).unwrap();
        write_linear_exr(&path, 4, 3, &rgb).unwrap();
        assert_eq!(
            first,
            std::fs::read(&path).unwrap(),
            "EXR output must be deterministic"
        );
        let back = image::load_from_memory(&first).unwrap().into_rgb32f();
        assert_eq!((back.width(), back.height()), (4, 3));
        assert!(
            back.as_raw()
                .iter()
                .zip(&rgb)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert!(write_linear_exr(&path, 4, 3, &rgb[1..]).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn multi_layer_exr_writer_preserves_named_float_layers_and_metadata() {
        let dir = std::env::temp_dir().join(format!("byro-exr-layers-{}", std::process::id()));
        let path = dir.join("probe.exr");
        let color = vec![0.25, 0.5, 0.75, 1.25, 1.5, 1.75];
        let output = vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
        let layers = [
            LinearExrLayer::new("color", color.clone()),
            LinearExrLayer::new("output", output.clone()),
        ];
        let metadata = vec![("bench_mode".to_owned(), "renderer-static".to_owned())];
        write_linear_exr_layers(&path, 2, 1, &layers, &metadata).unwrap();

        let decoded = exr::prelude::read_all_flat_layers_from_file(&path).unwrap();
        assert_eq!(decoded.layer_data.len(), 2);
        let color_layer = decoded
            .layer_data
            .iter()
            .find(|layer| {
                layer
                    .attributes
                    .layer_name
                    .as_ref()
                    .is_some_and(|name| name.to_string() == "color")
            })
            .expect("color layer");
        let red = color_layer
            .channel_data
            .list
            .iter()
            .find(|channel| channel.name.to_string() == "R")
            .expect("red channel");
        let exr::prelude::FlatSamples::F32(samples) = &red.sample_data else {
            panic!("expected float samples");
        };
        assert_eq!(samples, &[0.25, 1.25]);
        let (width, height, round_trip, round_trip_metadata) =
            read_linear_exr_layers(&path).unwrap();
        assert_eq!((width, height), (2, 1));
        assert_eq!(
            round_trip
                .iter()
                .find(|layer| layer.name == "output")
                .unwrap()
                .rgb,
            output
        );
        assert_eq!(round_trip_metadata, metadata);
        assert!(write_linear_exr_layers(&path, 2, 1, &layers, &metadata).is_ok());
        assert!(write_linear_exr_layers(&path, 2, 1, &[], &metadata).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn denoiser_decoder_matches_the_gpu_staging_layout() {
        let mut bytes = vec![0u8; DENOISER_CAPTURE_BYTES_PER_PIXEL];
        for (offset, value) in [(0, 1.0f32), (4, 2.0), (8, 3.0), (28, 4.0)] {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        for (offset, value) in [
            (16, 2.0f32),
            (18, 5.0),
            (20, 255.0),
            (24, 0.25),
            (26, -0.5),
            (36, 0.125),
            (38, -0.25),
            (44, 8.0),
            (46, 9.0),
            (48, 10.0),
        ] {
            bytes[offset..offset + 2]
                .copy_from_slice(&half::f16::from_f32(value).to_bits().to_le_bytes());
        }
        bytes[32..36].copy_from_slice(&(15u32 << 6 | 15u32 << 17 | 15u32 << 27).to_le_bytes());
        bytes[40..44].copy_from_slice(&17u32.to_le_bytes());

        let (layers, nonfinite, age_mean) = decode_denoiser_capture(
            &bytes,
            vk::Extent2D {
                width: 1,
                height: 1,
            },
        )
        .unwrap();
        let layer = |name: &str| layers.iter().find(|layer| layer.name == name).unwrap();
        assert_eq!(layer("color").rgb, [1.0, 2.0, 3.0]);
        assert_eq!(layer("variance").rgb, [1.0, 1.0, 1.0]);
        assert_eq!(layer("age").rgb, [255.0, 255.0, 255.0]);
        assert_eq!(layer("depth").rgb, [4.0; 3]);
        assert_eq!(layer("motion").rgb, [0.125, -0.25, 0.0]);
        assert_eq!(layer("meshid").rgb, [17.0; 3]);
        assert_eq!(layer("alpha_blend").rgb, [0.0; 3]);
        assert_eq!(layer("output").rgb, [8.0, 9.0, 10.0]);
        assert_eq!(nonfinite, 0);
        assert_eq!(age_mean, 255.0);
    }

    #[test]
    fn denoiser_decoder_exports_alpha_blend_bit_without_float_id_rounding() {
        let mut bytes = vec![0u8; DENOISER_CAPTURE_BYTES_PER_PIXEL];
        bytes[40..44].copy_from_slice(&0x8000_0001u32.to_le_bytes());
        let (layers, _, _) = decode_denoiser_capture(
            &bytes,
            vk::Extent2D {
                width: 1,
                height: 1,
            },
        )
        .unwrap();
        let alpha_blend = layers
            .iter()
            .find(|layer| layer.name == "alpha_blend")
            .unwrap();
        assert_eq!(alpha_blend.rgb, [1.0; 3]);
    }

    #[test]
    fn r0_decoder_averaging_input_excludes_alpha_and_keeps_background() {
        let packed = 15u32 << 6 | 15u32 << 17 | 15u32 << 27;
        let mut bytes = Vec::new();
        for mesh_id in [7u32, 0x8000_0007, 0] {
            bytes.extend_from_slice(&packed.to_le_bytes());
            bytes.extend_from_slice(&(if mesh_id == 0 { 0.0f32 } else { 1.0f32 }).to_le_bytes());
            bytes.extend_from_slice(&mesh_id.to_le_bytes());
        }
        let (rgb, valid, nonfinite) = decode_r0_target_capture(
            &bytes,
            vk::Extent2D {
                width: 3,
                height: 1,
            },
        )
        .unwrap();
        assert_eq!(&rgb[..3], &[1.0, 1.0, 1.0]);
        assert_eq!(valid, [0, 0, 1]);
        assert_eq!(nonfinite, 0);
    }

    #[test]
    fn r0_mask_excludes_alpha_blended_no_history_surfaces() {
        let mut valid = [1, 1, 1];
        let alpha_blend = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, f32::NAN, 0.0, 0.0];
        exclude_alpha_blended_surfaces(&mut valid, &alpha_blend).unwrap();
        assert_eq!(valid, [1, 0, 0]);
        assert!(exclude_alpha_blended_surfaces(&mut valid, &[0.0; 2]).is_err());
    }
}
