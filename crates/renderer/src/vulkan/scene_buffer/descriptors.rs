//! Per-frame descriptor-set updates (AO + GBuffer + cluster + TLAS).
//!
//! `write_ao_texture` / `write_geometry_buffers` / `write_cluster_buffers` /
//! `write_tlas` + `reset_ray_budget`.

use super::super::allocator::SharedAllocator;
use super::super::descriptors::{
    write_acceleration_structure, write_combined_image_sampler, write_storage_buffer,
};
use super::ray_budget::AdaptiveRayBudget;
use super::*;
use anyhow::Result;
use ash::vk;
use crate::vulkan::descriptors::{sampled_image_info};

impl super::buffers::SceneBuffers {
    /// Write the SSAO texture into the scene descriptor set for a given frame.
    pub fn write_ao_texture(
        &self,
        device: &ash::Device,
        frame_index: usize,
        ao_image_view: vk::ImageView,
        ao_sampler: vk::Sampler,
    ) {
        let image_info = [sampled_image_info(ao_sampler, ao_image_view)];
        let write = write_combined_image_sampler(self.descriptor_sets[frame_index], 7, &image_info);
        unsafe {
            // SAFETY: `device` is live; `descriptor_sets[frame_index]` is device-allocated
            // and live; `write` borrows `image_info`, whose `ao_sampler`/`ao_image_view`
            // are caller-owned live handles, and it stays valid for the whole call. No
            // descriptor copies.
            device.update_descriptor_sets(&[write], &[]);
        }
    }

    /// Write the SKYAL baked sky cubemap (binding 20) into the scene
    /// descriptor set for a given frame.
    ///
    /// `SkyCubePipeline` owns one cube per frame in flight (the #267
    /// cross-frame-hazard reason SSAO's target is per-frame), so this is
    /// called once per frame slot at init with that slot's own `CUBE`
    /// view — not re-written per frame.
    pub fn write_sky_cube(
        &self,
        device: &ash::Device,
        frame_index: usize,
        cube_view: vk::ImageView,
        sampler: vk::Sampler,
        irradiance_buffer: vk::Buffer,
        cloud_shadow: (vk::ImageView, vk::Sampler),
    ) {
        let image_info = [sampled_image_info(sampler, cube_view)];
        let write =
            write_combined_image_sampler(self.descriptor_sets[frame_index], 20, &image_info);
        let sh_info = [vk::DescriptorBufferInfo::default()
            .buffer(irradiance_buffer)
            .range(crate::vulkan::sky_cube::SKY_IRRADIANCE_BYTES)];
        let sh_write = write_storage_buffer(self.descriptor_sets[frame_index], 21, &sh_info);
        let shadow_info = [sampled_image_info(cloud_shadow.1, cloud_shadow.0)];
        let shadow_write =
            write_combined_image_sampler(self.descriptor_sets[frame_index], 24, &shadow_info);
        unsafe {
            // SAFETY: `device` is live; `descriptor_sets[frame_index]` is
            // device-allocated and live; the writes borrow infos whose
            // handles are caller-owned and live for the whole call. No
            // descriptor copies.
            device.update_descriptor_sets(&[write, sh_write, shadow_write], &[]);
        }
    }

    /// Write the soft-particle depth-history texture (binding 15) into the
    /// scene descriptor set for a given frame. The image holds the prior
    /// frame's opaque depth; the effect-shader branch samples it to feather
    /// FX alpha. Sampled as `SHADER_READ_ONLY_OPTIMAL` (the layout the
    /// per-frame copy leaves it in).
    pub fn write_depth_history(
        &self,
        device: &ash::Device,
        frame_index: usize,
        depth_history_view: vk::ImageView,
        depth_history_sampler: vk::Sampler,
    ) {
        let image_info = [sampled_image_info(depth_history_sampler, depth_history_view)];
        let write =
            write_combined_image_sampler(self.descriptor_sets[frame_index], 15, &image_info);
        unsafe {
            // SAFETY: `device` is live; `descriptor_sets[frame_index]` is device-allocated
            // and live; `write` borrows `image_info`, whose depth-history view/sampler are
            // caller-owned live handles, and it stays valid for the whole call. No copies.
            device.update_descriptor_sets(&[write], &[]);
        }
    }

