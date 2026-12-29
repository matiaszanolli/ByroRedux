//! Swapchain recreation after window resize or suboptimal present.

use super::super::composite::HDR_FORMAT;
use super::super::gbuffer::{
    ALBEDO_FORMAT, FSR_MASK_FORMAT, MESH_ID_FORMAT, MOTION_FORMAT, NORMAL_FORMAT,
    RAW_INDIRECT_FORMAT,
};
use super::super::ssao::SsaoPipeline;
use super::super::sync::MAX_FRAMES_IN_FLIGHT;
use super::super::{pipeline, swapchain};
use super::helpers::{
    create_depth_resources, create_main_framebuffers, create_render_pass, destroy_depth_resources,
    destroy_main_framebuffers, destroy_render_pass_pipelines, init_depth_history_layout,
    GBufferFormats, GBufferViews,
};
use super::VulkanContext;
use anyhow::{Context, Result};
use ash::vk;

/// Screen-space image view handles collected early in `recreate_screen_passes`
/// (#3738 split of the former 700-LOC function) and consumed by later phases
/// — G-buffer outputs plus the composite pass's HDR views. Threading these
/// through a struct keeps each phase a `&mut self`-only method (mirroring the
/// #1671 `recreate_swapchain` split) while avoiding re-deriving the same
/// handles from `self.post.gbuffer` / `self.post.composite` in every phase that needs
/// them.
struct ScreenPassViews {
    raw_indirect_views: Vec<vk::ImageView>,
    motion_views: Vec<vk::ImageView>,
    mesh_id_views: Vec<vk::ImageView>,
    normal_views: Vec<vk::ImageView>,
    albedo_views: Vec<vk::ImageView>,
    reactive_views: Vec<vk::ImageView>,
    transparency_views: Vec<vk::ImageView>,
    /// Populated by `recreate_taa_and_presentation`; empty before it runs.
    hdr_views: Vec<vk::ImageView>,
    /// #3572 — composite's post-composite scene views, the TAA resolve
    /// input. Populated by `recreate_taa_and_presentation` alongside
    /// `hdr_views` (which stays dedicated to the main framebuffers).
    scene_views: Vec<vk::ImageView>,
}

impl VulkanContext {
    /// Recreate the swapchain after a resize or suboptimal present.
    /// Phase 1 of resize (#1671) — swapchain handoff + depth + format-gated
    /// render-pass / rasterization-pipeline rebuild. Captures the old surface
    /// format, destroys the old framebuffers / depth / image views, creates
    /// the new swapchain (atomic `oldSwapchain` handoff), recreates depth +
    /// depth-history, and rebuilds the render pass + raster/UI/water pipelines
    /// only when the surface format changed (#576). Extracted verbatim from
    /// the former 761-LOC `recreate_swapchain`; every local it computes
    /// (`old_swapchain_format` / `format_changed` / `old_image_views` /
    /// `old_swapchain`) is consumed before this phase returns, so nothing
    /// crosses into the later phases — they read the `self` state set here.
    fn recreate_swapchain_core(&mut self, window_size: [u32; 2]) -> Result<()> {
        unsafe {
            // SAFETY: `self.device` is the live logical device; `device_wait_idle`
            // is a pure host-side wait that only requires the device handle to be
            // valid, which it is for the lifetime of `self`.
            self.device.device_wait_idle().context("device_wait_idle")?;
        }

        // #1005 — shrink the BLAS build scratch buffer to fit. The
        // scratch is grow-only across the process lifetime by design
        // (#495); without this call a session that touched one heavy
        // mesh (Starfield `Saturn.nif`, FO4 LOD terrain) keeps the
        // ~80–200 MB scratch resident across every subsequent resize
        // until a cell unload triggers the shrink. Resize already
        // paid the `device_wait_idle` cost above, so the BLAS build
        // command buffer (fenced one-time submit) is guaranteed
        // complete and the scratch buffer is safe to destroy/realloc.
        // SAFETY: post-`device_wait_idle` — no in-flight GPU work
        // references the scratch. Skipped when `accel_manager` or
        // `allocator` are absent (pre-init / headless paths).
        if let (Some(accel), Some(allocator)) =
            (self.accel_manager.as_mut(), self.allocator.as_ref())
        {
            unsafe {
                // SAFETY: `accel`, `self.device` and `allocator` are live;
                // recreate already waited the frames-in-flight idle, so the
                // freed BLAS scratch is not referenced by any in-flight build.
                accel.shrink_blas_scratch_to_fit(&self.device, allocator);
            }
        }

        // Capture the old swapchain format BEFORE recreation so the
        // post-recreate comparison can decide whether to keep the
        // render pass + rasterization pipelines. They depend on
        // attachment formats (HDR_FORMAT / G-buffer / depth — all
        // stable across resize) but bind to the render pass, so the
        // rebuild is only required when the swapchain surface format
        // changes (HDR toggle, monitor swap, etc.). Pre-#576 every
        // resize destroyed and rebuilt them unconditionally — drag-
        // resize stalled on pipeline recompilation. See PIPE-2.
        let old_swapchain_format = self.swapchain.state.format;

        // Destroy old framebuffers, depth resources, swapchain views.
        // Handles are nulled after destruction so that if a later creation
        // step fails and Drop runs, the destroy calls are no-ops (Vulkan
        // spec: vkDestroy* on VK_NULL_HANDLE is always valid). The
        // framebuffer + depth steps are encoded once in helpers.rs so
        // Drop and resize stay in lockstep — see #33 / R-10.
        unsafe {
            // SAFETY: `device_wait_idle` above guarantees the device is idle, so
            // these framebuffers, depth image/view, and depth-history image/view —
            // all created by `self.device`/`self.allocator` and not yet destroyed —
            // are no longer referenced by any in-flight command buffer and can be
            // destroyed. Each handle is nulled by the helper so a later Drop is a
            // no-op on VK_NULL_HANDLE.
            destroy_main_framebuffers(&self.device, &mut self.swapchain.framebuffers);

            destroy_depth_resources(
                &self.device,
                self.allocator
                    .as_ref()
                    .expect("allocator missing during resize"),
                &mut self.swapchain.depth_image_view,
                &mut self.swapchain.depth_image,
                &mut self.swapchain.depth_allocation,
            );

            // Soft-particle depth-history image follows the depth buffer's
            // extent — recreated below. The sampler is extent-independent so
            // it survives the resize untouched.
            destroy_depth_resources(
                &self.device,
                self.allocator
                    .as_ref()
                    .expect("allocator missing during resize"),
                &mut self.swapchain.depth_history_view,
                &mut self.swapchain.depth_history_image,
                &mut self.swapchain.depth_history_allocation,
            );

            // NOTE: pipeline + render pass destruction is deferred
            // until after we know the new swapchain format. The
            // existing comment block below the recreate_swapchain call
            // explains the format-stable fast path that #576
            // introduced.
        }

        // #654 / LIFE-M1 — defer image-view destruction until AFTER the
        // new swapchain is created. Image views are children of the
        // old swapchain's images; destroying them BEFORE
        // `vkCreateSwapchainKHR(... oldSwapchain = old_swapchain ...)`
        // leaves the old swapchain in a state where validation
        // layers (and some IHV drivers) emit "swapchain image not in
        // expected state" warnings on the handoff.
        //
        // Take ownership of the old views before the assignment at
        // line ~80 overwrites `self.swapchain.state` — once the
        // assignment runs, `self.swapchain.state.image_views` points
        // at the new (just-created) views and would destroy the
        // wrong set. `mem::take` leaves a default-empty Vec in place
        // so the old struct is in a valid state through the
        // create_swapchain call (and the assignment immediately
        // replaces it anyway).
        let mut old_image_views: Vec<vk::ImageView> =
            std::mem::take(&mut self.swapchain.state.image_views);

        let old_swapchain = self.swapchain.state.swapchain;

        // #4890 — retire the old swapchain IMMEDIATELY after the new one
        // exists. Pre-#4890 the old-view destroy loop and the old-swapchain
        // destroy sat after the extent and FSR computations, leaving two
        // `?` windows in which a failure leaked the retired handles: the
        // mem::taken views via a plain drop, and the retired swapchain
        // forever (Drop only knows `self.swapchain.state.swapchain`, which
        // by then records the NEW one — a VUID-vkDestroySurfaceKHR-
        // surface-01266 violation at exit). A create_swapchain failure is
        // handled in the Err arm below: the taken views are destroyed
        // before the error propagates and Drop still finds the OLD
        // swapchain recorded in `self.swapchain.state`.
        let new_state = match swapchain::create_swapchain(
            swapchain::SwapchainSurfaceCtx {
                instance: &self.instance,
                device: &self.device,
                physical_device: self.physical_device,
                surface_loader: &self.surface_loader,
                surface: self.surface,
            },
            self.queue_indices,
            window_size,
            old_swapchain, // atomic handoff — avoids flicker during resize
        ) {
            Ok(state) => state,
            Err(e) => {
                // #4890 (A) — destroy the taken views on the way out; a
                // plain drop would leak them, since the mem::take above
                // removed them from `self.swapchain.state.image_views`.
                for view in old_image_views.drain(..) {
                    unsafe {
                        // SAFETY: `device_wait_idle` at entry guarantees no
                        // in-flight work references these views, and they
                        // were created by this device and never handed out.
                        self.device.destroy_image_view(view, None);
                    }
                }
                return Err(e);
            }
        };
        self.swapchain.state = new_state;

        // #654 / LIFE-M1 — destroy the old swapchain's image views NOW,
        // after the new swapchain has been created (so the handoff above
        // saw the old swapchain in a consistent state with its child views
        // still alive) but before we destroy the old swapchain itself.
        // Vulkan spec allows destroying child views either before or after
        // the parent swapchain; this ordering satisfies the strictest
        // validation-layer interpretation (VUID-VkSwapchainCreateInfoKHR-
        // oldSwapchain-01933 + the "swapchain image not in expected state"
        // check). Moved directly beside the create by #4890 so no later
        // `?` can run in between.
        unsafe {
            // SAFETY: the device is idle (device_wait_idle at entry) and the new
            // swapchain is already created, so these retired image views — created
            // by `self.device` from the old swapchain's images and not yet
            // destroyed — have no in-flight references and can be destroyed.
            for &view in &old_image_views {
                self.device.destroy_image_view(view, None);
            }
        }

        // Destroy the retired old swapchain now that the new one is active.
        if old_swapchain != vk::SwapchainKHR::null() {
            unsafe {
                // SAFETY: the device is idle (device_wait_idle at entry), its child
                // image views were destroyed just above, and the new swapchain is
                // already active, so the retired `old_swapchain` (non-null per the
                // guard) has no remaining references and can be destroyed by the
                // loader that created it.
                self.swapchain
                    .state
                    .swapchain_loader
                    .destroy_swapchain(old_swapchain, None);
            }
        }

        let max_image_dimension_2d = unsafe {
            // SAFETY: `self.physical_device` was selected from `self.instance`
            // and both remain live for the context lifetime.
            self.instance
                .get_physical_device_properties(self.physical_device)
                .limits
                .max_image_dimension2_d
        };
        let frame_extents = super::super::upscaling::FrameExtentSet::for_output(
            self.swapchain.state.extent,
            self.renderer_config.upscaler,
            max_image_dimension_2d,
        )?;
        let fsr_temporal = match self.renderer_config.upscaler {
            super::super::upscaling::UpscalerMode::Taa => None,
            super::super::upscaling::UpscalerMode::Fsr3(_) => Some(
                super::super::upscaling::FsrTemporalState::new(frame_extents)
                    .context("query resized FSR temporal jitter sequence")?,
            ),
        };
        self.frame_extents = frame_extents;
        self.post.fsr_temporal = fsr_temporal;

        // Decide whether to rebuild the render pass + rasterization
        // pipelines. Both reference attachment formats only — extent
        // is dynamic state on the pipelines, and the framebuffers
        // (which bind the extent) are rebuilt unconditionally below.
        // The main render pass attachments are HDR_FORMAT,
        // NORMAL_FORMAT, MOTION_FORMAT, MESH_ID_FORMAT,
        // RAW_INDIRECT_FORMAT, ALBEDO_FORMAT (compile-time consts) +
        // self.swapchain.depth_format (stable across the device's lifetime).
        // None of those depend on the swapchain surface format, so a
        // format-stable resize can keep every pipeline handle. See
        // PIPE-2 / #576.
        let format_changed = self.swapchain.state.format != old_swapchain_format;
        if format_changed {
            unsafe {
                // SAFETY: the device is idle (device_wait_idle at entry), so the
                // old pipelines and render pass — all created by `self.device` and
                // not yet destroyed — are free of in-flight references. Pipelines
                // are torn down before the render pass they were built against, and
                // `render_pass` is nulled so a later Drop is a no-op.
                // Destroy old pipelines before the render pass they
                // reference (Vulkan spec: pipelines must outlive their
                // render pass for a clean teardown). Helper drains the
                // blend cache — every pipeline in it is bound to the
                // old render pass and must be rebuilt against the new
                // one. Subsequent frames lazy-create on demand. See
                // #392 / #33.
                destroy_render_pass_pipelines(
                    &self.device,
                    &mut self.pipeline,
                    &mut self.pipeline_early,
                    &mut self.pipeline_wireframe,
                    &mut self.blend_pipeline_cache,
                );

                self.device
                    .destroy_render_pass(self.swapchain.render_pass, None);
                self.swapchain.render_pass = vk::RenderPass::null();
            }
        }

        let (depth_image, depth_image_view, depth_allocation) = create_depth_resources(
            &self.device,
            self.allocator.as_ref().expect("allocator missing"),
            self.frame_extents.render,
            self.swapchain.depth_format,
            // TRANSFER_SRC: soft-particle depth-history copy source (#1583).
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
                | vk::ImageUsageFlags::SAMPLED
                | vk::ImageUsageFlags::TRANSFER_SRC,
            "depth_buffer",
        )?;
        self.swapchain.depth_image = depth_image;
        self.swapchain.depth_image_view = depth_image_view;
        self.swapchain.depth_allocation = Some(depth_allocation);

        // Re-create the soft-particle depth-history image at the new extent
        // and re-prime its layout (UNDEFINED → far-clear → SHADER_READ_ONLY).
        // Its descriptor (set 1, binding 15) is rewritten alongside the AO
        // texture further down (the view handle changed).
        let (depth_history_image, depth_history_view, depth_history_allocation) =
            create_depth_resources(
                &self.device,
                self.allocator.as_ref().expect("allocator missing"),
                self.frame_extents.render,
                self.swapchain.depth_format,
                vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
                "depth_history",
            )?;
        self.swapchain.depth_history_image = depth_history_image;
        self.swapchain.depth_history_view = depth_history_view;
        self.swapchain.depth_history_allocation = Some(depth_history_allocation);
        init_depth_history_layout(
            &self.device,
            &self.graphics_queue,
            self.command_pool,
            self.swapchain.depth_history_image,
        )?;
        for f in 0..MAX_FRAMES_IN_FLIGHT {
            self.scene_buffers.write_depth_history(
                &self.device,
                f,
                self.swapchain.depth_history_view,
                self.swapchain.depth_history_sampler,
            );
        }

        // Pair the destroy-side gate above: only rebuild render pass +
        // rasterization pipelines when the swapchain surface format
        // changed. Format-stable resizes keep their handles — the
        // rasterization pipelines have dynamic viewport + scissor
        // state, so an extent change doesn't invalidate them, and
        // every attachment format the render pass binds is constant
        // across resizes. See PIPE-2 / #576.
        if format_changed {
            // Main render pass: 8 color (HDR + G-buffer + raw_indirect
            // + albedo + fsr_reactive + fsr_transparency) + depth. (The
            // ReSTIR reservoir attachment this used to name was removed
            // under #1583.)
            self.swapchain.render_pass = create_render_pass(
                &self.device,
                GBufferFormats {
                    color_format: HDR_FORMAT,
                    normal_format: NORMAL_FORMAT,
                    motion_format: MOTION_FORMAT,
                    mesh_id_format: MESH_ID_FORMAT,
                    raw_indirect_format: RAW_INDIRECT_FORMAT,
                    albedo_format: ALBEDO_FORMAT,
                    fsr_mask_format: FSR_MASK_FORMAT,
                    depth_format: self.swapchain.depth_format,
                },
            )?;

            // Recreate pipelines against the new render pass, reusing
            // existing layout.
            let pipelines = pipeline::recreate_triangle_pipelines(
                &self.device,
                self.swapchain.render_pass,
                self.frame_extents.render,
                self.pipeline_cache,
                self.pipeline_layout,
                self.device_caps.fill_mode_non_solid_supported,
            )?;
            self.pipeline = pipelines.opaque;
            self.pipeline_early = pipelines.opaque_early;
            self.pipeline_wireframe = pipelines.opaque_wireframe;

            // The UI overlay pipeline is not rebuilt here — since #3426 it
            // belongs to the presentation pass, which is destroyed and
            // recreated further down with the new swapchain views.

            // Water pipeline depends on the render pass. Destroy +
            // recreate when the render pass changes; absorb failure
            // by falling back to no water rendering (same robustness
            // policy as the initial create site).
            if let Some(mut old) = self.water.take() {
                // SAFETY: the resize path called device_wait_idle before this
                // rebuild, so the old water pipeline — created by `self.device`
                // and not yet destroyed — has no in-flight references and is safe
                // to destroy.
                unsafe { old.destroy(&self.device) };
            }
            self.water = match super::super::water::WaterPipeline::new(
                &self.device,
                self.allocator
                    .as_ref()
                    .expect("allocator missing during water pipeline recreate"),
                self.swapchain.render_pass,
                self.pipeline_cache,
                self.texture_registry.descriptor_set_layout,
                self.scene_buffers.descriptor_set_layout,
            ) {
                Ok(w) => Some(w),
                Err(e) => {
                    log::warn!("Water pipeline recreate after resize failed: {e}");
                    None
                }
            };

            // #4307 — ground cover draws into this same main pass and was the
            // one main-pass pipeline set this block did not rebuild, so its
            // two graphics pipelines kept pointing at the render pass
            // destroyed above. Harmless only while the new pass stays
            // compatible with the old one; the day a main-pass attachment
            // format is derived from the swapchain surface format it becomes
            // VUID-vkCmdDraw-renderPass-02684, on a path no test exercises.
            //
            // Unlike water, only the pipelines are rebuilt: dropping the whole
            // object would also discard the blade arena, chunk residency and
            // the displacement field, none of which depend on the render pass.
            // Failure is absorbed the same way water's is — one warning, and
            // the ground cover stops drawing rather than the resize failing.
            // The object is deliberately kept: it has no `Drop`, so replacing
            // it with `None` here would leak the blade arena, the field images
            // and the descriptor pool. `record_draw` skips on the null
            // pipeline the failed rebuild leaves behind.
            if let Some(groundcover) = self.exterior.groundcover.as_mut()
                && let Err(e) = groundcover.recreate_draw_pipelines(
                    &self.device,
                    self.pipeline_cache,
                    self.swapchain.render_pass,
                ) {
                    log::warn!("Ground-cover pipeline recreate after resize failed: {e}");
                }
        }

        Ok(())
    }

