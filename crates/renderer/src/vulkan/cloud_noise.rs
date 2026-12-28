//! SKYAL — the cloud density volumes, shared by every cloud consumer.
//!
//! The volumetric cloud body (`shaders/include/clouds.glsl`) is marched in
//! two places: once per texel by the sky-cube bake, and once per clear-depth
//! pixel by the composite background. Both must sample the same field or the
//! sky seen directly and the sky seen in a reflection disagree.
//!
//! The volumes therefore belong to neither pipeline. The bake is optional
//! (it may fail under VRAM pressure); composite is mandatory, is rebuilt on
//! every resize, and its descriptor set is not PARTIALLY_BOUND, so it needs
//! valid views unconditionally. A resolution-independent resource owned by
//! the context, created before both, is the one shape that satisfies all of
//! that. It is also small — 128³ + 32³ texels of RGBA8, 8.1 MiB — so there is
//! no degraded mode worth having: failing to create it is an init error.
//!
//! The texels are the cloud deck's own (`generate.rs`); froxel fog keeps its
//! single-channel volumes in `volumetrics/noise.rs`.

pub(crate) mod generate;

use super::allocator::SharedAllocator;
use super::image::{GpuImage, GpuImageDesc};
use super::texture::OneTimeCommandError;
use super::volumetrics::noise::{
    create_density_noise_staging, record_density_noise_upload, release_density_noise_staging,
};
use generate::{CLOUD_BASE_SIZE, CLOUD_DETAIL_SIZE, cloud_base_noise, cloud_detail_noise};
use anyhow::{Context, Result};
use ash::vk;

/// The handles a consumer needs to bind the volumes. `Copy` so it can be
/// passed by value into pipeline constructors and the resize path.
#[derive(Clone, Copy, Debug)]
pub struct CloudNoiseViews {
    pub base: vk::ImageView,
    pub detail: vk::ImageView,
    /// `LINEAR` / `REPEAT` on all three axes — both volumes are generated
    /// tileable, and the march relies on that to advect a world-space field
    /// through them without a seam.
    pub sampler: vk::Sampler,
}

/// VRAM the two RGBA8 volumes hold, in bytes: four per texel of
/// `CLOUD_BASE_SIZE³ + CLOUD_DETAIL_SIZE³`, no mips. Not per frame in flight
/// — one shared pair. Ledgered in `docs/engine/memory-budget.md` (#4300).
pub const fn cloud_noise_bytes() -> u64 {
    let base = CLOUD_BASE_SIZE as u64;
    let detail = CLOUD_DETAIL_SIZE as u64;
    4 * (base * base * base + detail * detail * detail)
}

pub struct CloudNoiseVolumes {
    base: Option<GpuImage>,
    detail: Option<GpuImage>,
    sampler: vk::Sampler,
}

impl CloudNoiseVolumes {
    /// Create both volumes, upload their texels, and leave them in
    /// `SHADER_READ_ONLY_OPTIMAL`.
    ///
    /// # Safety
    ///
    /// Caller must ensure `device`, `queue` and `pool` are valid and live,
    /// the device is not lost, and `pool` belongs to `device`. The images are
    /// created here, so no command buffer can be in flight against them.
    pub unsafe fn new(
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        pool: vk::CommandPool,
    ) -> Result<Self> {
        let mut partial = Self {
            base: None,
            detail: None,
            sampler: vk::Sampler::null(),
        };
        if let Err(error) = partial.create_volumes(device, allocator) {
            // SAFETY: every handle in `partial` was created by this device
            // above and nothing has been submitted against any of them.
            unsafe { partial.destroy(device, allocator) };
            return Err(error);
        }
        let result = partial.upload(device, allocator, queue, pool);
        match result {
            Ok(()) => Ok(partial),
            Err(error) => {
                if OneTimeCommandError::may_be_in_flight(&error) {
                    // #5947 — the upload may still be writing these images;
                    // leak them rather than race a host-side destroy (#4891).
                    std::mem::forget(partial);
                } else {
                    // SAFETY: every handle in `partial` was created by this
                    // device in `create_and_upload`, and the one-time submit
                    // either never ran or was never handed to the queue.
                    unsafe { partial.destroy(device, allocator) };
                }
                Err(error)
            }
        }
    }

