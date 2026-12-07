//! Realtime radiance cache pipelines — update + resolve compute passes.
//!
//! Implements the hash-grid radiance cache of the
//! [Radiance Cache and GI Coverage PRD](../prd/radiance-cache-gi-coverage.md).
//! This revision is a scaffold: the update pass writes a test pattern into the
//! cache (validating the pipeline infrastructure), and the resolve pass ages,
//! accumulates and evicts entries each frame. The full ray-tracing update
//! (tracing from sparse screen pixels, shading with `pathHitRadiance`) lands
//! in a follow-up revision.
//!
//! The cache buffer is a single device-local SSBO shared across frames
//! (no double-buffering per frame in flight — RCG-MEM-001). Frames are
//! serialized by the queue fence, so there is no cross-frame race. The header
//! (frame counter etc.) is rewritten each frame with `cmd_update_buffer`.

use super::allocator::SharedAllocator;
use super::buffer::GpuBuffer;
use super::descriptors::{
    write_storage_buffer, compute_binding, DescriptorPoolBuilder, PassHandles,
    destroy_pass_objects,
};
use super::pipeline::create_compute_pipeline;
use super::reflect::{validate_set_layout, ReflectedShader};
use super::sync::MAX_FRAMES_IN_FLIGHT;
use anyhow::{Context, Result};
use ash::vk;

pub(super) const RADIANCE_CACHE_UPDATE_COMP_SPV: &[u8] =
    include_bytes!("../../shaders/radiance_cache_update.comp.spv");
pub(super) const RADIANCE_CACHE_RESOLVE_COMP_SPV: &[u8] =
    include_bytes!("../../shaders/radiance_cache_resolve.comp.spv");

// Cache entry count — 2^20 entries × 64 B = 64 MiB. Fixed at renderer init;
// independent of framebuffer size, render scale, FSR quality, or grid radius
// (RCG-MEM-001, RCG-MEM-003, RCG-LOD-005). Tuned in Phase 1 against the
// A7 gate and VRAM ceiling.
const CACHE_ENTRY_COUNT: u32 = 1 << 20;
const CACHE_ENTRY_STRIDE: u64 = 64; // std430: vec4 + vec4 + u32 + u32 + u32 + u32
const CACHE_HEADER_WORDS: u64 = 6; // entryCount, frame, levelCount, staleFrames, occupancy, evictions
const CACHE_LEVEL_COUNT: u32 = 8; // logarithmic levels 0..=7

/// Binding of the RadianceCacheBuffer in both shader stages (set 0).
const CACHE_BINDING: u32 = 12;

/// Manages the radiance cache buffer, update + resolve compute pipelines, and
/// their descriptor sets.
pub struct RadianceCachePipeline {
    /// Cache SSBO: header + `CACHE_ENTRY_COUNT` entries of 64 B each.
    cache_buffer: Option<GpuBuffer>,
    /// Update-pass pipeline + layout + descriptor set.
    update_pipeline: vk::Pipeline,
    update_layout: vk::PipelineLayout,
    update_set_layout: vk::DescriptorSetLayout,
    update_pool: vk::DescriptorPool,
    update_sets: Vec<vk::DescriptorSet>,
    /// Resolve-pass pipeline + layout + descriptor set.
    resolve_pipeline: vk::Pipeline,
    resolve_layout: vk::PipelineLayout,
    resolve_set_layout: vk::DescriptorSetLayout,
    resolve_pool: vk::DescriptorPool,
    resolve_sets: Vec<vk::DescriptorSet>,
    /// Triangle set-2 cache binding: per-FIF descriptor sets + layout + pool
    /// exposing the cache buffer at binding 0 of set 2 for `triangle.frag`.
    triangle_set_layout: vk::DescriptorSetLayout,
    triangle_pool: vk::DescriptorPool,
    triangle_sets: Vec<vk::DescriptorSet>,
    /// Read-back of `cacheOccupancy` + `cacheEvictions` (two u32s, 8 bytes).
    telemetry_buffer: Option<GpuBuffer>,
    telemetry_pending: [bool; MAX_FRAMES_IN_FLIGHT],
    latest_occupancy: u32,
    latest_evictions: u32,
    /// Monotonic frame counter, rewritten into the buffer header each frame.
    cache_frame: u32,
}