    /// Phase 2 of resize (#1671) — texture + SSAO descriptor rebind: refresh
    /// the per-texture descriptor sets for the new swapchain image count, then
    /// destroy+rebuild the SSAO pipeline (its descriptor sets referenced the
    /// destroyed depth view) and rewrite the AO texture binding. Extracted
    /// verbatim from `recreate_swapchain`; reads only `self` state.
    fn recreate_texture_ssao_bindings(&mut self) -> Result<()> {
        // Recreate descriptor sets for existing textures at the new extent's
        // material mip bias (bindless sets do not depend on the image count).
        let material_mip_bias = self
            .frame_extents
            .material_mip_bias(self.renderer_config.upscaler)
            .clamp(
                -self.device_caps.max_sampler_lod_bias,
                self.device_caps.max_sampler_lod_bias,
            );
        self.texture_registry.recreate_descriptor_sets(&self.device, material_mip_bias)?;

        // Recreate SSAO pipeline with the new depth image view and dimensions.
        // The old pipeline's descriptor sets still reference the destroyed depth
        // image view (VUID-VkDescriptorImageInfo-imageView-parameter), so we
        // must destroy and rebuild it. The scene descriptor set binding 7
        // (aoTexture) is also re-written to point at the new AO image.
        if let Some(ref mut old_ssao) = self.post.ssao {
            let allocator = self
                .allocator
                .as_ref()
                .expect("allocator missing during resize");
            // SAFETY: the resize path called device_wait_idle before this phase,
            // so the old SSAO pipeline — its images/views/descriptors created by
            // `self.device`/`allocator` and not yet destroyed — has no in-flight
            // references and is safe to destroy.
            unsafe { old_ssao.destroy(&self.device, allocator) };
            self.post.ssao = None;
            // Re-use `self.pipeline_cache` for the rebuilt SSAO
            // pipeline. The cache survives the destroy + recreate
            // by design — `pipeline_cache` is the engine-wide
            // VkPipelineCache handle owned by VulkanContext, not
            // the per-pipeline cache slot — so the rebuilt SSAO
            // pipeline reads any cached blob the prior session's
            // pipeline-cache file deposited at startup. Pre-fix
            // this looked like an opportunity to allocate a fresh
            // cache on resize (cosmetic finding REN-D7-NEW-08,
            // audit 2026-05-09); reusing it is the right call —
            // a fresh cache would warm-cold every resize and
            // negate the disk-cache savings.
            match SsaoPipeline::new(
                &self.device,
                allocator,
                self.pipeline_cache,
                self.swapchain.depth_image_view,
                self.frame_extents.render.width,
                self.frame_extents.render.height,
            ) {
                Ok(new_ssao) => {
                    // Transition AO image to valid layout before first use.
                    if let Err(e) = unsafe {
                        // SAFETY: `self.device`, `self.graphics_queue` and
                        // `self.transfer_pool` are all live; the AO images being
                        // transitioned were just created by `new_ssao` and are
                        // owned by it, so recording + submitting the one-time
                        // layout-transition command buffer is valid.
                        new_ssao.initialize_ao_images(
                            &self.device,
                            &self.graphics_queue,
                            self.transfer_pool,
                        )
                    } {
                        // #8124 — an init failure means the AO image layout may
                        // still be UNDEFINED; binding it and declaring
                        // SHADER_READ_ONLY in dispatch is Vulkan spec UB.
                        // Retire the pipeline (leaking if the submit may be in
                        // flight, per #4891) and bind the placeholder instead.
                        let allocator = self
                            .allocator
                            .as_ref()
                            .expect("allocator missing during resize");
                        crate::vulkan::texture::release_after_failed_submit(new_ssao, &e, |mut s| unsafe {
                            s.destroy(&self.device, allocator);
                        });
                        log::warn!("SSAO AO image init failed after resize: {e} — no ambient occlusion");
                        match self.placeholder_ao.as_ref() {
                            Some(p) => {
                                for f in 0..MAX_FRAMES_IN_FLIGHT {
                                    self.scene_buffers.write_ao_texture(
                                        &self.device,
                                        f,
                                        p.gpu.view,
                                        p.sampler,
                                    );
                                }
                            }
                            None => log::error!(
                                "SSAO recreation failed and no AO placeholder exists — scene \
                                 binding 7 still references the destroyed AO view (#2141)"
                            ),
                        }
                        // self.post.ssao is already None (set above before SsaoPipeline::new)
                        return Ok(());
                    }
                    for f in 0..MAX_FRAMES_IN_FLIGHT {
                        self.scene_buffers.write_ao_texture(
                            &self.device,
                            f,
                            new_ssao.ao_image_view(f),
                            new_ssao.ao_sampler,
                        );
                    }
                    self.post.ssao = Some(new_ssao);
                }
                Err(e) => {
                    // #2141 / RL-D6-01 — the old SSAO pipeline (and its
                    // per-FIF AO images + views) was destroyed above, but
                    // scene set 1 / binding 7 still names those views and
                    // `triangle.frag` samples `aoTexture` unconditionally.
                    // This arm only warned, and the failure doesn't
                    // propagate — `recreate_screen_passes` completes and
                    // the #1211 `framebuffers.is_empty()` bail-out doesn't
                    // catch it — so every subsequent frame bound a
                    // descriptor referencing freed GPU memory.
                    log::warn!("SSAO recreation failed after resize: {e} — no ambient occlusion");
                    match self.placeholder_ao.as_ref() {
                        Some(p) => {
                            for f in 0..MAX_FRAMES_IN_FLIGHT {
                                self.scene_buffers.write_ao_texture(
                                    &self.device,
                                    f,
                                    p.gpu.view,
                                    p.sampler,
                                );
                            }
                        }
                        None => log::error!(
                            "SSAO recreation failed and no AO placeholder exists — scene \
                             binding 7 still references the destroyed AO view (#2141)"
                        ),
                    }
                }
            }
        }

        Ok(())
    }

    /// Phase 3 of resize (#1671) — screen-sized pass recreation: G-buffer,
    /// SVGF, ReSTIR reservoirs, caustics, bloom, composite, egui framebuffers,
    /// TAA, main framebuffers, then per-image sync recreate + temporal-recovery
    /// reset. Extracted verbatim from `recreate_swapchain`; further split into
    /// five phases under #3738 (see below) once it regrew past 700 LOC.
    ///
    /// Recreate every screen-sized (extent-dependent) render pass and its
    /// descriptor sets after a resize. Thin orchestrator over the five phases
    /// split out under #3738 (was a single 700-LOC function, the same regrowth
    /// pattern #1671 split `recreate_swapchain` for): each phase runs in
    /// sequence and later phases either read `self` state the earlier ones
    /// wrote, or read the `ScreenPassViews` handles threaded through
    /// explicitly — mirroring the #1671 split's "no locals cross a phase
    /// boundary" invariant.
    ///
    /// Caution: this is render-pass adjacent (recreates attachments, rewrites
    /// descriptor sets). The split preserves the original statements' exact
    /// relative order; it does not change any layout-transition or barrier
    /// placement.
    fn recreate_screen_passes(&mut self) -> Result<()> {
        let mut views = self.recreate_gbuffer_dependent_passes()?;
        self.recreate_bloom_and_volumetrics()?;
        self.recreate_composite_and_egui(&views)?;
        self.recreate_taa_and_presentation(&mut views)?;
        // #4111 — last, because it is the only phase ordering that sees every
        // input at its post-resize value: `recreate_taa_and_presentation` is
        // what refreshes the upscaler's SDK memory figure for the new extent.
        self.recompute_blas_budget_for_current_state();
        self.finalize_screen_pass_state(&views)
    }