    /// Write global geometry SSBO references for RT reflection UV lookups.
    pub fn write_geometry_buffers(
        &self,
        device: &ash::Device,
        frame_index: usize,
        vertex_buffer: vk::Buffer,
        vertex_size: vk::DeviceSize,
        index_buffer: vk::Buffer,
        index_size: vk::DeviceSize,
    ) {
        let vert_info = [vk::DescriptorBufferInfo {
            buffer: vertex_buffer,
            offset: 0,
            range: vertex_size,
        }];
        let idx_info = [vk::DescriptorBufferInfo {
            buffer: index_buffer,
            offset: 0,
            range: index_size,
        }];
        let set = self.descriptor_sets[frame_index];
        let writes = [
            write_storage_buffer(set, 8, &vert_info),
            write_storage_buffer(set, 9, &idx_info),
        ];
        unsafe {
            // SAFETY: `device` is live; `set` is device-allocated and live; the two
            // `writes` borrow `vert_info`/`idx_info`, whose vertex/index buffers are
            // caller-owned live handles, and stay valid for the whole call. No copies.
            device.update_descriptor_sets(&writes, &[])
        }
    }

    /// Write cluster buffer references into the scene descriptor set for a given frame.
    /// Called once during init after the cluster cull pipeline is created.
    pub fn write_cluster_buffers(
        &self,
        device: &ash::Device,
        frame_index: usize,
        grid_buffer: vk::Buffer,
        grid_size: vk::DeviceSize,
        index_buffer: vk::Buffer,
        index_size: vk::DeviceSize,
    ) {
        let grid_info = [vk::DescriptorBufferInfo {
            buffer: grid_buffer,
            offset: 0,
            range: grid_size,
        }];
        let index_info = [vk::DescriptorBufferInfo {
            buffer: index_buffer,
            offset: 0,
            range: index_size,
        }];
        let set = self.descriptor_sets[frame_index];
        let writes = [
            write_storage_buffer(set, 5, &grid_info),
            write_storage_buffer(set, 6, &index_info),
        ];
        unsafe {
            // SAFETY: `device` is live; `set` is device-allocated and live; the two
            // `writes` borrow `grid_info`/`index_info`, whose cluster grid/index buffers
            // are caller-owned live handles, and stay valid for the whole call. No copies.
            device.update_descriptor_sets(&writes, &[]);
        }
    }

    /// Write the ReSTIR-DI reservoir SSBOs into the scene descriptor set for
    /// a given frame: binding 16 = this frame's write target (`curr`),
    /// binding 17 = the previous frame's slot read as temporal history
    /// (`prev`). Ping-pong is owned by `ReservoirBuffers`, which
    /// resolves the curr/prev buffers per frame. Binding 22 is the per-pixel
    /// ownership claim (#5765), the claim words in the tail of `curr`;
    /// binding 23 the claim winner's unshadowed direct radiance, after them.
    /// Called at init and re-called after a swapchain resize recreates the
    /// buffers. Mirrors `write_cluster_buffers`. See `vulkan::restir`.
    pub fn write_reservoir_buffers(
        &self,
        device: &ash::Device,
        frame_index: usize,
        reservoirs: &crate::vulkan::restir::ReservoirBuffers,
    ) {
        let curr_buffer = reservoirs.curr_buffer(frame_index);
        let curr_info = [vk::DescriptorBufferInfo {
            buffer: curr_buffer,
            offset: 0,
            range: reservoirs.buffer_size(),
        }];
        let prev_info = [vk::DescriptorBufferInfo {
            buffer: reservoirs.prev_buffer(frame_index),
            offset: 0,
            range: reservoirs.buffer_size(),
        }];
        let claim_info = [vk::DescriptorBufferInfo {
            buffer: curr_buffer,
            offset: reservoirs.claim_offset(),
            range: reservoirs.claim_size(),
        }];
        let unshadowed_info = [vk::DescriptorBufferInfo {
            buffer: curr_buffer,
            offset: reservoirs.unshadowed_offset(),
            range: reservoirs.unshadowed_size(),
        }];
        let set = self.descriptor_sets[frame_index];
        let writes = [
            write_storage_buffer(set, 16, &curr_info),
            write_storage_buffer(set, 17, &prev_info),
            write_storage_buffer(set, 22, &claim_info),
            write_storage_buffer(set, 23, &unshadowed_info),
        ];
        unsafe {
            // SAFETY: `device` is live; `set` is device-allocated and live; the
            // `writes` borrow `curr_info`/`prev_info`/`claim_info`, whose reservoir buffers are
            // caller-owned live handles, and stay valid for the whole call. No copies.
            device.update_descriptor_sets(&writes, &[]);
        }
    }