impl RadianceCachePipeline {
    /// Create the cache buffer and both compute pipelines.
    pub(super) fn new(
        device: &ash::Device,
        allocator: &SharedAllocator,
        pipeline_cache: vk::PipelineCache,
    ) -> Result<Self> {
        let cache_buffer_size =
            (CACHE_HEADER_WORDS * 4 + CACHE_ENTRY_COUNT as u64 * CACHE_ENTRY_STRIDE)
                as vk::DeviceSize;

        // Build a partially-initialized struct so `destroy()` can clean up on error.
        let mut partial = Self {
            cache_buffer: None,
            update_pipeline: vk::Pipeline::null(),
            update_layout: vk::PipelineLayout::null(),
            update_set_layout: vk::DescriptorSetLayout::null(),
            update_pool: vk::DescriptorPool::null(),
            update_sets: Vec::new(),
            resolve_pipeline: vk::Pipeline::null(),
            resolve_layout: vk::PipelineLayout::null(),
            resolve_set_layout: vk::DescriptorSetLayout::null(),
            resolve_pool: vk::DescriptorPool::null(),
            resolve_sets: Vec::new(),
            triangle_set_layout: vk::DescriptorSetLayout::null(),
            triangle_pool: vk::DescriptorPool::null(),
            triangle_sets: Vec::new(),
            telemetry_buffer: None,
            telemetry_pending: [false; MAX_FRAMES_IN_FLIGHT],
            latest_occupancy: 0,
            latest_evictions: 0,
            cache_frame: 0,
        };

        // ── Cache buffer (device-local, TRANSFER_DST for header updates) ──
        partial.cache_buffer = Some(try_or_cleanup!(
            partial,
            device,
            allocator,
            GpuBuffer::create_device_local_uninit(
                device,
                allocator,
                cache_buffer_size,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            )
            .context("radiance cache buffer creation")
        ));

        // ── Readback buffer for cacheOccupancy + cacheEvictions (RCG-DBG-003) ──
        partial.telemetry_buffer = Some(try_or_cleanup!(
            partial,
            device,
            allocator,
            GpuBuffer::create_host_readback(
                device,
                allocator,
                8, // two u32s
                vk::BufferUsageFlags::TRANSFER_DST,
            )
            .context("radiance cache telemetry readback buffer creation")
        ));

        // Descriptor set layout (set 0: RadianceCacheBuffer at binding 12).
        let bindings = [compute_binding(
            CACHE_BINDING,
            vk::DescriptorType::STORAGE_BUFFER,
        )];
        partial.update_set_layout = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_set_layout(device, &bindings, "radiance_cache_set0")
        );
        partial.resolve_set_layout = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_set_layout(device, &bindings, "radiance_cache_resolve_set0")
        );

        partial.update_layout = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_pipeline_layout(
                device,
                &[partial.update_set_layout],
                "radiance_cache_update",
            )
        );
        partial.resolve_layout = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_pipeline_layout(
                device,
                &[partial.resolve_set_layout],
                "radiance_cache_resolve",
            )
        );

        // Validate layouts against SPIR-V reflections.
        validate_set_layout(
            0,
            &bindings,
            &[ReflectedShader {
                name: "radiance_cache_update.comp",
                spirv: RADIANCE_CACHE_UPDATE_COMP_SPV,
            }],
            "radiance_cache_update",
            &[],
        )
        .context("radiance_cache_update layout drifted against shader")?;
        validate_set_layout(
            0,
            &bindings,
            &[ReflectedShader {
                name: "radiance_cache_resolve.comp",
                spirv: RADIANCE_CACHE_RESOLVE_COMP_SPV,
            }],
            "radiance_cache_resolve",
            &[],
        )
        .context("radiance_cache_resolve layout drifted against shader")?;

        // ── Update compute pipeline ───────────────────────────────────
        partial.update_pipeline = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_compute_pipeline(
                device,
                pipeline_cache,
                RADIANCE_CACHE_UPDATE_COMP_SPV,
                partial.update_layout,
                "radiance cache update",
            )
        );

        // ── Resolve compute pipeline ──────────────────────────────────
        partial.resolve_pipeline = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_compute_pipeline(
                device,
                pipeline_cache,
                RADIANCE_CACHE_RESOLVE_COMP_SPV,
                partial.resolve_layout,
                "radiance cache resolve",
            )
        );

        // ── Descriptor pools + sets (per FIF) ─────────────────────────
        partial.update_pool = try_or_cleanup!(
            partial,
            device,
            allocator,
            DescriptorPoolBuilder::from_layout_bindings(
                &bindings,
                MAX_FRAMES_IN_FLIGHT as u32,
            )
            .max_sets(MAX_FRAMES_IN_FLIGHT as u32)
            .build(device, "Failed to create radiance cache update descriptor pool")
        );

        partial.resolve_pool = try_or_cleanup!(
            partial,
            device,
            allocator,
            DescriptorPoolBuilder::from_layout_bindings(
                &bindings,
                MAX_FRAMES_IN_FLIGHT as u32,
            )
            .max_sets(MAX_FRAMES_IN_FLIGHT as u32)
            .build(device, "Failed to create radiance cache resolve descriptor pool")
        );

        let update_layouts = [partial.update_set_layout; MAX_FRAMES_IN_FLIGHT];
        partial.update_sets = try_or_cleanup!(
            partial,
            device,
            allocator,
            unsafe {
                device
                    .allocate_descriptor_sets(
                        &vk::DescriptorSetAllocateInfo::default()
                            .descriptor_pool(partial.update_pool)
                            .set_layouts(&update_layouts),
                    )
                    .context("Failed to allocate radiance cache update descriptor sets")
            }
        );

        let resolve_layouts = [partial.resolve_set_layout; MAX_FRAMES_IN_FLIGHT];
        partial.resolve_sets = try_or_cleanup!(
            partial,
            device,
            allocator,
            unsafe {
                device
                    .allocate_descriptor_sets(
                        &vk::DescriptorSetAllocateInfo::default()
                            .descriptor_pool(partial.resolve_pool)
                            .set_layouts(&resolve_layouts),
                    )
                    .context("Failed to allocate radiance cache resolve descriptor sets")
            }
        );

        // ── Write descriptor sets (same for every FIF) ────────────────
        let cache_info = [vk::DescriptorBufferInfo {
            buffer: partial.cache_buffer.as_ref().unwrap().buffer,
            offset: 0,
            range: cache_buffer_size,
        }];
        for f in 0..MAX_FRAMES_IN_FLIGHT {
            unsafe {
                device.update_descriptor_sets(
                    &[
                        write_storage_buffer(
                            partial.update_sets[f],
                            CACHE_BINDING,
                            &cache_info,
                        ),
                    ],
                    &[],
                );
                device.update_descriptor_sets(
                    &[
                        write_storage_buffer(
                            partial.resolve_sets[f],
                            CACHE_BINDING,
                            &cache_info,
                        ),
                    ],
                    &[],
                );
            }
        }

        // Triangle set-2 cache binding (set 2 binding 0 for triangle.frag).
        let triangle_bindings = [compute_binding(0, vk::DescriptorType::STORAGE_BUFFER)];
        partial.triangle_set_layout = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_set_layout(device, &triangle_bindings, "radiance_cache_triangle_set")
        );
        partial.triangle_pool = try_or_cleanup!(
            partial,
            device,
            allocator,
            DescriptorPoolBuilder::from_layout_bindings(
                &triangle_bindings,
                MAX_FRAMES_IN_FLIGHT as u32,
            )
            .max_sets(MAX_FRAMES_IN_FLIGHT as u32)
            .build(device, "Failed to create radiance cache triangle descriptor pool")
        );
        let triangle_layouts = [partial.triangle_set_layout; MAX_FRAMES_IN_FLIGHT];
        partial.triangle_sets = try_or_cleanup!(
            partial,
            device,
            allocator,
            unsafe {
                device
                    .allocate_descriptor_sets(
                        &vk::DescriptorSetAllocateInfo::default()
                            .descriptor_pool(partial.triangle_pool)
                            .set_layouts(&triangle_layouts),
                    )
                    .context("Failed to allocate radiance cache triangle descriptor sets")
            }
        );
        for f in 0..MAX_FRAMES_IN_FLIGHT {
            unsafe {
                device.update_descriptor_sets(
                    &[
                        write_storage_buffer(
                            partial.triangle_sets[f],
                            0,
                            &cache_info,
                        ),
                    ],
                    &[],
                );
            }
        }

        log::info!(
            "Radiance cache created: {} entries × {} B = {} MiB",
            CACHE_ENTRY_COUNT,
            CACHE_ENTRY_STRIDE,
            cache_buffer_size / 1_048_576
        );

        Ok(partial)
    }

    /// Record the update + resolve dispatches into `cmd`.
    ///
    /// Must be called after the TLAS is built (cluster cull has run) and
    /// before the main render pass reads the cache. The caller must insert a
    /// COMPUTE→FRAGMENT barrier after this returns so the main pass sees
    /// resolved entries.
    ///
    /// # Safety
    /// Caller must ensure `cmd` is recording, `frame < MAX_FRAMES_IN_FLIGHT`,
    /// and the cache buffer is not in use by another in-flight command buffer.
    pub(super) unsafe fn dispatch(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
        mut timers: Option<&mut super::gpu_timers::GpuPerFrameTimers>,
        screen_extent: vk::Extent2D,
    ) {
        unsafe {
            // ── Update pass ───────────────────────────────────────────
            if let Some(ref mut timers) = timers {
                timers.cmd_start(super::gpu_timers::TimerPass::CacheUpdate, device, cmd, frame);
            }
            device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.update_pipeline,
            );
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.update_layout,
                0,
                &[self.update_sets[frame]],
                &[],
            );
            let groups_x = (screen_extent.width as u32 + 15) / 16;
            let groups_y = (screen_extent.height as u32 + 15) / 16;
            device.cmd_dispatch(cmd, groups_x, groups_y, 1);
            if let Some(ref mut timers) = timers {
                timers.cmd_end(super::gpu_timers::TimerPass::CacheUpdate, device, cmd, frame);
            }

            // ── Resolve pass ──────────────────────────────────────────
            // Increment the frame counter and rewrite the buffer header.
            self.cache_frame = self.cache_frame.wrapping_add(1);
            self.write_header(device, cmd);

            if let Some(ref mut timers) = timers {
                timers.cmd_start(super::gpu_timers::TimerPass::CacheResolve, device, cmd, frame);
            }
            device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.resolve_pipeline,
            );
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.resolve_layout,
                0,
                &[self.resolve_sets[frame]],
                &[],
            );
            let resolve_groups = (CACHE_ENTRY_COUNT + 255) / 256;
            device.cmd_dispatch(cmd, resolve_groups, 1, 1);
            if let Some(ref mut timers) = timers {
                timers.cmd_end(super::gpu_timers::TimerPass::CacheResolve, device, cmd, frame);
            }

            // Read back cacheOccupancy + cacheEvictions for `gi.cache`.
            self.record_telemetry_readback(device, cmd, frame);
        }
    }

    /// Write the cache buffer header via `cmd_update_buffer`.
    /// Header words: entryCount, frame, levelCount, staleFrames, occupancy(0), evictions(0).
    fn write_header(&self, device: &ash::Device, cmd: vk::CommandBuffer) {
        let level_count: u32 = CACHE_LEVEL_COUNT;
        let stale_frames: u32 = 4;
        let header: [u32; CACHE_HEADER_WORDS as usize] = [
            CACHE_ENTRY_COUNT,
            self.cache_frame,
            level_count,
            stale_frames,
            0,
            0,
        ];
        unsafe {
            device.cmd_update_buffer(
                cmd,
                self.cache_buffer.as_ref().unwrap().buffer,
                0,
                super::buffer::byte_view(&header[..]),
            );
        }
    }

    /// Copy `cacheOccupancy` + `cacheEvictions` (header words 4,5) into the
    /// readback buffer; `collect_telemetry` drains it after the frame fence.
    unsafe fn record_telemetry_readback(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
    ) {
        unsafe {
            let Some(ref telemetry) = self.telemetry_buffer else {
                return;
            };
            let cache = self.cache_buffer.as_ref().unwrap();
            // resolve pass writes happen in COMPUTE; copy source is cache header.
            super::descriptors::memory_barrier(
                device,
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::AccessFlags::SHADER_WRITE,
                vk::PipelineStageFlags::TRANSFER,
                vk::AccessFlags::TRANSFER_READ,
            );
            let region = [vk::BufferCopy::default()
                .src_offset(16) // cacheOccupancy at word 4
                .dst_offset(0)
                .size(8)]; // cacheOccupancy + cacheEvictions
            device.cmd_copy_buffer(cmd, cache.buffer, telemetry.buffer, &region);
            super::descriptors::memory_barrier(
                device,
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::AccessFlags::TRANSFER_WRITE,
                vk::PipelineStageFlags::HOST,
                vk::AccessFlags::HOST_READ,
            );
            self.telemetry_pending[frame] = true;
        }
    }

    /// Harvest the prior use of `frame` after its fence has signalled.
    pub(super) fn collect_telemetry(&mut self, device: &ash::Device, frame: usize) {
        if !self.telemetry_pending[frame] {
            return;
        }
        self.telemetry_pending[frame] = false;
        let result = (|| -> Result<(u32, u32)> {
            let buffer = self
                .telemetry_buffer
                .as_mut()
                .context("telemetry readback buffer missing")?;
            buffer.invalidate_if_needed(device)?;
            let mapped = buffer.mapped_slice_mut()?;
            let read = |offset: usize| {
                mapped
                    .get(offset..offset + 4)
                    .and_then(|slice| slice.try_into().ok())
                    .map(u32::from_ne_bytes)
                    .unwrap_or(0)
            };
            Ok((read(0), read(4)))
        })();
        match result {
            Ok((occupancy, evictions)) => {
                self.latest_occupancy = occupancy;
                self.latest_evictions = evictions;
            }
            Err(error) => {
                log::warn!("radiance cache telemetry readback failed: {error:#}");
            }
        }
    }

    /// Number of entries in the fixed cache table.
    pub(super) fn cache_entry_count() -> u32 {
        CACHE_ENTRY_COUNT
    }

    /// Number of logarithmic levels.
    pub(super) fn cache_level_count() -> u32 {
        CACHE_LEVEL_COUNT
    }

    /// Resident cache memory in MiB.
    pub(super) fn cache_size_mib() -> u32 {
        (cache_buffer_size_bytes() / 1_048_576) as u32
    }

    /// Voxel edge per level (world units): `scene_scale * base^level`.
    pub(super) fn cache_voxel_edges() -> [u32; 8] {
        let scale = crate::shader_constants::RADIANCE_CACHE_SCENE_SCALE;
        let base = crate::shader_constants::RADIANCE_CACHE_LOGARITHM_BASE;
        let mut edges = [0u32; 8];
        for (level, edge) in edges.iter_mut().enumerate() {
            *edge = (scale * base.powi(level as i32)).round() as u32;
        }
        edges
    }

    /// Last read-back `cacheOccupancy`.
    pub(super) fn latest_occupancy(&self) -> u32 {
        self.latest_occupancy
    }

    /// Last read-back `cacheEvictions`.
    pub(super) fn latest_evictions(&self) -> u32 {
        self.latest_evictions
    }

    /// Descriptor set layout for triangle.frag set 2 (RadianceCacheBuffer at
    /// binding 0 of set 2). Passed to `create_triangle_pipeline`.
    pub(super) fn triangle_cache_set_layout(&self) -> vk::DescriptorSetLayout {
        self.triangle_set_layout
    }

    /// Per-FIF descriptor set for triangle.frag set 2, binding the cache
    /// buffer. Bound at set index 2 in `record_main_batches`.
    pub(super) fn triangle_cache_set(&self, frame: usize) -> vk::DescriptorSet {
        self.triangle_sets[frame]
    }

    /// Destroy all pipeline objects and buffers.
    pub(super) unsafe fn destroy(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
    ) {
        if let Some(ref mut buf) = self.cache_buffer {
            buf.destroy(device, allocator);
        }
        if let Some(ref mut buf) = self.telemetry_buffer {
            buf.destroy(device, allocator);
        }
        unsafe {
            destroy_pass_objects(
                device,
                PassHandles {
                    pipeline: &mut self.update_pipeline,
                    layout: &mut self.update_layout,
                    pool: &mut self.update_pool,
                    set_layout: &mut self.update_set_layout,
                },
            );
            destroy_pass_objects(
                device,
                PassHandles {
                    pipeline: &mut self.resolve_pipeline,
                    layout: &mut self.resolve_layout,
                    pool: &mut self.resolve_pool,
                    set_layout: &mut self.resolve_set_layout,
                },
            );
            let mut dummy_pipeline = vk::Pipeline::null();
            let mut dummy_layout = vk::PipelineLayout::null();
            destroy_pass_objects(
                device,
                PassHandles {
                    pipeline: &mut dummy_pipeline,
                    layout: &mut dummy_layout,
                    pool: &mut self.triangle_pool,
                    set_layout: &mut self.triangle_set_layout,
                },
            );
        };
    }
}

/// Byte size of the shared cache SSBO (header + `CACHE_ENTRY_COUNT` entries).
fn cache_buffer_size_bytes() -> vk::DeviceSize {
    (CACHE_HEADER_WORDS * 4 + CACHE_ENTRY_COUNT as u64 * CACHE_ENTRY_STRIDE) as vk::DeviceSize
}

/// Create a single descriptor set layout.
fn create_set_layout(
    device: &ash::Device,
    bindings: &[vk::DescriptorSetLayoutBinding],
    name: &str,
) -> Result<vk::DescriptorSetLayout> {
    unsafe {
        device
            .create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(bindings),
                None,
            )
            .with_context(|| format!("Failed to create radiance cache {name} descriptor set layout"))
    }
}

/// Create a pipeline layout from descriptor set layouts.
fn create_pipeline_layout(
    device: &ash::Device,
    set_layouts: &[vk::DescriptorSetLayout],
    name: &str,
) -> Result<vk::PipelineLayout> {
    unsafe {
        device
            .create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default().set_layouts(set_layouts),
                None,
            )
            .with_context(|| format!("Failed to create radiance cache {name} pipeline layout"))
    }
}
