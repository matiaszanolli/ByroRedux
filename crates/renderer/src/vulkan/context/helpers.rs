//! Stateless helper functions used by VulkanContext::new(), recreate_swapchain(), and Drop.

use super::super::allocator::{free_allocation_recovering, lock_recovering, SharedAllocator};
use super::super::gbuffer::TRANSPARENCY_SUN_FORMAT;
use anyhow::{Context, Result};
use ash::vk;
use gpu_allocator::vulkan as vk_alloc;

/// Create a host-visible `TRANSFER_DST` buffer for GPU→CPU readback.
///
/// The screenshot, depth-capture and linear-capture paths own byte-identical
/// staging buffers; this is the one constructor for all three, as
/// [`destroy_staging_buffer`] is the one destructor. `GpuToCpu` prefers
/// `HOST_CACHED`, so every reader must invalidate before reading (#2740).
/// Returns `None` after logging when creation, allocation or binding fails;
/// a failed bind frees the allocation and destroys the buffer first.
pub(super) fn create_staging_buffer(
    device: &ash::Device,
    allocator: Option<&SharedAllocator>,
    size: vk::DeviceSize,
    name: &str,
) -> Option<(vk::Buffer, vk_alloc::Allocation, vk::DeviceSize)> {
    let alloc = allocator?;
    let buffer_info = vk::BufferCreateInfo::default()
        .size(size)
        .usage(vk::BufferUsageFlags::TRANSFER_DST)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);

    // SAFETY: `device` is live; `buffer_info` is fully populated with no
    // dangling `p_next` chain.
    let buffer = match unsafe { device.create_buffer(&buffer_info, None) } {
        Ok(b) => b,
        Err(e) => {
            log::warn!("{name} buffer creation failed: {e}");
            return None;
        }
    };
    // SAFETY: `buffer` was just created above by this same device.
    let requirements = unsafe { device.get_buffer_memory_requirements(buffer) };

    let allocation = {
        let mut allocator = lock_recovering(alloc);
        match allocator.allocate(&vk_alloc::AllocationCreateDesc {
            name,
            requirements,
            location: gpu_allocator::MemoryLocation::GpuToCpu,
            linear: true,
            allocation_scheme: vk_alloc::AllocationScheme::GpuAllocatorManaged,
        }) {
            Ok(a) => a,
            Err(e) => {
                log::warn!("{name} allocation failed: {e}");
                // SAFETY: `buffer` was just created, has no bound memory,
                // and is referenced by no command buffer.
                unsafe { device.destroy_buffer(buffer, None) };
                return None;
            }
        }
    };

    // SAFETY: `buffer` and `allocation` were both just produced by this
    // device/allocator pair; on bind failure the buffer is unbound and
    // unreferenced, so freeing the memory and destroying it is sound.
    if let Err(e) = unsafe { device.bind_buffer_memory(buffer, allocation.memory(), allocation.offset()) }
    {
        log::warn!("{name} bind failed: {e}");
        // #4599 — poison-recovered free, not a bare unwrap on the lock.
        free_allocation_recovering(alloc, allocation, name);
        // SAFETY: as above — unbound and unreferenced.
        unsafe { device.destroy_buffer(buffer, None) };
        return None;
    }
    Some((buffer, allocation, size))
}

/// Destroy a readback staging buffer and return its allocation.
///
/// The screenshot, depth-capture and linear-capture (#6815) paths own
/// byte-identical staging buffers; the first two freed them with byte-identical code under two SAFETY comments that
/// justified the same `unsafe` on different grounds. One of the two was wrong
/// and was corrected in isolation (#3628), leaving the original it was copied
/// from asserting a caller that has never existed (#4039). Sharing the free —
/// and therefore the contract — is what stops them diverging a third time.
///
/// # Safety
/// Every owner has exactly two callers, and none can leave a submitted
/// copy targeting `buffer`:
///
/// - The grow branch of their own `ensure_*_staging`, reached only from
///   `screenshot_record_copy` / `depth_capture_record_copy` and, for linear
///   capture, `linear_capture_copy_target` (called by `linear_capture_record_copy`
///   and `linear_capture_record_copy_post_taa`). Those run DURING
///   command-buffer recording, not between frames — neither path has a resize
///   call site. It is sound regardless, because `draw_frame` waits BOTH
///   frames-in-flight fences before recording anything, so every previously
///   submitted copy has retired. That both-slots wait is the real invariant
///   here; see the `#870` remediation block in `vulkan/sync.rs`, which lists
///   `screenshot_staging`, `depth_capture_staging` and `linear_capture_staging` among the resources
///   whose safety rests on it. That wait's all-slots ARGUMENT is pinned
///   by `the_all_slots_wait_argument_is_pinned` in `sync.rs` (#4601) —
///   #3442 landed the all-slots spelling, but its pin only rejects the
///   `(f + 1) % MAX_FRAMES_IN_FLIGHT` form, so "pinned since ac48ab63"
///   overstated it until #4601. Both #4039 and its sibling audit note
///   describe it as the one
///   correct reason that nothing guards, which stopped being true the day
///   after they were written.
/// - Shutdown teardown, after `device_wait_idle`.
pub(super) fn destroy_staging_buffer(
    device: &ash::Device,
    allocator: Option<&SharedAllocator>,
    staging: Option<(vk::Buffer, vk_alloc::Allocation, vk::DeviceSize)>,
) {
    let Some((buffer, allocation, _)) = staging else {
        return;
    };
    // SAFETY: the fn-level contract above — no in-flight command buffer can
    // still reference `buffer` at either call site.
    unsafe { device.destroy_buffer(buffer, None) };
    if let Some(alloc) = allocator {
        // #4599 — poison-recovered free, not a bare unwrap on the lock.
        free_allocation_recovering(alloc, allocation, "destroy_staging_buffer");
    }
}

/// Render-extent VRAM the depth pair holds, per pixel (#3992 / #3993).
///
/// `depth_image` and `depth_history_image`, both created by
/// [`create_depth_resources`] at the render extent, both single-buffered
/// rather than per-frame-in-flight. [`find_depth_format`] selects
/// `D32_SFLOAT` and `depth_capture_record_copy` has refused anything else
/// since #3570, so 4 B/px each.
pub(crate) const DEPTH_BYTES_PER_PIXEL: u32 = 2 * 4;

