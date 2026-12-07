//! `VulkanContext` teardown — split out of `mod.rs` (#1749 / TD1-004),
//! the mirror image of `init.rs`. Contents moved verbatim: the
//! allocator-owned-resource destroy helper (already split out of the
//! destructor under #2406 / TD1-003) plus the destructor `impl` itself.
//! Destruction order inside is load-bearing and unchanged.

use super::*;

/// Teardown helper split out of `Drop` (#2406 / TD1-003).
impl VulkanContext {
    /// Destroy every subsystem whose resources are owned by the GPU
    /// allocator.
    ///
    /// **Not reverse-creation order** (corrected 2026-08-30,
    /// CONC-D6-2026-08-30-02) — an earlier revision of this doc claimed it
    /// was; the sequence actually starts with `texture_registry`, the
    /// *first*-created subsystem. After the `device_wait_idle` this
    /// function's contract requires, Vulkan imposes no cross-subsystem
    /// destroy ordering (a descriptor set may name a destroyed image view
    /// as long as it is never used again, and every parent/child pair is
    /// contained inside one subsystem's own `destroy`) — only three
    /// orderings below are load-bearing, each commented at its own site:
    /// `skin_slots` before `skin_compute`; `frame_upscaler::destroy_allocations`
    /// after `destroy_device_objects`; and `exposure` before the
    /// `Arc::try_unwrap`. The 1×1 placeholders are **not** a fourth: they
    /// are allocator-backed, so they must be destroyed before
    /// `self.allocator.take()`, but their position relative to the passes
    /// whose descriptors name them is unconstrained once `device_wait_idle`
    /// has run (#4188 — the earlier version of this list asserted a
    /// "placeholders after the passes" ordering the code visibly does not
    /// implement; a documented ordering the code violates discredits the
    /// three entries that are real). **Do not "restore" reverse-creation
    /// order** — that would reshuffle the three local constraints, and
    /// moving `skin_compute`'s pipeline/pool destroy ahead of its per-slot
    /// `free_descriptor_sets` is a real
    /// `VUID-vkFreeDescriptorSets-descriptorPool-parameter` violation.
    ///
    /// Extracted verbatim from `Drop` as one contiguous block — the densest
    /// branch cluster in the teardown (~25 `Option` arms, each paired with
    /// the subsystem's own `destroy`). The ordering inside is load-bearing
    /// and unchanged: this is a *move*, not a reorganisation. A flat,
    /// explicitly-ordered destroy sequence is the correct shape for Vulkan
    /// teardown, so no attempt is made to abstract the steps further — the
    /// rest of `Drop` still reads in order at the call site.
    ///
    /// # Safety
    /// Caller must have waited for the device to go idle (`Drop` does so as
    /// its first action) so no in-flight command buffer still references any
    /// of these objects, and `alloc` must be the allocator these resources
    /// were allocated from.
    unsafe fn destroy_allocator_owned_resources(&mut self, alloc: &SharedAllocator) {
        // SAFETY: this is the whole body of the `unsafe fn`; each operation in it is
        // covered by the caller contract documented on the function.
        unsafe {
            self.texture_registry.destroy(&self.device, alloc);
            self.scene_buffers.destroy(&self.device, alloc);
            // EX-05 / #2736 — the image-health counter buffers. `GpuBuffer::Drop`
            // is a safety net only; the canonical path destroys explicitly here so
            // the allocation is returned while the allocator is still live.
            // SAFETY: device idle by this fn's contract, and `alloc` is the
            // allocator these buffers were created from.
            for mut buffer in self.diag.image_health_buffers.drain(..) {
                buffer.destroy(&self.device, alloc);
            }
            // M29 — destroy SkinSlots BEFORE the SkinComputePipeline
            // because slots own descriptor sets allocated from the
            // pipeline's descriptor pool. Pool destruction implicitly
            // frees the sets but the FREE_DESCRIPTOR_SET flag means
            // we should explicitly free them through the pipeline
            // first to keep the validation layer quiet. The ordering
            // also matches the static `accel_manager` teardown
            // pattern (skinned_blas before pipeline scratch buffers).
            //
            // #3657 — the *drain* is unconditional; only the descriptor-set
            // free is gated on the pipeline, because only that half needs it.
            // This is the same shape #3374 un-nested for `morph_slots` below,
            // and here the consequence of skipping was worse than a plain leak:
            // each `SkinSlot::output_buffer` holds its own
            // `Arc<Mutex<Allocator>>` clone, so leaving the slots in place
            // released those clones only in the natural `Drop` pass that runs
            // *after* the `Arc::try_unwrap` at the end of this destructor has
            // already given up — taking the #665 leak-guard branch that
            // deliberately leaks the device, surface, instance and debug
            // messenger. Not reachable at HEAD (`skin_compute` is assigned once
            // and every `skin_slots.insert` sits inside a `skin_compute` guard);
            // pinned by `skin_slot_drain_is_not_nested_under_skin_compute_tests`
            // so a device-lost recovery or RT-optional path cannot reintroduce it.
            for (_eid, mut slot) in std::mem::take(&mut self.skin.slots) {
                if let Some(ref skin) = self.skin.compute {
                    skin.destroy_slot(&self.device, alloc, slot);
                } else {
                    slot.destroy(&self.device, alloc);
                }
            }
            // #3231 — MorphSlot owns its private weight buffer and an Arc to a
            // mesh-shared delta. Destroying every slot destroys the delta with the
            // last one, even though the weak cache still indexes it (#4838); the
            // cache is only an index and is cleared after its owners are gone.
            for (_eid, slot) in std::mem::take(&mut self.skin.morph_slots) {
                slot.destroy(&self.device, alloc);
            }
            self.skin.morph_delta_cache.clear();
            if let Some(ref mut accel) = self.accel_manager {
                // Pre-drain per-skinned-entity BLAS via the
                // `pending_destroy_blas` queue so the
                // `MAX_FRAMES_IN_FLIGHT` countdown lets any in-flight
                // refit settle before destruction. Post-#1138 /
                // CONC-D3-NEW-01 `manager.destroy()` also drains
                // `skinned_blas` directly, so this pre-drain is now
                // an optimization (countdown-aware destruction)
                // rather than a correctness requirement — the
                // `device_wait_idle` above already covers any
                // in-flight reference.
                for eid in accel.skinned_blas_entities() {
                    accel.drop_skinned_blas(eid);
                }
                // `destroy()` calls `drain_pending_destroys`
                // internally (#732) so we do NOT need a separate
                // `tick_deferred_destroy` here even though
                // `draw_frame` won't run another tick after
                // shutdown. REN-D7-NEW-05 (audit 2026-05-09)
                // flagged the missing tick; the structural fix
                // already landed via #732's factor-out of the
                // drain into `destroy()`.
                accel.destroy(&self.device, alloc);
            }
            if let Some(ref mut cc) = self.cluster_cull {
                cc.destroy(&self.device, alloc);
            }
            // Radiance cache pipeline (RCG PRD scaffold revision).
            self.radiance_cache.destroy(&self.device, alloc);
            // #4054 / #4055 — the ground-cover scatter + draw pipelines and
            // their buffers (chunk/cell/species per frame slot, plus the shared
            // blade / indirect / counter allocations).
            if let Some(ref mut gc) = self.exterior.groundcover {
                // SAFETY: same contract as every sibling here — `device_wait_idle`
                // ran at the top of `Drop`.
                gc.destroy(&self.device, alloc);
            }
            // #4413 — the authored-model tier: pipeline, per-slot uploads and the
            // shared placement slab / counters / indirect draws.
            if let Some(ref mut tier) = self.exterior.groundcover_models {
                // SAFETY: `device_wait_idle` ran at the top of `Drop`.
                tier.destroy(&self.device, alloc);
            }
            // #7152 — the terrain patch pass (pipeline, sets, readback buffers).
            // Its reserved meshes live in `mesh_registry`, torn down with it.
            if let Some(ref mut patches) = self.exterior.terrain_patch {
                // SAFETY: `device_wait_idle` ran at the top of `Drop`.
                patches.destroy(&self.device, alloc);
            }
            // #4052 — the §11.1 sampling bench. Allocator-owned (three array
            // images, a raster target and its per-frame record buffers), so it
            // belongs in this block rather than the allocator-independent one.
            if let Some(ref mut bench) = self.exterior.groundcover_bench {
                // SAFETY: same contract as every sibling here — `device_wait_idle`
                // ran at the top of `Drop`, so nothing in flight references the
                // bench's pipelines, sets, images or buffers.
                bench.destroy(&self.device, alloc);
            }
            if let Some(ref mut sc) = self.skin.compute {
                sc.destroy(&self.device);
            }
            // NOTE: `skin_palette` + `gpu_timers` teardown was
            // hoisted to the allocator-independent block near the top
            // of Drop (#1483) — they need no allocator and must run on
            // the allocator-`None` path too. `skin_compute` above
            // stays here: its descriptor pool must outlive the
            // allocator-dependent per-slot teardown earlier in this
            // guard.
            if let Some(ref mut sky_cube) = self.post.sky_cube {
                sky_cube.destroy(&self.device, alloc);
            }
            if let Some(ref mut ssao) = self.post.ssao {
                ssao.destroy(&self.device, alloc);
            }
            // #2141 / #2142 — the 1×1 placeholders. Both are
            // allocator-backed, so they must be destroyed before the
            // `self.allocator.take()` + `Arc::try_unwrap` below. Their
            // position relative to the passes whose descriptors name them
            // is unconstrained: the device_wait_idle at the top of Drop
            // guarantees nothing is in flight, and Vulkan imposes no
            // cross-subsystem ordering past that point (#4188 — this is
            // why the header does not list the placeholders as a
            // load-bearing ordering).
            // SAFETY (both `destroy` calls): `device_wait_idle` ran at
            // the top of Drop, so no in-flight command buffer still
            // references these handles.
            if let Some(ref mut p) = self.placeholder_ao {
                p.destroy(&self.device, alloc);
            }
            if let Some(ref mut p) = self.placeholder_caustic_sink {
                p.destroy(&self.device, alloc);
            }
            // The exposure meter is destroyed BEFORE the exposure resource it
            // writes each frame (reverse of construction order). Allocator-backed
            // UBOs, so it must precede the `Arc::try_unwrap` below as well.
            if let Some(ref mut meter) = self.post.exposure_meter {
                // SAFETY: `device_wait_idle` ran at the top of Drop; no in-flight
                // command buffer references the meter's handles.
                meter.destroy(&self.device, alloc);
            }
            // The exposure resource owns its own device + allocator (an
            // `Arc` clone of the shared allocator), so it self-frees via
            // stored handles rather than the `alloc` local. It MUST be
            // destroyed here — before the `self.allocator.take()` +
            // `Arc::try_unwrap` below — or its lingering allocator clone
            // trips the outstanding-reference leak guard (#665). `destroy`
            // is idempotent, so the field's own `Drop` later is a no-op.
            self.post.exposure.destroy();
            // The output views must be retired after presentation
            // descriptors and before composed-scene inputs. The SDK
            // context half already ran in the allocator-independent block
            // above (#2158) — do not move it back down here.
            if let Some(ref mut upscaler) = self.post.frame_upscaler {
                upscaler.destroy_allocations(&self.device, alloc);
            }
            if let Some(ref mut composite) = self.post.composite {
                composite.destroy(&self.device, alloc);
            }
            // SKYAL cloud density volumes — after BOTH pipelines that bind their
            // views: `sky_cube` (destroyed above) and `composite` (just here).
            // Allocator-backed, so before the `Arc::try_unwrap` below too.
            self.post.cloud_noise.destroy(&self.device, alloc);
            if let Some(ref mut caustic) = self.post.caustic {
                caustic.destroy(&self.device, alloc);
            }
            if let Some(ref mut vol) = self.post.volumetrics {
                vol.destroy(&self.device, alloc);
            }
            if let Some(ref mut b) = self.post.bloom {
                b.destroy(&self.device, alloc);
            }
            // `self.water` teardown is hoisted above because WaterPipeline owns
            // the SharedAllocator clone needed to free its parameter SSBOs. Its
            // destroy must stay before the Arc::try_unwrap below; the per-FIF
            // accumulator images still use the context allocator here (#3140).
            if let Some(ref mut wca) = self.post.water_caustic_accum {
                // SAFETY: parent Drop runs after `device_wait_idle`
                // earlier in the teardown sequence; no in-flight
                // command buffer references the per-FIF accumulator
                // images. #1255 / Phase C of #1210.
                wca.destroy(&self.device, alloc);
            }
            if let Some(ref mut svgf) = self.post.svgf {
                svgf.destroy(&self.device, alloc);
            }
            // Reads the reservoir buffers, so it goes before them.
            if let Some(ref mut shadow_filter) = self.post.shadow_filter {
                shadow_filter.destroy(&self.device, alloc);
            }
            // SAFETY: Drop runs after device_wait_idle; no in-flight
            // command references the reservoir buffers. (Already inside an
            // `unsafe` block, so no inner `unsafe` wrap needed.)
            self.reservoir_buffers.destroy(&self.device, alloc);
            if let Some(ref mut taa) = self.post.taa {
                taa.destroy(&self.device, alloc);
            }
            if let Some(ref mut gbuffer) = self.post.gbuffer {
                gbuffer.destroy(&self.device, alloc);
            }
        }
    }
}

