//! Volumetrics pipeline construction — the one-time build path.
//!
//! Split out of `volumetrics.rs` under #2256, which tracked that file
//! crossing the 2000-LOC threshold behind the Session-62 fog/shadow-policy
//! feature arc. The seam is the one the issue proposed and the one
//! `context/{mod,draw,resize,…}.rs` already established for `VulkanContext`:
//! **construct here, record next door**. This module owns `new` /
//! `new_inner` / `create_volume` / `initialize_layouts`; the per-frame
//! recording path (`dispatch`, `record_neutral_frame`, the `write_*`
//! descriptor updates) stays in the parent, along with every pure helper and
//! GPU-struct definition the shader contract is pinned against.
//!
//! Nothing here changed in the move — the functions were relocated verbatim,
//! and the `impl VolumetricsPipeline` block below continues the parent's, so
//! `VolumetricsPipeline::new` and `initialize_layouts` remain inherent
//! methods and no call site outside this crate moved with them.

use super::*;
use crate::vulkan::descriptors::clamp_sampler;
use crate::vulkan::descriptors::compute_binding;
// The relocated code addressed these as `super::<mod>` while it lived one
// level up in `volumetrics.rs`. Importing them by name — rather than
// re-spelling six call sites as `super::super::<mod>` — keeps every moved
// line at or below its original length, so the move introduces no
// reformatting and stays diffable against the original.
use super::super::{descriptors, pipeline, texture};
use crate::vulkan::descriptors::{general_sampled_image_info, sampled_image_info, storage_image_info};