/// Query the physical device for a supported depth format.
///
/// #948 / REN-D4-NEW-02 — restricted to pure-depth formats. The packed
/// `D32_SFLOAT_S8_UINT` / `D24_UNORM_S8_UINT` candidates were removed
/// because the depth image view is created with `aspect_mask: DEPTH`
/// only, while the render pass uses the combined-layout
/// `DEPTH_STENCIL_READ_ONLY_OPTIMAL` final_layout. On a device that
/// falls back to packed depth-stencil, the stencil aspect would never
/// transition correctly. Bethesda content doesn't author stencil-tested
/// decals so dropping packed-format support costs nothing. If a future
/// renderer surface needs stencil, the packed format must come back
/// with separate stencil-layout transitions (VK_KHR_separate_depth_
/// stencil_layouts, Vulkan 1.2+).
pub(super) fn find_depth_format(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> Result<vk::Format> {
    let candidates = [vk::Format::D32_SFLOAT, vk::Format::D16_UNORM];

    for &format in &candidates {
        let props = unsafe {
            // SAFETY: pure format-capability query on the live `instance`;
            // `physical_device` was enumerated from that instance and outlives
            // this call.
            instance.get_physical_device_format_properties(physical_device, format)
        };

        if props
            .optimal_tiling_features
            .contains(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT)
        {
            log::info!("Depth format selected: {:?}", format);
            return Ok(format);
        }
    }

    anyhow::bail!("No supported depth format found (tried D32_SFLOAT, D16_UNORM)")
}

/// Assert every G-buffer color attachment format supports `COLOR_ATTACHMENT`
/// in `optimal_tiling_features` on this device (plus `COLOR_ATTACHMENT_BLEND`
/// for the four formats the transparent/water blend pipeline writes with
/// blending enabled — HDR color, raw_indirect, albedo, and the FSR masks;
/// see `pipeline.rs`'s `attachments` array in the blend-pipeline builder).
///
/// Every format here carries mandatory `COLOR_ATTACHMENT` support per the
/// Vulkan mandatory-format table *except* `NORMAL_FORMAT` (`R16G16_SNORM`,
/// #275): 16-bit SNORM formats are mandated only for `SAMPLED_IMAGE` /
/// `SAMPLED_IMAGE_FILTER_LINEAR` / `BLIT_SRC` / `VERTEX_BUFFER`, not
/// `COLOR_ATTACHMENT`. `find_depth_format` above already queries before
/// committing to a depth format (#948 / REN-D4-NEW-02); this applies the
/// same discipline to the color side instead of discovering a missing
/// feature as a generic `VK_ERROR_FORMAT_NOT_SUPPORTED` deep inside
/// `GBuffer::new`. REN-D11-2026-08-07-05 / #2502.
pub(super) fn check_gbuffer_color_formats(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    formats: GBufferFormats,
) -> Result<()> {
    // (format, name, needs COLOR_ATTACHMENT_BLEND)
    let checks = [
        (formats.color_format, "color (HDR)", true),
        (formats.normal_format, "normal", false),
        (formats.motion_format, "motion", false),
        (formats.mesh_id_format, "mesh_id", false),
        (formats.raw_indirect_format, "raw_indirect", true),
        (formats.albedo_format, "albedo", true),
        (formats.fsr_mask_format, "fsr reactive mask", true),
        (TRANSPARENCY_SUN_FORMAT, "fsr transparency / far sun", true),
    ];

    for (format, name, needs_blend) in checks {
        let features = unsafe {
            // SAFETY: pure format-capability query on the live `instance`;
            // `physical_device` was enumerated from that instance and
            // outlives this call.
            instance.get_physical_device_format_properties(physical_device, format)
        }
        .optimal_tiling_features;

        if !features.contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT) {
            anyhow::bail!(
                "G-buffer '{name}' format {format:?} does not support \
                 COLOR_ATTACHMENT on this device"
            );
        }
        if needs_blend && !features.contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT_BLEND) {
            anyhow::bail!(
                "G-buffer '{name}' format {format:?} does not support \
                 COLOR_ATTACHMENT_BLEND on this device"
            );
        }
    }

    Ok(())
}

/// The nine attachment formats the main render pass writes — eight
/// G-buffer color targets (the two FSR masks share one format) plus
/// depth. Groups the formats that travel together into
/// [`create_render_pass`].
#[derive(Clone, Copy)]
pub(super) struct GBufferFormats {
    /// HDR color (attachment 0).
    pub color_format: vk::Format,
    /// Octahedral world-space normal (attachment 1).
    pub normal_format: vk::Format,
    /// Screen-space motion vector (attachment 2).
    pub motion_format: vk::Format,
    /// Per-instance mesh ID (attachment 3).
    pub mesh_id_format: vk::Format,
    /// Raw indirect lighting (attachment 4).
    pub raw_indirect_format: vk::Format,
    /// Albedo (attachment 5).
    pub albedo_format: vk::Format,
    /// FSR reactive + transparency masks (attachments 6 and 7 — both
    /// single-channel, so one format covers the pair).
    pub fsr_mask_format: vk::Format,
    /// Depth attachment.
    pub depth_format: vk::Format,
}