    /// Update the TLAS acceleration structure in the descriptor set for a given frame.
    pub fn write_tlas(
        &mut self,
        device: &ash::Device,
        frame_index: usize,
        tlas: vk::AccelerationStructureKHR,
    ) {
        self.tlas_written[frame_index] = true;
        let accel_structs = [tlas];
        let mut accel_write = vk::WriteDescriptorSetAccelerationStructureKHR::default()
            .acceleration_structures(&accel_structs);

        let write =
            write_acceleration_structure(self.descriptor_sets[frame_index], 2, &mut accel_write);

        unsafe {
            // SAFETY: `device` is live; `descriptor_sets[frame_index]` is device-allocated
            // and live; `write` is chained to `accel_write`, which borrows `accel_structs`
            // (the caller-owned live TLAS handle), and both stay valid for the whole call.
            device.update_descriptor_sets(&[write], &[]);
        }
    }

    /// Update adaptive quality from the last completed GPU sample and upload
    /// the complete ray allocation for this frame.
    ///
    /// Called from `draw_frame` after uploading instances and before
    /// `cmd_begin_render_pass`. The fragment shader atomically increments this
    /// counter for each Phase-3 IOR glass ray pair it fires. Other words bound
    /// direct shadows and indirect path work without recompiling shaders.
    pub fn reset_ray_budget(
        &mut self,
        device: &ash::Device,
        frame: usize,
        measured_lighting_ms: Option<f32>,
        test_quality_tier: Option<u32>,
    ) -> Result<()> {
        self.ray_budget_controller.observe(measured_lighting_ms);
        let budget = test_quality_tier.map_or_else(
            || self.ray_budget_controller.settings(),
            AdaptiveRayBudget::settings_for_tier,
        );
        let offset = (frame as vk::DeviceSize) * RAY_BUDGET_STRIDE;
        let off_usize = offset as usize;
        let mapped = self.ray_budget_buffer.mapped_slice_mut()?;
        for (word_index, word) in budget.words().into_iter().enumerate() {
            let start = off_usize + word_index * std::mem::size_of::<u32>();
            mapped[start..start + 4].copy_from_slice(&word.to_le_bytes());
        }
        self.ray_budget_buffer.flush_range(
            device,
            offset,
            std::mem::size_of::<GpuRayBudget>() as vk::DeviceSize,
        )
    }

    pub fn current_ray_budget(&self, test_quality_tier: Option<u32>) -> GpuRayBudget {
        test_quality_tier.map_or_else(
            || self.ray_budget_controller.settings(),
            AdaptiveRayBudget::settings_for_tier,
        )
    }

