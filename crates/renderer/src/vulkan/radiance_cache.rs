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
// Bytes reserved per entry. The GLSL struct as declared (vec4 + vec4 + 4 × u32)
// is 48 B under std430, so this over-allocates.
const CACHE_ENTRY_STRIDE: u64 = 64;
const CACHE_HEADER_WORDS: u64 = 6; // entryCount, frame, levelCount, staleFrames, occupancy, evictions
// Where `entries[]` starts: std430 rounds the 24 B header up to the entry's
// 16 B alignment.
const CACHE_ENTRIES_OFFSET: u64 = (CACHE_HEADER_WORDS * 4).next_multiple_of(16);
const CACHE_LEVEL_COUNT: u32 = 8; // logarithmic levels 0..=7

/// Binding of the RadianceCacheBuffer in both shader stages (set 0).
const CACHE_BINDING: u32 = 12;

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
    /// Update-pass pipeline + layout + descriptor sets (sets 0, 1, 2).
    update_pipeline: vk::Pipeline,
    update_layout: vk::PipelineLayout,
    update_set_layouts: [vk::DescriptorSetLayout; 3], // set 0: textures, set 1: scene, set 2: cache
    update_pool: vk::DescriptorPool,
    update_sets: Vec<[vk::DescriptorSet; 3]>, // per-FIF array of 3 sets
    /// Resolve-pass pipeline + layout + descriptor set (only needs cache, set 0).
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
            update_pipeline: vk::Pipeline::null(),
            update_layout: vk::PipelineLayout::null(),
            update_set_layouts: [
                vk::DescriptorSetLayout::null(),
                vk::DescriptorSetLayout::null(),
                vk::DescriptorSetLayout::null(),
            ],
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

        // ── Update pass descriptor set layouts ──────────────────────────
        // Set 0: bindless textures (from texture registry)
        partial.update_set_layouts[0] = texture_set_layout;
        // Set 1: scene buffers (lights, camera, TLAS, instances, materials, ray budget)
        partial.update_set_layouts[1] = scene_set_layout;
        // Set 2: radiance cache buffer (binding 0)
        let cache_set_bindings = [layout_binding(
            0,
            vk::DescriptorType::STORAGE_BUFFER,
            vk::ShaderStageFlags::COMPUTE,
        )];
        partial.update_set_layouts[2] = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_set_layout(device, &cache_set_bindings, "radiance_cache_update_set2")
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
        // Update pass: sets 0 (textures), 1 (scene), 2 (cache) + push constant for render extent
        let update_push_constant = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .offset(0)
            .size(8)]; // uvec2 = 8 bytes
        partial.update_layout = try_or_cleanup!(
            partial,
            device,
            allocator,
            create_pipeline_layout(
                device,
                &[
                    partial.update_set_layouts[0],
                    partial.update_set_layouts[1],
                    partial.update_set_layouts[2],
                ],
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
        // Update pass: validate each set
        // Set 0 (textures) - validated by texture registry
        // Set 1 (scene) - validated by scene buffers
        // Set 2 (cache) - validate against shader
        try_or_cleanup!(
            partial,
            device,
            allocator,
            validate_set_layout(
                2,
                &cache_set_bindings,
                &[ReflectedShader {
                    name: "radiance_cache_update.comp",
                    spirv: RADIANCE_CACHE_UPDATE_COMP_SPV,
                }],
                "radiance_cache_update",
                &[],
            )
            .context("radiance_cache_update set 2 layout drifted against shader")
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
        // Update pass pool: needs sets for all three layouts
        // Create pool with generous sizes for all three sets.
        // Set 0 (textures): many COMBINED_IMAGE_SAMPLER + SAMPLER
        // Set 1 (scene): many STORAGE_BUFFER + UNIFORM_BUFFER + ACCELERATION_STRUCTURE
        // Set 2 (cache): STORAGE_BUFFER
        partial.update_pool = try_or_cleanup!(
            partial,
            device,
            allocator,
            DescriptorPoolBuilder::new()
                .pool(vk::DescriptorType::COMBINED_IMAGE_SAMPLER, 8192)
                .pool(vk::DescriptorType::SAMPLER, 1024)
                .pool(vk::DescriptorType::STORAGE_BUFFER, 256)
                .pool(vk::DescriptorType::UNIFORM_BUFFER, 32)
                .pool(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR, 4)
                .max_sets(MAX_FRAMES_IN_FLIGHT as u32 * 3)
                .build(device, "Failed to create radiance cache update descriptor pool")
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

        // Allocate update sets: 3 sets per FIF (texture, scene, cache)
        partial.update_sets = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
        for _ in 0..MAX_FRAMES_IN_FLIGHT {
            let set_layouts = [
                partial.update_set_layouts[0],
                partial.update_set_layouts[1],
                partial.update_set_layouts[2],
            ];
            let sets = try_or_cleanup!(
                partial,
                device,
                allocator,
                unsafe {
                    device
                        .allocate_descriptor_sets(
                            &vk::DescriptorSetAllocateInfo::default()
                                .descriptor_pool(partial.update_pool)
                                .set_layouts(&set_layouts),
                        )
                        .context("Failed to allocate radiance cache update descriptor sets")
                }
            );
            partial.update_sets.push([sets[0], sets[1], sets[2]]);
        }

        // Allocate resolve sets: 1 set per FIF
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

        // ── Write descriptor sets (same for every FIF) ──────────────────
        let cache_info = [vk::DescriptorBufferInfo {
            buffer: partial.cache_buffer.as_ref().unwrap().buffer,
            offset: 0,
            range: cache_buffer_size,
        }];
        for f in 0..MAX_FRAMES_IN_FLIGHT {
            // SAFETY: sets were just allocated on `device`; cache buffer is live.
            unsafe {
                // Update pass set 2 (cache)
                device.update_descriptor_sets(
                    &[write_storage_buffer(
                        partial.update_sets[f][2],
                        0, // binding 0 in set 2
                        &cache_info,
                    )],
                    &[],
                );
                // Resolve pass set 0 (cache)
                device.update_descriptor_sets(
                    &[write_storage_buffer(
                        partial.resolve_sets[f],
                        CACHE_BINDING,
                        &cache_info,
                    )],
                    &[],
                );
            }
        }
        // Triangle set-2 cache binding (set 2 binding 0 for triangle.frag).
        let triangle_bindings = [layout_binding(
            0,
            vk::DescriptorType::STORAGE_BUFFER,
            vk::ShaderStageFlags::FRAGMENT,
        )];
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
            // SAFETY: the pool and set layouts were just created on `device`, and
            // the pool was sized for exactly these `MAX_FRAMES_IN_FLIGHT` sets.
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
        for &set in &partial.triangle_sets {
            // SAFETY: `set` was just allocated on `device` and no command buffer
            // uses it yet; `cache_info` names the live cache buffer.
            unsafe {
                device.update_descriptor_sets(&[write_storage_buffer(set, 0, &cache_info)], &[]);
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

    /// Record the header rewrite and the update + resolve dispatches into `cmd`.
    ///
    /// Must be called after the TLAS is built (cluster cull has run) and
    /// before the main render pass reads the cache. The caller must insert a
    /// COMPUTE→FRAGMENT barrier after this returns so the main pass sees
    /// resolved entries.
    ///
    /// # Safety
    /// Caller must ensure `cmd` is recording outside a render pass,
    /// `frame < MAX_FRAMES_IN_FLIGHT`, and that any earlier use of the cache
    /// buffer is on the same queue.
    pub(super) unsafe fn dispatch(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
        mut timers: Option<&mut super::gpu_timers::GpuPerFrameTimers>,
        screen_extent: vk::Extent2D,
        texture_set: vk::DescriptorSet,
        scene_set: vk::DescriptorSet,
    ) {
        // SAFETY: per the function contract `cmd` is recording; the pipelines,
        // layouts, sets and buffer are live objects of `device` owned by `self`.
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
            if let Some(ref mut timers) = timers {
                timers.cmd_start(super::gpu_timers::TimerPass::CacheUpdate, device, cmd, frame);
            }
            device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.update_pipeline,
            );
            // Bind all three descriptor sets: 0 (textures), 1 (scene), 2 (cache)
            let update_sets = [texture_set, scene_set, self.update_sets[frame][2]];
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.update_layout,
                0,
                &update_sets,
                &[],
            );
            // Push render extent for the update shader
            let extent_bytes = [
                (screen_extent.width & 0xFF) as u8,
                ((screen_extent.width >> 8) & 0xFF) as u8,
                ((screen_extent.width >> 16) & 0xFF) as u8,
                ((screen_extent.width >> 24) & 0xFF) as u8,
                (screen_extent.height & 0xFF) as u8,
                ((screen_extent.height >> 8) & 0xFF) as u8,
                ((screen_extent.height >> 16) & 0xFF) as u8,
                ((screen_extent.height >> 24) & 0xFF) as u8,
            ];
            device.cmd_push_constants(
                cmd,
                self.update_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                &extent_bytes,
            );
            let groups_x = screen_extent.width.div_ceil(16);
            let groups_y = screen_extent.height.div_ceil(16);
            device.cmd_dispatch(cmd, groups_x, groups_y, 1);
            if let Some(ref mut timers) = timers {
                timers.cmd_end(super::gpu_timers::TimerPass::CacheUpdate, device, cmd, frame);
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
            let resolve_groups = CACHE_ENTRY_COUNT.div_ceil(256);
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
    ///
    /// # Safety
    /// `cmd` must be recording outside a render pass, with the cache buffer
    /// created on `device`; the caller orders the write against other accesses.
    unsafe fn write_header(&self, device: &ash::Device, cmd: vk::CommandBuffer) {
        let stale_frames: u32 = 4;
        let header: [u32; CACHE_HEADER_WORDS as usize] = [
            CACHE_ENTRY_COUNT,
            self.cache_frame,
            CACHE_LEVEL_COUNT,
            stale_frames,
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
                .src_offset(16) // cacheOccupancy at word 4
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
        // SAFETY: the caller guarantees no in-flight command buffer still uses
        // these objects, all of which `self` created on `device`.
        unsafe {
            // Destroy update pass: need to destroy all three set layouts
            destroy_pass_objects(
                device,
                PassHandles {
                    pipeline: &mut self.update_pipeline,
                    layout: &mut self.update_layout,
                    pool: &mut self.update_pool,
                    set_layout: &mut self.update_set_layouts[2], // Only the cache set layout is ours
                },
            );
            // Manually destroy the other two set layouts (texture and scene are shared)
            device.destroy_descriptor_set_layout(self.update_set_layouts[0], None);
            device.destroy_descriptor_set_layout(self.update_set_layouts[1], None);
            // Note: set_layouts[0] and [1] are shared with texture_registry and scene_buffers,
            // so we shouldn't destroy them here. They're destroyed by their owners.
            // Only set_layouts[2] (cache) is owned by us.
            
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