pub(super) fn create_render_pass(
    device: &ash::Device,
    formats: GBufferFormats,
) -> Result<vk::RenderPass> {
    let GBufferFormats {
        color_format,
        normal_format,
        motion_format,
        mesh_id_format,
        raw_indirect_format,
        albedo_format,
        fsr_mask_format,
        depth_format,
    } = formats;
    // Main render pass writes to 8 color attachments + depth.
    // Formats are the authoritative constants in `vulkan/gbuffer.rs`; the
    // list below names them for orientation.
    //   0 — HDR color    (RGBA16F)        — direct lighting only
    //   1 — normal       (RG16_SNORM)     — octahedral-encoded world-space
    //                                       normal (#275, 4 B/px vs 8 B/px)
    //   2 — motion       (R16G16_SFLOAT)  — screen-space motion vector
    //   3 — mesh_id      (R32_UINT)       — stable opaque surface ID, or
    //                                       alpha draw index + 1 for caustics.
    //                                       Bit 31 is the ALPHA_BLEND_NO_HISTORY
    //                                       flag, defined once as
    //                                       `shader_constants::MESH_ID_NO_HISTORY_BIT`
    //                                       and written by `triangle.frag`'s
    //                                       `outMeshID` assignment (search that
    //                                       name — a raw line number drifts,
    //                                       #2757; #3881 replaced the literal
    //                                       this used to say to search for), so
    //                                       the encoding ceiling is
    //                                       `MESH_ID_STABLE_MASK` distinct IDs
    //                                       — `MAX_INSTANCES`
    //                                       sits well below that to bound the
    //                                       persistent SSBO allocation. Overflow
    //                                       is handled by the warn-once
    //                                       `log::error!` in
    //                                       `context/build_and_upload_instances.rs`
    //                                       (search `RP-1: visible instance
    //                                       count`) plus the clamp in
    //                                       `scene_buffer/upload.rs`.
    //                                       #4005 — this used to send the
    //                                       reader to `draw.rs::draw_frame`
    //                                       for that `log::error!`; the #3282
    //                                       phase split moved it out, and
    //                                       `draw.rs`'s surviving `RP-1`
    //                                       mention is the *indirect-draw*
    //                                       ceiling in
    //                                       `should_use_indirect_draws` — a
    //                                       different overflow on a different
    //                                       buffer. Same class of stale
    //                                       pointer #3881 fixed one line up.
    //                                       (#956/#992 removed the prior
    //                                       `debug_assert!` — it leaked the
    //                                       in-flight cmd buffer on unwind).
    //                                       background = 0.
    //                                       See #318 / R34-02 / #992.
    //   4 — raw_indirect (B10G11R11_UFLOAT) — demodulated indirect light (for SVGF)
    //   5 — albedo       (B10G11R11_UFLOAT) — surface color (re-multiplied at composite)
    //   6 — reactive     (R8_UNORM)       — FSR reactive mask. Cleared to 0;
    //                                       MAX-blended by transparent draws
    //                                       so overlapping translucents report
    //                                       the most reactive coverage, not the
    //                                       last one drawn.
    //   7 — transparency (RGBA16F)       — FSR transparency mask in R and
    //                                       opaque far-field sun radiance in GBA.
    //   8 — depth        (D32)
    //
    // All color attachments use final_layout SHADER_READ_ONLY_OPTIMAL so
    // the composite pass and SVGF compute passes can sample them.
    let make_color = |fmt: vk::Format| -> vk::AttachmentDescription {
        vk::AttachmentDescription::default()
            .format(fmt)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
    };
    let color_attachment = make_color(color_format);
    let normal_attachment = make_color(normal_format);
    let motion_attachment = make_color(motion_format);
    let mesh_id_attachment = make_color(mesh_id_format);
    let raw_indirect_attachment = make_color(raw_indirect_format);
    let albedo_attachment = make_color(albedo_format);
    let reactive_attachment = make_color(fsr_mask_format);
    let transparency_attachment = make_color(TRANSPARENCY_SUN_FORMAT);

    // Depth is STORED (not DONT_CARE) so the SSAO compute pass can read it
    // after the render pass. Final layout is READ_ONLY for shader sampling.
    let depth_attachment = vk::AttachmentDescription::default()
        .format(depth_format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);

    // Attachments 0..=7 are color, attachment 8 is depth.
    let make_color_ref = |i: u32| vk::AttachmentReference {
        attachment: i,
        layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    };
    let color_refs = [
        make_color_ref(0), // HDR
        make_color_ref(1), // normal
        make_color_ref(2), // motion
        make_color_ref(3), // mesh_id
        make_color_ref(4), // raw_indirect
        make_color_ref(5), // albedo
        make_color_ref(6), // FSR reactive mask
        make_color_ref(7), // FSR transparency & composition mask
    ];

    let depth_ref = vk::AttachmentReference {
        attachment: 8,
        layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
    };

    let subpass = vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&color_refs)
        .depth_stencil_attachment(&depth_ref);

    // Include LATE_FRAGMENT_TESTS because the fragment shader uses `discard`,
    // which can defer depth writes to the late fragment test stage per spec.
    let dependency = vk::SubpassDependency::default()
        .src_subpass(vk::SUBPASS_EXTERNAL)
        .dst_subpass(0)
        .src_stage_mask(
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS
                | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
        )
        .src_access_mask(vk::AccessFlags::empty())
        .dst_stage_mask(
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS
                | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
        )
        .dst_access_mask(
            vk::AccessFlags::COLOR_ATTACHMENT_WRITE
                | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
        );

    // Outgoing dependency: ensure color + depth writes are complete before
    // downstream passes read them.
    // - Composite fragment shader reads HDR color as a sampled texture.
    // - SSAO compute shader reads depth in READ_ONLY layout.
    let dependency_out = vk::SubpassDependency::default()
        .src_subpass(0)
        .dst_subpass(vk::SUBPASS_EXTERNAL)
        // #947 / REN-D4-NEW-01: include EARLY_FRAGMENT_TESTS in
        // symmetry with `dependency` above. Depth writes can complete
        // in either EARLY or LATE depending on whether the fragment
        // shader hits a `discard` / `gl_FragDepth` branch. LATE alone
        // is spec-legal (LATE is logically-later so the dep
        // transitively covers EARLY writes) but Synchronization2
        // validation treats the missing EARLY as an
        // under-synchronisation hint.
        .src_stage_mask(
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS
                | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
        )
        .src_access_mask(
            vk::AccessFlags::COLOR_ATTACHMENT_WRITE
                | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
        )
        // BOTTOM_OF_PIPE is omitted intentionally (#573 / SY-2). Per
        // Vulkan spec the BOTTOM_OF_PIPE stage in `dst_stage_mask`
        // must be paired with a zero `dst_access_mask`; combining it
        // with `SHADER_READ` is rejected by Synchronization2
        // validation. The flag also provides no memory-ordering
        // guarantee on its own — the FRAGMENT_SHADER + COMPUTE_SHADER
        // pair is what actually gates the downstream reads (composite
        // fragment shader for HDR color, SSAO compute shader for
        // depth in READ_ONLY layout). The two sibling sites that
        // previously paired `BOTTOM_OF_PIPE` with an empty
        // `dst_access_mask` (composite.rs outgoing dep + screenshot.rs
        // present-layout transition) migrated to
        // `vk::PipelineStageFlags::NONE` under #1160 / REN-D10-NEW-13,
        // matching the SRC-side `TOP_OF_PIPE → NONE` sweep done under
        // #949 / #1100 / #1121 / #1122.
        .dst_stage_mask(
            vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::COMPUTE_SHADER,
        )
        .dst_access_mask(vk::AccessFlags::SHADER_READ);

    let attachments = [
        color_attachment,
        normal_attachment,
        motion_attachment,
        mesh_id_attachment,
        raw_indirect_attachment,
        albedo_attachment,
        reactive_attachment,
        transparency_attachment,
        depth_attachment,
    ];
    let subpasses = [subpass];
    let dependencies = [dependency, dependency_out];

    let create_info = vk::RenderPassCreateInfo::default()
        .attachments(&attachments)
        .subpasses(&subpasses)
        .dependencies(&dependencies);

    let render_pass = unsafe {
        // SAFETY: `device` is the live logical device; `create_info` and the
        // attachment / subpass / dependency slices it borrows all outlive this
        // call (they are locals held above), so the CreateInfo pointers are
        // valid for the duration of the call.
        device
            .create_render_pass(&create_info, None)
            .context("Failed to create render pass")?
    };

    log::info!("Render pass created (8 color + depth)");
    Ok(render_pass)
}

/// The per-frame G-buffer color views (parallel slices, each of length
/// `MAX_FRAMES_IN_FLIGHT`) bound by [`create_main_framebuffers`].
#[derive(Clone, Copy)]
pub(super) struct GBufferViews<'a> {
    /// HDR color views (attachment 0).
    pub hdr_views: &'a [vk::ImageView],
    /// Normal views (attachment 1).
    pub normal_views: &'a [vk::ImageView],
    /// Motion-vector views (attachment 2).
    pub motion_views: &'a [vk::ImageView],
    /// Mesh-ID views (attachment 3).
    pub mesh_id_views: &'a [vk::ImageView],
    /// Raw-indirect views (attachment 4).
    pub raw_indirect_views: &'a [vk::ImageView],
    /// Albedo views (attachment 5).
    pub albedo_views: &'a [vk::ImageView],
    /// FSR reactive-mask views (attachment 6).
    pub reactive_views: &'a [vk::ImageView],
    /// FSR transparency-and-composition views (attachment 7).
    pub transparency_views: &'a [vk::ImageView],
}