    /// Read one retired frame slot's diagnostic RT-LOD counters.
    ///
    /// The caller has already waited for this slot's fence and the command
    /// buffer publishes fragment writes through a FRAGMENT→HOST barrier.
    /// Invalidation is still required on a non-coherent host-visible heap.
    pub(crate) fn collect_rt_lod_telemetry(
        &mut self,
        device: &ash::Device,
        frame: usize,
    ) -> Result<RtLodTelemetry> {
        self.ray_budget_buffer.invalidate_if_needed(device)?;
        let offset = frame * RAY_BUDGET_STRIDE as usize;
        let size = std::mem::size_of::<GpuRayBudget>();
        let mapped = self.ray_budget_buffer.mapped_slice_mut()?;
        let bytes = &mapped[offset..offset + size];
        // SAFETY: the per-FIF byte stride is Vulkan-aligned, but the mapped
        // slice's Rust pointer has no typed-alignment guarantee.
        let budget = unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast::<GpuRayBudget>()) };
        Ok(budget.into())
    }

    /// HAIR-SHD-008 — the hair walk exhaustion count of one retired frame
    /// slot. Same fence and FRAGMENT→HOST contract as
    /// [`Self::collect_rt_lod_telemetry`], but read every frame.
    pub(crate) fn collect_hair_walk_exhausted(
        &mut self,
        device: &ash::Device,
        frame: usize,
    ) -> Result<u32> {
        self.ray_budget_buffer.invalidate_if_needed(device)?;
        let offset = frame * RAY_BUDGET_STRIDE as usize
            + std::mem::offset_of!(GpuRayBudget, hair_walk_exhausted);
        let mapped = self.ray_budget_buffer.mapped_slice_mut()?;
        let mut word = [0u8; 4];
        word.copy_from_slice(&mapped[offset..offset + 4]);
        Ok(u32::from_le_bytes(word))
    }

    /// `(submitted, uploaded)` light counts from the latest scene upload.
    pub fn light_upload_counts(&self) -> (u32, u32) {
        self.last_light_counts
    }

    /// `(submitted, kept)` moved surface IDs from the latest mover-list
    /// upload (#6493); `kept < submitted` while the list is over its cap.
    pub fn moved_surface_counts(&self) -> (u32, u32) {
        self.last_moved_surface_counts
    }

    /// Read the prior use of this frame slot after its fence has signalled.
    /// An armed-but-not-ready record is still returned: it means the requested
    /// pixel had no eligible main-pass fragment, an important result rather
    /// than a request that should wait forever.
    pub(crate) fn collect_selected_ray_probe(
        &mut self,
        device: &ash::Device,
        frame: usize,
    ) -> Result<Option<GpuSelectedRayProbe>> {
        let buffer = &mut self.selected_ray_probe_buffers[frame];
        buffer.invalidate_if_needed(device)?;
        let bytes = buffer.mapped_slice_mut()?;
        if bytes.len() < std::mem::size_of::<GpuSelectedRayProbe>() {
            anyhow::bail!("selected-ray probe buffer is smaller than its GPU contract");
        }
        // SAFETY: the length check above covers the complete repr(C), Copy
        // record. The mapped byte slice need not satisfy the struct's native
        // alignment, so use read_unaligned rather than creating a reference.
        let record: GpuSelectedRayProbe =
            unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast()) };
        if record.control[0] == 0 || record.control[1] == GpuSelectedRayProbe::STATUS_DISABLED {
            Ok(None)
        } else {
            Ok(Some(record))
        }
    }

    /// Arm (or disable) the bounded selected-ray record for this frame slot.
    /// Must run after the slot fence wait and before the HOST→FRAGMENT barrier.
    pub(crate) fn arm_selected_ray_probe(
        &mut self,
        device: &ash::Device,
        frame: usize,
        request: Option<(u32, [u32; 2])>,
    ) -> Result<()> {
        let record = request.map_or_else(GpuSelectedRayProbe::default, |(generation, pixel)| {
            GpuSelectedRayProbe::armed(generation, pixel)
        });
        self.selected_ray_probe_buffers[frame].write_mapped(device, std::slice::from_ref(&record))
    }

    /// Destroy all resources.
    ///
    /// Pre-#732 LIFE-N1 the per-Vec `buf.destroy()` loops below freed
    /// every GPU allocation but never cleared the `Vec`s, so each
    /// `GpuBuffer` struct stayed alive (with `allocation: None` after
    /// `destroy`) and kept its `Arc<Mutex<Allocator>>` clone live until
    /// `SceneBuffers` itself naturally dropped — *after*
    /// `VulkanContext::Drop` had already failed `Arc::try_unwrap` and
    /// taken the warn-and-leak fall-through path. The post-fix
    /// `.clear()` calls drop each `GpuBuffer` immediately so the
    /// allocator unwrap sees a smaller strong count by the time it
    /// runs.
    ///
    /// # Safety
    ///
    /// Caller must ensure `device` and `allocator` are valid and live, the
    /// device is not lost, and that none of the scene buffers are still in
    /// use by an in-flight command buffer. The buffers must not be used
    /// after this call.
    pub unsafe fn destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
        // covered by the caller contract documented on the function.
        unsafe {
            for buf in &mut self.light_buffers {
                buf.destroy(device, allocator);
            }
            self.light_buffers.clear();
            for buf in &mut self.camera_buffers {
                buf.destroy(device, allocator);
            }
            self.camera_buffers.clear();
            for buf in &mut self.bone_device_buffers {
                buf.destroy(device, allocator);
            }
            self.bone_device_buffers.clear();
            // M29.5 — bone-world + bind-inverse pairs for the palette
            // compute pass. Destroy in the same group as the palette pair.
            for buf in &mut self.bone_world_staging_buffers {
                buf.destroy(device, allocator);
            }
            self.bone_world_staging_buffers.clear();
            for buf in &mut self.bone_world_device_buffers {
                buf.destroy(device, allocator);
            }
            self.bone_world_device_buffers.clear();
            // M29.6 — single persistent SSBO + small staging.
            self.bind_inverses_persistent.destroy(device, allocator);
            self.bind_inverse_upload_staging.destroy(device, allocator);
            for buf in &mut self.instance_buffers {
                buf.destroy(device, allocator);
            }
            self.instance_buffers.clear();
            for buf in &mut self.previous_model_buffers {
                buf.destroy(device, allocator);
            }
            self.previous_model_buffers.clear();
            // #4199 — buffers a grow replaced but whose countdown had not run out.
            self.retired_instance_buffers
                .drain(|mut buffer| buffer.destroy(device, allocator));
            for buf in &mut self.material_buffers {
                buf.destroy(device, allocator);
            }
            self.material_buffers.clear();
            for buf in &mut self.dalc_buffers {
                buf.destroy(device, allocator);
            }
            self.dalc_buffers.clear();
            for buf in &mut self.indirect_buffers {
                buf.destroy(device, allocator);
            }
            self.indirect_buffers.clear();
            // #683 / MEM-2-8 — single shared buffer, single destroy.
            self.ray_budget_buffer.destroy(device, allocator);
            for buf in &mut self.selected_ray_probe_buffers {
                buf.destroy(device, allocator);
            }
            self.selected_ray_probe_buffers.clear();
            // #6250 / #6521 — the ReSTIR moved-surface lists. Missed here when they
            // were added, which leaked the allocator `Arc` and failed the teardown
            // `unwrap` (SAFE-2026-10-27-01).
            for buf in &mut self.moved_surface_buffers {
                buf.destroy(device, allocator);
            }
            self.moved_surface_buffers.clear();
            // RLT-IBL-003 — the environment BRDF table.
            self.env_brdf_lut_buffer.destroy(device, allocator);
            // RLT-IBL-006 — the interior sky aperture planes.
            for buf in &mut self.sky_aperture_buffers {
                buf.destroy(device, allocator);
            }
            self.sky_aperture_buffers.clear();
            for staging in &mut self.terrain_tile_staging_buffers {
                if let Some(staging) = staging.take() {
                    staging.destroy();
                }
            }
            self.terrain_tile_staging_buffers.clear();
            self.terrain_tile_staging_pool.destroy();
            self.terrain_tile_buffer.destroy(device, allocator);
            device.destroy_descriptor_pool(self.descriptor_pool, None);
            device.destroy_descriptor_set_layout(self.descriptor_set_layout, None);
        }
    }
}