    /// Create the images and sampler. Nothing is submitted, so a failure here
    /// leaves `self` safe to [`Self::destroy`] immediately.
    fn create_volumes(&mut self, device: &ash::Device, allocator: &SharedAllocator) -> Result<()> {
        for (is_base, size) in [(true, CLOUD_BASE_SIZE), (false, CLOUD_DETAIL_SIZE)] {
            let image = GpuImage::create(
                device,
                allocator,
                &GpuImageDesc::color_3d(
                    "sky cloud noise",
                    vk::Extent3D {
                        width: size,
                        height: size,
                        depth: size,
                    },
                    // Four bytes per texel — `cloud_noise_bytes` assumes it.
                    vk::Format::R8G8B8A8_UNORM,
                    vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
                ),
            )?;
            if is_base {
                self.base = Some(image);
            } else {
                self.detail = Some(image);
            }
        }

        // SAFETY: fully-populated create info; the handle is owned by `self`
        // from the assignment onward and freed by `destroy`.
        self.sampler = unsafe {
            device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::LINEAR)
                        .min_filter(vk::Filter::LINEAR)
                        .address_mode_u(vk::SamplerAddressMode::REPEAT)
                        .address_mode_v(vk::SamplerAddressMode::REPEAT)
                        .address_mode_w(vk::SamplerAddressMode::REPEAT),
                    None,
                )
                .context("sky cloud noise sampler")?
        };
        Ok(())
    }

    /// Upload the memoized texels. A failure that
    /// [`OneTimeCommandError::may_be_in_flight`] reports leaves the images
    /// possibly still being written.
    fn upload(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        pool: vk::CommandPool,
    ) -> Result<()> {
        // The texels are memoized in `generate`; the staging and copy sequence
        // is `volumetrics::noise`'s (#4344).
        let staging = create_density_noise_staging(
            device,
            allocator,
            [cloud_base_noise(), cloud_detail_noise()],
        )?;

        let images = [
            self.base.as_ref().expect("base noise").image,
            self.detail.as_ref().expect("detail noise").image,
        ];
        let result = super::texture::with_one_time_commands(device, queue, pool, |cmd| {
            let to_dst = images
                .map(|image| super::descriptors::image_barrier_undef_to_transfer_dst(image, 1));
            // SAFETY: `cmd` is recording; both images were created above and
            // are exclusively owned by `self`.
            unsafe {
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::NONE,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &to_dst,
                );
            }

            // SAFETY: the staging buffers are live and fully populated, and
            // both destinations were just moved to TRANSFER_DST_OPTIMAL with
            // matching RGBA8 extents and TRANSFER_DST usage.
            unsafe {
                record_density_noise_upload(
                    device,
                    cmd,
                    &staging,
                    images,
                    [CLOUD_BASE_SIZE, CLOUD_DETAIL_SIZE],
                )
            };

            // Both consumers sample from their own shader stage (compute for
            // the bake, fragment for composite), so publish the transfer
            // writes to every stage that can read them.
            let ready = images.map(|image| {
                super::descriptors::image_barrier_transfer_dst_to_shader_read(image, 1)
            });
            // SAFETY: `cmd` is recording and both images were written by the
            // copies above; this publishes those writes and moves each image
            // into the layout both consumers' descriptors declare.
            unsafe {
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::COMPUTE_SHADER
                        | vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &ready,
                );
            }
            Ok(())
        });

        // #5947 — leak the staging when the submit may still be in flight.
        release_density_noise_staging(device, allocator, staging, &result);
        result
    }

    pub fn views(&self) -> CloudNoiseViews {
        CloudNoiseViews {
            base: self.base.as_ref().expect("cloud base noise").view,
            detail: self.detail.as_ref().expect("cloud detail noise").view,
            sampler: self.sampler,
        }
    }

    /// # Safety
    ///
    /// Caller must ensure `device` and `allocator` are valid and live, the
    /// device is not lost, and that no in-flight command buffer references
    /// these volumes — every consumer holding their views must already be
    /// destroyed, or at least idle.
    pub unsafe fn destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        for mut image in [self.base.take(), self.detail.take()].into_iter().flatten() {
            image.destroy(device, allocator);
        }
        if self.sampler != vk::Sampler::null() {
            // SAFETY: created by this device; no consumer is in flight (see
            // the function's safety contract).
            unsafe { device.destroy_sampler(self.sampler, None) };
            self.sampler = vk::Sampler::null();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::cloud_noise_bytes;

    fn src() -> &'static str {
        crate::source_scan::production_text(include_str!("cloud_noise.rs"))
    }
    const INIT: &str = crate::vulkan::context::INIT_SOURCES;
    const TEARDOWN: &str = include_str!("context/teardown.rs");

    /// The clouds upload their own texels through the froxel pipeline's
    /// staging path, not a second copy of it.
    #[test]
    fn the_volumes_upload_their_own_texels_through_the_shared_path() {
        assert!(
            src().contains("[cloud_base_noise(), cloud_detail_noise()]")
                && src().contains("record_density_noise_upload("),
            "cloud noise must upload cloud_noise/generate.rs through volumetrics/noise.rs",
        );
    }

    /// Both consumers bind these views, so the resource has to exist before
    /// either is constructed — and composite is mandatory with a
    /// non-PARTIALLY_BOUND set, so there is no "construct it later" order.
    #[test]
    fn init_creates_the_volumes_before_both_consumers() {
        let noise = INIT
            .find("CloudNoiseVolumes::new(")
            .expect("init constructs the cloud noise volumes");
        let bake = INIT
            .find("SkyCubePipeline::new(")
            .expect("init constructs the sky-cube bake");
        let composite = INIT
            .find("CompositePipeline::new(")
            .expect("init constructs composite");
        assert!(
            noise < bake && noise < composite,
            "CloudNoiseVolumes must be created before the sky-cube bake and composite, \
             both of which write its views into their descriptor sets at construction",
        );
    }

    /// Composite and the bake both hold these views in descriptor sets, so
    /// the volumes must outlive both.
    #[test]
    fn teardown_destroys_the_volumes_after_both_consumers() {
        let noise = TEARDOWN
            .find("cloud_noise.destroy(")
            .expect("teardown destroys the cloud noise volumes");
        let bake = TEARDOWN
            .find("sky_cube.destroy(")
            .expect("teardown destroys the sky-cube bake");
        let composite = TEARDOWN
            .find("composite.destroy(")
            .expect("teardown destroys composite");
        assert!(
            noise > bake && noise > composite,
            "the cloud noise volumes must be destroyed after every pipeline that binds them",
        );
    }

    /// The march advects a world-space field through the volumes and relies
    /// on them tiling. `CLAMP_TO_EDGE` would smear the last texel slab across
    /// the sky once the field drifted past one tile.
    #[test]
    fn the_sampler_repeats_on_all_three_axes() {
        for axis in ["address_mode_u", "address_mode_v", "address_mode_w"] {
            assert!(
                src().contains(&format!(".{axis}(vk::SamplerAddressMode::REPEAT)")),
                "the cloud noise sampler must REPEAT along {axis}",
            );
        }
    }

    /// CLD-PERF-002 — the cloud feature's added video memory is at most 16 MiB.
    /// The two RGBA8 volumes hold `4 * (CLOUD_BASE_SIZE³ + CLOUD_DETAIL_SIZE³)`
    /// bytes, no mips, shared by every cloud consumer.
    #[test]
    fn cloud_noise_bytes_is_within_the_16_mib_budget() {
        const BUDGET_BYTES: u64 = 16 * 1024 * 1024;
        let bytes = cloud_noise_bytes();
        assert!(
            bytes <= BUDGET_BYTES,
            "cloud noise volumes are {bytes} bytes, over the {BUDGET_BYTES} byte budget"
        );
    }
}

#[cfg(test)]
mod metrics;