/// Create one main framebuffer per frame-in-flight slot. Each framebuffer
/// binds that slot's HDR + normal + motion + mesh_id + raw_indirect +
/// albedo views + the two FSR masks, plus the shared depth view.
///
/// All the color view slices must have the same length (MAX_FRAMES_IN_FLIGHT).
pub(super) fn create_main_framebuffers(
    device: &ash::Device,
    render_pass: vk::RenderPass,
    views: GBufferViews,
    depth_view: vk::ImageView,
    extent: vk::Extent2D,
) -> Result<Vec<vk::Framebuffer>> {
    let GBufferViews {
        hdr_views,
        normal_views,
        motion_views,
        mesh_id_views,
        raw_indirect_views,
        albedo_views,
        reactive_views,
        transparency_views,
    } = views;
    debug_assert_eq!(hdr_views.len(), normal_views.len());
    debug_assert_eq!(hdr_views.len(), motion_views.len());
    debug_assert_eq!(hdr_views.len(), mesh_id_views.len());
    debug_assert_eq!(hdr_views.len(), raw_indirect_views.len());
    debug_assert_eq!(hdr_views.len(), albedo_views.len());
    debug_assert_eq!(hdr_views.len(), reactive_views.len());
    debug_assert_eq!(hdr_views.len(), transparency_views.len());

    (0..hdr_views.len())
        .map(|i| {
            let attachments = [
                hdr_views[i],
                normal_views[i],
                motion_views[i],
                mesh_id_views[i],
                raw_indirect_views[i],
                albedo_views[i],
                reactive_views[i],
                transparency_views[i],
                depth_view,
            ];
            let create_info = vk::FramebufferCreateInfo::default()
                .render_pass(render_pass)
                .attachments(&attachments)
                .width(extent.width)
                .height(extent.height)
                .layers(1);
            unsafe {
                // SAFETY: `device` is the live logical device; `render_pass`
                // and the attachment image views were created by this device
                // and outlive the framebuffer; `create_info` borrows the local
                // `attachments` array for the duration of the call.
                device
                    .create_framebuffer(&create_info, None)
                    .context("Failed to create main framebuffer")
            }
        })
        .collect()
}

/// Create the depth image, view, and allocation.
pub(super) fn create_depth_resources(
    device: &ash::Device,
    allocator: &SharedAllocator,
    extent: vk::Extent2D,
    depth_format: vk::Format,
    usage: vk::ImageUsageFlags,
    name: &str,
) -> Result<(vk::Image, vk::ImageView, vk_alloc::Allocation)> {
    // #3860 — was ~110 lines of create → allocate → bind → view with its own
    // three-arm cleanup, and the site of #1165 ("deadlock identical to
    // #1163"): the allocator `MutexGuard` had to be bound to a local so it
    // dropped before the error arms re-locked to free. `GpuImage::create`
    // states that rule once.
    //
    // `into_parts` rather than returning the `GpuImage`: the three handles are
    // stored as flat `VulkanContext` fields and freed by
    // `destroy_depth_resources`, and reworking that is a `VulkanContext`
    // field-count question (#3736) with ~108 references, not this issue's.
    Ok(super::super::image::GpuImage::create(
        device,
        allocator,
        &super::super::image::GpuImageDesc::depth_2d(
            name,
            extent.width,
            extent.height,
            depth_format,
            usage,
        ),
    )?
    .into_parts())
}

// --- Shared teardown helpers (#33 / R-10) -----------------------------------
//
// Both `recreate_swapchain` (resize.rs) and `Drop` (mod.rs) tear down the
// same three resource categories in the same relative order: framebuffers,
// depth attachment, and the rasterization pipelines bound to the main render
// pass. Pre-#33 each site inlined its own loops, which were correct but
// drifted from each other and made future additions (e.g., a new render-
// pass-bound pipeline) easy to miss in one location. The helpers below
// encode the correct order once.
//
// The helpers null out handles after destruction so callers can rebuild
// idempotently (resize) or fall through cleanly (Drop, where nulling is a
// no-op since the struct is being dropped anyway).

/// Destroy every entry in the main framebuffer set and clear the Vec.
/// Called by both `recreate_swapchain` (rebuild path) and `Drop` (final
/// teardown) — see #33 / R-10.
///
/// SAFETY: All framebuffers must have been created by `device` and not
/// already destroyed. `device_wait_idle` (or equivalent fence wait) must
/// have completed before the call so no in-flight command buffer is still
/// referencing them.
pub(super) unsafe fn destroy_main_framebuffers(
    device: &ash::Device,
    framebuffers: &mut Vec<vk::Framebuffer>,
) {
    // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
    // covered by the caller contract documented on the function.
    unsafe {
        for &fb in framebuffers.iter() {
            device.destroy_framebuffer(fb, None);
        }
        framebuffers.clear();
    }
}

/// Destroy the depth attachment in the order Vulkan requires:
/// view → image → backing allocation. The image must outlive its memory
/// (VUID-vkFreeMemory-memory-00677). Handles are nulled so callers can
/// rebuild idempotently. Called by both `recreate_swapchain` and `Drop`
/// — see #33 / R-10.
///
/// SAFETY: All three handles must have been created by `device` /
/// `allocator` and not already destroyed. `device_wait_idle` must have
/// completed before the call.
pub(super) unsafe fn destroy_depth_resources(
    device: &ash::Device,
    allocator: &SharedAllocator,
    view: &mut vk::ImageView,
    image: &mut vk::Image,
    allocation: &mut Option<vk_alloc::Allocation>,
) {
    // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
    // covered by the caller contract documented on the function.
    unsafe {
        device.destroy_image_view(*view, None);
        *view = vk::ImageView::null();
        device.destroy_image(*image, None);
        *image = vk::Image::null();
        if let Some(alloc) = allocation.take() {
            // #4599 — teardown path: poison-recovered + logged, not `expect`ed,
            // so a poisoned allocator cannot abort here and skip the rest of
            // `VulkanContext::drop`.
            free_allocation_recovering(allocator, alloc, "destroy_depth_resources");
        }
    }
}

/// Subresource range covering the single depth aspect of a depth image.
/// Shared by the soft-particle depth-history barriers / copy / clear.
pub(super) fn depth_subresource_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::DEPTH,
        base_mip_level: 0,
        level_count: 1,
        base_array_layer: 0,
        layer_count: 1,
    }
}

/// Point sampler with clamp-to-edge addressing for the soft-particle
/// depth-history image. No mips, no comparison — the effect-shader branch
/// reads raw non-linear depth and reconstructs world position itself.
pub(super) fn create_depth_history_sampler(device: &ash::Device) -> Result<vk::Sampler> {
    // SAFETY: `device` is the live logical device; the caller owns the sampler
    // (#6155: the shared clamp sampler — its zero LOD range is the image's one mip).
    unsafe { crate::vulkan::descriptors::clamp_sampler(device, vk::Filter::NEAREST, vk::SamplerMipmapMode::NEAREST) }
        .context("Failed to create depth-history sampler")
}

/// One-time init of the depth-history image: UNDEFINED → clear to far depth
/// (1.0) → SHADER_READ_ONLY_OPTIMAL, so the first frame's effect-shader FX
/// sample a valid layout (and a "no near occluder" depth ⇒ full alpha)
/// before any per-frame depth copy has populated it.
pub(super) fn init_depth_history_layout(
    device: &ash::Device,
    queue: &std::sync::Mutex<vk::Queue>,
    pool: vk::CommandPool,
    image: vk::Image,
) -> Result<()> {
    let range = depth_subresource_range();
    crate::vulkan::texture::with_one_time_commands(device, queue, pool, |cmd| {
        let to_dst = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::empty())
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range);
        let to_read = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range);
        let clear = vk::ClearDepthStencilValue {
            // #3308 — far plane under the active depth mapping. The depth
            // history starts out "nothing here", which is the far end
            // whichever way the buffer runs.
            depth: crate::vulkan::pipeline::DEPTH_CLEAR_VALUE,
            stencil: 0,
        };
        unsafe {
            // SAFETY: `cmd` is the one-time command buffer supplied by
            // `with_one_time_commands`, currently in the recording state;
            // `device` owns it and `image` (the depth-history image). The
            // barriers and clear reference only `image` and the `range` local,
            // and the layout transitions are recorded in dependency order
            // (UNDEFINED → TRANSFER_DST → SHADER_READ_ONLY).
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_dst],
            );
            device.cmd_clear_depth_stencil_image(
                cmd,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &clear,
                &[range],
            );
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_read],
            );
        }
        Ok(())
    })
}