impl Drop for VulkanContext {
    fn drop(&mut self) {
        // SAFETY: device_wait_idle ensures all GPU work is complete before
        // destroying resources. Destruction does NOT follow reverse-creation
        // order (see `destroy_allocator_owned_resources`'s doc, corrected
        // 2026-08-30) — Vulkan imposes no cross-subsystem ordering once the
        // device is idle; only three local orderings (documented at their
        // own sites) are load-bearing.
        unsafe {
            let _ = self.device.device_wait_idle();

            // Egui pass destroys its render pass + framebuffers
            // here; its `Renderer` field's own Drop tears down the
            // pipeline + descriptor pool + per-frame buffer pools
            // when the `Option<EguiPass>` itself drops below.
            if let Some(mut pass) = self.overlay.egui_pass.take() {
                pass.destroy(&self.device);
            }
            // egui 0.36 debug-asserts that a dropped `TexturesDelta` was
            // drained. An output submitted after the last drawn frame (a
            // skipped frame before exit) is never rendered: discard its
            // uploads on purpose rather than tripping the assert.
            if let Some((_, output)) = self.overlay.egui_pending_output.take() {
                output.drop_without_applying_deltas();
            }
            if let Some(mut presentation) = self.post.presentation.take() {
                presentation.destroy(&self.device);
            }

            // ── Allocator-independent teardown (#1483 / REN-D23-NEW-02
            // + sibling scan) ─────────────────────────────────────────
            // These subsystems own only device-level handles (query
            // pools, compute/graphics pipelines, descriptor pools +
            // layouts) — no gpu-allocator memory. They were previously
            // nested inside the `Some(allocator)` guard further down, so
            // on an allocator-`None` Drop path (#1426 early-return, or
            // any future allocator-taken-early path — **hypothetical at
            // HEAD**: `VulkanContext::allocator` is never set to `None`
            // except this function's own final `take()`, verified
            // 2026-08-30) their handles would leak and the validation
            // layer would flag "destroyed device with live objects".
            // Hoisting them here is still worth keeping as
            // defence-in-depth — alongside
            // `egui_pass.destroy()` above — runs them on EVERY Drop path,
            // and still before the `VkDevice` is destroyed at the bottom.
            // The pipelines reference `self.swapchain.render_pass`, destroyed far
            // below, so pipeline-before-render-pass ordering is preserved.
            //
            // NOTE: `skin_compute`'s pipeline destroy is deliberately NOT
            // hoisted — it must run AFTER the allocator-dependent per-slot
            // teardown (slots own descriptor sets from its pool; see the
            // ordering comment in the guard below), so it stays inside the
            // guard where that ordering holds.
            if let Some(ref mut timers) = self.gpu_timers {
                // INVARIANT (REG-06 / #1638, #1483): this query-pool destroy
                // lives in the allocator-INDEPENDENT block (above), NOT inside
                // the `Some(allocator)` guard below — query pools own no
                // gpu-allocator memory, so they must be torn down on the
                // allocator-`None` Drop path too or they leak. Do not move it
                // back under the allocator guard.
                // #1194 — per-pass GPU timer query pools. Queue idle is
                // guaranteed by the `device_wait_idle()` at the top.
                timers.destroy(&self.device);
            }
            if let Some(ref mut sp) = self.skin.palette {
                // M29.5 — palette compute pipeline. No per-slot
                // allocations to drain (single dispatch per frame, not
                // per-skinned-entity), so destroy is unconditional.
                sp.destroy(&self.device);
            }
            if let Some(ref mut w) = self.water {
                w.destroy(&self.device);
            }
            // #2158 — the FSR SDK context is allocator-independent: it owns
            // SDK-side pipelines, descriptor pools, and `VkDeviceMemory`
            // allocated outside gpu-allocator's view. Left inside the
            // `Some(allocator)` guard below it would be skipped entirely on an
            // allocator-`None` Drop path (hypothetical at HEAD — see #1483's
            // note above), dropping (or never dropping) SDK
            // objects relative to `vkDestroyDevice` — exactly the #1483 failure
            // mode this hoist defends against. Its per-FIF output images DO need the allocator and stay in
            // the guard, run after this so the context has already let go of
            // them. Ordered after `presentation.destroy()` above, which is what
            // the guard-side comment required.
            if let Some(ref mut upscaler) = self.post.frame_upscaler {
                upscaler.destroy_device_objects();
            }

            self.destroy_screenshot_staging();
            self.destroy_depth_capture_staging();
            self.destroy_linear_capture_staging();

            self.frame_sync.destroy(&self.device);
            // Destroy persistent transfer fence (#302). device_wait_idle
            // above ensures it's not signaled in-flight.
            {
                // #5209 — #4599's poison policy, one lock further out: the
                // transfer-fence mutex is held across reset/submit/wait in
                // `with_one_time_commands_inner`, so a panic inside that
                // window poisons it. `expect`ing here would skip
                // `save_pipeline_cache`, `destroy_device` and
                // `destroy_instance`. Poison only means a one-time
                // submission panicked mid-window; the fence handle itself
                // is still valid (and idle, per the wait above).
                let fence = *super::super::allocator::lock_recovering(&self.transfer_fence);
                self.device.destroy_fence(fence, None);
            }
            self.device.destroy_command_pool(self.transfer_pool, None);
            self.device
                .free_command_buffers(self.command_pool, &self.command_buffers);
            self.device.destroy_command_pool(self.command_pool, None);
            destroy_main_framebuffers(&self.device, &mut self.swapchain.framebuffers);
            // Destroy texture registry, scene buffers, and acceleration structures.
            // Allocator-owned subsystems (#2406) — NOT reverse-creation order,
            // see `destroy_allocator_owned_resources`'s doc.
            // `alloc` is cloned rather than borrowed out of `self` so the
            // helper can take `&mut self`; `SharedAllocator` is an `Arc`,
            // so this is a refcount bump, not a copy of the allocator.
            if let Some(alloc) = self.allocator.clone() {
                self.destroy_allocator_owned_resources(&alloc);
            }

            // Destroy depth resources before the allocator.
            // Helper enforces order: view → image → free allocation. The
            // image must be destroyed while its bound memory is still
            // valid (Vulkan spec VUID-vkFreeMemory-memory-00677). Same
            // helper used by recreate_swapchain — see #33 / R-10.
            if let Some(ref allocator) = self.allocator {
                destroy_depth_resources(
                    &self.device,
                    allocator,
                    &mut self.swapchain.depth_image_view,
                    &mut self.swapchain.depth_image,
                    &mut self.swapchain.depth_allocation,
                );
                // Soft-particle depth-history image + its sampler.
                self.device
                    .destroy_sampler(self.swapchain.depth_history_sampler, None);
                self.swapchain.depth_history_sampler = vk::Sampler::null();
                destroy_depth_resources(
                    &self.device,
                    allocator,
                    &mut self.swapchain.depth_history_view,
                    &mut self.swapchain.depth_history_image,
                    &mut self.swapchain.depth_history_allocation,
                );
            }

            // `destroy_render_pass_pipelines` destroys `self.pipeline`
            // (the opaque raster path), the wireframe variant, and every
            // entry in `blend_pipeline_cache`. They all share the single
            // `self.pipeline_layout` destroyed immediately below, so one
            // layout destroy covers every pipeline. Pre-fix the sharing was
            // load-bearing but undocumented; a future pipeline variant with
            // its own layout needs a matching second
            // `destroy_pipeline_layout` call here. See REN-D7-NEW-01 (audit
            // 2026-05-09).
            //
            // The UI overlay pipeline shares that same layout but is owned by
            // `PresentationPipeline` since #3426, and is destroyed with it
            // far above (`presentation.destroy()`) — i.e. still before this
            // layout destroy, which is the ordering that matters.
            destroy_render_pass_pipelines(
                &self.device,
                &mut self.pipeline,
                &mut self.pipeline_early,
                &mut self.pipeline_wireframe,
                &mut self.blend_pipeline_cache,
            );
            self.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            // Meshes after pipelines: pipelines consume meshes at draw time,
            // so meshes should outlive the pipelines that reference them.
            if let Some(ref alloc) = self.allocator {
                self.mesh_registry.destroy_all(&self.device, alloc);
            }
            // Save pipeline cache to disk while every subsystem's
            // pipeline-create activity is fresh in the cache. The
            // cache survives all the subsystem destroys above (the
            // file payload is the cache *contents*, not a handle to
            // the device-side blob), so saving here vs earlier in
            // the teardown is structurally equivalent. The previous
            // ordering (save then destroy) is preserved — the
            // REN-D7-NEW-02 concern was that subsystem destroy
            // panicking would lose the save; the actual `destroy_*`
            // calls here can't panic (every fallible op is masked
            // by the surrounding `unsafe` block) so the ordering is
            // also safe under abnormal teardown. Documented for the
            // next reader. See audit 2026-05-09.
            save_pipeline_cache(&self.device, self.pipeline_cache);
            self.device
                .destroy_pipeline_cache(self.pipeline_cache, None);
            self.device
                .destroy_render_pass(self.swapchain.render_pass, None);
            self.swapchain.state.destroy(&self.device);
            // Drop the allocator before destroying the device.
            // take() extracts from Option, then try_unwrap gets the inner
            // Mutex if we hold the last Arc, then into_inner gives us the
            // Allocator which we drop — running its cleanup while the device
            // is still alive.
            if let Some(alloc_arc) = self.allocator.take() {
                match std::sync::Arc::try_unwrap(alloc_arc) {
                    // #4599 — a poisoned allocator is recovered, not
                    // `expect`ed: this is the last step before
                    // `destroy_device`/`destroy_instance`, and a panic here
                    // would skip both (plus the leak-the-handles fallback
                    // below on the Err arm would never run). Poison only
                    // means another thread panicked mid-allocation; the
                    // Allocator's own cleanup remains sound to run.
                    Ok(mutex) => {
                        drop(super::super::allocator::into_inner_recovering(mutex))
                    }
                    Err(arc) => {
                        // #665 / LIFE-L1 — the strong-count clones live
                        // inside `GpuBuffer` / `Texture` / `StagingPool`
                        // fields that haven't naturally dropped yet.
                        // Pre-fix the code logged a warning, hit
                        // `debug_assert!(false, …)` (silent in release
                        // builds), and FELL THROUGH to
                        // `device.destroy_device` below. The natural-
                        // Drop pass that runs once this method returns
                        // would then release those Arc clones; when the
                        // last one drops, the inner `Allocator` runs
                        // its destructor, which calls `vkFreeMemory`
                        // on whatever sub-allocations are still tracked
                        // — against a destroyed `VkDevice`. Driver-
                        // level use-after-free.
                        //
                        // Safer in release: leak the device + surface +
                        // instance + debug messenger handles entirely.
                        // The natural-Drop pass below now happens with
                        // a still-valid device, the late `vkFreeMemory`
                        // calls succeed against alive memory, and the
                        // OS reaps the leaked Vulkan handles at process
                        // exit. Debug builds still hit the assertion
                        // so the leak source is investigatable in CI.
                        log::error!(
                            "GPU allocator has {} outstanding references — \
                             leaking allocator + device + surface + instance to avoid \
                             use-after-free on driver-side `vkFreeMemory` of late \
                             natural-Drop allocations. Process must terminate to reclaim.",
                            std::sync::Arc::strong_count(&arc),
                        );
                        debug_assert!(false, "GPU allocator leaked: outstanding Arc references");
                        return;
                    }
                }
            }
            self.device.destroy_device(None);
            self.surface_loader.destroy_surface(self.surface, None);
            if let Some((ref utils, messenger)) = self.debug_messenger {
                utils.destroy_debug_utils_messenger(messenger, None);
            }
            self.instance.destroy_instance(None);
        }
        log::info!("Vulkan context destroyed cleanly");
    }
}

