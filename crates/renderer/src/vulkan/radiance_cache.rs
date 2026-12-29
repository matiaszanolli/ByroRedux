//! Realtime radiance cache pipelines — update + resolve compute passes.
//!
//! Implements the hash-grid radiance cache of the
//! [Radiance Cache and GI Coverage PRD](../prd/radiance-cache-gi-coverage.md).
//! The update pass traces one path per `GpuRayBudget::cache_update_stride` pixel block with the
//! walk the main pass runs (`include/path_walk.glsl`) and writes the light leaving the surface it
//! reaches; the resolve pass folds each frame's sample into the entry's running average with a
//! capped history (`RADIANCE_CACHE_HISTORY_CAP`) and evicts entries no update path wrote for
//! `RADIANCE_CACHE_STALE_FRAMES` (RCG-UPD-002). The average lives in the entry fields the update
//! pass never writes; `crate::radiance_cache::resolve_entry` is its CPU reference.
//!
//! The cache buffer is a single device-local SSBO shared across frames
//! (no double-buffering per frame in flight — RCG-MEM-001). It is zeroed and
//! given a valid header when created, because every shader that touches it
//! derives its slot mask from `cacheEntryCount`. The header (frame counter
//! etc.) is rewritten each frame, before the update pass, with
//! `cmd_update_buffer`. `dispatch`'s entry barrier orders that rewrite after
//! the previous frame's accesses (rider list in `sync.rs`).

use super::allocator::SharedAllocator;
use super::buffer::GpuBuffer;
use super::descriptors::{
    compute_binding, destroy_pass_objects, layout_binding, memory_barrier, write_storage_buffer,
    DescriptorPoolBuilder, PassHandles,
};
use super::pipeline::create_compute_pipeline;
use super::reflect::{validate_set_layout, ReflectedShader};
use super::sync::MAX_FRAMES_IN_FLIGHT;
use super::texture::with_one_time_commands;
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
// Bytes reserved per entry, the std430 size of `RadianceCacheEntry` (vec4 + vec4 + 4 × u32 + uvec4).
// `radiance_cache_entry_glsl_is_the_host_stride` pins both shader copies of the struct to it.
pub(crate) const CACHE_ENTRY_STRIDE: u64 = 64;
const CACHE_HEADER_WORDS: u64 = 6; // entryCount, frame, levelCount, staleFrames, occupancy, evictions
// Where `entries[]` starts: std430 rounds the 24 B header up to the entry's
// 16 B alignment.
const CACHE_ENTRIES_OFFSET: u64 = (CACHE_HEADER_WORDS * 4).next_multiple_of(16);
// `cacheOccupancy` is header word 4 (0-based), i.e. byte offset 4*4=16.
pub(crate) const CACHE_OCCUPANCY_OFFSET: u64 = 4 * 4;
const CACHE_LEVEL_COUNT: u32 = 8; // logarithmic levels 0..=7

/// Binding of the RadianceCacheBuffer in the resolve pass (set 0).
const CACHE_BINDING: u32 = 12;

/// `local_size_x` / `_y` of radiance_cache_update.comp: one invocation per update block.
const UPDATE_WORKGROUP_SIZE: u32 = 8;

/// `local_size_x` of radiance_cache_resolve.comp: one invocation per cache entry.
const RESOLVE_WORKGROUP_SIZE: u32 = 256;

/// Workgroups covering one update path per `stride × stride` block of `pixels`.
fn update_group_count(pixels: u32, stride: u32) -> u32 {
    pixels.div_ceil(stride).div_ceil(UPDATE_WORKGROUP_SIZE)
}

/// What the update pass reads from the rest of the frame.
pub(super) struct UpdateInputs {
    /// The render extent the camera's matrices cover.
    pub extent: vk::Extent2D,
    /// This frame slot's bindless texture set (set 0).
    pub texture_set: vk::DescriptorSet,
    /// This frame slot's scene set (set 1), its TLAS written this frame.
    pub scene_set: vk::DescriptorSet,
    /// This frame's `GpuRayBudget::cache_update_stride`; `0` traces nothing.
    pub stride: u32,
}