/// Destroy the rasterization pipelines that bind the main render pass:
/// forward, two-sided variant, the on-demand blend pipeline cache, and the
/// UI overlay pipeline. The render pass itself is **not** destroyed here:
/// `recreate_swapchain` keeps it on a format-stable resize, and `Drop` has
/// additional dependencies (pipeline_layout, mesh_registry, pipeline_cache)
/// to walk in order before reaching it. Handles are nulled so callers can
/// rebuild idempotently. See #33 / R-10.
///
/// SAFETY: All pipeline handles must have been created by `device` and
/// must outlive any descriptor set / command buffer still referencing them.
/// `device_wait_idle` must have completed before the call.
pub(super) unsafe fn destroy_render_pass_pipelines(
    device: &ash::Device,
    pipeline: &mut vk::Pipeline,
    pipeline_early: &mut vk::Pipeline,
    pipeline_wireframe: &mut Option<vk::Pipeline>,
    blend_pipeline_cache: &mut rustc_hash::FxHashMap<(u8, u8, bool, bool), vk::Pipeline>,
) {
    // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
    // covered by the caller contract documented on the function.
    unsafe {
        device.destroy_pipeline(*pipeline, None);
        *pipeline = vk::Pipeline::null();
        device.destroy_pipeline(*pipeline_early, None);
        *pipeline_early = vk::Pipeline::null();
        if let Some(wf) = pipeline_wireframe.take() {
            device.destroy_pipeline(wf, None);
        }
        for (_, pipe) in blend_pipeline_cache.drain() {
            device.destroy_pipeline(pipe, None);
        }
        // The UI overlay pipeline is NOT here: #3426 moved it into the
        // presentation pass, so `PresentationPipeline::destroy` owns it and a
        // swapchain recreate rebuilds it along with that pass.
    }
}

pub(super) fn create_command_pool(
    device: &ash::Device,
    queue_family: u32,
) -> Result<vk::CommandPool> {
    let create_info = vk::CommandPoolCreateInfo::default()
        .queue_family_index(queue_family)
        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);

    let pool = unsafe {
        // SAFETY: `device` is the live logical device; `create_info` is a
        // local, self-contained CommandPoolCreateInfo (its queue-family index
        // was validated at device creation) that outlives the call.
        device
            .create_command_pool(&create_info, None)
            .context("Failed to create command pool")?
    };

    log::info!("Command pool created");
    Ok(pool)
}

/// Create a command pool for one-time upload/transfer commands.
///
/// Unlike the per-frame draw pool, this pool does NOT set
/// RESET_COMMAND_BUFFER because one-time commands are allocated, used
/// once, and freed — never reset. Using a separate pool avoids Vulkan
/// external-sync contention with draw command buffer operations
/// (VUID-vkAllocateCommandBuffers-commandPool-00044).
pub(super) fn create_transfer_pool(
    device: &ash::Device,
    queue_family: u32,
) -> Result<vk::CommandPool> {
    let create_info = vk::CommandPoolCreateInfo::default()
        .queue_family_index(queue_family)
        .flags(vk::CommandPoolCreateFlags::TRANSIENT);

    let pool = unsafe {
        // SAFETY: `device` is the live logical device; `create_info` is a
        // local, self-contained CommandPoolCreateInfo (its queue-family index
        // was validated at device creation) that outlives the call.
        device
            .create_command_pool(&create_info, None)
            .context("Failed to create transfer command pool")?
    };

    log::info!("Transfer command pool created");
    Ok(pool)
}

pub(super) fn allocate_command_buffers(
    device: &ash::Device,
    pool: vk::CommandPool,
    count: usize,
) -> Result<Vec<vk::CommandBuffer>> {
    let alloc_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(count as u32);

    let buffers = unsafe {
        // SAFETY: `device` is the live logical device; `alloc_info` borrows
        // `pool`, a device-owned command pool that outlives the call, and the
        // requested count is a plain u32.
        device
            .allocate_command_buffers(&alloc_info)
            .context("Failed to allocate command buffers")?
    };

    log::info!("{} command buffers allocated", count);
    Ok(buffers)
}

fn pipeline_cache_path() -> std::path::PathBuf {
    // Resolve next to the executable so the cache persists across working-directory
    // changes (launcher, read-only cwd, packaged distribution) — the shared
    // cache-root rule, so `BYRO_CACHE_DIR` redirects it with the other caches.
    byroredux_core::paths::cache_file("pipeline_cache.bin")
}

/// Validate a Vulkan pipeline cache header against the running
/// device's properties. Per VK spec
/// [`VkPipelineCacheHeaderVersionOne`] the on-disk header is 32
/// bytes:
///
/// | bytes | field            |
/// |-------|------------------|
/// |  0–3  | u32 headerSize   |
/// |  4–7  | u32 headerVersion (= 1, `VK_PIPELINE_CACHE_HEADER_VERSION_ONE`) |
/// |  8–11 | u32 vendorID     |
/// | 12–15 | u32 deviceID     |
/// | 16–31 | u8[16] pipelineCacheUUID |
///
/// Returns `true` only when every field matches the running device.
/// Drivers re-validate independently, but defense-in-depth: a buggy
/// driver — or a malicious cache file dropped next to the binary by
/// a process with filesystem write access — could trip undefined
/// behaviour parsing partial bad data before its own validator runs.
/// Re-checking here means a bad header never reaches the driver.
/// See SAFE-11 / #91.
///
/// Pure helper, separated from the load path so the bit-shuffling
/// can be unit-tested without a Vulkan device.
pub(super) fn validate_pipeline_cache_header(
    initial_data: &[u8],
    expected_vendor_id: u32,
    expected_device_id: u32,
    expected_uuid: &[u8; 16],
) -> bool {
    // VK_PIPELINE_CACHE_HEADER_VERSION_ONE has exactly 32 bytes of
    // fixed prefix; anything shorter is corrupt or truncated.
    if initial_data.len() < 32 {
        return false;
    }
    let header_size = u32::from_le_bytes([
        initial_data[0],
        initial_data[1],
        initial_data[2],
        initial_data[3],
    ]);
    let header_version = u32::from_le_bytes([
        initial_data[4],
        initial_data[5],
        initial_data[6],
        initial_data[7],
    ]);
    let vendor_id = u32::from_le_bytes([
        initial_data[8],
        initial_data[9],
        initial_data[10],
        initial_data[11],
    ]);
    let device_id = u32::from_le_bytes([
        initial_data[12],
        initial_data[13],
        initial_data[14],
        initial_data[15],
    ]);
    // Indexing 16..32 is safe — we already early-returned on len < 32.
    let mut uuid = [0u8; 16];
    uuid.copy_from_slice(&initial_data[16..32]);

    // headerSize is the size of the fixed-prefix struct itself
    // (always 32 today). A driver that writes a longer prefix would
    // bump this; a value < 32 means the file lies about its own
    // shape — reject.
    //
    // The upper bound is the file's own length, not a version constant
    // (#4004). The original comment here declined to bound `headerSize`
    // at all, reasoning that "a future version might legitimately grow
    // the prefix" — true, and this preserves it: a grown prefix still
    // fits inside the file that carries it. What it does reject is the
    // one shape this gate's own threat model names — a file "dropped
    // next to the binary by a process with filesystem write access"
    // that describes a prefix longer than itself. Before this, a
    // 32-byte file claiming `headerSize = 0xFFFF_FFFF` passed every
    // check, matching vendor/device/UUID, and was handed to
    // `vkCreatePipelineCache`.
    //
    // `as usize` rather than casting the length to u32: on a 64-bit
    // host every u32 is representable, and comparing in the wider type
    // cannot truncate a large `header_size` down into the valid range.
    if header_size < 32 || header_size as usize > initial_data.len() {
        return false;
    }
    if header_version != 1 {
        return false;
    }
    if vendor_id != expected_vendor_id {
        return false;
    }
    if device_id != expected_device_id {
        return false;
    }
    if uuid != *expected_uuid {
        return false;
    }
    true
}