/// Content hash of a `GpuMaterial` slice for the dirty-gate in
/// [`SceneBuffers::upload_materials`] (#878 / DIM8-01). Uses
/// `rustc_hash::FxHasher` (#1368) — seedless + deterministic, so two
/// identical slices in the same run produce the same `u64` and the
/// upload skip is byte-content-addressable.
///
/// FxHash is ~5-10× faster than the SipHash it replaced, well under
/// the per-frame budget; collision resistance is irrelevant for a
/// same-frame content gate.
///
/// Routed through the crate's single bounded byte view (#4445) — the
/// same view `GpuMaterial::as_bytes` gives its `PartialEq`/`Eq` impls,
/// so the slice hash and the dedup equality stay defined over exactly
/// the same bytes.
pub(super) fn hash_material_slice(materials: &[super::super::material::GpuMaterial]) -> u64 {
    use std::hash::Hasher;
    let mut hasher = rustc_hash::FxHasher::default();
    hasher.write(crate::vulkan::buffer::byte_view(materials));
    hasher.finish()
}

/// Sibling of [`hash_material_slice`] for the [`SceneBuffers::upload_instances`]
/// dirty-gate (#1134 / PERF-D8-NEW-01). MedTek ships 7359 draws at 160 B
/// per `GpuInstance` (`size_of::<GpuInstance>()`, pinned by
/// `gpu_instance_is_160_bytes_std430_compatible`) ≈ 1.12 MiB/frame;
/// static interiors produce byte-identical slices in steady state so the
/// copy + flush skip saves ~67 MB/s sustained PCIe at 60 fps. (#2692 — the
/// then-112 B / 805 KB / 48 MB/s figures here predated #2219's
/// `skinned_vertex_address`; #4029 — the then-128 B / 920 KB / 54 MB/s
/// figures that replaced them predated #3231's growth to 160 B and were
/// never recomputed.)
///
/// `GpuInstance` is `#[repr(C)]` scalars **plus three `u64`s**
/// (`skinned_vertex_address`, `morph_delta_address`, `morph_weight_address`),
/// positioned so no implicit padding appears — #3990 corrected this comment,
/// which had described the struct as f32/u32-only since #2219 added the first
/// of those and thereby the only way padding could ever enter it. Hashing over
/// a byte view that contained uninitialised padding would be UB here exactly as
/// it would be in the upload copy.
///
/// The positional argument now lives once, on `unsafe impl NoUninit for
/// GpuInstance` in `gpu_types.rs`, next to the field offsets it reasons about.
/// Routed through the crate's bounded byte view (`byte_view`, #4521) so the
/// no-uninitialised-bytes argument is upheld by the type bound rather than
/// restated per site.
pub(super) fn hash_instance_slice(instances: &[super::gpu_types::GpuInstance]) -> u64 {
    use std::hash::Hasher;
    let mut hasher = rustc_hash::FxHasher::default();
    hasher.write(crate::vulkan::buffer::byte_view(instances));
    hasher.finish()
}