    /// Phase 1 of #3738 — G-buffer images, SVGF history, ReSTIR reservoir
    /// buffers, and the caustic (+ water-caustic) accumulators. Returns the
    /// fresh G-buffer view handles later phases need.
    fn recreate_gbuffer_dependent_passes(&mut self) -> Result<ScreenPassViews> {
        // Recreate G-buffer images FIRST (they're referenced by composite
        // descriptor sets, which we'll rewrite during composite recreation).
        if let Some(ref mut gbuffer) = self.post.gbuffer {
            gbuffer.recreate_on_resize(
                &self.device,
                self.allocator
                    .as_ref()
                    .expect("allocator missing during resize"),
                self.frame_extents.render.width,
                self.frame_extents.render.height,
            )?;
            // New images start UNDEFINED — transition to SHADER_READ_ONLY so
            // the "prev" frame slot is valid on the first frame after resize.
            if let Err(e) = unsafe {
                // SAFETY: `self.device`, `self.graphics_queue` and
                // `self.transfer_pool` are all live; the G-buffer images being
                // transitioned were just (re)created by `gbuffer` and are owned by
                // it, so recording + submitting the one-time layout-transition
                // command buffer is valid.
                gbuffer.initialize_layouts(&self.device, &self.graphics_queue, self.transfer_pool)
            } {
                // #6343 — fail the resize like the `recreate_on_resize` above
                // does for an allocation failure: a G-buffer left UNDEFINED
                // is a layout mismatch for every post pass on every frame.
                // The pass stays owned by `self.post`, whose teardown idles
                // the device first, so nothing is disposed here.
                return Err(e).context(
                    "G-buffer post-resize layout init failed — every post pass samples the G-buffer",
                );
            }
        }

        // Collect fresh G-buffer views before we borrow &mut self.post.svgf /
        // self.post.composite. Motion and mesh_id are needed by SVGF.
        let (
            raw_indirect_views,
            motion_views_in,
            mesh_id_views_in,
            normal_views_in,
            albedo_views,
            reactive_views,
            transparency_views,
        ) = {
            let gbuffer_ref = self
                .post
                .gbuffer
                .as_ref()
                .expect("gbuffer must exist during resize");
            let n = MAX_FRAMES_IN_FLIGHT;
            let ri: Vec<vk::ImageView> = (0..n).map(|i| gbuffer_ref.raw_indirect_view(i)).collect();
            let mo: Vec<vk::ImageView> = (0..n).map(|i| gbuffer_ref.motion_view(i)).collect();
            let mi: Vec<vk::ImageView> = (0..n).map(|i| gbuffer_ref.mesh_id_view(i)).collect();
            // #650 / SH-5 — SVGF temporal needs the GBuffer normal
            // attachments for the 2×2 bilinear consistency loop. Same
            // ping-pong source as mesh_id; rebuilt on every resize so
            // the descriptor write picks up the new image views.
            let nm: Vec<vk::ImageView> = (0..n).map(|i| gbuffer_ref.normal_view(i)).collect();
            let ab: Vec<vk::ImageView> = (0..n).map(|i| gbuffer_ref.albedo_view(i)).collect();
            let re: Vec<vk::ImageView> = (0..n).map(|i| gbuffer_ref.reactive_view(i)).collect();
            let tr: Vec<vk::ImageView> = (0..n).map(|i| gbuffer_ref.transparency_view(i)).collect();
            (ri, mo, mi, nm, ab, re, tr)
        };

        // Recreate SVGF history images + rewrite its descriptor sets
        // against the new G-buffer views. Must happen before composite
        // (whose descriptor sets reference SVGF's indirect_view). The
        // post-recreate `initialize_layouts` call lives INSIDE
        // `recreate_on_resize` (#1031) — the function is self-contained
        // so a new caller can't forget to walk the fresh history
        // images to GENERAL.
        if let Some(ref mut svgf) = self.post.svgf {
            svgf.recreate_on_resize(
                crate::upload_ctx!(self),
                crate::vulkan::svgf::SvgfInputViews {
                    raw_indirect_views: &raw_indirect_views,
                    motion_views: &motion_views_in,
                    mesh_id_views: &mesh_id_views_in,
                    normal_views: &normal_views_in,
                    albedo_views: &albedo_views,
                    depth_view: self.swapchain.depth_image_view,
                },
                self.frame_extents.render.width,
                self.frame_extents.render.height,
            )?;
        }

        // ReSTIR reservoir buffers are screen-sized — recreate them at the
        // new extent and re-write the scene descriptor set (bindings 16/17)
        // so triangle.frag reads/writes the fresh buffers. History is
        // meaningless across a resize; the final visibility ray re-validates
        // every shaded sample, so stale contents are harmless.
        {
            let allocator = self
                .allocator
                .as_ref()
                .expect("allocator missing during resize");
            self.reservoir_buffers.recreate_on_resize(
                &self.device,
                allocator,
                &self.graphics_queue,
                self.transfer_pool,
                self.frame_extents.render.width,
                self.frame_extents.render.height,
            )?;
            for i in 0..MAX_FRAMES_IN_FLIGHT {
                self.scene_buffers.write_reservoir_buffers(
                    &self.device,
                    i,
                    &self.reservoir_buffers,
                );
            }
            // The shadow filter reads the recreated reservoir buffers and
            // the recreated G-buffer mesh-ID views above (its ownership
            // gate, #6249); a failed recreate drops the pass (composite then
            // reads no correction) rather than failing the resize.
            if let Some(ref mut filter) = self.post.shadow_filter {
                let upload = crate::upload_ctx!(self);
                // Two stages so the failure class is known: recreating the
                // images submits nothing, the layout walk does (#6063).
                let outcome = filter
                    .recreate_on_resize(
                        upload,
                        &self.reservoir_buffers,
                        &mesh_id_views_in,
                        self.frame_extents.render.width,
                        self.frame_extents.render.height,
                    )
                    .map_err(|e| (e, false))
                    .and_then(|()| {
                        filter.initialize_layouts(upload).map_err(|e| {
                            let pending =
                                crate::vulkan::texture::OneTimeCommandError::may_be_in_flight(&e);
                            (e, pending)
                        })
                    });
                if let Err((e, may_be_in_flight)) = outcome {
                    log::warn!("shadow filter resize failed: {e} — direct shadows unfiltered");
                    if let Some(mut filter) = self.post.shadow_filter.take() {
                        if may_be_in_flight {
                            // #6063 — the layout submit may still be executing
                            // against the recreated images, which the both-
                            // frames wait does not cover; leak rather than
                            // race a host-side destroy (#4891, #5947).
                            std::mem::forget(filter);
                        } else {
                            // SAFETY: the resize path waited both frames in
                            // flight and no layout submit reached the queue.
                            unsafe { filter.destroy(&self.device, allocator) };
                        }
                    }
                }
            }
        }
        // Recreate caustic accumulator images + rewrite its descriptor sets
        // before composite (composite samples caustic's views).
        let normal_views_in: Vec<vk::ImageView> = {
            let gb = self
                .post
                .gbuffer
                .as_ref()
                .expect("gbuffer must exist during resize");
            (0..MAX_FRAMES_IN_FLIGHT)
                .map(|i| gb.normal_view(i))
                .collect()
        };
        if let Some(ref mut caustic) = self.post.caustic {
            // `recreate_on_resize` walks the new slots to GENERAL
            // internally (#1031).
            caustic.recreate_on_resize(
                super::super::GpuUploadCtx {
                    device: &self.device,
                    allocator: self
                        .allocator
                        .as_ref()
                        .expect("allocator missing during resize"),
                    queue: &self.graphics_queue,
                    command_pool: self.transfer_pool,
                },
                super::super::caustic::CausticInputs {
                    depth_view: self.swapchain.depth_image_view,
                    normal_views: &normal_views_in,
                    mesh_id_views: &mesh_id_views_in,
                    light_buffers: self.scene_buffers.light_buffers(),
                    light_buffer_size: self.scene_buffers.light_buffer_size(),
                    camera_buffers: self.scene_buffers.camera_buffers(),
                    camera_buffer_size: self.scene_buffers.camera_buffer_size(),
                    instance_buffers: self.scene_buffers.instance_buffers(),
                    instance_buffer_sizes: &self.scene_buffers.instance_buffer_sizes(),
                },
                self.frame_extents.render.width,
                self.frame_extents.render.height,
            )?;
        }
        // #1255 / Phase C of #1210 — water-caustic accumulator
        // resizes alongside the existing caustic image. SAFETY:
        // `recreate_swapchain` paid `device_wait_idle` earlier so
        // no in-flight command buffer references the old slots.
        if let Some(ref mut wca) = self.post.water_caustic_accum {
            let allocator = self
                .allocator
                .as_ref()
                .expect("allocator missing during resize");
            unsafe {
                // SAFETY: `recreate_swapchain` paid device_wait_idle before
                // this, so the water-caustic accumulator's old slot handles are
                // unreferenced by any in-flight command buffer and can be
                // recreated in place.
                if let Err(e) = wca.recreate_on_resize(
                    &self.device,
                    allocator,
                    self.frame_extents.render.width,
                    self.frame_extents.render.height,
                ) {
                    log::warn!(
                        "Water-caustic accumulator resize failed: {e} — disabling for the rest of the session"
                    );
                    wca.destroy(&self.device, allocator);
                    self.post.water_caustic_accum = None;
                } else if let Err(e) =
                    wca.initialize_layouts(&self.device, &self.graphics_queue, self.transfer_pool)
                {
                    // Fresh per-FIF slot images come up UNDEFINED again
                    // after recreate; if the transition fails we can't
                    // safely use the accumulator this session.
                    log::warn!(
                        "Water-caustic initialize_layouts after resize failed: {e} — disabling for the rest of the session"
                    );
                    if let Some(wca) = self.post.water_caustic_accum.take() {
                        // Inside the block's `unsafe`: the resize path waited both
                        // frames in flight, and the helper only destroys when the
                        // layout submit never reached the queue (#6146).
                        crate::vulkan::texture::release_after_failed_submit(wca, &e, |mut wca| {
                            wca.destroy(&self.device, allocator)
                        });
                    }
                }
            }
        }
        // Rebind WaterPipeline's set 2 to the new accumulator views (the
        // recreate above produced fresh `vk::ImageView` handles per FIF
        // slot), or to the 1×1 storage sink if the accumulator dropped out.
        //
        // #2142 / RL-D6-02 — this used to be `if let (Some(w), Some(accum))`,
        // so both failure arms above (which destroy the accumulator and set
        // it to `None`) skipped the rebind entirely and left set 2 holding
        // the destroyed per-FIF storage view. `record_draw` binds set 2
        // unconditionally and the geometry pass gates the water draw only on
        // `self.water.is_some()` — never on the accumulator — so every
        // subsequent exterior/water frame issued an `imageAtomicAdd` against
        // freed memory. Strictly worse than the AO case above: a write, not
        // a read.
        if let Some(w) = self.water.as_ref() {
            let views: Option<Vec<vk::ImageView>> = match self.post.water_caustic_accum.as_ref() {
                Some(accum) => Some(
                    (0..MAX_FRAMES_IN_FLIGHT)
                        .map(|i| accum.storage_view(i))
                        .collect(),
                ),
                None => self
                    .placeholder_caustic_sink
                    .as_ref()
                    .map(|p| vec![p.gpu.view; MAX_FRAMES_IN_FLIGHT]),
            };
            match views {
                Some(views) => w.update_water_caustic_descriptors(&self.device, &views),
                None => log::error!(
                    "Water-caustic accumulator dropped out and no sink placeholder exists — \
                     WaterPipeline set 2 still references the destroyed storage view (#2142)"
                ),
            }
        }
        Ok(ScreenPassViews {
            raw_indirect_views,
            motion_views: motion_views_in,
            mesh_id_views: mesh_id_views_in,
            normal_views: normal_views_in,
            albedo_views,
            reactive_views,
            transparency_views,
            hdr_views: Vec::new(),
            scene_views: Vec::new(),
        })
    }