/// Check if the shader compile cache (pipeline cache) is enabled.
/// Reads from the `render.shader_cache` setting, with fallback to
/// the `BYROREDUX_SHADER_CACHE` environment variable.
fn shader_compile_cache_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        // First check the setting (if available via env var override)
        // Fall back to the legacy env var
        std::env::var("BYROREDUX_SHADER_CACHE")
            .ok()
            .as_deref()
            .map(|v| v.trim() == "1")
            .unwrap_or(false)
    })
}

/// Load pipeline cache data from disk, or create an empty cache.
///
/// Validates the on-disk header against the running device's
/// `VkPhysicalDeviceProperties` (vendor / device / pipelineCacheUUID)
/// before handing the bytes to the driver. A mismatch — driver
/// upgrade, GPU swap, mod-installed bad file, malicious payload —
/// silently degrades to an empty cache with a one-line warn rather
/// than feeding suspect bytes through `vkCreatePipelineCache`. See
/// SAFE-11 / #91.
///
/// When the shader compile cache is disabled (via `render.shader_cache`
/// setting or `BYROREDUX_SHADER_CACHE` env var), returns an empty cache
/// without reading from disk.
pub(super) fn load_or_create_pipeline_cache(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    device: &ash::Device,
) -> Result<vk::PipelineCache> {
    // Check if shader compile cache is enabled
    if !shader_compile_cache_enabled() {
        log::info!("Shader compile cache disabled — creating empty pipeline cache");
        let create_info = vk::PipelineCacheCreateInfo::default();
        let cache = unsafe {
            device
                .create_pipeline_cache(&create_info, None)
                .context("Failed to create pipeline cache")?
        };
        return Ok(cache);
    }

    let initial_data = std::fs::read(pipeline_cache_path()).unwrap_or_default();

    // Header validation gate — drop the bytes when any field
    // disagrees with the running device. The driver would reject
    // these too, but pre-validating keeps untrusted bytes off the
    // driver's parse path entirely. SAFE-11 / #91.
    let validated_data = if !initial_data.is_empty() {
        // SAFETY: `instance` + `physical_device` are valid for the
        // lifetime of `VulkanContext::new` (the only caller); both
        // were minted by `pick_physical_device` immediately above
        // this call site and aren't destroyed until VulkanContext
        // shutdown.
        let props = unsafe { instance.get_physical_device_properties(physical_device) };
        if validate_pipeline_cache_header(
            &initial_data,
            props.vendor_id,
            props.device_id,
            &props.pipeline_cache_uuid,
        ) {
            log::info!(
                "Loading pipeline cache from disk ({} bytes, header validated)",
                initial_data.len()
            );
            initial_data
        } else {
            log::warn!(
                "Pipeline cache header mismatch — discarding {} stale bytes \
                 (driver upgrade, GPU swap, or tampered file). Starting with \
                 empty cache. SAFE-11 / #91.",
                initial_data.len()
            );
            Vec::new()
        }
    } else {
        Vec::new()
    };

    let create_info = if validated_data.is_empty() {
        log::info!("Creating empty pipeline cache");
        vk::PipelineCacheCreateInfo::default()
    } else {
        vk::PipelineCacheCreateInfo::default().initial_data(&validated_data)
    };

    let cache = unsafe {
        // SAFETY: `device` is the live logical device; `create_info` borrows
        // `validated_data` (a local that outlives the call) as initial cache
        // bytes, already header-validated against this device above.
        device
            .create_pipeline_cache(&create_info, None)
            .context("Failed to create pipeline cache")?
    };

    Ok(cache)
}

/// Save pipeline cache data to disk. Best-effort — logs warnings on failure.
/// Respects the shader compile cache setting — does nothing if disabled.
pub(super) fn save_pipeline_cache(device: &ash::Device, cache: vk::PipelineCache) {
    save_pipeline_cache_impl(device, cache, false);
}

/// Mid-session variant of [`save_pipeline_cache`]: skips the write when the
/// file on disk already holds a blob of the same size. A process that
/// creates pipelines the driver cache already had (every warm run) leaves
/// the blob unchanged, so this only writes when a compile actually grew it.
/// Respects the shader compile cache setting — does nothing if disabled.
pub(super) fn save_pipeline_cache_if_grown(device: &ash::Device, cache: vk::PipelineCache) {
    save_pipeline_cache_impl(device, cache, true);
}

fn save_pipeline_cache_impl(device: &ash::Device, cache: vk::PipelineCache, skip_same_size: bool) {
    // Check if shader compile cache is enabled
    if !shader_compile_cache_enabled() {
        return;
    }

    // SAFETY: get_pipeline_cache_data returns a Vec<u8> copy of the cache.
    // The cache handle is valid (not yet destroyed).
    let data = unsafe {
        match device.get_pipeline_cache_data(cache) {
            Ok(data) => data,
            Err(e) => {
                log::warn!("Failed to get pipeline cache data: {:?}", e);
                return;
            }
        }
    };

    let path = pipeline_cache_path();
    if skip_same_size && std::fs::metadata(&path).is_ok_and(|meta| meta.len() == data.len() as u64)
    {
        return;
    }
    if let Err(e) = std::fs::write(&path, &data) {
        log::error!("Failed to save pipeline cache to {}: {}", path.display(), e);
    } else {
        log::info!(
            "Pipeline cache saved to {} ({} bytes)",
            path.display(),
            data.len()
        );
    }
}