/// Content hash for the previous-rigid-model upload dirty gate. The payload is
/// a tightly packed slice of 16 `f32` matrix lanes with no implicit padding.
/// Routed through `byte_view` (#4521): `GpuPreviousModel` is `[[f32; 4]; 4]`,
/// and the `NoUninit` blanket impl for `[T; N]` over a `NoUninit` element
/// covers it, so the no-padding invariant rides the type bound.
pub(super) fn hash_previous_model_slice(models: &[super::gpu_types::GpuPreviousModel]) -> u64 {
    use std::hash::Hasher;
    let mut hasher = rustc_hash::FxHasher::default();
    hasher.write(crate::vulkan::buffer::byte_view(models));
    hasher.finish()
}

/// Sibling of [`hash_instance_slice`] / [`hash_material_slice`] for the
/// [`SceneBuffers::upload_indirect_draws`] dirty-gate (#1809 /
/// PERF-D4-NEW-03). The indirect command list is derived from the same
/// per-frame batches as instances and materials, so it's byte-identical
/// under the exact same "static interior" conditions those two gates
/// already exploit — this closes the one sibling that was still
/// unconditionally `copy_nonoverlapping` + `flush_range`'d every frame.
///
/// `VkDrawIndexedIndirectCommand` is a Vulkan-spec `#[repr(C)]` struct of
/// five `u32`/`i32` fields (20 B, no padding — all 4-byte-aligned), so the
/// raw byte-slice cast is sound. #4521 — this is the one deliberate
/// `byte_view` exemption in the crate: the type is ash-owned, and this
/// crate's `NoUninit` impls for foreign Vulkan types are kept as a single
/// audited list in `buffer.rs` (`AccelerationStructureInstanceKHR`)
/// instead of accreting per call site, so the view stays hand-rolled with
/// its invariant restated below. Documented at `byte_view`'s doc claim;
/// pinned by
/// `descriptors_hash_views_route_through_byte_view_except_the_ash_type`.
pub(super) fn hash_indirect_slice(draws: &[ash::vk::DrawIndexedIndirectCommand]) -> u64 {
    use std::hash::Hasher;
    let mut hasher = rustc_hash::FxHasher::default();
    let byte_size = std::mem::size_of_val(draws);
    // SAFETY: `VkDrawIndexedIndirectCommand` is `#[repr(C)]` with five
    // 4-byte-aligned `u32`/`i32` fields (20 B, no implicit padding), so
    // every byte of a valid element is initialised; `byte_size` is exactly
    // the slice footprint, and the returned slice borrows `draws`.
    let bytes: &[u8] =
        unsafe { std::slice::from_raw_parts(draws.as_ptr() as *const u8, byte_size) };
    hasher.write(bytes);
    hasher.finish()
}