    /// Phase 2 of #3738 — bloom's down/up mip pyramid and the render-resolution
    /// froxel volumetrics pass, both sized from the new render extent.
    fn recreate_bloom_and_volumetrics(&mut self) -> Result<()> {
        // Recreate bloom pipeline (#905). Bloom's down/up mip pyramid
        // is sized from screen_extent; the old mips are stuck at the
        // pre-resize extent and would alias when sampled by composite.
        // Mirrors the SSAO destroy+new pattern above. Pipelines/layouts
        // /sampler/pool aren't extent-dependent but get rebuilt anyway
        // — this is the simpler path; recreate is rare. Failing closed:
        // composite needs SOME bloom view for binding 7, so a recreate
        // failure is fatal (matches `VulkanContext::new`'s `bloom_views`
        // arm in `context/init.rs`, which bails for the same reason).
        if let Some(ref mut old_bloom) = self.post.bloom {
            let allocator = self
                .allocator
                .as_ref()
                .expect("allocator missing during resize");
            // SAFETY: the resize path called device_wait_idle before this phase,
            // so the old bloom pipeline — its mip images/views created by
            // `self.device`/`allocator` and not yet destroyed — has no in-flight
            // references and is safe to destroy.
            unsafe { old_bloom.destroy(&self.device, allocator) };
            self.post.bloom = None;
            match super::super::bloom::BloomPipeline::new(
                &self.device,
                allocator,
                self.pipeline_cache,
                self.frame_extents.render,
            ) {
                Ok(new_bloom) => {
                    if let Err(e) = unsafe {
                        // SAFETY: `self.device`, `self.graphics_queue` and
                        // `self.transfer_pool` are all live; the bloom mip images
                        // being transitioned were just created by `new_bloom` and
                        // are owned by it, so recording + submitting the one-time
                        // layout-transition command buffer is valid.
                        new_bloom.initialize_layouts(
                            &self.device,
                            &self.graphics_queue,
                            self.transfer_pool,
                        )
                    } {
                        // #6343 — fail closed like the creation arm below (and
                        // the volumetrics arm after it): composite needs a
                        // usable bloom view for binding 7, and a pyramid left
                        // UNDEFINED breaks bloom's GENERAL barriers on every
                        // frame. `new_bloom` is unpublished, so dispose it on
                        // the submit's failure class (#4891, #6146).
                        crate::vulkan::texture::release_after_failed_submit(
                            new_bloom,
                            &e,
                            |mut new_bloom| {
                                // SAFETY: the resize path waited the device idle,
                                // and the helper only destroys when the layout
                                // submit never reached the queue.
                                unsafe { new_bloom.destroy(&self.device, allocator) }
                            },
                        );
                        return Err(e).context(
                            "initialize recreated bloom layouts — composite binding 7 would \
                             dangle. See #905.",
                        );
                    }
                    self.post.bloom = Some(new_bloom);
                }
                Err(e) => {
                    return Err(anyhow::anyhow!(
                        "Bloom pipeline re-creation failed during resize: {e} \
                         — composite binding 7 would dangle. See #905."
                    ));
                }
            }
        }

        // Froxel XY is derived from the new render resolution (after the FSR
        // preset query), so the volume cannot survive a render-extent change.
        // The resize path is device-idle here; rebuild the whole pass to keep
        // images, per-FIF history descriptors, and dispatch dimensions atomic.
        let volumetrics_config = self
            .post
            .volumetrics
            .as_ref()
            .map_or(self.renderer_config.volumetrics, |volume| volume.config());
        if let Some(mut old_volumetrics) = self.post.volumetrics.take() {
            let allocator = self
                .allocator
                .as_ref()
                .expect("allocator missing during resize");
            // SAFETY: `recreate_swapchain` waited for the device to become
            // idle before this phase, so no command buffer can reference the
            // old froxel images, descriptors, or pipelines.
            unsafe { old_volumetrics.destroy(&self.device, allocator) };
        }
        let allocator = self
            .allocator
            .as_ref()
            .expect("allocator missing during resize");
        let max_image_dimension_3d = unsafe {
            // SAFETY: `self.physical_device` was selected from `self.instance`
            // and both remain live for the context lifetime.
            self.instance
                .get_physical_device_properties(self.physical_device)
                .limits
                .max_image_dimension3_d
        };
        let mut new_volumetrics = super::super::volumetrics::VolumetricsPipeline::new(
            &self.device,
            allocator,
            self.pipeline_cache,
            self.frame_extents.render,
            volumetrics_config,
            max_image_dimension_3d,
            self.texture_registry.descriptor_set_layout,
        )
        .context("recreate render-resolution froxel volume")?;
        // SAFETY: `new_volumetrics` exclusively owns freshly-created images;
        // the device, queue, and transfer pool are live and device-idle here.
        if let Err(error) = unsafe {
            new_volumetrics.initialize_layouts(
                &self.device,
                allocator,
                &self.graphics_queue,
                self.transfer_pool,
            )
        } {
            if crate::vulkan::texture::OneTimeCommandError::may_be_in_flight(&error) {
                // #5947 — the layout/noise submit may still be executing
                // against the froxel and noise images; leak rather than race
                // a host-side destroy (#4891).
                std::mem::forget(new_volumetrics);
            } else {
                // SAFETY: initialization failed before the layout submit
                // reached the queue and the pipeline was never published to
                // `self` or used by a frame, so its owned handles have no
                // in-flight users and can be destroyed immediately.
                unsafe { new_volumetrics.destroy(&self.device, allocator) };
            }
            return Err(error).context("initialize recreated froxel layouts");
        }
        self.post.volumetrics = Some(new_volumetrics);
        // #3839 / #3988 — the budget recompute this pass used to end with has
        // moved to `recompute_blas_budget_for_current_state`, called at the end
        // of `recreate_screen_passes`. See that method for why it cannot run
        // here.
        Ok(())
    }

    /// Re-derive the BLAS residency budget against the state the resize just
    /// produced. Called at the end of [`Self::recreate_screen_passes`], which
    /// is what `recompute_blas_budget`'s own doc asks for ("at the end of every
    /// swapchain recreate").
    ///
    /// #3839 established that the budget has to move with the render extent:
    /// the froxel grid is the largest resolution-scaled allocation in the
    /// engine and roughly quadruples when the window doubles in each axis, so a
    /// budget frozen at its construction-time value keeps evicting against VRAM
    /// that pass has since claimed. #3988 added the FSR SDK's own reservation,
    /// which is allocated outside `gpu-allocator` and is invisible to everyone
    /// else.
    ///
    /// #4111 — this used to run at the end of `recreate_bloom_and_volumetrics`,
    /// which is phase 2 of 4. It therefore paired the already-updated
    /// `frame_extents` with `sdk_memory_bytes()` read off the *pre-resize*
    /// upscaler, because `recreate_taa_and_presentation` — the phase that
    /// invokes [`FrameUpscaler::recreate`] and so refreshes that figure for the
    /// new extent — is phase 4. Nothing re-derived the budget afterwards, so the
    /// mismatch persisted until the next resize, which repeated it against the
    /// next extent. `set_upscaler_mode` reuses this path, so a runtime upscaler
    /// switch had the same one-cycle lag.
    ///
    /// `init.rs` had the same bug shape and fixed it with an explicit two-phase
    /// call (`0` before the upscaler exists, the real figure straight after).
    /// The resize path needs only the second phase: every input already exists
    /// by the time this runs.
    ///
    /// Pure arithmetic over a cached heap size — no device probe, no
    /// allocation, no Vulkan object touched — so its placement is free to be
    /// chosen for correctness.
    fn recompute_blas_budget_for_current_state(&mut self) {
        // Re-derived rather than threaded down from
        // `recreate_bloom_and_volumetrics`: the pass has been rebuilt by now,
        // and it is rebuilt *from* this same config, so reading it back off the
        // live pass is the value that pass actually holds.
        let volumetrics_config = self
            .post
            .volumetrics
            .as_ref()
            .map_or(self.renderer_config.volumetrics, |volume| volume.config());
        let extents = self.frame_extents;
        // Read before the `as_mut` borrow so the two field borrows do not
        // overlap.
        let sdk_bytes = self
            .post
            .frame_upscaler
            .as_ref()
            .map_or(0, |upscaler| upscaler.sdk_memory_bytes());
        if let Some(accel) = self.accel_manager.as_mut() {
            accel.recompute_blas_budget(extents, volumetrics_config, sdk_bytes);
        }
    }

    /// Phase 3 of #3738 — the composite pipeline's raw + composed HDR images
    /// and per-frame framebuffers (rewriting descriptor sets against every
    /// upstream pass's fresh views), plus the egui overlay.
    fn recreate_composite_and_egui(&mut self, views: &ScreenPassViews) -> Result<()> {
        // Choose the indirect source for composite: SVGF accumulated (in
        // GENERAL layout) if available, else raw G-buffer indirect.
        let (composite_indirect_views, indirect_is_general): (Vec<vk::ImageView>, bool) =
            if let Some(ref s) = self.post.svgf {
                let n = MAX_FRAMES_IN_FLIGHT;
                ((0..n).map(|i| s.indirect_view(i)).collect(), true)
            } else {
                (views.raw_indirect_views.clone(), false)
            };

        let caustic_views: Vec<vk::ImageView> = match self.post.caustic {
            Some(ref c) => (0..MAX_FRAMES_IN_FLIGHT)
                .map(|i| c.sampled_view(i))
                .collect(),
            None => {
                return Err(anyhow::anyhow!(
                    "RGB caustic pipeline absent during resize — composite binding 5 requires a 2D array view"
                ));
            }
        };

        let bloom_views: Vec<vk::ImageView> = match self.post.bloom.as_ref() {
            Some(b) => b.output_views(),
            None => {
                return Err(anyhow::anyhow!(
                    "Bloom pipeline absent during resize — \
                     composite binding 7 cannot be bound. See #905."
                ));
            }
        };
        let local_fire = match self
            .post
            .volumetrics
            .as_ref()
            .and_then(|v| v.local_fire_views())
        {
            Some(views) => views,
            None => {
                return Err(anyhow::anyhow!(
                    "Volumetrics local grid absent during resize — \
                     composite bindings 12..=17 cannot be bound (#6533)."
                ));
            }
        };
        let volumetric_views: Vec<vk::ImageView> = match self.post.volumetrics.as_ref() {
            Some(v) => v.integrated_views(),
            None => {
                return Err(anyhow::anyhow!(
                    "Volumetrics pipeline absent during resize — \
                     composite binding 6 cannot be bound. See #905."
                ));
            }
        };

        // Recreate composite pipeline's raw + composed HDR images and
        // per-frame framebuffers. Also rewrites descriptor sets to point at
        // the new indirect + albedo + caustic + volumetric + bloom views.
        // #1257 / Phase E of #1210 — gather the resized water-caustic
        // sampled views. The RGB glass accumulator is a 2D array, so the
        // type-compatible fallback is the existing 1×1 R32_UINT 2D sink.
        let water_caustic_views: Vec<vk::ImageView> = match self.post.water_caustic_accum.as_ref() {
            Some(a) => (0..MAX_FRAMES_IN_FLIGHT)
                .map(|i| a.sampled_view(i))
                .collect(),
            None => match self.placeholder_caustic_sink.as_ref() {
                Some(p) => vec![p.gpu.view; MAX_FRAMES_IN_FLIGHT],
                None => {
                    return Err(anyhow::anyhow!(
                        "Water-caustic accumulator and its sampled placeholder are both absent during resize"
                    ));
                }
            },
        };
        let shadow_correction_views: Vec<vk::ImageView> = match self.post.shadow_filter {
            Some(ref f) => (0..MAX_FRAMES_IN_FLIGHT).map(|i| f.correction_view(i)).collect(),
            None => views.albedo_views.clone(),
        };
        let shadow_correction = super::super::composite::ShadowCorrectionViews {
            views: &shadow_correction_views,
            layout: if self.post.shadow_filter.is_some() {
                vk::ImageLayout::GENERAL
            } else {
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
            },
        };
        if let Some(ref mut composite) = self.post.composite {
            composite.recreate_on_resize(
                &self.device,
                self.allocator
                    .as_ref()
                    .expect("allocator missing during resize"),
                super::super::composite::CompositeInputs {
                    indirect_views: &composite_indirect_views,
                    indirect_is_general,
                    albedo_views: &views.albedo_views,
                    depth_view: self.swapchain.depth_image_view,
                    caustic_views: &caustic_views,
                    water_caustic_views: &water_caustic_views,
                    volumetric_views: &volumetric_views,
                    local_fire: &local_fire,
                    bloom_views: &bloom_views,
                    reactive_views: &views.reactive_views,
                    transparency_views: &views.transparency_views,
                    shadow_correction,
                    cloud_noise: self.post.cloud_noise.views(),
                },
                self.frame_extents,
            )?;
        }

        // Phase 4 — recreate the egui overlay for the new swapchain.
        // #2475 / REN-D20-NEW-01 — a swapchain surface-format change
        // (HDR toggle, monitor move, driver format renegotiation) is
        // reachable (the main render pass above is explicitly
        // format-gated for exactly this), but egui previously only
        // ever rebuilt its framebuffers, never its render pass or the
        // egui-ash-renderer `Renderer`'s `srgb_framebuffer` option —
        // both derived from the format at construction time. On a
        // format-STABLE resize (the common per-drag-resize case) only
        // framebuffers + extent refresh, same as before. On a format
        // CHANGE, tear down and reconstruct the whole pass, mirroring
        // how `presentation` below is handled unconditionally — a
        // format change is rare enough that always paying the
        // teardown/rebuild cost there was never worth guarding.
        if let Some(mut pass) = self.overlay.egui_pass.take() {
            if pass.format() == self.swapchain.state.format.format {
                // #2685 / SAFE-D10-01 — `EguiPass` has no `Drop`; its render
                // pass and framebuffers are freed only by the explicit
                // `destroy`. `?`-ing straight through here dropped the *taken*
                // pass on a framebuffer-creation failure, leaking one
                // `VkRenderPass` per failed resize until process exit (live
                // objects at `vkDestroyDevice`). Every sibling `take()` in this
                // function destroys immediately with no fallible call in
                // between; egui was the only asymmetric site, and the
                // format-CHANGE arm below was already correct, which is why
                // #2475 did not cover this.
                match pass.recreate_framebuffers(
                    &self.device,
                    &self.swapchain.state.image_views,
                    self.swapchain.state.extent,
                ) {
                    Ok(()) => self.overlay.egui_pass = Some(pass),
                    Err(e) => {
                        // SAFETY: `device_wait_idle` at the top of
                        // `recreate_swapchain_core` guarantees no in-flight
                        // command buffer references the render pass, and
                        // `recreate_framebuffers` drained + destroyed the old
                        // framebuffers before failing, so `destroy` frees the
                        // render pass exactly once.
                        pass.destroy(&self.device);
                        return Err(e).context("recreate egui overlay framebuffers");
                    }
                }
            } else {
                // #5072 — the app's egui context survives this rebuild, so
                // its font atlas must come with us: drain the texture
                // mirrors BEFORE destroy (the rebuilt renderer would else
                // only ever see partial grow-deltas and answer every one
                // with BadTexture, killing the overlay for the session).
                let mirrors = pass.take_image_mirrors();
                // SAFETY: `device_wait_idle` at the top of
                // `recreate_swapchain_core` guarantees no in-flight command
                // buffer references the old render pass or framebuffers
                // `destroy` tears down here.
                pass.destroy(&self.device);
                let in_flight_frames = pass.in_flight_frames();
                match self.allocator.clone() {
                    Some(allocator) => match super::super::egui_pass::EguiPass::new(
                        self.device.clone(),
                        allocator,
                        self.swapchain.state.format.format,
                        &self.swapchain.state.image_views,
                        self.swapchain.state.extent,
                        in_flight_frames,
                    ) {
                        Ok(mut rebuilt) => {
                            // Replay the old pass's textures as full uploads;
                            // a failure here is the same session-dead state
                            // the hand-over exists to prevent, so disable the
                            // overlay rather than limp into BadTexture spam.
                            if let Err(e) = rebuilt.reseed_textures(
                                mirrors,
                                &self.graphics_queue,
                                self.transfer_pool,
                            ) {
                                log::warn!(
                                    "egui overlay texture re-seed after swapchain \
                                     format change failed: {e:#} — overlay disabled \
                                     for this session"
                                );
                                rebuilt.destroy(&self.device);
                            } else {
                                self.overlay.egui_pass = Some(rebuilt);
                            }
                        }
                        Err(e) => log::warn!(
                            "egui overlay rebuild after swapchain format change \
                             failed: {e:#} — overlay disabled for this session"
                        ),
                    },
                    None => log::warn!(
                        "egui overlay rebuild after swapchain format change \
                         skipped: allocator missing — overlay disabled"
                    ),
                }
            }
        }
        Ok(())
    }