pub(in crate::vulkan) fn volumetrics_inject_layout_bindings(
) -> Vec<vk::DescriptorSetLayoutBinding<'static>> {
    vec![
        compute_binding(0, vk::DescriptorType::STORAGE_IMAGE),
        compute_binding(1, vk::DescriptorType::UNIFORM_BUFFER),
        // 2: scene TLAS (Phase 2c). Updated each frame via
        // `write_tlas` from `draw_frame` before dispatch — same flow
        // as `CausticPipeline::write_tlas`. Used by the injection
        // shader's shadow visibility ray query.
        compute_binding(2, vk::DescriptorType::ACCELERATION_STRUCTURE_KHR),
        // 3/4/5: Phase 2b point/spot light injection — the same
        // per-frame lights SSBO + cluster grid + light-index list
        // `ClusterCullPipeline` already builds for the fragment
        // shader (`triangle.frag`'s `lights[]` / `clusters[]` /
        // `clusterLightIndices[]`), reused here rather than
        // building a separate froxel-space light-culling
        // structure. Written per-frame via `write_lights_and_clusters`
        // (same deferred-write flow as `write_tlas`, since the
        // buffer *contents* are rebuilt every frame even though the
        // handles are frame-in-flight-stable).
        compute_binding(3, vk::DescriptorType::STORAGE_BUFFER),
        compute_binding(4, vk::DescriptorType::STORAGE_BUFFER),
        compute_binding(5, vk::DescriptorType::STORAGE_BUFFER),
        // 6: previous frame's raw V-buffer for temporal reprojection.
        compute_binding(6, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
        // 7/8/9: analytic local fog primitives and their camera-centered
        // 16^3 world-space clustered cull list.
        compute_binding(7, vk::DescriptorType::STORAGE_BUFFER),
        compute_binding(8, vk::DescriptorType::STORAGE_BUFFER),
        compute_binding(9, vk::DescriptorType::STORAGE_BUFFER),
        // Immutable boot-generated Perlin-Worley base density and
        // higher-frequency erosion detail.
        compute_binding(10, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
        compute_binding(11, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
        // 12/13: current write + previous sampled scalar emission share.
        // This provenance cannot be reconstructed from the RGBA V-buffer
        // after thermal emission and stochastic lighting are combined.
        compute_binding(12, vk::DescriptorType::STORAGE_IMAGE),
        compute_binding(13, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
        // 14/15: current write + previous sampled canonical chemistry
        // `(fuel, temperature, soot extinction, radiance calibration)`.
        compute_binding(14, vk::DescriptorType::STORAGE_IMAGE),
        compute_binding(15, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
        // 16/17: current write + previous sampled canonical dynamics
        // `(world-space velocity xyz, specific overpressure)`.
        compute_binding(16, vk::DescriptorType::STORAGE_IMAGE),
        compute_binding(17, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
        // 18: fixed-point transported-field radiant moments. GPU writes
        // this slot; the host drains it only after the slot fence.
        compute_binding(18, vk::DescriptorType::STORAGE_BUFFER),
        // 19/20/21: current GpuInstance table plus canonical global
        // vertex/index SSBOs. A TLAS committed hit's custom index lands
        // directly in binding 19, and its primitive index addresses the
        // matching rigid triangle in bindings 20/21.
        compute_binding(19, vk::DescriptorType::STORAGE_BUFFER),
        compute_binding(20, vk::DescriptorType::STORAGE_BUFFER),
        compute_binding(21, vk::DescriptorType::STORAGE_BUFFER),
        // 22/23: current write + previous sampled spectral scattering
        // coefficient. Keeping optics separate leaves bindings 14-17 as
        // single-purpose thermochemical and kinematic state.
        compute_binding(22, vk::DescriptorType::STORAGE_IMAGE),
        compute_binding(23, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
        // 24/25: #4784 — this frame's transport-occupancy mask (GPU
        // atomicOr marks) and the previous frame's (the read-side skip
        // gate). Same per-FIF previous-rotation as bindings 14-23.
        compute_binding(24, vk::DescriptorType::STORAGE_BUFFER),
        compute_binding(25, vk::DescriptorType::STORAGE_BUFFER),
    ]
    .into_iter()
    // 26..=31: the world-space combustion local grid (#6533).
    .chain(local_grid::inject_local_grid_bindings())
    // 32: the material table, read by the alpha-aware sun trace (VLM-SH-009). Its textures come from
    // the TextureRegistry's bindless set, the pipeline layout's second set, not from this one.
    .chain(std::iter::once(compute_binding(32, vk::DescriptorType::STORAGE_BUFFER)))
    .collect()
}

pub(in crate::vulkan) fn volumetrics_integrate_layout_bindings(
) -> Vec<vk::DescriptorSetLayoutBinding<'static>> {
    vec![
        // 0: read-only injection volume
        compute_binding(0, vk::DescriptorType::STORAGE_IMAGE),
        // 1: write-only integrated volume
        compute_binding(1, vk::DescriptorType::STORAGE_IMAGE),
        // 2: dt UBO
        compute_binding(2, vk::DescriptorType::UNIFORM_BUFFER),
    ]
}

impl VolumetricsPipeline {
    pub fn new(
        device: &ash::Device,
        allocator: &SharedAllocator,
        pipeline_cache: vk::PipelineCache,
        render_extent: vk::Extent2D,
        config: VolumetricsConfig,
        max_image_dimension_3d: u32,
        bindless_layout: vk::DescriptorSetLayout,
    ) -> Result<Self> {
        let config = config.validate()?;
        // #4781 — size the images from a divisor the device's 3D limit can
        // hold, but keep reporting the requested config through `config()`:
        // resize rebuilds from it, so a later smaller render extent gets the
        // finer requested grid back.
        let fitted =
            super::fit_froxel_divisor_to_device(render_extent, config, max_image_dimension_3d)
                .validate()?;
        if fitted != config {
            log::warn!(
                "Froxel XY divisor {} would exceed maxImageDimension3D {} at render {}x{}; \
                 using {} for this extent",
                config.froxel_xy_divisor,
                max_image_dimension_3d,
                render_extent.width,
                render_extent.height,
                fitted.froxel_xy_divisor,
            );
        }
        let result = Self::new_inner(
            device,
            allocator,
            pipeline_cache,
            render_extent,
            fitted,
            bindless_layout,
        )
        .map(
            |mut pipeline| {
                pipeline.config = config;
                pipeline
            },
        );
        if let Err(ref e) = result {
            log::debug!("Volumetrics pipeline creation failed at: {e}");
        }
        result
    }

    fn new_inner(
        device: &ash::Device,
        allocator: &SharedAllocator,
        pipeline_cache: vk::PipelineCache,
        render_extent: vk::Extent2D,
        config: VolumetricsConfig,
        bindless_layout: vk::DescriptorSetLayout,
    ) -> Result<Self> {
        let extent = froxel_extent(render_extent, config);
        let mut partial = Self {
            pipeline: vk::Pipeline::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            descriptor_set_layout: vk::DescriptorSetLayout::null(),
            descriptor_pool: vk::DescriptorPool::null(),
            descriptor_sets: Vec::new(),
            history_sampler: vk::Sampler::null(),
            transport_sampler: vk::Sampler::null(),
            density_noise_sampler: vk::Sampler::null(),
            base_noise_volume: None,
            detail_noise_volume: None,
            extent,
            config,
            lighting_volumes: Vec::new(),
            emission_history_volumes: Vec::new(),
            combustion_state_volumes: Vec::new(),
            combustion_dynamics_volumes: Vec::new(),
            combustion_optical_volumes: Vec::new(),
            param_buffers: Vec::new(),
            fog_volume_buffers: Vec::new(),
            fog_cluster_buffers: Vec::new(),
            fog_cluster_index_buffers: Vec::new(),
            combustion_light_moment_buffers: Vec::new(),
            combustion_light_grid_centers: [[0.0; 3]; MAX_FRAMES_IN_FLIGHT],
            combustion_light_grid_valid: [false; MAX_FRAMES_IN_FLIGHT],
            // `true`: the allocation is not zeroed, so the first drain must
            // still run its `fill(0)` to prime it for the first `atomicAdd`.
            combustion_moment_dirty: [true; MAX_FRAMES_IN_FLIGHT],
            combustion_light_candidates_scratch: Vec::new(),
            last_combustion_light_topology: None,
            fog_volume_upload: Box::new(GpuFogVolumeUpload::default()),
            fog_cluster_entries: fog_cluster_entries(),
            fog_cluster_indices: vec![0; FOG_VOLUME_INDEX_COUNT].into_boxed_slice(),
            fog_cluster_refs_scratch: Vec::new(),
            // Full extent: forces the first write to each buffer to cover the
            // whole range, since the allocation is not zero-initialised.
            fog_cluster_dirty_range: [(0, FOG_VOLUME_CLUSTER_COUNT); MAX_FRAMES_IN_FLIGHT],
            fog_cluster_occupancy: Box::new([0u32; FOG_VOLUME_CLUSTER_COUNT]),
            combustion_occupancy_buffers: Vec::new(),
            integration_pipeline: vk::Pipeline::null(),
            integration_pipeline_layout: vk::PipelineLayout::null(),
            integration_descriptor_set_layout: vk::DescriptorSetLayout::null(),
            integration_descriptor_pool: vk::DescriptorPool::null(),
            integration_descriptor_sets: Vec::new(),
            integrated_volumes: Vec::new(),
            integration_param_buffers: Vec::new(),
            history_valid: false,
            dispatched_this_frame: false,
            transport_fields: TransportFieldState::default(),
            last_simulation_time_seconds: None,
            pending_simulation_time_seconds: None,
            combustion_active_until_seconds: f32::NEG_INFINITY,
            tlas_written: [false; MAX_FRAMES_IN_FLIGHT],
            lights_written: [false; MAX_FRAMES_IN_FLIGHT],
            boundary_geometry_written: [false; MAX_FRAMES_IN_FLIGHT],
            local_grid: None,
        };

        Self::create_froxel_volumes(&mut partial, device, allocator, extent)?;
        Self::create_inject_params(&mut partial, device, allocator)?;
        Self::build_inject_pass(&mut partial, device, allocator, pipeline_cache, bindless_layout)?;
        Self::build_integration_pass(&mut partial, device, allocator, pipeline_cache, config, extent)?;
        Self::create_local_grid(&mut partial, device, allocator, pipeline_cache, render_extent, config, extent)?;

        Ok(partial)
    }

    /// Stage 1: the per-frame-in-flight froxel volumes and the shared noise volumes and samplers. Builds into `partial`; on a failure `try_or_cleanup!` has already
    /// torn `partial` down, so the caller only propagates the error.
    fn create_froxel_volumes(
        partial: &mut Self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        extent: vk::Extent3D,
    ) -> Result<()> {
        // ── 1. Allocate per-frame-in-flight froxel volumes ────────────
        // Six volumes per frame: lighting (injection output → integration
        // input), integrated (integration output → composite read), scalar
        // emission provenance, and three transported-combustion history fields.
        for i in 0..MAX_FRAMES_IN_FLIGHT {
            let slot = try_or_cleanup!(
                partial,
                device,
                allocator,
                Self::create_volume(
                    device,
                    allocator,
                    &format!("volumetrics_lighting_{i}"),
                    extent,
                    FROXEL_FORMAT,
                    vk::ImageUsageFlags::STORAGE
                        | vk::ImageUsageFlags::SAMPLED
                        | vk::ImageUsageFlags::TRANSFER_DST,
                )
            );
            partial.lighting_volumes.push(slot);
            let emission_history = try_or_cleanup!(
                partial,
                device,
                allocator,
                Self::create_volume(
                    device,
                    allocator,
                    &format!("volumetrics_emission_history_{i}"),
                    extent,
                    EMISSION_HISTORY_FORMAT,
                    vk::ImageUsageFlags::STORAGE
                        | vk::ImageUsageFlags::SAMPLED
                        | vk::ImageUsageFlags::TRANSFER_DST,
                )
            );
            partial.emission_history_volumes.push(emission_history);
            let combustion_state = try_or_cleanup!(
                partial,
                device,
                allocator,
                Self::create_volume(
                    device,
                    allocator,
                    &format!("volumetrics_combustion_state_{i}"),
                    extent,
                    COMBUSTION_FIELD_FORMAT,
                    vk::ImageUsageFlags::STORAGE
                        | vk::ImageUsageFlags::SAMPLED
                        | vk::ImageUsageFlags::TRANSFER_DST,
                )
            );
            partial.combustion_state_volumes.push(combustion_state);
            let combustion_dynamics = try_or_cleanup!(
                partial,
                device,
                allocator,
                Self::create_volume(
                    device,
                    allocator,
                    &format!("volumetrics_combustion_dynamics_{i}"),
                    extent,
                    COMBUSTION_FIELD_FORMAT,
                    vk::ImageUsageFlags::STORAGE
                        | vk::ImageUsageFlags::SAMPLED
                        | vk::ImageUsageFlags::TRANSFER_DST,
                )
            );
            partial
                .combustion_dynamics_volumes
                .push(combustion_dynamics);
            let combustion_optical = try_or_cleanup!(
                partial,
                device,
                allocator,
                Self::create_volume(
                    device,
                    allocator,
                    &format!("volumetrics_combustion_optical_{i}"),
                    extent,
                    COMBUSTION_FIELD_FORMAT,
                    vk::ImageUsageFlags::STORAGE
                        | vk::ImageUsageFlags::SAMPLED
                        | vk::ImageUsageFlags::TRANSFER_DST,
                )
            );
            partial.combustion_optical_volumes.push(combustion_optical);
            let integrated = try_or_cleanup!(
                partial,
                device,
                allocator,
                Self::create_volume(
                    device,
                    allocator,
                    &format!("volumetrics_integrated_{i}"),
                    extent,
                    FROXEL_FORMAT,
                    vk::ImageUsageFlags::STORAGE
                        | vk::ImageUsageFlags::SAMPLED
                        | vk::ImageUsageFlags::TRANSFER_DST,
                )
            );
            partial.integrated_volumes.push(integrated);
        }
        partial.base_noise_volume = Some(try_or_cleanup!(
            partial,
            device,
            allocator,
            Self::create_volume(
                device,
                allocator,
                "volumetrics_base_noise",
                vk::Extent3D {
                    width: BASE_NOISE_SIZE,
                    height: BASE_NOISE_SIZE,
                    depth: BASE_NOISE_SIZE,
                },
                DENSITY_NOISE_FORMAT,
                vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            )
        ));
        partial.detail_noise_volume = Some(try_or_cleanup!(
            partial,
            device,
            allocator,
            Self::create_volume(
                device,
                allocator,
                "volumetrics_detail_noise",
                vk::Extent3D {
                    width: DETAIL_NOISE_SIZE,
                    height: DETAIL_NOISE_SIZE,
                    depth: DETAIL_NOISE_SIZE,
                },
                DENSITY_NOISE_FORMAT,
                vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            )
        ));

        // History must never filter across XY froxel boundaries: adjacent
        // columns can be separated by opaque structure. The shader performs
        // explicit nearest-XY/linear-Z texelFetch reconstruction, and the
        // nearest sampler keeps accidental future texture() calls conservative.
        // All volumes remain in GENERAL for storage writes and history reads.
        // SAFETY: `device` is live; the create info contains no borrowed
        // extension chain, and the resulting sampler is owned by `partial`
        // until construction rollback or `destroy`.
        partial.history_sampler = try_or_cleanup!(partial, device, allocator, unsafe {
            clamp_sampler(device, vk::Filter::NEAREST, vk::SamplerMipmapMode::NEAREST)
                .context("Volumetrics history sampler")
        });

        // Transport needs sub-froxel motion: nearest sampling would keep
        // velocity pinned until it crossed a whole cell and produce blocky
        // smoke. A dedicated linear/clamp sampler is safe here because the
        // chemistry field is continuous; raw radiance history deliberately
        // keeps its separate nearest-column sampler to avoid wall bleeding.
        // SAFETY: same ownership/lifetime contract as `history_sampler`.
        partial.transport_sampler = try_or_cleanup!(partial, device, allocator, unsafe {
            clamp_sampler(device, vk::Filter::LINEAR, vk::SamplerMipmapMode::NEAREST)
                .context("Volumetrics transport sampler")
        });

        // The density generator is periodic at the voxel boundary, so
        // trilinear filtering remains continuous across every repeat seam.
        // SAFETY: `device` is live, the create info has no extension chain,
        // and the sampler handle is owned by `partial` until rollback or
        // explicit pipeline destruction.
        partial.density_noise_sampler = try_or_cleanup!(partial, device, allocator, unsafe {
            device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::LINEAR)
                        .min_filter(vk::Filter::LINEAR)
                        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                        .address_mode_u(vk::SamplerAddressMode::REPEAT)
                        .address_mode_v(vk::SamplerAddressMode::REPEAT)
                        .address_mode_w(vk::SamplerAddressMode::REPEAT),
                    None,
                )
                .context("Volumetrics density-noise sampler")
        });
        Ok(())
    }
    /// Stage 2: the per-frame injection parameter UBOs. Builds into `partial`; on a failure `try_or_cleanup!` has already
    /// torn `partial` down, so the caller only propagates the error.
    fn create_inject_params(
        partial: &mut Self,
        device: &ash::Device,
        allocator: &SharedAllocator,
    ) -> Result<()> {
        // ── 2. Per-frame parameter UBOs ───────────────────────────────
        let param_size = std::mem::size_of::<VolumetricsParams>() as vk::DeviceSize;
        for _ in 0..MAX_FRAMES_IN_FLIGHT {
            let buf = try_or_cleanup!(
                partial,
                device,
                allocator,
                GpuBuffer::create_host_visible(
                    device,
                    allocator,
                    param_size,
                    vk::BufferUsageFlags::UNIFORM_BUFFER,
                )
            );
            partial.param_buffers.push(buf);
            partial.fog_volume_buffers.push(try_or_cleanup!(
                partial,
                device,
                allocator,
                GpuBuffer::create_host_visible(
                    device,
                    allocator,
                    std::mem::size_of::<GpuFogVolumeUpload>() as vk::DeviceSize,
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )
            ));
            partial.fog_cluster_buffers.push(try_or_cleanup!(
                partial,
                device,
                allocator,
                GpuBuffer::create_host_visible(
                    device,
                    allocator,
                    std::mem::size_of::<[GpuFogClusterEntry; FOG_VOLUME_CLUSTER_COUNT]>()
                        as vk::DeviceSize,
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )
            ));
            partial.fog_cluster_index_buffers.push(try_or_cleanup!(
                partial,
                device,
                allocator,
                GpuBuffer::create_host_visible(
                    device,
                    allocator,
                    std::mem::size_of::<[u32; FOG_VOLUME_INDEX_COUNT]>() as vk::DeviceSize,
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )
            ));
            let moment_buffer = try_or_cleanup!(
                partial,
                device,
                allocator,
                GpuBuffer::create_host_readback(
                    device,
                    allocator,
                    std::mem::size_of::<[GpuCombustionLightMoment; COMBUSTION_LIGHT_GRID_COUNT]>()
                        as vk::DeviceSize,
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )
            );
            partial.combustion_light_moment_buffers.push(moment_buffer);
            let moment_init = (|| -> Result<()> {
                let moment_buffer = partial
                    .combustion_light_moment_buffers
                    .last_mut()
                    .expect("moment buffer was just pushed");
                moment_buffer.mapped_slice_mut()?.fill(0);
                moment_buffer.flush_if_needed(device)
            })();
            try_or_cleanup!(
                partial,
                device,
                allocator,
                moment_init
            );
            // #4784 — per-slot coarse transport-occupancy mask on the 16³
            // fog-cluster grid. Host-visible because `dispatch` zeroes it and
            // seed-marks transported-source clusters before every submit (the
            // all-slots fence wait at the top of `draw_frame` has retired its
            // previous reader); the inject pass then accumulates GPU marks
            // into it, and the NEXT frame's inject reads it as the skip gate.
            let occupancy_buffer = try_or_cleanup!(
                partial,
                device,
                allocator,
                GpuBuffer::create_host_visible(
                    device,
                    allocator,
                    std::mem::size_of::<[u32; FOG_VOLUME_CLUSTER_COUNT]>() as vk::DeviceSize,
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )
            );
            partial.combustion_occupancy_buffers.push(occupancy_buffer);
            let occupancy_init = (|| -> Result<()> {
                let occupancy_buffer = partial
                    .combustion_occupancy_buffers
                    .last_mut()
                    .expect("occupancy buffer was just pushed");
                occupancy_buffer.mapped_slice_mut()?.fill(0);
                occupancy_buffer.flush_if_needed(device)
            })();
            try_or_cleanup!(
                partial,
                device,
                allocator,
                occupancy_init
            );
        }
        Ok(())
    }
    /// Stages 3-6: the injection pass — descriptor set layout, compute pipeline, descriptor pool and sets, and their writes. Builds into `partial`; on a failure `try_or_cleanup!` has already
    /// torn `partial` down, so the caller only propagates the error.
    fn build_inject_pass(
        partial: &mut Self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        pipeline_cache: vk::PipelineCache,
        bindless_layout: vk::DescriptorSetLayout,
    ) -> Result<()> {
        let param_size = std::mem::size_of::<VolumetricsParams>() as vk::DeviceSize;

        // ── 3. Descriptor set layout ──────────────────────────────────
        let bindings = volumetrics_inject_layout_bindings();
        validate_set_layout(
            0,
            &bindings,
            &[ReflectedShader {
                name: "volumetrics_inject.comp",
                spirv: VOLUMETRICS_INJECT_COMP_SPV,
            }],
            "volumetrics",
            &[],
        )
        .expect("volumetrics descriptor layout drifted against volumetrics_inject.comp (see #427)");
        // SAFETY: `device` is live; `bindings` outlives the call; the layout
        // is owned by `partial` and destroyed on the error path / in destroy().
        partial.descriptor_set_layout = try_or_cleanup!(partial, device, allocator, unsafe {
            device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                    None,
                )
                .context("Volumetrics descriptor set layout")
        });

        // SAFETY: `device` is live; the referenced descriptor set layout was
        // just created above and is still live; result owned by `partial`.
        partial.pipeline_layout = try_or_cleanup!(partial, device, allocator, unsafe {
            device
                .create_pipeline_layout(
                    // set 0 = this pipeline's own; set 1 = the TextureRegistry's bindless
                    // texture array, for the alpha-aware sun trace (VLM-SH-009).
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(&[partial.descriptor_set_layout, bindless_layout]),
                    None,
                )
                .context("Volumetrics pipeline layout")
        });

        // ── 4. Compute pipeline ───────────────────────────────────────
        // load-module → create → destroy-module centralized in
        // pipeline::create_compute_pipeline (#1751); try_or_cleanup! adds the
        // partial-struct rollback on error.
        partial.pipeline = try_or_cleanup!(
            partial,
            device,
            allocator,
            pipeline::create_compute_pipeline(
                device,
                pipeline_cache,
                VOLUMETRICS_INJECT_COMP_SPV,
                partial.pipeline_layout,
                "Volumetrics injection",
            )
        );

        // ── 5. Descriptor pool + sets ─────────────────────────────────
        // Pool sizes derived from `bindings` (#1030 / REN-D10-NEW-09).
        partial.descriptor_pool = try_or_cleanup!(
            partial,
            device,
            allocator,
            DescriptorPoolBuilder::from_layout_bindings(&bindings, MAX_FRAMES_IN_FLIGHT as u32,)
                .max_sets(MAX_FRAMES_IN_FLIGHT as u32)
                .build(device, "Volumetrics descriptor pool")
        );

        let layouts = vec![partial.descriptor_set_layout; MAX_FRAMES_IN_FLIGHT];
        // SAFETY: `device` is live; `partial.descriptor_pool` was just built and
        // `layouts` (clones of the live set layout) outlive the call.
        partial.descriptor_sets = try_or_cleanup!(partial, device, allocator, unsafe {
            device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(partial.descriptor_pool)
                        .set_layouts(&layouts),
                )
                .context("Volumetrics descriptor sets")
        });

        // ── 6. Write descriptor sets ──────────────────────────────────
        for f in 0..MAX_FRAMES_IN_FLIGHT {
            let previous = (f + MAX_FRAMES_IN_FLIGHT - 1) % MAX_FRAMES_IN_FLIGHT;
            let lighting_info = [storage_image_info(partial.lighting_volumes[f].view)];
            let history_info = [general_sampled_image_info(partial.history_sampler, partial.lighting_volumes[previous].view)];
            let emission_history_write_info = [storage_image_info(partial.emission_history_volumes[f].view)];
            let previous_emission_history_info = [general_sampled_image_info(partial.history_sampler, partial.emission_history_volumes[previous].view)];
            let combustion_state_write_info = [storage_image_info(partial.combustion_state_volumes[f].view)];
            let previous_combustion_state_info = [general_sampled_image_info(partial.transport_sampler, partial.combustion_state_volumes[previous].view)];
            let combustion_dynamics_write_info = [storage_image_info(partial.combustion_dynamics_volumes[f].view)];
            let previous_combustion_dynamics_info = [general_sampled_image_info(partial.transport_sampler, partial.combustion_dynamics_volumes[previous].view)];
            let combustion_optical_write_info = [storage_image_info(partial.combustion_optical_volumes[f].view)];
            let previous_combustion_optical_info = [general_sampled_image_info(partial.transport_sampler, partial.combustion_optical_volumes[previous].view)];
            let params_info = [vk::DescriptorBufferInfo {
                buffer: partial.param_buffers[f].buffer,
                offset: 0,
                range: param_size,
            }];
            let fog_volume_info = [vk::DescriptorBufferInfo {
                buffer: partial.fog_volume_buffers[f].buffer,
                offset: 0,
                range: std::mem::size_of::<GpuFogVolumeUpload>() as vk::DeviceSize,
            }];
            let fog_cluster_info = [vk::DescriptorBufferInfo {
                buffer: partial.fog_cluster_buffers[f].buffer,
                offset: 0,
                range: std::mem::size_of::<[GpuFogClusterEntry; FOG_VOLUME_CLUSTER_COUNT]>()
                    as vk::DeviceSize,
            }];
            let fog_index_info = [vk::DescriptorBufferInfo {
                buffer: partial.fog_cluster_index_buffers[f].buffer,
                offset: 0,
                range: std::mem::size_of::<[u32; FOG_VOLUME_INDEX_COUNT]>() as vk::DeviceSize,
            }];
            let combustion_light_moment_info = [vk::DescriptorBufferInfo {
                buffer: partial.combustion_light_moment_buffers[f].buffer,
                offset: 0,
                range: std::mem::size_of::<[GpuCombustionLightMoment; COMBUSTION_LIGHT_GRID_COUNT]>(
                ) as vk::DeviceSize,
            }];
            let occupancy_range =
                std::mem::size_of::<[u32; FOG_VOLUME_CLUSTER_COUNT]>() as vk::DeviceSize;
            let occupancy_out_info = [vk::DescriptorBufferInfo {
                buffer: partial.combustion_occupancy_buffers[f].buffer,
                offset: 0,
                range: occupancy_range,
            }];
            let occupancy_in_info = [vk::DescriptorBufferInfo {
                buffer: partial.combustion_occupancy_buffers[previous].buffer,
                offset: 0,
                range: occupancy_range,
            }];
            let set = partial.descriptor_sets[f];
            let base_noise_info = [sampled_image_info(partial.density_noise_sampler, partial.base_noise_volume.as_ref().expect("base noise").view)];
            let detail_noise_info = [sampled_image_info(partial.density_noise_sampler, partial
                        .detail_noise_volume
                        .as_ref()
                        .expect("detail noise")
                        .view,)];
            let writes = [
                write_storage_image(set, 0, &lighting_info),
                write_uniform_buffer(set, 1, &params_info),
                write_combined_image_sampler(set, 6, &history_info),
                write_storage_buffer(set, 7, &fog_volume_info),
                write_storage_buffer(set, 8, &fog_cluster_info),
                write_storage_buffer(set, 9, &fog_index_info),
                write_combined_image_sampler(set, 10, &base_noise_info),
                write_combined_image_sampler(set, 11, &detail_noise_info),
                write_storage_image(set, 12, &emission_history_write_info),
                write_combined_image_sampler(set, 13, &previous_emission_history_info),
                write_storage_image(set, 14, &combustion_state_write_info),
                write_combined_image_sampler(set, 15, &previous_combustion_state_info),
                write_storage_image(set, 16, &combustion_dynamics_write_info),
                write_combined_image_sampler(set, 17, &previous_combustion_dynamics_info),
                write_storage_buffer(set, 18, &combustion_light_moment_info),
                write_storage_image(set, 22, &combustion_optical_write_info),
                write_combined_image_sampler(set, 23, &previous_combustion_optical_info),
                // #4784 — occupancy out points at THIS frame's mask (GPU
                // marks), in at the previous slot's (skip gate).
                write_storage_buffer(set, 24, &occupancy_out_info),
                write_storage_buffer(set, 25, &occupancy_in_info),
            ];
            // SAFETY: the written descriptor sets and the referenced froxel image
            // view + param UBO are freshly created here and not yet in use by any
            // in-flight frame.
            unsafe { device.update_descriptor_sets(&writes, &[]) };
        }
        Ok(())
    }
    /// Stages 7-11: the integration pass — its parameters, descriptor set layout, compute pipeline, descriptor pool and sets, and their writes. Builds into `partial`; on a failure `try_or_cleanup!` has already
    /// torn `partial` down, so the caller only propagates the error.
    fn build_integration_pass(
        partial: &mut Self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        pipeline_cache: vk::PipelineCache,
        config: VolumetricsConfig,
        extent: vk::Extent3D,
    ) -> Result<()> {
        // ── 7. Per-FIF integration parameters ─────────────────────────
        // The hybrid distribution makes slab thickness depend on Z. Keep the
        // parameters per-FIF so future weather-driven reach changes cannot
        // introduce a host-write / in-flight-read WAR hazard.
        let int_param_size = std::mem::size_of::<IntegrationParams>() as vk::DeviceSize;
        let int_params = IntegrationParams {
            grid: [
                config.grid_far_meters as f32 * WORLD_UNITS_PER_METER,
                LINEAR_DEPTH,
                LINEAR_SLICE_FRACTION,
                extent.depth as f32,
            ],
        };
        for _ in 0..MAX_FRAMES_IN_FLIGHT {
            let buffer = try_or_cleanup!(
                partial,
                device,
                allocator,
                GpuBuffer::create_host_visible(
                    device,
                    allocator,
                    int_param_size,
                    vk::BufferUsageFlags::UNIFORM_BUFFER,
                )
            );
            // #5946 — pushed before it is filled, so a failed write leaves the
            // buffer where `partial.destroy` frees it (the #5772 shape).
            partial.integration_param_buffers.push(buffer);
            let params_init = partial
                .integration_param_buffers
                .last_mut()
                .expect("integration params buffer was just pushed")
                .write_mapped(device, std::slice::from_ref(&int_params))
                .context("write integration params");
            try_or_cleanup!(
                partial,
                device,
                allocator,
                params_init
            );
        }

        // ── 8. Integration descriptor set layout ──────────────────────
        let int_bindings = volumetrics_integrate_layout_bindings();
        validate_set_layout(
            0,
            &int_bindings,
            &[ReflectedShader {
                name: "volumetrics_integrate.comp",
                spirv: VOLUMETRICS_INTEGRATE_COMP_SPV,
            }],
            "volumetrics_integrate",
            &[],
        )
        .expect(
            "volumetrics integration layout drifted against volumetrics_integrate.comp (see #427)",
        );
        // SAFETY: `device` is live; `int_bindings` outlives the call; result is
        // owned by `partial` and destroyed on error / in destroy().
        partial.integration_descriptor_set_layout =
            try_or_cleanup!(partial, device, allocator, unsafe {
                device
                    .create_descriptor_set_layout(
                        &vk::DescriptorSetLayoutCreateInfo::default().bindings(&int_bindings),
                        None,
                    )
                    .context("Volumetrics integration descriptor set layout")
            });

        // SAFETY: `device` is live; the integration descriptor set layout was
        // just created above and is still live; result owned by `partial`.
        partial.integration_pipeline_layout = try_or_cleanup!(partial, device, allocator, unsafe {
            device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default().set_layouts(std::slice::from_ref(
                        &partial.integration_descriptor_set_layout,
                    )),
                    None,
                )
                .context("Volumetrics integration pipeline layout")
        });

        // ── 9. Integration compute pipeline ───────────────────────────
        // Shared builder (#1751); try_or_cleanup! rolls back `partial` on error.
        partial.integration_pipeline = try_or_cleanup!(
            partial,
            device,
            allocator,
            pipeline::create_compute_pipeline(
                device,
                pipeline_cache,
                VOLUMETRICS_INTEGRATE_COMP_SPV,
                partial.integration_pipeline_layout,
                "Volumetrics integration",
            )
        );

        // ── 10. Integration descriptor pool + sets ────────────────────
        // Pool sizes derived from `int_bindings` (#1030 / REN-D10-NEW-09).
        partial.integration_descriptor_pool =
            try_or_cleanup!(
                partial,
                device,
                allocator,
                DescriptorPoolBuilder::from_layout_bindings(
                    &int_bindings,
                    MAX_FRAMES_IN_FLIGHT as u32,
                )
                .max_sets(MAX_FRAMES_IN_FLIGHT as u32)
                .build(device, "Volumetrics integration descriptor pool")
            );

        let int_layouts = vec![partial.integration_descriptor_set_layout; MAX_FRAMES_IN_FLIGHT];
        // SAFETY: `device` is live; the integration descriptor pool was just
        // built and `int_layouts` (clones of the live set layout) outlive the call.
        partial.integration_descriptor_sets = try_or_cleanup!(partial, device, allocator, unsafe {
            device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(partial.integration_descriptor_pool)
                        .set_layouts(&int_layouts),
                )
                .context("Volumetrics integration descriptor sets")
        });

        // ── 11. Write integration descriptor sets ─────────────────────
        for f in 0..MAX_FRAMES_IN_FLIGHT {
            let inj_info = [storage_image_info(partial.lighting_volumes[f].view)];
            let int_info = [storage_image_info(partial.integrated_volumes[f].view)];
            let ubo_info = [vk::DescriptorBufferInfo {
                buffer: partial.integration_param_buffers[f].buffer,
                offset: 0,
                range: int_param_size,
            }];
            let set = partial.integration_descriptor_sets[f];
            let int_writes = [
                write_storage_image(set, 0, &inj_info),
                write_storage_image(set, 1, &int_info),
                write_uniform_buffer(set, 2, &ubo_info),
            ];
            // SAFETY: the written integration descriptor sets and the referenced
            // froxel image views + dt UBO are freshly created here and not yet in
            // use by any in-flight frame.
            unsafe { device.update_descriptor_sets(&int_writes, &[]) };
        }
        Ok(())
    }
    /// Stage 12: the world-space local grid (#6533). Builds into `partial`; on a failure `try_or_cleanup!` has already
    /// torn `partial` down, so the caller only propagates the error.
    fn create_local_grid(
        partial: &mut Self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        pipeline_cache: vk::PipelineCache,
        render_extent: vk::Extent2D,
        config: VolumetricsConfig,
        extent: vk::Extent3D,
    ) -> Result<()> {
        // ── 12. World-space local grid (#6533) ────────────────────────
        // Required: the inject set's bindings 26..=31 and composite's 12..=17
        // point at its resources, so a missing grid cannot be papered over.
        partial.local_grid = Some(try_or_cleanup!(
            partial,
            device,
            allocator,
            local_grid::LocalGrid::new(
                device,
                allocator,
                pipeline_cache,
                partial.descriptor_set_layout,
                extent,
            )
            .context("Volumetrics local grid")
        ));
        if let Some(grid) = partial.local_grid.as_ref() {
            for (f, &set) in partial.descriptor_sets[..MAX_FRAMES_IN_FLIGHT].iter().enumerate() {
                grid.write_inject_bindings(device, set, f);
            }
        }

        log::info!(
            "Volumetrics pipeline created from render {}x{}: {}x{}x{} froxels (1/{} XY), {} MiB / slot ({} volumes: 5×RGBA16F + R32F), far={} m",
            render_extent.width,
            render_extent.height,
            extent.width,
            extent.height,
            extent.depth,
            config.froxel_xy_divisor,
            (extent.width as u64
                * extent.height as u64
                * extent.depth as u64
                * FROXEL_BYTES_PER_SLOT)
                / (1024 * 1024),
            FROXEL_VOLUMES_PER_SLOT,
            config.grid_far_meters,
        );
        Ok(())
    }

    /// #3860 — was ~85 lines of create → allocate → bind → view with its own
    /// three-arm cleanup. The only 3D site in the renderer, which is why
    /// `GpuImageDesc` carries an `image_type`/`view_type` pair rather than
    /// assuming 2D.
    fn create_volume(
        device: &ash::Device,
        allocator: &SharedAllocator,
        name: &str,
        extent: vk::Extent3D,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
    ) -> Result<FroxelSlot> {
        GpuImage::create(
            device,
            allocator,
            &GpuImageDesc::color_3d(name, extent, format, usage),
        )
    }

    /// One-time UNDEFINED → GENERAL transition for every writable froxel
    /// volume followed by a `cmd_clear_color_image`: lighting/integration use
    /// `(rgb=0 inscatter, a=1 transmittance)`, while emission provenance and
    /// transported combustion fields use zero (the shader interprets empty
    /// chemistry as ambient air). Without the integrated clear, uninitialized
    /// `vol.a ≈ 0`
    /// makes the composite formula `final = scene * vol.a + vol.rgb`
    /// collapse the scene to black on the first frame volumetrics is
    /// enabled (#1082). Call once after `new()`.
    ///
    /// This neutral value is also the entire safety net for
    /// `VOLUMETRIC_OUTPUT_CONSUMED == false`: #1926 removed
    /// `composite.frag`'s shader-side gate, so `combined * vol.a +
    /// vol.rgb` runs unconditionally regardless of the const.
    /// `post_passes.rs` skips both volumetric dispatches when the const
    /// is false, which means composite reads whatever this clear left
    /// behind — do not "optimize" it to a plain zero-fill, that would
    /// make the off-path black out the scene.
    ///
    /// # Safety
    ///
    /// Caller must ensure all passed Vulkan handles (`device`, `cmd`) are
    /// valid and live, `cmd` is in the recording state, the device is not
    /// lost, and the froxel images are not concurrently accessed by another
    /// command buffer.
    pub unsafe fn initialize_layouts(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        pool: vk::CommandPool,
    ) -> Result<()> {
        // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
        // covered by the caller contract documented on the function.
        unsafe {
            // #2231 / REN-D5-03 — memoized: this function reruns on every window
            // resize (the whole pipeline is rebuilt because the froxel grid
            // follows render resolution), but the noise itself is resolution-
            // independent, so regenerating it via ~10^7 hash evaluations per
            // resize was pure waste. See `noise::cached_base_density_noise`.
            let base_texels = cached_base_density_noise();
            let detail_texels = cached_detail_density_noise();
            // Staging creation lives with the generator (#4344) — SKYAL's cloud
            // volumes go through the same sequence.
            let staging = noise::create_density_noise_staging(
                device,
                allocator,
                [noise::cached_base_density_noise(), noise::cached_detail_density_noise()],
            )?;

            let upload_result = texture::with_one_time_commands(device, queue, pool, |cmd| {
                let full_range = descriptors::color_subresource_single_mip();
                let base_noise = self.base_noise_volume.as_ref().expect("base noise");
                let detail_noise = self.detail_noise_volume.as_ref().expect("detail noise");

                // ── 1. Initialize writable froxels and upload-only noise images.
                let mut barriers = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT * 9 + 2);
                for slot in self
                    .lighting_volumes
                    .iter()
                    .chain(self.integrated_volumes.iter())
                    .chain(self.emission_history_volumes.iter())
                    .chain(self.combustion_state_volumes.iter())
                    .chain(self.combustion_dynamics_volumes.iter())
                    .chain(self.combustion_optical_volumes.iter())
                    .chain(self.local_grid.iter().flat_map(|grid| grid.images()))
                {
                    barriers.push(image_barrier_undef_to_general(slot.image).dst_access_mask(
                        vk::AccessFlags::SHADER_READ
                            | vk::AccessFlags::SHADER_WRITE
                            | vk::AccessFlags::TRANSFER_WRITE,
                    ));
                }
                for noise in [base_noise, detail_noise] {
                    // #2413 / TD2-116 SIBLING — same shape as the three sites
                    // the issue named; `full_range` is
                    // `color_subresource_single_mip()`, which is what the helper
                    // builds for (mips=1, layers=1).
                    barriers.push(descriptors::image_barrier_undef_to_transfer_dst(
                        noise.image,
                        1,
                    ));
                }
                // SAFETY: `cmd` is recording; every image is freshly allocated
                // and exclusively owned by this pipeline. The barriers move
                // froxels/noise from UNDEFINED to the layouts used by the
                // immediately following transfer commands.
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::NONE,
                    vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &barriers,
                );

                // ── 2. Clear froxels to the no-fog sentinel.
                // Zero inscatter + unit transmittance is the correct "no fog"
                // sentinel: composite `final = scene * vol.a + vol.rgb`
                // becomes `scene * 1 + 0 = scene`.
                let clear_value = vk::ClearColorValue {
                    float32: [0.0, 0.0, 0.0, 1.0],
                };
                for slot in self
                    .lighting_volumes
                    .iter()
                    .chain(self.integrated_volumes.iter())
                {
                    // SAFETY: this freshly allocated froxel is in GENERAL, has
                    // TRANSFER_DST usage, and cannot be referenced by an in-flight
                    // frame before initialization publishes the pipeline.
                    device.cmd_clear_color_image(
                        cmd,
                        slot.image,
                        vk::ImageLayout::GENERAL,
                        &clear_value,
                        &[full_range],
                    );
                }
                let clear_history = vk::ClearColorValue { float32: [0.0; 4] };
                for slot in self
                    .emission_history_volumes
                    .iter()
                    .chain(self.combustion_state_volumes.iter())
                    .chain(self.combustion_dynamics_volumes.iter())
                    .chain(self.combustion_optical_volumes.iter())
                    .chain(self.local_grid.iter().flat_map(|grid| grid.images()))
                {
                    // SAFETY: same ownership/layout/usage contract as the RGBA
                    // froxels above; R32F consumes only the first clear channel,
                    // while the RGBA16F transport fields consume all four.
                    device.cmd_clear_color_image(
                        cmd,
                        slot.image,
                        vk::ImageLayout::GENERAL,
                        &clear_history,
                        &[full_range],
                    );
                }

                // ── 3. Copy deterministic R8 fields into their immutable images.
                // SAFETY: both staging buffers are live and fully populated; both
                // destination images are in TRANSFER_DST_OPTIMAL with matching R8
                // extents and TRANSFER_DST usage.
                noise::record_density_noise_upload(
                    device,
                    cmd,
                    &staging,
                    [base_noise.image, detail_noise.image],
                    [noise::BASE_NOISE_SIZE, noise::DETAIL_NOISE_SIZE],
                );

                // ── 4. Publish transfer writes to the compute injector.
                memory_barrier(
                    device,
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::AccessFlags::TRANSFER_WRITE,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE,
                );
                // The clear above is visible to compute; fill the phase table.
                if let Some(grid) = self.local_grid.as_ref() {
                    // SAFETY: `cmd` is recording and the table was moved to GENERAL
                    // and cleared in this same command buffer.
                    grid.record_phase_bake(device, cmd);
                }
                let noise_ready = [base_noise, detail_noise].map(|image| {
                    descriptors::image_barrier_transfer_dst_to_shader_read(image.image, 1)
                });
                // SAFETY: `cmd` is recording and the noise images were written by
                // the preceding copies. This makes those writes visible and moves
                // both images into their descriptor-declared sampled layout.
                device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &noise_ready,
                );

                Ok(())
            });

            // #5947 — a submit/wait failure may leave the copies pending; the
            // helper leaks the staging in that case and destroys it otherwise.
            noise::release_density_noise_staging(device, allocator, staging, &upload_result);
            upload_result?;
            log::info!(
                "Volumetric density noise uploaded: {}^3 base + {}^3 detail ({} KiB R8)",
                BASE_NOISE_SIZE,
                DETAIL_NOISE_SIZE,
                (base_texels.len() + detail_texels.len()) / 1024,
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    /// #5772 / #5946 — every resource `new_inner` creates through
    /// `try_or_cleanup!` is handed to `partial` by the very next statement, so a
    /// later failure (a mapped write, the next allocation) finds it in
    /// `partial.destroy` instead of in a dropped local, whose `GpuBuffer::Drop`
    /// debug-asserts and masks the `Err`. A buffer filled before its push needs
    /// a `let mut` binding, so that is refused outright too.
    #[test]
    fn every_created_resource_is_pushed_before_anything_else_runs() {
        let source = crate::source_scan::production_text(include_str!("init.rs"));
        let mut bindings = 0;
        let mut rest: &str = source;
        while let Some(at) = rest.find("= try_or_cleanup!(") {
            let head = &rest[..at];
            let name = head.trim_end().rsplit(char::is_whitespace).next().unwrap();
            let is_binding = head.trim_end().ends_with(&format!("let {name}"));
            assert!(!head.trim_end().ends_with(&format!("let mut {name}")), "`let mut {name}` is filled before its push");
            let body = &rest[at + "= try_or_cleanup!".len()..];
            let mut depth = 0usize;
            let close = body
                .char_indices()
                .find(|&(_, c)| {
                    match c {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })
                .map(|(index, _)| index)
                .expect("balanced try_or_cleanup! call");
            let after = &body[close + 1..];
            if is_binding {
                bindings += 1;
                let mut next = after.trim_start_matches(';').trim_start();
                while next.starts_with("//") {
                    next = next[next.find('\n').unwrap_or(next.len())..].trim_start();
                }
                let statement = &next[..next.find(';').unwrap_or(next.len())];
                assert!(
                    statement.starts_with("partial") && statement.contains(&format!(".push({name})")),
                    "`{name}` is not pushed into `partial` by the next statement: {statement:?}"
                );
            }
            rest = after;
        }
        assert!(bindings >= 10, "scan found only {bindings} bound resources; the shape it reads moved");
    }
}