/// Sibling of [`hash_instance_slice`] / [`hash_material_slice`] /
/// [`hash_indirect_slice`] for the [`SceneBuffers::upload_lights`]
/// dirty-gate (#2036 / PERF-D4-01). Light buffers are only a few KB/frame
/// so the win is small, but this closes the one per-frame SSBO upload
/// that was still unconditional while every sibling had already gained
/// the gate.
///
/// `GpuLight` is `#[repr(C)]` with four `[f32; 4]` fields and no
/// implicit padding. The hash covers the clamped
/// prefix actually written (`lights[..count]`), so its length changing
/// (e.g. the scene going from N lights to 0) always changes the hash
/// even though the `LightHeader.count` the hash doesn't directly cover
/// is a pure function of that same length.
///
/// Routed through the crate's bounded byte view (`byte_view`, #4521)
/// like its three siblings.
/// #4954 — the gate covers everything `upload_lights` writes: the light count,
/// the `previous_to_current` remap of the header and the light slice. One
/// `FxHasher` over byte views; the remap used to go through a SipHash
/// `DefaultHasher` and `Hash`, element by element, every frame.
pub(super) fn hash_light_upload(
    lights: &[super::gpu_types::GpuLight],
    previous_to_current: &[u32],
) -> u64 {
    use std::hash::Hasher;
    let mut hasher = rustc_hash::FxHasher::default();
    hasher.write_usize(lights.len());
    hasher.write(crate::vulkan::buffer::byte_view(lights));
    hasher.write(crate::vulkan::buffer::byte_view(previous_to_current));
    hasher.finish()
}

/// #4521 — `byte_view` needs the `NoUninit` bound. The impl sits here
/// rather than beside its `gpu_types.rs` siblings only so this file's
/// hash-view conversion is one auditable unit; the invariant it states
/// is the same one `upload_lights`' raw `copy_nonoverlapping` already
/// rests on.
// SAFETY: `GpuLight` is `#[repr(C)]` with four `[f32; 4]` fields
// (16 B each, 64 B total) — homogeneous scalar arrays tile the declared
// size with no implicit padding, so every byte of a valid instance is
// initialised. Same argument as `unsafe impl NoUninit for
// GpuSelectedRayProbe` in `gpu_types.rs`; `gpu_light_is_64_bytes` (in
// `gpu_instance_layout_tests.rs`) holds the layout fixed.
unsafe impl crate::vulkan::buffer::NoUninit for super::gpu_types::GpuLight {}