    /// Phase 4 of #3738 — TAA history (needs composite's fresh HDR views),
    /// composite's HDR binding rewired to TAA output, and the presentation
    /// pipeline rebuilt against the (possibly resized) upscaler output.
    fn recreate_taa_and_presentation(&mut self, views: &mut ScreenPassViews) -> Result<()> {
        // Snapshot composite's HDR views (owned Vec) so subsequent &mut
        // borrows for TAA + composite don't conflict.
        views.hdr_views = self
            .post
            .composite
            .as_ref()
            .expect("composite must exist during resize")
            .hdr_views()
            .clone();
        // #3572 — and the post-composite scene views, the TAA resolve input.
        views.scene_views = self
            .post
            .composite
            .as_ref()
            .expect("composite must exist during resize")
            .scene_views()
            .clone();

        // Recreate TAA history images + descriptor sets. The
        // post-recreate layout walk to GENERAL lives inside
        // `recreate_on_resize` (#1031).
        if let Some(ref mut taa) = self.post.taa {
            taa.recreate_on_resize(
                crate::upload_ctx!(self),
                crate::vulkan::taa::TaaInputViews {
                    src_color_views: &views.scene_views,
                    motion_views: &views.motion_views,
                    mesh_id_views: &views.mesh_id_views,
                    normal_views: &views.normal_views,
                    reactive_views: &views.reactive_views,
                },
                self.frame_extents.render.width,
                self.frame_extents.render.height,
            )?;
        }
        // Presentation descriptors reference the upscaler's output views, so
        // retire presentation before replacing those views. The resize entry
        // point paid device_wait_idle before reaching this method.
        if let Some(mut presentation) = self.post.presentation.take() {
            // SAFETY: the resize entry point called device_wait_idle before
            // reaching this method, so `presentation` — created by
            // `self.device` and not yet destroyed — has no in-flight
            // command-buffer references and is safe to destroy.
            unsafe { presentation.destroy(&self.device) };
        }
        let allocator = self
            .allocator
            .as_ref()
            .expect("allocator missing during resize");
        let upscaled_views = {
            let upscaler = self
                .post
                .frame_upscaler
                .as_mut()
                .expect("frame upscaler must exist during resize");
            upscaler.recreate(
                &self.instance,
                self.physical_device,
                super::super::GpuUploadCtx {
                    device: &self.device,
                    allocator,
                    queue: &self.graphics_queue,
                    command_pool: self.transfer_pool,
                },
                self.renderer_config.upscaler,
                self.frame_extents,
            )?;
            upscaler.output_views().to_vec()
        };
        // The health counter buffers are not swapchain-sized and deliberately
        // outlive the recreate — the rebuilt pipeline rebinds the same ones.
        let health_handles: Vec<ash::vk::Buffer> =
            self.diag.image_health_buffers.iter().map(|b| b.buffer).collect();
        self.post.presentation = Some(
            super::super::presentation::PresentationPipeline::new(
                &self.device,
                self.pipeline_cache,
                super::super::presentation::PresentationTargets {
                    swapchain_format: self.swapchain.state.format.format,
                    swapchain_views: &self.swapchain.state.image_views,
                    upscaled_views: &upscaled_views,
                    // 1x1, resolution-independent — the same slots survive
                    // the recreate; only the descriptor rebind happens here.
                    exposure_views: &self.post.exposure.views(),
                    health_buffers: &health_handles,
                    extent: self.frame_extents.output,
                },
                self.pipeline_layout,
            )
            .context("recreate presentation pipeline")?,
        );
        Ok(())
    }

    /// Phase 5 of #3738 — reset permanent-failure latches, recreate per-image
    /// sync + the main framebuffers, and reset the frame/epoch counters that
    /// must realign with the freshly-recreated history images.
    fn finalize_screen_pass_state(&mut self, views: &ScreenPassViews) -> Result<()> {
        // Reset permanent-failure latches — every downstream pass has
        // just been recreated so any previous lost-device state is no
        // longer authoritative. See #479.
        self.post_state.taa_failed = false;
        self.post_state.svgf_failed = false;
        self.post_state.caustic_failed = false;
        // #2507 — fresh slot images post-resize; a stale latch would skip
        // the needed clear on the first post-resize frame that skips.
        self.post_state.caustic_cleared_on_skip = [false; MAX_FRAMES_IN_FLIGHT];
        // #3685 — same reasoning as the caustic latch above: the froxel
        // grid is derived from the render extent and rebuilt by
        // `recreate_bloom_and_volumetrics` in this same resize, so its slot
        // images are fresh and a stale latch would skip the first
        // post-resize skip frame's needed clear.
        self.post_state.volumetrics_cleared_on_skip = [false; MAX_FRAMES_IN_FLIGHT];

        // Command buffers are per frame-in-flight (fixed count), so they
        // don't need reallocation on swapchain resize. They'll be reset
        // before re-recording on the next draw_frame. See #259.

        // Recreate per-image semaphores and fence tracking for the new
        // swapchain BEFORE the main framebuffers are (re)built. `self.
        // framebuffers` was drained empty earlier in the resize (see
        // `destroy_main_framebuffers` above) and the #1211 sentinel
        // elsewhere reads `framebuffers.is_empty()` as "resize still in
        // progress / failed". If a fallible fence recreate here errors
        // out, this function returns before touching `self.swapchain.framebuffers`,
        // so it's still empty and the sentinel correctly reports a
        // failed-and-recoverable resize instead of looking complete.
        unsafe {
            // SAFETY: the resize path called device_wait_idle before this phase,
            // so the retired per-image semaphores/fences owned by `frame_sync` are
            // no longer in use by any in-flight submission and can be destroyed and
            // recreated against `self.device` (which is live).
            self.frame_sync
                .recreate_for_swapchain(&self.device, self.swapchain.state.images.len())?;
        }

        // Main framebuffers bind the new HDR + G-buffer views + depth.
        // #3738 — these are the same handles `recreate_gbuffer_dependent_passes`
        // and `recreate_taa_and_presentation` already collected; reused via
        // `views` instead of re-deriving them from `self.post.gbuffer` a second time.
        self.swapchain.framebuffers = create_main_framebuffers(
            &self.device,
            self.swapchain.render_pass,
            GBufferViews {
                hdr_views: &views.hdr_views,
                normal_views: &views.normal_views,
                motion_views: &views.motion_views,
                mesh_id_views: &views.mesh_id_views,
                raw_indirect_views: &views.raw_indirect_views,
                albedo_views: &views.albedo_views,
                reactive_views: &views.reactive_views,
                transparency_views: &views.transparency_views,
            },
            self.swapchain.depth_image_view,
            self.frame_extents.render,
        )?;

        // Reset frame-in-flight counter so the first post-resize frame
        // starts from slot 0 with a clean fence/semaphore cycle.
        self.current_frame = 0;

        // #913 / REN-D7-NEW-07 — reset the per-frame counter that
        // feeds the Halton TAA jitter sequence (`taa_jitter`, called from
        // `assemble_camera_and_lights`) and the camera UBO
        // (`GpuCamera::frame_counter`) so the first post-resize frame's
        // jitter aligns with the freshly-recreated TAA history image
        // (which TAA's force-history-reset gate below will treat as
        // pure current pixel). Without this reset the Halton index
        // continued from wherever it was pre-resize while the history
        // image was just allocated UNDEFINED — one frame of mis-aligned
        // reprojection visible as a ghost / smear on the first post-
        // resize frame.
        self.frame_counter = 0;

        // #2925 / PERF-D3-01 — `frame_counter` has a SECOND reader that the
        // #913 jitter reset above did not account for: it is the clock the
        // `SkinSlot` LRU measures idleness against
        // (`skinned_blas_refit.rs` stamps `slot.last_used_frame =
        // self.frame_counter`, and the eviction sweep passes the same counter
        // as `now` to `should_evict_skin_slot`). Zeroing the counter without
        // rebasing the stamps leaves every slot holding a stamp from the old
        // epoch, and `should_evict_skin_slot`'s `current.saturating_sub(last)`
        // then floors to 0 — so those slots read as "used this frame" and are
        // pinned against eviction until the counter climbs back past their
        // stale stamp, i.e. for as many frames as the session had run before
        // the resize. Their skinned BLAS is released through the same sweep,
        // so the VRAM stays held too.
        //
        // #4969 — rebase to the new epoch's first stamp (`skin_lru_stamp(0)`,
        // i.e. 1), NOT to 0. 0 is the #643 "never dispatched" sentinel, which
        // is never evicted, and a slot leaves it only when re-stamped: a live
        // entity is re-stamped on the next frame, but one despawned outside
        // `unload_cell` within `min_idle` frames of the recreate never is, so
        // its slot, skinned BLAS and (morph) weight buffer leaked until
        // shutdown. With a real stamp, live slots re-stamp as before and dead
        // or idle ones age out on the normal threshold in the new epoch.
        let epoch_stamp = crate::vulkan::skin_compute::skin_lru_stamp(self.frame_counter);
        for slot in self.skin.slots.values_mut() {
            slot.last_used_frame = epoch_stamp;
        }
        // #3231 — same epoch-rebase, `MorphSlot` sibling: its eviction
        // sweep in `skinned_blas_refit.rs` reads the identical
        // `frame_counter` clock via the same `should_evict_skin_slot`
        // call, so it's exposed to the exact same stale-stamp hazard
        // described above.
        for slot in self.skin.morph_slots.values_mut() {
            slot.last_used_frame = epoch_stamp;
        }

        // Force a few-frame TAA history reset + SVGF α-elevation
        // window so the first post-resize frames are clean
        // accumulations rather than reprojections against the
        // freshly-recreated (effectively undefined) history images.
        // 8 frames matches the cell-streaming discontinuity budget
        // (`SVGF_TAA_STREAMING_RECOVERY_FRAMES`, declared in
        // `byroredux/src/streaming_helpers.rs`) — at 60 FPS that's
        // ~130 ms of recovery, in
        // the same band as TAA's own first-frame reset gate. The
        // robust half of the #913 fix; option 2 from the audit body.
        const RESIZE_RECOVERY_FRAMES: u32 = 8;
        self.signal_temporal_discontinuity(RESIZE_RECOVERY_FRAMES);

        log::info!(
            "Swapchain recreated: render={}x{}, output={}x{}",
            self.frame_extents.render.width,
            self.frame_extents.render.height,
            self.frame_extents.output.width,
            self.frame_extents.output.height,
        );
        Ok(())
    }

    /// Recreate the swapchain and every extent-dependent GPU resource after a
    /// window resize. Thin orchestrator over the three phases extracted under
    /// #1671 (was a single 761-LOC function): each runs in sequence, and the
    /// later phases read the `self` state the earlier ones wrote — no locals
    /// cross a phase boundary, so the split is behaviour-identical.
    pub fn recreate_swapchain(&mut self, window_size: [u32; 2]) -> Result<()> {
        self.recreate_swapchain_core(window_size)?;
        self.recreate_texture_ssao_bindings()?;
        self.recreate_screen_passes()?;
        Ok(())
    }