/// #3657 — source-shape pin for the `skin_slots` drain, mirroring the #3374
/// pin `skinned_blas_refit.rs` added for the `morph_slots` half.
///
/// The property is a *nesting* property, and nesting is not observable at
/// runtime without a live device configured with no skin-compute pipeline —
/// which is precisely the configuration that does not exist yet and which the
/// gap is defence against. Source position is what is checkable without a GPU.
#[cfg(test)]
mod skin_slot_drain_is_not_nested_under_skin_compute_tests {
    /// #7364 — the terrain-patch pass and its patch BLAS set own raw handles (pipeline, descriptor pool, AS)
    /// that no `Drop` frees, and `GpuBuffer` fields that keep an allocator `Arc` alive. Both teardown calls
    /// must stay, the pass's before the `Arc::try_unwrap`, and the BLAS set's inside the acceleration
    /// manager's own `destroy` (which runs ahead of the allocator-owned block). A refactor that drops
    /// either leaks the handles and trips the outstanding-references path at the end of `Drop`.
    #[test]
    fn the_terrain_patch_pass_and_blas_set_are_destroyed_before_the_allocator_goes() {
        let teardown = crate::source_scan::production_text(include_str!("teardown.rs"));
        let patches = teardown
            .find("if let Some(ref mut patches) = self.exterior.terrain_patch {")
            .expect("the terrain patch pass must be torn down (#7364)");
        let call = teardown[patches..]
            .find("patches.destroy(&self.device, alloc);")
            .map(|off| patches + off)
            .expect("the patch pass must be destroyed inside its `if let` (#7364)");
        let take = teardown
            .find("if let Some(alloc_arc) = self.allocator.take()")
            .expect("the allocator is taken at the end of Drop");
        assert!(call < take, "the patch pass must be destroyed before the allocator is taken (#7364)");

        let accel = crate::source_scan::production_text(include_str!("../acceleration/mod.rs"));
        let (_, destroy) = accel.split_once("pub unsafe fn destroy(").expect("AccelerationManager::destroy");
        assert!(
            destroy.contains("self.destroy_terrain_patch_blas(device, allocator);"),
            "AccelerationManager::destroy must free the patch BLAS set (#7364)"
        );
        let patch_src = crate::source_scan::production_text(include_str!("../acceleration/blas_terrain_patch.rs"));
        let (_, body) = patch_src
            .split_once("unsafe fn destroy_terrain_patch_blas(")
            .expect("destroy_terrain_patch_blas must exist");
        assert!(
            body.contains("destroy_acceleration_structure(") && body.contains("scratch.take()"),
            "the set destroys each entry's AS and its scratch buffer (#7364)"
        );
    }