/// #4005 — the prose on this surface must keep naming code that exists.
///
/// Three claims went stale here at once and none was reachable by the
/// compiler: a pointer to a `log::error!` that a phase split had moved, a
/// push-constant size that had shrunk 8x, and a doc sentence that
/// contradicted the render pass it described. #2757's rule ("line numbers
/// rot, name the symbol") stops line numbers rotting but not file names, and
/// #3881 had just fixed the sibling pointer one line above the first of
/// these — so the class recurs and is worth a gate rather than another
/// careful comment.
#[cfg(test)]
mod prose_pointer_tests {
    /// The mesh-ID attachment comment sends the reader somewhere for the
    /// warn-once instance-overflow `log::error!`. That has to be where the
    /// `log::error!` actually is.
    ///
    /// Pinned by locating the message text rather than the file name, so a
    /// future move fails here with the real destination in hand instead of
    /// silently re-staling the comment. `context/helpers.rs` and
    /// `acceleration/tlas.rs` both point at it and both were stale; a third
    /// site would be caught the same way.
    #[test]
    fn the_rp1_overflow_error_pointers_name_the_file_that_has_it() {
        const RP1_MESSAGE: &str = "RP-1: visible instance count";

        let owner = crate::source_scan::production_text(include_str!("build_and_upload_instances.rs"));
        assert!(
            owner.contains(RP1_MESSAGE),
            "the RP-1 instance-overflow log::error! moved out of \
             build_and_upload_instances.rs — every comment pointing readers \
             at it is now stale; update them to the new home (#4005)"
        );

        // `draw.rs` keeps an RP-1 mention via the indirect-draw ceiling
        // policy in `should_use_indirect_draws` (in `frame_params.rs` since
        // #5087) — a different overflow on a different buffer. Sending a
        // reader there for the instance-overflow error is precisely the bug
        // this fixed, so pin that the instance message is NOT in either
        // half of the former draw.rs.
        for (label, src) in [
            ("draw.rs", include_str!("draw.rs")),
            ("frame_params.rs", include_str!("frame_params.rs")),
        ] {
            assert!(
                !src.contains(RP1_MESSAGE),
                "{label} now carries the RP-1 instance-overflow message too — if \
                 it moved back, the pointers corrected by #4005 need moving back \
                 with it"
            );
        }

        for (label, src) in [
            ("context/helpers.rs", crate::source_scan::production_text(include_str!("helpers.rs"))),
            (
                "acceleration/tlas.rs",
                include_str!("../acceleration/tlas.rs"),
            ),
        ] {
            assert!(
                src.contains("build_and_upload_instances"),
                "{label} explains the MAX_INSTANCES ceiling but no longer \
                 names the file enforcing it (#4005)"
            );
        }
    }

    /// The G-buffer layout doc and the render pass it documents must agree
    /// on where the depth attachment ends up.
    ///
    /// This one is worth a gate beyond the other two: the doc is the source
    /// the audit skill treats as authoritative for G-buffer layout, it
    /// contradicted *itself* three paragraphs apart, and two subsystems
    /// (`copy_depth_to_history`, `depth_capture_record_copy`) name the depth
    /// layout by hand as a precondition (#3628).
    #[test]
    fn the_gbuffer_doc_agrees_with_the_render_pass_depth_final_layout() {
        let code = crate::source_scan::production_text(include_str!("helpers.rs"));
        assert!(
            code.contains("final_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)"),
            "create_render_pass no longer gives depth a \
             DEPTH_STENCIL_READ_ONLY_OPTIMAL final_layout — the doc, \
             copy_depth_to_history and depth_capture_record_copy all state \
             that layout by hand and must be updated together (#3628/#4005)"
        );

        let doc = include_str!("../../../../../docs/engine/shader-pipeline.md");
        let marker = "After `vkCmdEndRenderPass`";
        let start = doc
            .find(marker)
            .expect("shader-pipeline.md must state where attachments end up after the pass");
        // The claim is one paragraph; stop at the blank line so a later
        // correct mention elsewhere in the file cannot satisfy it — that
        // self-contradiction is what #4005 fixed.
        let end = doc[start..].find("\n\n").map_or(doc.len(), |o| start + o);
        let claim = &doc[start..end];
        assert!(
            claim.contains("DEPTH_STENCIL_READ_ONLY_OPTIMAL"),
            "the post-render-pass transition paragraph claims a single \
             layout for every attachment; depth goes to \
             DEPTH_STENCIL_READ_ONLY_OPTIMAL, not SHADER_READ_ONLY_OPTIMAL, \
             and two subsystems depend on that by name (#4005). Paragraph \
             read: {claim:?}"
        );
    }
}

#[cfg(test)]
mod pipeline_cache_header_tests {
    //! Regression tests for `validate_pipeline_cache_header` — issue
    //! #91 / SAFE-11. The header is the only part of the cache file
    //! we can sanity-check without a Vulkan device, so the unit tests
    //! pin all six rejection paths plus the happy path.
    use super::*;

    /// Build a synthetic `VkPipelineCacheHeaderVersionOne` prefix
    /// (32 bytes) with caller-controlled fields. Body bytes (driver-
    /// specific opaque payload) follow at offset 32 — the validator
    /// doesn't inspect them, so the body length is whatever the
    /// caller appends.
    fn make_header(
        header_size: u32,
        header_version: u32,
        vendor_id: u32,
        device_id: u32,
        uuid: [u8; 16],
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        out.extend_from_slice(&header_size.to_le_bytes());
        out.extend_from_slice(&header_version.to_le_bytes());
        out.extend_from_slice(&vendor_id.to_le_bytes());
        out.extend_from_slice(&device_id.to_le_bytes());
        out.extend_from_slice(&uuid);
        out
    }

    /// Canonical "matching device" header — the happy path. Plus a
    /// kilobyte of zero body bytes so the validator's prefix-only
    /// scope is verified (it must not touch the body).
    #[test]
    fn happy_path_valid_header_returns_true() {
        // Test-fixture body size — has no relation to `BINDLESS_CEILING`
        // (`device.rs::BINDLESS_CEILING == 65535`) or any other in-tree
        // 1024-shaped constant. 1 KiB is just "enough body bytes that
        // the validator obviously can't be reading them by accident".
        const TEST_BODY_PAD_BYTES: usize = 1024;
        let uuid = [0x42u8; 16];
        let mut data = make_header(32, 1, 0x1002, 0x73BF, uuid);
        data.resize(TEST_BODY_PAD_BYTES, 0); // body bytes — must be ignored
        assert!(validate_pipeline_cache_header(&data, 0x1002, 0x73BF, &uuid));
    }

    #[test]
    fn empty_data_returns_false() {
        assert!(!validate_pipeline_cache_header(
            &[],
            0x1002,
            0x73BF,
            &[0u8; 16]
        ));
    }

    #[test]
    fn truncated_under_32_bytes_returns_false() {
        let data = vec![0u8; 31];
        assert!(!validate_pipeline_cache_header(
            &data, 0x1002, 0x73BF, &[0u8; 16]
        ));
    }

    /// `headerSize < 32` is a malformed file claiming a smaller
    /// fixed-prefix than VK_PIPELINE_CACHE_HEADER_VERSION_ONE — reject.
    #[test]
    fn header_size_below_32_returns_false() {
        let uuid = [0x42u8; 16];
        let data = make_header(16, 1, 0x1002, 0x73BF, uuid);
        assert!(!validate_pipeline_cache_header(
            &data, 0x1002, 0x73BF, &uuid
        ));
    }

    /// #4004 — `headerSize` larger than the file it describes. The gate
    /// exists so "a bad header never reaches the driver", and this is the
    /// exact shape its threat model names: a hand-written file with the
    /// right vendor/device/UUID whose prefix claims to be longer than the
    /// whole file. Every other check passes; only the length bound stops it.
    #[test]
    fn header_size_larger_than_the_file_returns_false() {
        let uuid = [0x42u8; 16];
        // A 32-byte file claiming a 4 GiB fixed prefix.
        let data = make_header(u32::MAX, 1, 0x1002, 0x73BF, uuid);
        assert_eq!(data.len(), 32);
        assert!(!validate_pipeline_cache_header(
            &data, 0x1002, 0x73BF, &uuid
        ));
    }