    /// Switch the temporal reconstruction path at runtime.
    ///
    /// The render extent, the FSR context, the jitter sequence, the material
    /// mip bias, and every render-sized target are all derived from
    /// `renderer_config.upscaler`, so the switch is "set the mode, then take
    /// the resize path" — with the TAA pipeline as the one resource the
    /// resize path cannot decide about on its own, because it recreates a TAA
    /// that exists rather than creating or retiring one.
    ///
    /// The two paths are mutually exclusive by construction: leaving TAA
    /// destroys its history and hands composite's HDR binding back to the raw
    /// attachment, and entering TAA builds it only after the resize settled
    /// the new render extent. Neither upscaler ever sees the other's output.
    ///
    /// Runs at a frame boundary: `device_wait_idle` first, so no in-flight
    /// command buffer references the resources being replaced.
    ///
    /// `Ok(())` means the renderer is drawable — either the switch landed, or
    /// it failed and the rollback below restored the previous configuration.
    /// `Err` means neither the new nor the old configuration could be built,
    /// so there is no drawable state left to return to; the call site must
    /// treat it as fatal rather than continuing to spin the frame loop
    /// (#2156).
    pub fn set_upscaler_mode(
        &mut self,
        mode: super::super::upscaling::UpscalerMode,
        window_size: [u32; 2],
    ) -> Result<()> {
        if self.renderer_config.upscaler == mode {
            return Ok(());
        }
        let previous = self.renderer_config.upscaler;

        // SAFETY: the only wait strong enough for what follows — both frame
        // slots retire before any descriptor, image, or pipeline they
        // reference is destroyed below.
        unsafe { self.device.device_wait_idle() }.context("wait idle before upscaler switch")?;

        if let Some(mut taa) = self.post.taa.take() {
            let allocator = self
                .allocator
                .as_ref()
                .expect("allocator missing during upscaler switch")
                .clone();
            // SAFETY: the device is idle, so no submitted command buffer can
            // still reference the TAA history images or descriptor sets.
            unsafe { taa.destroy(&self.device, &allocator) };
            // #3572 — composite samples the raw HDR attachment directly, so
            // destroying TAA's output requires no descriptor hand-back (the
            // pre-move rebind here is gone with the composite-side tap).
        }

        // Every history the old path accumulated describes a different render
        // extent, so none of it survives the switch.
        // Same window the resize path uses — the switch invalidates history
        // for exactly the same reason a resize does.
        const SWITCH_RECOVERY_FRAMES: u32 = 8;

        self.renderer_config.upscaler = mode;
        if let Err(error) = self
            .recreate_swapchain(window_size)
            .with_context(|| format!("rebuild render targets for upscaler {mode}"))
        {
            // #2156 — a `?` here would return with the renderer mid-rebuild:
            // `recreate_swapchain` destroys the framebuffers up front and only
            // rebuilds them at the very end, so an earlier failure (the FSR
            // `upscaler.recreate`, `PresentationPipeline::new`, …) leaves
            // `framebuffers` empty and `presentation` None. The #1211 guard
            // then converts that into "skip every frame, forever" — nothing in
            // the frame loop ever retries, so the window freezes until the user
            // happens to resize it. Roll the mode back and take the resize path
            // once more: the previous configuration rendered a frame ago, so it
            // is the best shot at landing in a drawable state. The switch
            // request itself is dropped, which is what the doc comment above
            // already promises. A failing rollback is unrecoverable and
            // propagates — the call site treats that as fatal.
            log::error!("upscaler switch {previous} -> {mode} failed: {error:#} — rolling back");
            self.renderer_config.upscaler = previous;
            self.recreate_swapchain(window_size).with_context(|| {
                format!("roll back render targets to upscaler {previous} after failed switch")
            })?;
            if previous == super::super::upscaling::UpscalerMode::Taa {
                // The TAA pipeline was destroyed on the way in; the rollback
                // has to rebuild it or `previous` is only nominally restored.
                self.build_taa_pipeline();
            }
            self.signal_temporal_discontinuity(SWITCH_RECOVERY_FRAMES);
            return Ok(());
        }

        if mode == super::super::upscaling::UpscalerMode::Taa {
            self.build_taa_pipeline();
        }

        self.signal_temporal_discontinuity(SWITCH_RECOVERY_FRAMES);
        log::info!(
            "Upscaler switched {previous} -> {mode} (render {}x{}, output {}x{})",
            self.frame_extents.render.width,
            self.frame_extents.render.height,
            self.frame_extents.output.width,
            self.frame_extents.output.height,
        );
        Ok(())
    }

    /// Build the TAA pipeline for the current render extent. Mirrors the
    /// construction block in `VulkanContext::new`, which cannot be shared
    /// because that one runs before `self` exists. A failure here is
    /// non-fatal in exactly the same way it is at startup: the frame
    /// renders without temporal anti-aliasing. #3572 — composite samples
    /// the raw HDR attachment directly and TAA's output feeds the upscale
    /// tap, so there is no composite-side rebind to perform.
    fn build_taa_pipeline(&mut self) {
        let Some(scene_views) = self
            .post
            .composite
            .as_ref()
            .map(|composite| composite.scene_views())
        else {
            log::warn!("composite missing — TAA left disabled after upscaler switch");
            return;
        };
        let Some(gbuffer) = self.post.gbuffer.as_ref() else {
            log::warn!("G-buffer missing — TAA left disabled after upscaler switch");
            return;
        };
        let motion_views: Vec<vk::ImageView> =
            (0..MAX_FRAMES_IN_FLIGHT).map(|i| gbuffer.motion_view(i)).collect();
        let mesh_id_views: Vec<vk::ImageView> =
            (0..MAX_FRAMES_IN_FLIGHT).map(|i| gbuffer.mesh_id_view(i)).collect();
        let normal_views: Vec<vk::ImageView> =
            (0..MAX_FRAMES_IN_FLIGHT).map(|i| gbuffer.normal_view(i)).collect();
        let reactive_views: Vec<vk::ImageView> =
            (0..MAX_FRAMES_IN_FLIGHT).map(|i| gbuffer.reactive_view(i)).collect();
        let allocator = self
            .allocator
            .as_ref()
            .expect("allocator missing during upscaler switch")
            .clone();

        let taa = match super::super::taa::TaaPipeline::new(
            &self.device,
            &allocator,
            self.pipeline_cache,
            super::super::taa::TaaInputViews {
                src_color_views: &scene_views,
                motion_views: &motion_views,
                mesh_id_views: &mesh_id_views,
                normal_views: &normal_views,
                reactive_views: &reactive_views,
            },
            self.frame_extents.render.width,
            self.frame_extents.render.height,
        ) {
            Ok(taa) => taa,
            Err(error) => {
                log::warn!("TAA pipeline creation failed: {error} — falling back to raw HDR");
                return;
            }
        };
        if let Err(error) = unsafe {
            // SAFETY: the pipeline's images were just created by this device
            // and no frame command buffer has referenced them yet.
            taa.initialize_layouts(&self.device, &self.graphics_queue, self.transfer_pool)
        } {
            log::warn!("TAA layout init failed: {error} — disabling TAA");
            crate::vulkan::texture::release_after_failed_submit(taa, &error, |mut taa| unsafe {
                // SAFETY: the pipeline's images were just created and no frame has
                // referenced them; the layout submit never reached the queue (#6146).
                taa.destroy(&self.device, &allocator)
            });
            return;
        }
        self.post.taa = Some(taa);
        self.post_state.taa_failed = false;
    }
}

#[cfg(test)]
mod tests {
    /// Regression for #654 / LIFE-M1. The old swapchain's image-view
    /// destruction must happen AFTER `swapchain::create_swapchain`
    /// returns (so the `oldSwapchain` handoff sees the parent
    /// swapchain in a consistent state with its child views still
    /// alive) but BEFORE the old swapchain itself is destroyed.
    ///
    /// This is a static source check — no Vulkan context is
    /// available in unit tests. The check parses the file and
    /// asserts the byte offsets of three landmark strings appear in
    /// the right relative order, with the captured `old_image_views`
    /// `mem::take` happening before the create_swapchain call.
    #[test]
    fn old_image_views_destroyed_between_new_swapchain_creation_and_old_destroy() {
        let src = crate::source_scan::production_text(include_str!("resize.rs"));

        // Find the four key landmarks in the source:
        //   1. The `mem::take` capture of old image views.
        //   2. The `swapchain::create_swapchain(` call (new swapchain alive).
        //   3. The `for &view in &old_image_views` destroy loop (#654 site).
        //   4. The `destroy_swapchain(old_swapchain` call (old parent gone).
        let take_pos = src
            .find("std::mem::take(&mut self.swapchain.state.image_views)")
            .expect("must capture old image_views via mem::take (#654)");
        let create_pos = src
            .find("swapchain::create_swapchain(")
            .expect("must call swapchain::create_swapchain");
        let destroy_views_pos = src
            .find("for &view in &old_image_views")
            .expect("must destroy old_image_views in a for-loop (#654)");
        let destroy_swapchain_pos = src
            .find("destroy_swapchain(old_swapchain")
            .expect("must call destroy_swapchain on old_swapchain");

        // mem::take precedes create_swapchain — so the old vec is
        // owned before the field gets overwritten.
        assert!(
            take_pos < create_pos,
            "old_image_views must be captured via mem::take BEFORE \
             create_swapchain overwrites self.swapchain.state (#654)"
        );
        // create_swapchain precedes the views-destroy loop — strict
        // validation requires the old swapchain still have its child
        // views alive at handoff time.
        assert!(
            create_pos < destroy_views_pos,
            "old image views must be destroyed AFTER create_swapchain \
             returns (the new one is alive). Pre-fix the loop ran \
             before create_swapchain, leaving the old swapchain in \
             an inconsistent state during handoff. See #654 / LIFE-M1."
        );
        // Views destroyed before the old swapchain itself.
        assert!(
            destroy_views_pos < destroy_swapchain_pos,
            "old image views must be destroyed BEFORE the old \
             swapchain (children-before-parent). #654."
        );
        // #4890 — the retirement (views + old swapchain) must complete
        // BEFORE the first failing step after the create: the extent and
        // FSR computations both return `?`, and pre-#4890 they ran while
        // the retired handles were still only in locals — a failure there
        // leaked the views (plain drop) and the retired swapchain (Drop
        // only knows `self.swapchain.state.swapchain`, by then the new
        // one).
        let extents_pos = src
            .find("FrameExtentSet::for_output(")
            .expect("must compute frame extents after the swapchain create");
        assert!(
            destroy_swapchain_pos < extents_pos,
            "the retired views and old swapchain must be destroyed BEFORE \
             the frame-extent / FSR `?`s (#4890)"
        );
        // #4890 (A) — a create_swapchain failure must destroy the taken
        // views on its way out (drain), not drop them.
        let drain_pos = src
            .find("old_image_views.drain(..)")
            .expect("the create Err arm must drain-destroy the taken views (#4890)");
        assert!(
            drain_pos > create_pos && drain_pos < destroy_views_pos,
            "the Err-arm view cleanup sits between the create call and the \
             main destroy loop (#4890)"
        );
    }

    // ── #2141 / #2142 — failure-arm descriptor rebinds ──────────────
    //
    // Both bugs are failure-path-only and need a live device to reproduce
    // (`SsaoPipeline::new` / `WaterCausticAccum::recreate_on_resize` must
    // actually fail, realistically under VRAM exhaustion). Static source
    // checks, matching the #654 test above, are what this crate can pin.