    /// The drain must be a bare `for` over `std::mem::take(&mut
    /// self.skin.slots)`, not a loop inside `if let Some(ref skin) =
    /// self.skin.compute`.
    ///
    /// `SkinSlot::destroy` needs only the device and the allocator; only the
    /// `free_descriptor_sets` half needs the pipeline, and pool destruction
    /// frees those sets implicitly anyway. If the drain is ever re-nested, a
    /// `skin_compute == None` shutdown leaks every live skinned output buffer
    /// *and* the `Arc<Mutex<Allocator>>` clone each one holds — which trips
    /// the #665 outstanding-references guard and leaks the `VkDevice`,
    /// `VkSurfaceKHR`, `VkInstance` and debug messenger along with it.
    #[test]
    fn skin_slot_drain_sits_outside_the_skin_compute_guard() {
        let src = crate::source_scan::production_text(include_str!("teardown.rs"));

        let drain_pos = src
            .find("for (_eid, mut slot) in std::mem::take(&mut self.skin.slots)")
            .expect(
                "the skin_slots drain must be an unconditional `for` over the take — \
                 re-nesting it under `if let Some(ref skin) = self.skin.compute` leaks \
                 every output buffer and its allocator Arc clone on any configuration \
                 where the pipeline is None (#3657, the #3374 shape for the skin half)",
            );
        // The pipeline is still consulted, but only for the descriptor-set
        // free, and only from *inside* the loop body.
        let guarded_free_pos = src[drain_pos..]
            .find("if let Some(ref skin) = self.skin.compute {")
            .map(|off| drain_pos + off)
            .expect("the descriptor-set free must still be gated on the pipeline");
        let fallback_pos = src[drain_pos..]
            .find("slot.destroy(&self.device, alloc);")
            .map(|off| drain_pos + off)
            .expect(
                "the pipeline-free path must still destroy the slot's own buffer via \
                 SkinSlot::destroy",
            );
        assert!(
            drain_pos < guarded_free_pos && guarded_free_pos < fallback_pos,
            "the skin_compute guard must sit INSIDE the drain loop (drain → guarded \
             free → pipeline-less fallback), not around it"
        );

        // The load-bearing local ordering #3657's DROP check calls out: slots
        // must still drain before the pipeline's own pool destroy, or the
        // free_descriptor_sets above is a
        // VUID-vkFreeDescriptorSets-descriptorPool-parameter violation.
        let pipeline_destroy_pos = src
            .find("if let Some(ref mut sc) = self.skin.compute {\n                sc.destroy(&self.device);")
            .expect("the SkinComputePipeline destroy must exist");
        assert!(
            drain_pos < pipeline_destroy_pos,
            "skin_slots must drain BEFORE SkinComputePipeline::destroy tears down the \
             descriptor pool those sets were allocated from (M29 / \
             VUID-vkFreeDescriptorSets-descriptorPool-parameter)"
        );
    }
}