/// One frame slot's telemetry readback: `cacheOccupancy` + `cacheEvictions`.
const TELEMETRY_SLOT_BYTES: vk::DeviceSize = 8;

/// Where frame slot `frame`'s telemetry lands in the readback buffer (#7871).
fn telemetry_slot_offset(frame: usize) -> vk::DeviceSize {
    TELEMETRY_SLOT_BYTES * frame as vk::DeviceSize
}

/// Manages the radiance cache buffer, update + resolve compute pipelines, and
/// their descriptor sets.
pub struct RadianceCachePipeline {
    /// Cache SSBO: header + `CACHE_ENTRY_COUNT` entries of 64 B each.
    cache_buffer: Option<GpuBuffer>,
    /// Set 2 of both the update pass and `triangle.frag`: the cache buffer at binding 0.
    cache_set_layout: vk::DescriptorSetLayout,
    cache_pool: vk::DescriptorPool,
    cache_sets: Vec<vk::DescriptorSet>,
    /// Update-pass pipeline. Its sets 0 and 1 are the texture registry's and the scene's, borrowed.
    update_pipeline: vk::Pipeline,
    update_layout: vk::PipelineLayout,
    /// Resolve-pass pipeline + layout + descriptor set (only needs cache, set 0).
    resolve_pipeline: vk::Pipeline,
    resolve_layout: vk::PipelineLayout,
    resolve_set_layout: vk::DescriptorSetLayout,
    resolve_pool: vk::DescriptorPool,
    resolve_sets: Vec<vk::DescriptorSet>,
    /// Read-back of `cacheOccupancy` + `cacheEvictions` (two u32s, 8 bytes) per frame slot, at
    /// [`telemetry_slot_offset`]: each slot's copy lands in its own bytes, so reading one after its
    /// fence needs no other slot to be idle (#7871).
    telemetry_buffer: Option<GpuBuffer>,
    telemetry_pending: [bool; MAX_FRAMES_IN_FLIGHT],
    latest_occupancy: u32,
    latest_evictions: u32,
    /// Monotonic frame counter, rewritten into the buffer header each frame.
    cache_frame: u32,
}

impl RadianceCachePipeline {
    /// Create the cache buffer and both compute pipelines.
    ///
    /// # Arguments
    /// * `texture_set_layout` - Set 0: bindless texture descriptor set layout
    /// * `scene_set_layout` - Set 1: scene buffer descriptor set layout
    pub(super) fn new(
        device: &ash::Device,
        allocator: &SharedAllocator,
        pipeline_cache: vk::PipelineCache,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        texture_set_layout: vk::DescriptorSetLayout,
        scene_set_layout: vk::DescriptorSetLayout,
    ) -> Result<Self> {
        let cache_buffer_size = cache_buffer_size_bytes();

        // Build a partially-initialized struct so `destroy()` can clean up on error.
        let mut partial = Self {
            cache_buffer: None,
            cache_set_layout: vk::DescriptorSetLayout::null(),
            cache_pool: vk::DescriptorPool::null(),
            cache_sets: Vec::new(),
            update_pipeline: vk::Pipeline::null(),
            update_layout: vk::PipelineLayout::null(),
            resolve_pipeline: vk::Pipeline::null(),
            resolve_layout: vk::PipelineLayout::null(),
            resolve_set_layout: vk::DescriptorSetLayout::null(),
            resolve_pool: vk::DescriptorPool::null(),
            resolve_sets: Vec::new(),
            telemetry_buffer: None,
            telemetry_pending: [false; MAX_FRAMES_IN_FLIGHT],
            latest_occupancy: 0,
            latest_evictions: 0,
            cache_frame: 0,
        };

        // ── Cache buffer (device-local; TRANSFER_DST for the zero fill and header
        // updates, TRANSFER_SRC for the telemetry copy) ──
        partial.cache_buffer = Some(try_or_cleanup!(
            partial,
            device,
            allocator,
            GpuBuffer::create_device_local_uninit(
                device,
                allocator,
                cache_buffer_size,
                vk::BufferUsageFlags::STORAGE_BUFFER
                    | vk::BufferUsageFlags::TRANSFER_DST
                    | vk::BufferUsageFlags::TRANSFER_SRC,
            )
            .context("radiance cache buffer creation")
        ));
        try_or_cleanup_submit!(
            partial,
            device,
            allocator,
            partial
                .initialize_buffer(device, queue, command_pool)
                .context("radiance cache buffer initialisation")
        );

        // ── Readback buffer for cacheOccupancy + cacheEvictions (RCG-DBG-003) ──
        partial.telemetry_buffer = Some(try_or_cleanup!(
            partial,
            device,
            allocator,
            GpuBuffer::create_host_readback(
                device,
                allocator,
                TELEMETRY_SLOT_BYTES * MAX_FRAMES_IN_FLIGHT as vk::DeviceSize, // two u32s per frame slot
                vk::BufferUsageFlags::TRANSFER_DST,
            )
            .context("radiance cache telemetry readback buffer creation")
        ));

        // ── Set 2: the cache, shared by the update pass and the main pass ──
        let cache_set_bindings = [layout_binding(
            0,
            vk::DescriptorType::STORAGE_BUFFER,
            vk::ShaderStageFlags::FRAGMENT | vk::ShaderStageFlags::COMPUTE,
        )];
        partial.cache_set_layout = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_set_layout(device, &cache_set_bindings, "radiance_cache_set2")
        );