    /// The bound is the file's own length, so a prefix one byte longer than
    /// the file is rejected while one exactly filling it is accepted. Pins
    /// that the comparison is `>` and not `>=` — an off-by-one the other way
    /// would reject every canonical 32-byte-prefix cache with no body.
    #[test]
    fn header_size_may_equal_but_not_exceed_the_file_length() {
        let uuid = [0x42u8; 16];

        // Exactly the file length: a bodyless 32-byte cache, headerSize 32.
        let exact = make_header(32, 1, 0x1002, 0x73BF, uuid);
        assert!(validate_pipeline_cache_header(
            &exact, 0x1002, 0x73BF, &uuid
        ));

        // One byte over.
        let over = make_header(33, 1, 0x1002, 0x73BF, uuid);
        assert!(!validate_pipeline_cache_header(
            &over, 0x1002, 0x73BF, &uuid
        ));
    }

    #[test]
    fn unknown_header_version_returns_false() {
        let uuid = [0x42u8; 16];
        let data = make_header(32, 99, 0x1002, 0x73BF, uuid);
        assert!(!validate_pipeline_cache_header(
            &data, 0x1002, 0x73BF, &uuid
        ));
    }

    /// Vendor ID mismatch — running on AMD (0x1002) with a cache
    /// written by NVIDIA (0x10DE). Must reject — feeding a foreign
    /// vendor's IR through the wrong driver is exactly the
    /// undefined-behaviour surface SAFE-11 guards against.
    #[test]
    fn vendor_id_mismatch_returns_false() {
        let uuid = [0x42u8; 16];
        let data = make_header(32, 1, 0x10DE, 0x73BF, uuid); // NVIDIA file
        assert!(!validate_pipeline_cache_header(
            &data, 0x1002, 0x73BF, &uuid
        )); // AMD device
    }

    #[test]
    fn device_id_mismatch_returns_false() {
        let uuid = [0x42u8; 16];
        let data = make_header(32, 1, 0x1002, 0x1234, uuid);
        assert!(!validate_pipeline_cache_header(
            &data, 0x1002, 0x73BF, &uuid
        ));
    }

    /// `pipelineCacheUUID` mismatch is the most common rejection
    /// path in practice — drivers update the UUID on every minor
    /// version bump, so a cache from yesterday's driver is rejected
    /// by tomorrow's. The happy `vendor + device` match means the
    /// UUID-only check is the regression guard for driver-upgrade
    /// staleness.
    #[test]
    fn pipeline_cache_uuid_mismatch_returns_false() {
        let device_uuid = [0x42u8; 16];
        let cache_uuid = [0x99u8; 16]; // different driver build
        let data = make_header(32, 1, 0x1002, 0x73BF, cache_uuid);
        assert!(!validate_pipeline_cache_header(
            &data,
            0x1002,
            0x73BF,
            &device_uuid
        ));
    }

    /// All-zero header — the on-disk shape `std::fs::read` returns
    /// after a corruption that zero-fills the file. Must reject.
    /// Zero `headerSize` fails the `< 32` gate; zero `headerVersion`
    /// fails the `!= 1` gate.
    #[test]
    fn all_zero_header_returns_false() {
        let data = vec![0u8; 32];
        assert!(!validate_pipeline_cache_header(
            &data, 0x1002, 0x73BF, &[0u8; 16]
        ));
    }

    /// Future-driver headers may legitimately grow the prefix
    /// (`headerSize > 32`). The validator must accept that — only
    /// the < 32 case is malformed.
    ///
    /// #4004 added an upper bound, and this is the case that constrains its
    /// shape: the bound is the *file's own length*, not a version constant,
    /// so a grown prefix stays acceptable as long as it fits inside the file
    /// carrying it. Bounding against a fixed 32 instead would reject every
    /// future header this test exists to protect.
    #[test]
    fn larger_header_size_returns_true_when_other_fields_match() {
        let uuid = [0x42u8; 16];
        let mut data = make_header(64, 1, 0x1002, 0x73BF, uuid);
        // 32 bytes of forward-compat extension prefix the validator
        // ignores (driver consumes them; we don't).
        data.resize(64, 0);
        assert!(validate_pipeline_cache_header(&data, 0x1002, 0x73BF, &uuid));
    }
}

#[cfg(test)]
mod staging_destroy_contract_tests {
    /// #4039 (REN-2026-09-06-D5-05) — the screenshot, depth-capture and
    /// linear-capture (#6815) staging frees must keep sharing one contract.
    ///
    /// They were byte-identical code under two SAFETY comments making
    /// different claims. #3628 corrected the depth-capture one and left the
    /// screenshot original — which justified an `unsafe` free by "the resize
    /// path in `ensure_screenshot_staging` (only reached between frames)",
    /// a caller that has never existed: `ensure_screenshot_staging`'s sole
    /// caller is `screenshot_record_copy`, which runs DURING recording, and
    /// `resize.rs` contains no screenshot call site at all. The free was
    /// sound the whole time, for the reason the sibling states and this one
    /// did not — `draw_frame`'s both-slots fence wait.
    ///
    /// Re-inlining either free brings the second comment back with it, so
    /// this pins the delegation rather than the prose.
    #[test]
    fn every_capture_staging_free_delegates_to_the_shared_helper() {
        for (label, src, needle) in [
            (
                "screenshot",
                include_str!("screenshot.rs"),
                "pub(super) fn destroy_screenshot_staging(&mut self) {",
            ),
            (
                "depth_capture",
                include_str!("depth_capture.rs"),
                "pub(super) fn destroy_depth_capture_staging(&mut self) {",
            ),
            // #6815 — the third twin (75b4024df) delegated from the start, but
            // no guard noticed; a re-inlined raw free here would have passed.
            (
                "linear_capture",
                include_str!("linear_capture.rs"),
                "pub(super) fn destroy_linear_capture_staging(&mut self) {",
            ),
        ] {
            let body = src
                .split_once(needle)
                .unwrap_or_else(|| panic!("{label}: destroy fn must keep its name"))
                .1
                .split_once("\n    }")
                .expect("destroy fn must be brace-terminated")
                .0;

            assert!(
                body.contains("helpers::destroy_staging_buffer("),
                "{label}'s staging free must delegate to the shared helper — \
                 an inlined free grows its own SAFETY comment, which is how \
                 these two diverged in the first place (#4039)"
            );
            assert!(
                !body.contains("destroy_buffer(buffer"),
                "{label}'s staging free re-inlined the raw destroy; the \
                 contract now lives in one place (#4039)"
            );
        }

        // The specific retired claim, in either file. `ensure_*_staging` has
        // no resize call site, so nothing may justify the free by one.
        for (label, src) in [
            ("screenshot", include_str!("screenshot.rs")),
            ("depth_capture", include_str!("depth_capture.rs")),
            ("linear_capture", include_str!("linear_capture.rs")),
        ] {
            assert!(
                !src.contains("only reached between frames"),
                "{label} claims its staging free happens between frames — it \
                 does not: the grow branch runs during command-buffer \
                 recording, and soundness rests on draw_frame's both-slots \
                 fence wait instead (#4039 / #3628)"
            );
        }
    }
}