    /// `resize.rs` up to (not including) this test module.
    ///
    /// These tests assert on the *absence* of certain code shapes, and
    /// `include_str!` pulls in the assertions themselves — a test that
    /// names the shape it forbids would match its own source and fail
    /// against correct code.
    fn production_src() -> &'static str {
        crate::source_scan::production_text(include_str!("resize.rs"))
    }

    /// #2141 / RL-D6-01 — the SSAO `Err` arm must rebind scene binding 7
    /// to the placeholder.
    ///
    /// The old pipeline's AO images/views are destroyed *before* the
    /// rebuild is attempted, and the failure doesn't propagate, so without
    /// a rebind every subsequent frame samples a destroyed image view.
    #[test]
    fn ssao_recreate_failure_rebinds_binding_7_to_the_placeholder() {
        let src = production_src();

        let destroy_pos = src
            .find("old_ssao.destroy(&self.device, allocator)")
            .expect("the old SSAO pipeline is destroyed before the rebuild");
        let err_arm_pos = src
            .find("SSAO recreation failed after resize")
            .expect("the SSAO Err arm must still exist");
        // Match the call name only, not its argument list — rustfmt breaks
        // the args across lines once the arm grows, and a whitespace-exact
        // needle would make this test fail on a pure reformat.
        let rebind_pos = src[err_arm_pos..]
            .find("write_ao_texture(")
            .map(|off| err_arm_pos + off)
            .expect(
                "the SSAO Err arm must rebind scene binding 7 to the AO placeholder — \
                 the old AO views were already destroyed, and `triangle.frag` samples \
                 `aoTexture` unconditionally (#2141 / RL-D6-01)",
            );

        assert!(
            destroy_pos < err_arm_pos && err_arm_pos < rebind_pos,
            "the rebind must live inside the Err arm that follows the destroy"
        );
        assert!(
            src[err_arm_pos..rebind_pos].contains("placeholder_ao"),
            "the Err arm must rebind to `self.placeholder_ao`, not to a fresh \
             allocation — the realistic trigger for this arm is VRAM exhaustion, \
             where allocating on the failure path is exactly what won't work"
        );
    }

    /// #3636 — the presentation descriptor must never be left naming a
    /// destroyed upscale output view.
    ///
    /// `FrameUpscaler::recreate` is an unconditional destroy + `Self::new`,
    /// so every resize (and every preset switch) replaces the output
    /// `VkImage`/`VkImageView` handles. `PresentationPipeline` writes those
    /// views into its descriptor sets exactly once, in `create`/
    /// `write_inputs` — there is no `rebind_upscaled_views` sibling (the
    /// composite-side rebind helper that once had one was retired by
    /// #3572). The only thing keeping the
    /// presentation descriptor off a destroyed view is source ordering:
    /// retire the old presentation pipeline, THEN recreate the upscaler
    /// (destroying its old views), THEN rebuild presentation against the
    /// fresh ones. A live-device reproduction needs an actual resize with a
    /// real allocator; this pins the ordering at the source level instead,
    /// matching `ssao_recreate_failure_rebinds_binding_7_to_the_placeholder`
    /// above.
    #[test]
    fn presentation_is_retired_before_the_upscaler_view_handoff_it_depends_on() {
        let src = production_src();

        let presentation_destroy_pos = src
            .find("unsafe { presentation.destroy(&self.device) }")
            .expect("the old presentation pipeline must still be explicitly destroyed");
        let upscaler_recreate_pos = src
            .find("upscaler.recreate(")
            .expect("the upscaler must still be recreated during resize");
        let presentation_new_pos = src
            .find("PresentationPipeline::new(")
            .expect("presentation must still be rebuilt during resize");

        assert!(
            presentation_destroy_pos < upscaler_recreate_pos,
            "presentation must be retired BEFORE the upscaler destroys the output \
             views its descriptor sets reference — otherwise `destroy` runs against \
             a pipeline that's about to be rebuilt anyway, but more importantly \
             nothing has retired the *descriptor* naming those views before they die"
        );
        assert!(
            upscaler_recreate_pos < presentation_new_pos,
            "presentation must be rebuilt AFTER the upscaler produces its fresh \
             output views — rebuilding first would bind presentation's descriptor \
             sets to image views `upscaler.recreate` is about to destroy (#3636)"
        );
    }

    /// #2142 / RL-D6-02 — the water set-2 rebind must NOT be gated on the
    /// accumulator being present.
    ///
    /// The pre-fix `if let (Some(w), Some(accum))` skipped the rebind on
    /// exactly the two arms that had just destroyed the accumulator,
    /// leaving set 2 naming a freed storage view that the shader then
    /// wrote via `imageAtomicAdd`.
    #[test]
    fn water_caustic_rebind_is_not_gated_on_accumulator_presence() {
        let src = production_src();

        assert!(
            !src.contains("if let (Some(w), Some(accum)) = (self.water.as_ref()"),
            "the water set-2 rebind must not be gated on the accumulator being \
             Some — that guard skipped the rebind on the two failure arms that \
             had just destroyed it (#2142 / RL-D6-02)"
        );

        let rebind_pos = src
            .find("update_water_caustic_descriptors(&self.device, &views)")
            .expect("the water set-2 rebind must still exist");
        // Walk back to the enclosing `if let Some(w) = self.water` and
        // confirm the placeholder fallback sits between it and the rebind.
        let block_pos = src
            .find("if let Some(w) = self.water.as_ref()")
            .expect("the rebind must be gated on the water pipeline alone");
        assert!(block_pos < rebind_pos);
        assert!(
            src[block_pos..rebind_pos].contains("placeholder_caustic_sink"),
            "when the accumulator is absent, set 2 must be rebound to the 1×1 \
             storage sink — `record_draw` binds set 2 unconditionally and the \
             water draw is gated only on `self.water` (#2142)"
        );
    }

    /// #2156 / RL-D6-03 — a failed `recreate_swapchain` inside
    /// `set_upscaler_mode` must roll the mode back and rebuild, not
    /// `?`-propagate.
    ///
    /// `recreate_swapchain` drains the framebuffers up front and rebuilds them
    /// last, so a `?` from anything in between (`upscaler.recreate`,
    /// `PresentationPipeline::new`, …) leaves `framebuffers` empty and
    /// `presentation` None. The #1211 guard then turns every subsequent frame
    /// into a skip, and nothing retries — a frozen window with one log line.
    /// Static source check: the failing calls need a real allocation/SDK
    /// failure that `cargo test` cannot induce.
    #[test]
    fn upscaler_switch_failure_rolls_back_instead_of_propagating() {
        let src = production_src();

        let start = src
            .find("pub fn set_upscaler_mode")
            .expect("set_upscaler_mode disappeared");
        let end = start
            + src[start..]
                .find("fn build_taa_pipeline")
                .expect("build_taa_pipeline follows set_upscaler_mode");
        let body = &src[start..end];

        let first_rebuild = body
            .find("rebuild render targets for upscaler")
            .expect("the switch must still rebuild the render targets");
        let rollback = body
            .find("self.renderer_config.upscaler = previous")
            .expect(
                "the failure arm must roll `renderer_config.upscaler` back to \
                 `previous` — otherwise the config claims the new upscaler while \
                 no target for it exists (#2156)",
            );
        let retry = body.find("roll back render targets to upscaler").expect(
            "the failure arm must re-enter recreate_swapchain for the previous \
                 upscaler — a mode rollback without a rebuild still leaves the \
                 framebuffers drained (#2156)",
        );
        assert!(
            first_rebuild < rollback && rollback < retry,
            "expected rebuild -> mode rollback -> rebuild ordering in \
             set_upscaler_mode's failure arm (#2156)",
        );
        assert!(
            body[rollback..retry].contains("build_taa_pipeline")
                || body[retry..].contains("build_taa_pipeline"),
            "rolling back to a TAA `previous` must rebuild the TAA pipeline the \
             switch destroyed on the way in (#2156)",
        );
    }

    /// Both placeholders are created once at context init, never on the
    /// failure path. Pins the ordering that makes the `None` arms in
    /// `context/mod.rs` able to fall back at all.
    #[test]
    fn placeholders_are_created_before_the_passes_that_fall_back_to_them() {
        // #1749 / TD1-004 — this init-order sequence lives in `init.rs`'s
        // `build_pipelines_and_finish` (and its `init_stages.rs` stage
        // functions, #6143) now, not `mod.rs`.
        let src = crate::vulkan::context::INIT_SOURCES;

        let ao_create = src
            .find("PlaceholderImage::new_white_ao")
            .expect("the AO placeholder must be created at init");
        let sink_create = src
            .find("PlaceholderImage::new_storage_sink")
            .expect("the caustic-sink placeholder must be created at init");
        let ssao_init = src
            .find("match SsaoPipeline::new(")
            .expect("SSAO init block");
        let accum_init = src
            .find("let water_caustic_accum = match")
            .expect("water-caustic accumulator init block");

        assert!(
            ao_create < ssao_init,
            "the AO placeholder must exist before the SSAO init block, or its \
             failure arm has nothing to rebind binding 7 to (#2141)"
        );
        assert!(
            sink_create < accum_init,
            "the caustic sink must exist before the accumulator init block (#2142)"
        );
    }

    /// #2142 — the init-path set-2 wiring must also fall back, and the
    /// stale "scaffold-only window" justification must be gone.
    #[test]
    fn init_path_water_set_2_falls_back_and_drops_the_stale_comment() {
        // #1749 / TD1-004 — this init-path wiring lives in `init.rs`'s
        // `build_pipelines_and_finish` (and its `init_stages.rs` stage
        // functions, #6143) now, not `mod.rs`.
        let src = crate::vulkan::context::INIT_SOURCES;

        assert!(
            !src.contains("won't fire during the\n    // scaffold-only window"),
            "the `sunDirection.w > 0` / scaffold-only-window justification is stale — \
             Phase D and Phase E (#1255 / #1257) shipped, so set 2 is now bound \
             unconditionally AND written by the shader (#2142)"
        );

        let init_block = src
            .find("if let Some(w) = water.as_ref()")
            .expect("init-path set-2 wiring must be gated on the water pipeline alone");
        let rebind = src[init_block..]
            .find("update_water_caustic_descriptors(device, &views)")
            .map(|off| init_block + off)
            .expect("init-path rebind must still exist");
        assert!(
            src[init_block..rebind].contains("placeholder_caustic_sink"),
            "when the accumulator fails to create, init must still write set 2 — \
             leaving it unwritten is an atomic write to an uninitialised \
             descriptor once the water draw runs (#2142)"
        );
    }

    /// #2475 / REN-D20-NEW-01 — a swapchain surface-format change must
    /// rebuild the WHOLE egui pass (render pass + `Renderer`), not just
    /// its framebuffers: attaching new image views to a render pass
    /// built against a different format is
    /// VUID-VkFramebufferCreateInfo-pAttachments-00880, and
    /// `srgb_framebuffer` (derived from the format) never gets
    /// re-evaluated by a framebuffers-only refresh either. Static
    /// source check — exercising an actual format change needs a real
    /// swapchain / HDR toggle, unavailable to `cargo test`.
    #[test]
    fn egui_pass_rebuilds_fully_on_swapchain_format_change() {
        let src = production_src();

        let format_check_pos = src
            .find("pass.format() == self.swapchain.state.format.format")
            .expect(
                "the egui resize path must compare the pass's own build format \
                 against the live swapchain format before choosing the cheap \
                 framebuffers-only path (#2475)",
            );
        let cheap_path_pos = src
            .find("pass.recreate_framebuffers(")
            .expect("the format-stable path must still exist");
        // `rfind`: #2685 added a second `pass.destroy` on the format-STABLE
        // arm's error path, which sits earlier in the source. The one this
        // test is about is the last, in the format-changed arm.
        let destroy_pos = src.rfind("pass.destroy(&self.device);").expect(
            "the format-changed arm must destroy the old render pass / \
                 framebuffers before reconstructing — a bare reassignment would \
                 leak the raw vk::RenderPass / vk::Framebuffer handles, which \
                 have no Drop impl (#2475)",
        );
        let rebuild_pos = src
            .find("super::super::egui_pass::EguiPass::new(")
            .expect("the format-changed arm must reconstruct via EguiPass::new");

        assert!(
            format_check_pos < cheap_path_pos,
            "the format comparison must gate the cheap framebuffers-only path"
        );
        assert!(
            format_check_pos < destroy_pos && destroy_pos < rebuild_pos,
            "the format-changed arm must destroy the old pass BEFORE \
             reconstructing a new one (#2475)"
        );
    }

    /// #5072 — the format-change rebuild must hand the egui texture mirrors
    /// (the font atlas above all) from the old pass to the rebuilt one:
    /// take them BEFORE `destroy`, and re-seed the fresh pass with them
    /// after `EguiPass::new`. Static source check — exercising a real
    /// surface-format change needs a live swapchain, unavailable to
    /// `cargo test`; the mirror → full-delta mapping itself is unit-tested
    /// in `egui_pass.rs` (`reseed_tests`).
    #[test]
    fn egui_format_change_rebuild_hands_over_texture_mirrors() {
        let src = production_src();

        let take_pos = src
            .find("let mirrors = pass.take_image_mirrors();")
            .expect(
                "the format-changed arm must drain the old pass's texture \
                 mirrors — egui's context survives the rebuild and will only \
                 send partial deltas afterwards (#5072)",
            );
        // `rfind` matches the existing convention: the format-changed arm's
        // destroy is the last one in the source.
        let destroy_pos = src
            .rfind("pass.destroy(&self.device);")
            .expect("the format-changed arm still destroys the old pass");
        let rebuild_pos = src
            .find("super::super::egui_pass::EguiPass::new(")
            .expect("the format-changed arm must reconstruct via EguiPass::new");
        let reseed_pos = src
            .find(".reseed_textures(")
            .expect("the rebuilt pass must be re-seeded with the handed-over mirrors");

        assert!(
            take_pos < destroy_pos,
            "mirrors must be taken BEFORE destroy — destroy is the last reader \
             of the old pass, and the mirrors must not die with it"
        );
        assert!(
            destroy_pos < rebuild_pos && rebuild_pos < reseed_pos,
            "the hand-over order is destroy → rebuild → reseed (#5072)"
        );
    }

    /// #2685 / SAFE-D10-01 — the format-STABLE arm `take()`s the pass out of
    /// `self.overlay.egui_pass` and then makes a fallible call. `EguiPass` has no
    /// `Drop` impl, so a bare `?` there drops the taken pass without
    /// `destroy()` and strands its `vk::RenderPass` (plus any framebuffers
    /// already created) until process exit. Static source check — provoking a
    /// framebuffer-creation failure needs a real device under memory
    /// pressure, unavailable to `cargo test`.
    #[test]
    fn egui_framebuffer_recreate_failure_destroys_the_taken_pass() {
        let src = production_src();

        let take_pos = src
            .find("if let Some(mut pass) = self.overlay.egui_pass.take() {")
            .expect("the egui resize block must still take the pass out of self");
        let recreate_pos = src[take_pos..]
            .find("pass.recreate_framebuffers(")
            .map(|off| take_pos + off)
            .expect("the format-stable path must still exist");
        let rebuild_pos = src
            .find("super::super::egui_pass::EguiPass::new(")
            .expect("the format-changed arm must reconstruct via EguiPass::new");

        assert!(
            !src[recreate_pos..rebuild_pos].contains(")?;"),
            "the format-stable arm must not `?` through `recreate_framebuffers` — \
             the taken EguiPass has no Drop impl, so the error path has to call \
             destroy() itself (#2685)"
        );
        let destroy_pos = src[recreate_pos..rebuild_pos]
            .find("pass.destroy(&self.device);")
            .map(|off| recreate_pos + off)
            .expect(
                "the format-stable arm's Err path must destroy the taken pass \
                 before propagating (#2685)",
            );
        assert!(
            src[recreate_pos..destroy_pos].contains("Err(e) =>"),
            "the destroy must live on the recreate_framebuffers Err arm (#2685)"
        );
    }
    /// #4307 — every main-pass pipeline set must be rebuilt inside the
    /// `format_changed` block, not just the ones someone remembered.
    ///
    /// The block destroys the main render pass and builds a new one. Anything
    /// still holding the old handle is only safe while the two passes stay
    /// render-pass-*compatible*, which they are today because every main-pass
    /// attachment format is a compile-time constant plus a device-stable
    /// depth format. That is a property of the current attachment list, not a
    /// guarantee: derive one attachment from the swapchain surface format and
    /// the stale pipelines become VUID-vkCmdDraw-renderPass-02684 on a path —
    /// an HDR toggle, a monitor change — that no test drives and no validation
    /// run in CI would reach.
    ///
    /// Ground cover was the set that got missed. Naming each one here means
    /// the next main-pass pipeline added has to be named too.
    #[test]
    fn a_surface_format_change_rebuilds_every_main_pass_pipeline() {
        let src = production_src();
        let block = src
            .split("let format_changed =")
            .nth(1)
            .expect("the format-change gate must still exist");

        for (what, needle) in [
            (
                "the main render pass",
                "self.swapchain.render_pass = create_render_pass(",
            ),
            (
                "the triangle pipelines",
                "pipeline::recreate_triangle_pipelines(",
            ),
            ("the water pipeline", "WaterPipeline::new("),
            (
                "the ground-cover pipelines",
                "groundcover.recreate_draw_pipelines(",
            ),
        ] {
            assert!(
                block.contains(needle),
                "a surface-format change must rebuild {what} against the new render pass \
                 — `{needle}` is missing from the `format_changed` block (#4307)",
            );
        }
    }

    /// #4307 — the ground-cover failure arm must not drop the pipeline object.
    ///
    /// `GroundCoverPipeline` has no `Drop`; its blade arena, displacement-field
    /// images and descriptor pool are released only by the explicit `destroy`.
    /// Setting the slot to `None` to signal a failed rebuild — the obvious move,
    /// and what the water arm's shape suggests — would leak all of it on a code
    /// path that only fires when something has already gone wrong.
    #[test]
    fn a_failed_ground_cover_rebuild_keeps_the_object_for_teardown() {
        let src = production_src();
        let arm = src
            .split("groundcover.recreate_draw_pipelines(")
            .nth(1)
            .expect("the ground-cover rebuild must still exist")
            .split("\n        }")
            .next()
            .expect("split always yields a first segment");
        assert!(
            arm.contains("log::warn!"),
            "a failed ground-cover rebuild must report itself"
        );
        assert!(
            !arm.contains("self.exterior.groundcover = None"),
            "dropping the pipeline object leaks everything it owns — it has no `Drop`, \
             and `record_draw` already skips on the null pipeline a failed rebuild leaves"
        );
    }

    /// #4111 / REN-2026-09-11-D23-01 — the resize path's BLAS budget recompute
    /// must run *after* the upscaler has been recreated for the new extent.
    ///
    /// `recompute_blas_budget` takes the FSR SDK's memory footprint (#3988),
    /// which only becomes correct for an extent once
    /// `recreate_taa_and_presentation` has called `frame_upscaler.recreate(..)`.
    /// The recompute used to sit at the end of `recreate_bloom_and_volumetrics`
    /// — phase 2 of 4 — so it paired the new `frame_extents` with the *old*
    /// upscaler's figure, and nothing re-derived it afterwards. Same
    /// byte-offset ordering shape as the #654 test above, which is what this
    /// crate can pin without a live device.
    #[test]
    fn blas_budget_is_recomputed_after_the_upscaler_catches_up() {
        let src = production_src();

        let phases_pos = src
            .find("fn recreate_screen_passes(")
            .expect("recreate_screen_passes must still drive the resize phases");
        let phases = &src[phases_pos..];
        // The phase list is the function body; stop at its first sibling item
        // so a later mention of these calls cannot satisfy the ordering.
        let phases_end = phases
            .find("\n    /// Phase 1 of #3738")
            .expect("recreate_screen_passes' following sibling must still be phase 1");
        let phases = &phases[..phases_end];

        let taa_pos = phases
            .find("self.recreate_taa_and_presentation(")
            .expect("the upscaler recreate phase must still be called here");
        let budget_pos = phases
            .find("self.recompute_blas_budget_for_current_state()")
            .expect(
                "the resize path must re-derive the BLAS budget — without it the budget \
                 keeps a one-cycle lag against the extent (#4111)",
            );

        assert!(
            taa_pos < budget_pos,
            "the BLAS budget recompute must come AFTER recreate_taa_and_presentation: \
             that is the phase which calls frame_upscaler.recreate(..) and so refreshes \
             sdk_memory_bytes() for the new extent. Recomputing before it pairs the new \
             frame_extents with the pre-resize upscaler's footprint (#4111)."
        );

        // And it must not have been left behind in the volumetrics phase, which
        // is where the stale pairing lived.
        let bloom_pos = src
            .find("fn recreate_bloom_and_volumetrics(")
            .expect("the volumetrics phase must still exist");
        let bloom_body_end = src[bloom_pos..]
            .find("\n    /// Re-derive the BLAS residency budget")
            .expect("the budget method must still follow the volumetrics phase");
        // The call syntax, not the bare name: the phase's own comment points at
        // `recompute_blas_budget_for_current_state`, which shares the prefix
        // but never the open paren straight after `budget`.
        assert!(
            !src[bloom_pos..bloom_pos + bloom_body_end].contains("recompute_blas_budget("),
            "the budget recompute must not return to recreate_bloom_and_volumetrics — \
             that phase runs before the upscaler is recreated (#4111)"
        );
    }

    /// Whitespace-collapsed text of the statement that starts at `needle` (given
    /// in collapsed form), up to the first `;` — so a pin does not depend on how
    /// a call is wrapped.
    fn statement_from(src: &str, needle: &str) -> String {
        let squashed = src.split_whitespace().collect::<Vec<_>>().join(" ");
        let start = squashed
            .find(needle)
            .unwrap_or_else(|| panic!("`{needle}` must still exist"));
        let end = squashed[start..].find(';').map_or(squashed.len(), |at| start + at);
        squashed[start..end].to_string()
    }

    /// #6343 — a failed one-time layout walk (`initialize_layouts`, the only
    /// thing that moves these images out of UNDEFINED) must not leave the pass
    /// running: bloom's barriers declare GENERAL, SVGF samples the previous
    /// G-buffer slot as SHADER_READ_ONLY, SVGF/TAA/caustic bind their history
    /// as GENERAL storage, so a pass still UNDEFINED is
    /// VUID-VkImageMemoryBarrier-oldLayout-01197 on every later frame. The
    /// arms that used to `log::warn!` and carry on now fail closed — the
    /// volumetrics policy (#1389) — and an unpublished pass is disposed on the
    /// submit's failure class (#6146). Source-shape only: the failure needs a
    /// one-time-submit fault no unit test can inject.
    #[test]
    fn a_failed_layout_walk_fails_closed_instead_of_warning_and_continuing() {
        use crate::source_scan::{production_text, production_text_or_whole as prod};
        // Not every pass file has a test module to cut; `resize.rs` does.
        let init = prod(crate::vulkan::context::INIT_SOURCES);
        let resize = production_text(include_str!("resize.rs"));
        let taa = prod(include_str!("../taa.rs"));
        let svgf = prod(include_str!("../svgf.rs"));
        let caustic = prod(include_str!("../caustic.rs"));

        for (file, src, banned) in [
            ("init.rs", init, "log::warn!(\"G-buffer layout init failed: {e}\")"),
            ("init.rs", init, "log::warn!(\"Bloom pyramid layout init failed: {e}\")"),
            ("resize.rs", resize, "log::warn!(\"G-buffer post-resize layout init failed: {e}\")"),
            ("resize.rs", resize, "log::warn!(\"Bloom layout re-init after resize failed: {e}\")"),
            ("taa.rs", taa, "log::warn!(\"TAA layout re-init after resize failed: {e}\")"),
            ("svgf.rs", svgf, "log::warn!(\"SVGF layout re-init after resize failed: {e}\")"),
            ("caustic.rs", caustic, "log::warn!(\"Caustic layout re-init after resize failed: {e}\")"),
        ] {
            assert!(
                !src.contains(banned),
                "{file}: `{banned}` — a failed layout walk must fail closed, not warn and keep a \
                 pass whose images are still UNDEFINED (#6343, the #1389 class)"
            );
        }

        // The init arms dispose the unpublished pass and refuse to build.
        let g_buffer = statement_from(init, "if let Some(pass) = gbuffer.take()");
        assert!(g_buffer.contains("release_after_failed_submit(pass, &e,"), "{g_buffer}");
        assert!(
            init.contains("\"G-buffer layout init failed: {e} — every post pass samples the G-buffer\""),
            "the G-buffer init arm must return Err"
        );
        let bloom = statement_from(init, "crate::vulkan::texture::release_after_failed_submit(b, &e,");
        assert!(bloom.contains("b.destroy") || bloom.contains("release_after_failed_submit(b, &e,"));
        assert!(
            init.contains("\"Bloom pyramid layout init failed: {e} — composite"),
            "the bloom init arm must return Err"
        );

        // The resize arms: G-buffer stays owned (teardown idles the device), the
        // unpublished new bloom is disposed on the failure class; both return Err.
        assert!(
            statement_from(resize, "return Err(e).context( \"G-buffer post-resize layout init failed")
                .contains("every post pass samples the G-buffer"),
            "the G-buffer resize arm must return Err"
        );
        let new_bloom =
            statement_from(resize, "crate::vulkan::texture::release_after_failed_submit( new_bloom,");
        assert!(new_bloom.contains("release_after_failed_submit( new_bloom, &e,"), "{new_bloom}");
        assert!(
            resize.contains("initialize recreated bloom layouts"),
            "the bloom resize arm must return Err"
        );

        // The pass-internal resize walks return the error, and the context's
        // resize still propagates it with `?` rather than swallowing it.
        for (file, src, message) in [
            ("taa.rs", taa, "TAA layout re-init after resize failed"),
            ("svgf.rs", svgf, "SVGF layout re-init after resize failed"),
            ("caustic.rs", caustic, "Caustic layout re-init after resize failed"),
        ] {
            let wanted = format!("return Err(e.context(\"{message}\"))");
            assert!(src.contains(&wanted), "{file}: the layout walk must `{wanted}`");
        }
        for caller in ["svgf.recreate_on_resize(", "caustic.recreate_on_resize(", "taa.recreate_on_resize("] {
            // `statement_from` stops at the first `;`, which is the `)?` that ends the call.
            let call = statement_from(resize, caller);
            assert!(
                call.ends_with(")?"),
                "resize.rs must propagate `{caller}` with `?`, or the layout error is swallowed again: {call}"
            );
        }
    }

    /// #8124 — the SSAO `initialize_ao_images` failure arm must retire the
    /// pipeline (leaking if the submit may be in flight, per #4891) and bind
    /// the white AO placeholder, exactly like the `SsaoPipeline::new` failure
    /// arm. Source-scan only: the failure needs a one-time-submit fault no unit
    /// test can inject.
    #[test]
    fn ssao_init_failure_retires_pipeline_and_binds_placeholder() {
        let resize = production_src();
        let init = crate::vulkan::context::INIT_SOURCES;

        // The init_stages.rs arm must route the failure through
        // release_after_failed_submit and bind the placeholder.
        let init_ssao_pos = init
            .find("Ok(s) => {")
            .expect("the Ok(s) arm must still exist");
        let init_ao_fail = &init[init_ssao_pos..];
        assert!(
            init_ao_fail.contains("crate::vulkan::texture::release_after_failed_submit(s, &e,"),
            "init_stages.rs SSAO initialize_ao_images failure must route through release_after_failed_submit"
        );
        assert!(
            init_ao_fail.contains("s.destroy(device, gpu_allocator);"),
            "init_stages.rs SSAO initialize_ao_images failure must destroy the pipeline"
        );
        assert!(
            init.contains("\"SSAO AO image init failed: {e}\""),
            "init_stages.rs SSAO initialize_ao_images failure must still log a warning"
        );
        assert!(
            init.contains("return None;"),
            "init_stages.rs SSAO initialize_ao_images failure must return None"
        );

        // The resize.rs arm must route the failure through
        // release_after_failed_submit and bind the placeholder.
        let resize_ssao_pos = resize
            .find("Ok(new_ssao) => {")
            .expect("the Ok(new_ssao) arm must still exist");
        let resize_ao_fail = &resize[resize_ssao_pos..];
        assert!(
            resize_ao_fail.contains("crate::vulkan::texture::release_after_failed_submit(new_ssao, &e,"),
            "resize.rs SSAO initialize_ao_images failure must route through release_after_failed_submit"
        );
        assert!(
            resize_ao_fail.contains("s.destroy(&self.device, allocator);"),
            "resize.rs SSAO initialize_ao_images failure must destroy the pipeline"
        );
        assert!(
            resize.contains("return Ok(());"),
            "resize.rs SSAO initialize_ao_images failure must return Ok(())"
        );
        assert!(
            resize.contains("self.post.ssao = None;"),
            "resize.rs SSAO initialize_ao_images failure must leave ssao as None"
        );
    }
}