/// #4527 — the two doc sites naming the count of load-bearing local
/// teardown orderings must stay in agreement. #4188 demoted the 1×1
/// placeholder ordering in `destroy_allocator_owned_resources`'s doc but
/// missed Drop's own SAFETY comment, which kept claiming the stale count
/// across revisions — exactly the drift that leads a future teardown
/// edit to trust the wrong site.
#[cfg(test)]
mod ordering_count_doc_sites_agree_tests {
    /// Both sites are scanned from one flattened copy of this file with
    /// runtime-composed needles (same technique as the sync.rs source
    /// scans): a literal needle here would match its own source and stay
    /// green after the production comments drifted. The count lives in a
    /// single const so adding or removing a load-bearing ordering fails
    /// both needles until it is re-derived against the sites.
    const COUNT: &str = "three";

    #[test]
    fn both_ordering_count_sites_name_the_same_count() {
        let flat = include_str!("teardown.rs")
            .replace("///", " ")
            .replace("//", " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");

        let helper_doc = "only ".to_string() + COUNT + " orderings below are load-bearing";
        let drop_safety = "only ".to_string() + COUNT + " local orderings";
        assert!(
            flat.contains(&helper_doc),
            "the helper doc must still state the load-bearing-ordering \
             count; if the list changed, re-derive it and update every \
             site that names it (#4188, #4527)"
        );
        assert!(
            flat.contains(&drop_safety),
            "Drop's own SAFETY comment must state the same \
             load-bearing-ordering count as the helper doc — #4188 \
             corrected one site and missed this one, and a teardown edit \
             trusting the stale count is the exact failure this pins \
             (#4527)"
        );
    }
}