        // Resolve pass descriptor set layout (only needs cache at set 0)
        let resolve_bindings = [compute_binding(
            CACHE_BINDING,
            vk::DescriptorType::STORAGE_BUFFER,
        )];
        partial.resolve_set_layout = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_set_layout(device, &resolve_bindings, "radiance_cache_resolve_set0")
        );

        // ── Pipeline layouts ────────────────────────────────────────────
        // Update pass: sets 0 (textures), 1 (scene), 2 (cache) + the render extent.
        let update_push_constant = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .offset(0)
            .size(8)]; // uvec2
        partial.update_layout = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_pipeline_layout(
                device,
                &[texture_set_layout, scene_set_layout, partial.cache_set_layout],
                &update_push_constant,
                "radiance_cache_update",
            )
        );
        // Resolve pass: set 0 (cache)
        partial.resolve_layout = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_pipeline_layout(
                device,
                &[partial.resolve_set_layout],
                &[],
                "radiance_cache_resolve",
            )
        );

        // ── Validate layouts against SPIR-V reflections ─────────────────
        // Sets 0 and 1 are validated by their owners; set 2 here, against both
        // shaders that bind it.
        try_or_cleanup!(
            partial,
            device,
            allocator,
            validate_set_layout(
                2,
                &cache_set_bindings,
                &[
                    ReflectedShader {
                        name: "radiance_cache_update.comp",
                        spirv: RADIANCE_CACHE_UPDATE_COMP_SPV,
                    },
                    ReflectedShader {
                        name: "triangle.frag",
                        spirv: super::pipeline::TRIANGLE_FRAG_SPV,
                    },
                ],
                "radiance_cache_set2",
                &[],
            )
            .context("radiance cache set 2 layout drifted against its shaders")
        );
        // Resolve pass: validate set 0
        try_or_cleanup!(
            partial,
            device,
            allocator,
            validate_set_layout(
                0,
                &resolve_bindings,
                &[ReflectedShader {
                    name: "radiance_cache_resolve.comp",
                    spirv: RADIANCE_CACHE_RESOLVE_COMP_SPV,
                }],
                "radiance_cache_resolve",
                &[],
            )
            .context("radiance_cache_resolve layout drifted against shader")
        );

        // ── Compute pipelines ───────────────────────────────────────────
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

        // ── Descriptor pools + sets (per FIF) ──────────────────────────
        partial.cache_pool = try_or_cleanup!(
            partial,
            device,
            allocator,
            DescriptorPoolBuilder::from_layout_bindings(
                &cache_set_bindings,
                MAX_FRAMES_IN_FLIGHT as u32,
            )
            .max_sets(MAX_FRAMES_IN_FLIGHT as u32)
            .build(device, "Failed to create radiance cache descriptor pool")
        );
        partial.resolve_pool = try_or_cleanup!(
            partial,
            device,
            allocator,
            DescriptorPoolBuilder::from_layout_bindings(
                &resolve_bindings,
                MAX_FRAMES_IN_FLIGHT as u32,
            )
            .max_sets(MAX_FRAMES_IN_FLIGHT as u32)
            .build(device, "Failed to create radiance cache resolve descriptor pool")
        );

        let cache_layouts = [partial.cache_set_layout; MAX_FRAMES_IN_FLIGHT];
        partial.cache_sets = try_or_cleanup!(
            partial,
            device,
            allocator,
            // SAFETY: the pool and set layout were just created on `device`, and
            // the pool was sized for exactly these `MAX_FRAMES_IN_FLIGHT` sets.
            unsafe {
                device
                    .allocate_descriptor_sets(
                        &vk::DescriptorSetAllocateInfo::default()
                            .descriptor_pool(partial.cache_pool)
                            .set_layouts(&cache_layouts),
                    )
                    .context("Failed to allocate radiance cache descriptor sets")
            }
        );
        // Allocate resolve sets: 1 set per FIF
        let resolve_layouts = [partial.resolve_set_layout; MAX_FRAMES_IN_FLIGHT];
        partial.resolve_sets = try_or_cleanup!(
            partial,
            device,
            allocator,
            // SAFETY: the pool and set layout were just created on `device`, and
            // the pool was sized for exactly these `MAX_FRAMES_IN_FLIGHT` sets.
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

        // ── Write descriptor sets (same for every FIF) ──────────────────
        let cache_info = [vk::DescriptorBufferInfo {
            buffer: partial.cache_buffer.as_ref().unwrap().buffer,
            offset: 0,
            range: cache_buffer_size,
        }];
        for f in 0..MAX_FRAMES_IN_FLIGHT {
            // SAFETY: the sets were just allocated on `device`, no command buffer
            // uses them yet, and `cache_info` names the live cache buffer.
            unsafe {
                device.update_descriptor_sets(
                    &[
                        write_storage_buffer(partial.cache_sets[f], 0, &cache_info),
                        write_storage_buffer(partial.resolve_sets[f], CACHE_BINDING, &cache_info),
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

    /// Zero the whole buffer and write a valid header, as a fence-waited
    /// one-time submit. Without it `cacheEntryCount` is whatever the allocation
    /// held, and a shader's slot mask can reach far past the buffer.
    fn initialize_buffer(
        &self,
        device: &ash::Device,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
    ) -> Result<()> {
        let buffer = self.cache_buffer.as_ref().unwrap().buffer;
        with_one_time_commands(device, queue, command_pool, |cmd| {
            // SAFETY: `cmd` is recording (`with_one_time_commands`); `buffer` was
            // just created on `device` with TRANSFER_DST usage and no other
            // submission references it.
            unsafe {
                device.cmd_fill_buffer(cmd, buffer, 0, vk::WHOLE_SIZE, 0);
                memory_barrier(
                    device,
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::AccessFlags::TRANSFER_WRITE,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::AccessFlags::TRANSFER_WRITE,
                );
                self.write_header(device, cmd);
            }
            Ok(())
        })
    }

    /// Record the header rewrite, the update and resolve dispatches and the
    /// barrier that hands the resolved entries to the main pass.
    ///
    /// # Safety
    /// Caller must ensure `cmd` is recording outside a render pass,
    /// `frame < MAX_FRAMES_IN_FLIGHT`, that any earlier use of the cache
    /// buffer is on the same queue, and that `inputs` names this frame slot's
    /// sets with a TLAS built this frame.
    pub(super) unsafe fn dispatch(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
        mut timers: Option<&mut super::gpu_timers::GpuPerFrameTimers>,
        inputs: &UpdateInputs,
    ) {
        // SAFETY: per the function contract `cmd` is recording; the pipelines,
        // layouts, sets and buffer are live objects of `device`.
        unsafe {
            // The previous frame's compute writes, fragment reads and telemetry
            // copy finish before the header is rewritten.
            memory_barrier(
                device,
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER
                    | vk::PipelineStageFlags::FRAGMENT_SHADER
                    | vk::PipelineStageFlags::TRANSFER,
                vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::TRANSFER_WRITE,
                vk::PipelineStageFlags::TRANSFER,
                vk::AccessFlags::TRANSFER_WRITE,
            );
            // Written before the update pass: both passes read it, and the
            // resolve pass adds to its zeroed counters.
            self.cache_frame = self.cache_frame.wrapping_add(1);
            self.write_header(device, cmd);
            memory_barrier(
                device,
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::AccessFlags::TRANSFER_WRITE,
                vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE,
            );

            // ── Update pass ───────────────────────────────────────────
            if inputs.stride != 0 {
                if let Some(ref mut timers) = timers {
                    timers.cmd_start(super::gpu_timers::TimerPass::CacheUpdate, device, cmd, frame);
                }
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.update_pipeline);
                device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::COMPUTE,
                    self.update_layout,
                    0,
                    &[inputs.texture_set, inputs.scene_set, self.cache_sets[frame]],
                    &[],
                );
                let extent = [inputs.extent.width, inputs.extent.height];
                device.cmd_push_constants(
                    cmd,
                    self.update_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    super::buffer::byte_view(&extent[..]),
                );
                device.cmd_dispatch(
                    cmd,
                    update_group_count(inputs.extent.width, inputs.stride),
                    update_group_count(inputs.extent.height, inputs.stride),
                    1,
                );
                if let Some(ref mut timers) = timers {
                    timers.cmd_end(super::gpu_timers::TimerPass::CacheUpdate, device, cmd, frame);
                }
            }

            // ── Resolve pass ──────────────────────────────────────────
            memory_barrier(
                device,
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::AccessFlags::SHADER_WRITE,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE,
            );
            if let Some(ref mut timers) = timers {
                timers.cmd_start(super::gpu_timers::TimerPass::CacheResolve, device, cmd, frame);
            }
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.resolve_pipeline);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.resolve_layout,
                0,
                &[self.resolve_sets[frame]],
                &[],
            );
            let resolve_groups = CACHE_ENTRY_COUNT.div_ceil(RESOLVE_WORKGROUP_SIZE);
            device.cmd_dispatch(cmd, resolve_groups, 1, 1);
            if let Some(ref mut timers) = timers {
                timers.cmd_end(super::gpu_timers::TimerPass::CacheResolve, device, cmd, frame);
            }

            // Read back cacheOccupancy + cacheEvictions for `gi.cache`.
            self.record_telemetry_readback(device, cmd, frame);

            // The resolved entries → the main pass's lookups.
            memory_barrier(
                device,
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::AccessFlags::SHADER_WRITE,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::AccessFlags::SHADER_READ,
            );
        }
    }

    /// Write the cache buffer header via `cmd_update_buffer`.
    /// Header words: entryCount, frame, levelCount, staleFrames, occupancy(0), evictions(0).
    ///
    /// # Safety
    /// `cmd` must be recording outside a render pass, with the cache buffer
    /// created on `device`; the caller orders the write against other accesses.
    unsafe fn write_header(&self, device: &ash::Device, cmd: vk::CommandBuffer) {
        let header: [u32; CACHE_HEADER_WORDS as usize] = [
            CACHE_ENTRY_COUNT,
            self.cache_frame,
            CACHE_LEVEL_COUNT,
            crate::shader_constants::RADIANCE_CACHE_STALE_FRAMES,
            0,
            0,
        ];
        // SAFETY: see the function contract; the buffer has TRANSFER_DST usage and
        // the 24-byte write is in range and 4-byte aligned.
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
    ///
    /// # Safety
    /// As [`Self::write_header`].
    unsafe fn record_telemetry_readback(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
    ) {
        // SAFETY: the caller records into `cmd` outside a render pass; both buffers
        // are live, with TRANSFER_SRC / TRANSFER_DST usage, and the 8-byte region
        // is in range of each.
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
                .src_offset(CACHE_OCCUPANCY_OFFSET) // cacheOccupancy at word 4
                .dst_offset(telemetry_slot_offset(frame))
                .size(TELEMETRY_SLOT_BYTES)]; // cacheOccupancy + cacheEvictions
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
            let slot = telemetry_slot_offset(frame) as usize;
            let read = |offset: usize| {
                mapped
                    .get(offset..offset + 4)
                    .and_then(|slice| slice.try_into().ok())
                    .map(u32::from_ne_bytes)
                    .unwrap_or(0)
            };
            Ok((read(slot), read(slot + 4)))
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
        self.cache_set_layout
    }

    /// Per-FIF descriptor set for triangle.frag set 2, binding the cache
    /// buffer. Bound at set index 2 in `record_main_batches`.
    pub(super) fn triangle_cache_set(&self, frame: usize) -> vk::DescriptorSet {
        self.cache_sets[frame]
    }

    /// Destroy all pipeline objects and buffers.
    ///
    /// # Safety
    /// No in-flight command buffer may still use any of them.
    pub(super) unsafe fn destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        if let Some(ref mut buf) = self.cache_buffer {
            buf.destroy(device, allocator);
        }
        if let Some(ref mut buf) = self.telemetry_buffer {
            buf.destroy(device, allocator);
        }
        // SAFETY: the caller guarantees no in-flight command buffer still uses
        // these objects, all of which `self` created on `device`. The update
        // layout's sets 0 and 1 are borrowed and stay with their owners.
        unsafe {
            destroy_pass_objects(
                device,
                PassHandles {
                    pipeline: &mut self.update_pipeline,
                    layout: &mut self.update_layout,
                    pool: &mut self.cache_pool,
                    set_layout: &mut self.cache_set_layout,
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
        }
    }
}

/// Byte size of the shared cache SSBO (header + `CACHE_ENTRY_COUNT` entries).
fn cache_buffer_size_bytes() -> vk::DeviceSize {
    (CACHE_ENTRIES_OFFSET + CACHE_ENTRY_COUNT as u64 * CACHE_ENTRY_STRIDE) as vk::DeviceSize
}

/// Create a single descriptor set layout.
fn create_set_layout(
    device: &ash::Device,
    bindings: &[vk::DescriptorSetLayoutBinding],
    name: &str,
) -> Result<vk::DescriptorSetLayout> {
    // SAFETY: `device` is live and `bindings` outlives the call.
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
    push_constant_ranges: &[vk::PushConstantRange],
    name: &str,
) -> Result<vk::PipelineLayout> {
    // SAFETY: `device` is live and `set_layouts` are its live handles.
    unsafe {
        device
            .create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(set_layouts)
                    .push_constant_ranges(push_constant_ranges),
                None,
            )
            .with_context(|| format!("Failed to create radiance cache {name} pipeline layout"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #7871 — each frame slot's telemetry copy has its own bytes in the readback buffer, so a
    /// slot's harvest after its own fence never reads the other slot's in-flight copy.
    #[test]
    fn each_frame_slot_reads_back_its_own_telemetry() {
        let offsets: Vec<vk::DeviceSize> = (0..MAX_FRAMES_IN_FLIGHT).map(telemetry_slot_offset).collect();
        for (slot, offset) in offsets.iter().enumerate() {
            for other in &offsets[slot + 1..] {
                assert!(offset + TELEMETRY_SLOT_BYTES <= *other, "slots {offsets:?} overlap");
            }
        }
        let size = TELEMETRY_SLOT_BYTES * MAX_FRAMES_IN_FLIGHT as vk::DeviceSize;
        assert!(offsets.iter().all(|offset| offset + TELEMETRY_SLOT_BYTES <= size), "the buffer holds every slot");
    }

    /// One invocation per block, rounded up so a partial block and a partial
    /// workgroup are still covered.
    #[test]
    fn update_dispatch_covers_every_block() {
        assert_eq!(update_group_count(1280, 4), 40);
        assert_eq!(update_group_count(1281, 4), 41);
        assert_eq!(update_group_count(7, 8), 1);
        let shader = include_str!("../../shaders/radiance_cache_update.comp");
        let size = UPDATE_WORKGROUP_SIZE;
        assert!(shader.contains(&format!(
            "layout(local_size_x = {size}, local_size_y = {size}, local_size_z = 1) in;"
        )));
    }

    /// The `a` of `updateBlockOfThread`'s `l -> (a * l + h) mod n`, picked by `frame & 3`.
    const UPDATE_ORDER_MULTIPLIERS: [u64; 4] = [4294967291, 4294967279, 4294967231, 4294967197];

    /// CPU mirror of `updateBlockOfThread` in radiance_cache_update.comp: the block the thread at
    /// `thread` of a `grid`-thread dispatch traces on `frame`.
    fn update_block_of_thread(thread: (u32, u32), grid: (u32, u32), frame: u32) -> (u32, u32) {
        let n = u64::from(grid.0) * u64::from(grid.1);
        let l = u64::from(thread.1) * u64::from(grid.0) + u64::from(thread.0);
        let mut h = frame.wrapping_mul(2654435761);
        h ^= h >> 15;
        h = h.wrapping_mul(2246822519);
        h ^= h >> 13;
        let a = UPDATE_ORDER_MULTIPLIERS[(frame & 3) as usize];
        let p = (a * l + u64::from(h)) % n;
        ((p % u64::from(grid.0)) as u32, (p / u64::from(grid.0)) as u32)
    }

    /// The thread grid of a `width x height` render at `stride`, as the dispatch rounds it up.
    fn update_thread_grid(width: u32, height: u32, stride: u32) -> (u32, u32) {
        (
            update_group_count(width, stride) * UPDATE_WORKGROUP_SIZE,
            update_group_count(height, stride) * UPDATE_WORKGROUP_SIZE,
        )
    }

    /// Reordering the threads must not drop or repeat a block: every block of the padded grid is
    /// traced exactly once on every frame, for the grids the tiers launch (stride 3 to 7 at 720p,
    /// 1080p and 4K), the multiplier each `frame & 3` picks, and a frame counter near the wrap.
    #[test]
    fn the_update_launch_order_traces_every_block_once() {
        use super::super::scene_buffer::CACHE_UPDATE_STRIDE_BY_TIER;
        let frames = [0, 1, 2, 3, 4, 77, 1_000_003, u32::MAX - 1, u32::MAX];
        for (width, height) in [(1280, 720), (1920, 1080), (3840, 2160)] {
            for stride in CACHE_UPDATE_STRIDE_BY_TIER {
                let grid = update_thread_grid(width, height, stride);
                let n = (grid.0 * grid.1) as usize;
                // Every frame at 720p; the larger grids take the frames that exercise each multiplier.
                let frames: &[u32] = if width == 1280 { &frames } else { &frames[..5] };
                for &frame in frames {
                    let mut seen = vec![false; n];
                    for y in 0..grid.1 {
                        for x in 0..grid.0 {
                            let (bx, by) = update_block_of_thread((x, y), grid, frame);
                            assert!(bx < grid.0 && by < grid.1, "{width}x{height}/{stride} frame {frame}");
                            let slot = &mut seen[(by * grid.0 + bx) as usize];
                            assert!(!*slot, "block ({bx}, {by}) traced twice: {width}x{height}/{stride} frame {frame}");
                            *slot = true;
                        }
                    }
                    assert!(seen.iter().all(|&s| s), "{width}x{height}/{stride} frame {frame}");
                }
            }
        }
    }

    /// The bijection needs each multiplier coprime with the thread count: a prime above every
    /// count a launch can reach is. The shader carries exactly these constants and has no thread
    /// that keeps its own block.
    #[test]
    fn the_update_launch_order_multipliers_are_prime_and_in_the_shader() {
        // 8K at stride 3, rounded to workgroups, is under 2^22 threads; the bound leaves room.
        let largest_grid = 1u64 << 26;
        for a in UPDATE_ORDER_MULTIPLIERS {
            assert!(a > largest_grid && a < (1 << 32));
            assert!((2..=65_536u64).all(|d| a % d != 0), "{a} has a factor below 2^16, so it is not prime");
        }
        let shader = include_str!("../../shaders/radiance_cache_update.comp");
        for a in UPDATE_ORDER_MULTIPLIERS {
            assert!(shader.contains(&format!("{a}ul")), "the shader lost the multiplier {a}");
        }
        assert!(shader.contains("uvec2 block = updateBlockOfThread(gl_GlobalInvocationID.xy, frame);"));
        assert!(!shader.contains("uvec2 block = gl_GlobalInvocationID.xy;"));
    }

    /// #8084 — the shader and its Rust mirror must agree on every constant.
    /// `updateBlockOfThread` writes `h = frame * 2654435761u; h ^= h >> 15;
    // h *= 2246822519u; h ^= h >> 13;` — if either hash multiplier drifts,
    // the bijection between `frame` and `h` breaks and blocks can be
    // dropped or repeated. The mirror checks `a` multipliers; this test
    // checks the two `h` multipliers.
    #[test]
    fn the_update_hash_multipliers_are_in_the_shader() {
        let shader = include_str!("../../shaders/radiance_cache_update.comp");
        for h in [2654435761u32, 2246822519u32] {
            assert!(
                shader.contains(&format!("{h}u")),
                "the shader lost the hash multiplier {h}u for `h` in updateBlockOfThread"
            );
        }
    }

    /// What the order is for: the thread the GPU launches late must not always trace a late row.
    /// Launch order is the index `l`; the last quarter of it, as built, traces the last quarter of
    /// the rows (mean row 0.875 of the grid). Averaged over 64 frames the mean row of that quarter
    /// has to sit near the middle of the grid instead.
    #[test]
    fn the_last_launched_threads_do_not_trace_the_last_rows() {
        let grid = update_thread_grid(1280, 720, 5);
        let n = grid.0 * grid.1;
        let mut mean_row = 0.0;
        for frame in 0..64 {
            let mut sum = 0.0;
            for l in n - n / 4..n {
                let (_, row) = update_block_of_thread((l % grid.0, l / grid.0), grid, frame);
                sum += f64::from(row) / f64::from(grid.1 - 1);
            }
            mean_row += sum / f64::from(n / 4) / 64.0;
        }
        assert!((0.45..0.55).contains(&mean_row), "the last quarter of the launch traces mean row {mean_row:.3}");
    }

    /// One invocation per entry: the dispatch has to cover every slot, and the
    /// shader's workgroup width is the constant the dispatch divides by.
    #[test]
    fn resolve_dispatch_covers_every_entry() {
        assert!(
            u64::from(CACHE_ENTRY_COUNT.div_ceil(RESOLVE_WORKGROUP_SIZE))
                * u64::from(RESOLVE_WORKGROUP_SIZE)
                >= u64::from(CACHE_ENTRY_COUNT)
        );
        let shader = include_str!("../../shaders/radiance_cache_resolve.comp");
        assert!(shader.contains(&format!(
            "layout(local_size_x = {RESOLVE_WORKGROUP_SIZE}, local_size_y = 1, local_size_z = 1) in;"
        )));
        assert!(
            shader.contains("uint slot = gl_GlobalInvocationID.x;"),
            "the shader folds one entry per invocation"
        );
    }

    /// The header's stale limit is the named constant, not a literal that can
    /// drift from the one the PRD publishes.
    #[test]
    fn the_header_carries_the_named_stale_limit() {
        let source = crate::source_scan::production_text(include_str!("radiance_cache.rs"));
        let write = &source[source.find("unsafe fn write_header(").expect("write_header")..];
        let write = &write[..write.find("cmd_update_buffer").expect("the buffer write")];
        assert!(write.contains("RADIANCE_CACHE_STALE_FRAMES"));
    }

    #[test]
    fn the_buffer_covers_the_header_and_every_entry() {
        assert!(CACHE_ENTRY_COUNT.is_power_of_two(), "shaders mask with count - 1");
        assert_eq!(CACHE_ENTRIES_OFFSET, 32);
        assert_eq!(
            cache_buffer_size_bytes(),
            CACHE_ENTRIES_OFFSET + u64::from(CACHE_ENTRY_COUNT) * CACHE_ENTRY_STRIDE
        );
    }

    /// Both passes read `cacheEntryCount`, so the header has to be written (at
    /// creation, and in `dispatch` ahead of the update pass) before any dispatch.
    #[test]
    fn the_header_is_written_before_anything_reads_it() {
        let source = crate::source_scan::production_text(include_str!("radiance_cache.rs"));
        let body = |from: &str| &source[source.find(from).expect(from)..];
        assert!(body("pub(super) fn new(").contains(".initialize_buffer("));
        let dispatch = body("pub(super) unsafe fn dispatch(");
        let header = dispatch.find("self.write_header(").expect("header write");
        let update = dispatch.find("cmd_dispatch(").expect("update dispatch");
        assert!(header < update, "header must precede the update dispatch");
    }
}
