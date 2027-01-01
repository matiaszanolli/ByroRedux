//! The `fill_*` telemetry accessors — read-only projections of context
//! state into the debug-UI / ECS stats structs.
//!
//! #4217 — five methods, ~390 lines, none of which touch init, draw, resize
//! or teardown: they answer "what did the renderer just do", which is not a
//! lifecycle phase, so they had no home in the existing split. Moving them
//! also reunited the scratch-telemetry maintenance rule with
//! `fill_scratch_telemetry`; in `mod.rs` that doc block had drifted onto
//! `fill_upscaler_telemetry`, so the rule appeared to govern the wrong
//! function.

use super::super::scene_buffer;
use super::frame_params;
use super::{VulkanContext, SKIN_MAX_SLOTS};
use ash::vk;
use std::time::{Duration, Instant};

impl VulkanContext {
    /// Sample live Vulkan heap usage/budget twice per second. These
    /// physical-device property reads are host-side and do not synchronize a
    /// GPU queue; unsupported drivers simply leave the reading unavailable.
    pub fn sample_live_memory_budget(&mut self) -> Option<(u64, u64)> {
        if !self.device_caps.memory_budget_supported
            || self.last_live_memory_sample.elapsed() < Duration::from_millis(500)
        {
            return None;
        }
        self.last_live_memory_sample = Instant::now();
        self.live_memory_budget()
    }

    /// Unthrottled DEVICE_LOCAL `(usage, budget)` — for a decision that must
    /// see the headroom as it is now (the geometry rebuild's duplication
    /// gate, `MeshRegistry::rebuild_geometry_ssbo`), not the last half-second
    /// telemetry sample. `None` when the driver lacks `VK_EXT_memory_budget`.
    pub fn live_memory_budget(&self) -> Option<(u64, u64)> {
        super::super::allocator::query_live_memory_budget(
            &self.instance,
            self.physical_device,
            self.device_caps.memory_budget_supported,
        )
    }

    /// M39 — refresh the world-visible texture residency telemetry that
    /// `tex.residency` prints (TXS-TEL-001).
    pub fn fill_texture_residency_telemetry(
        &mut self,
        telemetry: &mut byroredux_core::ecs::TextureResidencyTelemetry,
    ) {
        self.texture_registry.fill_residency_telemetry(telemetry);
    }

    /// M39 TXS-BUD-001 — derive the texture pool budget (design §7.1) and
    /// hand it to the registry. Re-runs twice a second, or at once when
    /// `override_mib` (`render.texture_budget_mib`, 0 = derive) changes. The
    /// first derivation, and any change of source, is logged with its terms.
    fn refresh_texture_budget(&mut self, override_mib: u64) {
        if !self.texture_registry.texture_budget_due(override_mib) {
            return;
        }
        let live = self.live_memory_budget();
        let capacity_bytes = live.map_or_else(
            || {
                super::super::device::smallest_device_local_heap_bytes(
                    &self.instance,
                    self.physical_device,
                )
            },
            |(_, budget)| budget,
        );
        let in_use_bytes = match (live, self.allocator.as_ref()) {
            (Some((usage, _)), _) => usage,
            (None, Some(allocator)) => allocator
                .lock()
                .map_or(0, |a| a.generate_report().total_allocated_bytes),
            (None, None) => 0,
        };
        let blas_headroom_bytes = self.accel_manager.as_ref().map_or(0, |accel| {
            accel
                .blas_budget_bytes()
                .saturating_sub(accel.static_blas_bytes())
        });
        let budget = crate::texture_registry::derive_budget(&crate::texture_registry::BudgetInputs {
            capacity_bytes,
            capacity_is_live: live.is_some(),
            in_use_bytes,
            texture_bytes: self.texture_registry.texture_image_bytes(),
            blas_headroom_bytes,
            override_bytes: override_mib << 20,
        });
        let previous = self.texture_registry.texture_budget();
        if previous.is_none_or(|p| p.source != budget.source) {
            log::info!(
                "Texture budget {} MiB ({}): capacity {} MiB x {}/1000 less {} MiB held by \
                 everything that is not a texture",
                budget.bytes >> 20,
                budget.source.label(),
                budget.capacity_bytes >> 20,
                crate::texture_registry::BUDGET_FRACTION_PERMILLE,
                budget.reserve_bytes >> 20,
            );
        }
        self.texture_registry.set_texture_budget(budget);
    }

    /// M39 — the `render.texture_streaming` mode and, unless it is off, the
    /// texture budget under `budget_override_mib`. Call before the wanted-mip
    /// pass (`TextureRegistry::apply_wanted`): a pass with no budget asks for
    /// every promotion unchecked, and the reads the host takes from it land
    /// past a budget set afterwards (TXS-BUD-008).
    pub fn prepare_texture_streaming(
        &mut self,
        streaming: byroredux_core::settings::builtin::TextureStreamingMode,
        budget_override_mib: u64,
    ) {
        self.texture_registry.set_streaming(streaming);
        if streaming.enabled() {
            self.refresh_texture_budget(budget_override_mib);
        }
    }

    /// M39 — this frame's queued promotions and demotions, at most
    /// `MAX_PROMOTION_UPLOAD_BYTES_PER_FRAME` of uploads (TXS-BUD-006). Call
    /// after the finished reads have landed and before `draw_frame`, so the
    /// new images' descriptor writes reach this frame's slot at its
    /// `begin_frame`.
    pub fn flush_texture_streaming(&mut self) {
        if self.texture_registry.pending_promotion_count() == 0 {
            return;
        }
        let Some(allocator) = self.allocator.as_ref() else {
            return;
        };
        if let Err(e) = self.texture_registry.flush_pending_promotions(
            &self.device,
            allocator,
            &self.graphics_queue,
            self.transfer_pool,
            &self.transfer_fence,
            crate::texture_registry::MAX_PROMOTION_UPLOAD_BYTES_PER_FRAME,
        ) {
            log::warn!("texture promotion flush failed: {e}");
        }
    }

    /// Refresh the world-visible upscaler telemetry. Only rewrites the
    /// string when the described state actually changed (context creation,
    /// resize, preset switch, or a latched dispatch failure), so the steady
    /// state costs one string compare per frame rather than an allocation.
    pub fn fill_upscaler_telemetry(&self, telemetry: &mut byroredux_core::ecs::UpscalerTelemetry) {
        // #2821 — carry the bracket's `_active` flag across with the value.
        // `0.0` from an absent timer pool, an upscaler that never dispatched,
        // and a genuinely sub-microsecond upscale are three different states;
        // `ctx.upscaler` used to print all three as `0.000`.
        let (upscale_ms, upscale_active) =
            self.gpu_timers.as_ref().map_or((0.0, false), |timers| {
                let snapshot = timers.last_snapshot();
                (snapshot.upscale_ms, snapshot.upscale_active)
            });
        telemetry.gpu_ms = upscale_ms;
        telemetry.gpu_ms_active = upscale_active;
        let Some(ref upscaler) = self.post.frame_upscaler else {
            telemetry.summary.clear();
            return;
        };
        let summary = upscaler.telemetry();
        if telemetry.summary != summary {
            telemetry.summary = summary;
        }
    }

    /// Snapshot every persistent CPU-side scratch `Vec` owned by the
    /// renderer (R6). The rows land on the [`ScratchTelemetry`]
    /// resource via [`crate::vulkan::context::VulkanContext`] each
    /// frame and are surfaced by the `ctx.scratch` console command.
    ///
    /// **Maintenance**: every persistent container scratch declared in this
    /// crate must show up here. Adding a new scratch field on
    /// `VulkanContext` (or its sub-managers) without a row added below
    /// reintroduces the pre-R6 blind spot where scratches grow with
    /// zero observability. The rule is enforced from source, not from a
    /// list of names: `scratch_telemetry_coverage_tests` (in
    /// `context/mod.rs`) walks the crate for `*_scratch` container fields
    /// and fails on any without a row here (#4610).
    ///
    /// Reuses the caller's `Vec` to avoid a per-frame allocation in
    /// the telemetry path itself. Capacity stabilises at the number of
    /// declared scratches after the first frame.
    pub fn fill_scratch_telemetry(&self, rows: &mut Vec<byroredux_core::ecs::ScratchRow>) {
        use byroredux_core::ecs::ScratchRow;
        use std::mem::size_of;

        rows.clear();
        // M39 TXS-BUD — the texture budget pass's row scratch.
        let (len, capacity, elem_size_bytes) = self.texture_registry.budget_scratch_telemetry();
        rows.push(ScratchRow {
            name: "texture_budget_scratch",
            len,
            capacity,
            elem_size_bytes,
        });
        rows.push(ScratchRow {
            name: "volumetric_fog_scratch",
            len: self.volumetric_fog_scratch.len(),
            capacity: self.volumetric_fog_scratch.capacity(),
            elem_size_bytes: size_of::<super::super::volumetrics::GpuFogVolume>(),
        });
        // #5952 — the froxel pipeline's own persistent CPU scratches. They
        // live on `VolumetricsPipeline`, not `ctx.scratch`, so they need an
        // explicit row (zeroed while the pipeline is absent, like the TLAS
        // rows below, so the row set stays stable).
        let volumetrics_rows = self.post.volumetrics.as_ref().map_or(
            [
                ("fog_cluster_refs_scratch", 0, 0, 0),
            ],
            |volumetrics| volumetrics.scratch_telemetry(),
        );
        for (name, len, capacity, elem_size_bytes) in volumetrics_rows {
            rows.push(ScratchRow {
                name,
                len,
                capacity,
                elem_size_bytes,
            });
        }
        rows.push(ScratchRow {
            name: "gpu_instances_scratch",
            len: self.scratch.gpu_instances_scratch.len(),
            capacity: self.scratch.gpu_instances_scratch.capacity(),
            elem_size_bytes: size_of::<scene_buffer::GpuInstance>(),
        });
        rows.push(ScratchRow {
            name: "frame_lights_scratch",
            len: self.scratch.frame_lights_scratch.len(),
            capacity: self.scratch.frame_lights_scratch.capacity(),
            elem_size_bytes: size_of::<scene_buffer::GpuLight>(),
        });
        // #5055 — the identity vec parallels `frame_lights_scratch` and the
        // decorate-sort tuple carries one entry per point light.
        rows.push(ScratchRow {
            name: "frame_light_ids_scratch",
            len: self.scratch.frame_light_ids_scratch.len(),
            capacity: self.scratch.frame_light_ids_scratch.capacity(),
            elem_size_bytes: size_of::<[u32; 4]>(),
        });
        rows.push(ScratchRow {
            name: "light_resort_scratch",
            len: self.scratch.light_resort_scratch.len(),
            capacity: self.scratch.light_resort_scratch.capacity(),
            elem_size_bytes: size_of::<(f32, scene_buffer::GpuLight, [u32; 4])>(),
        });
        rows.push(ScratchRow {
            name: "previous_models_scratch",
            len: self.scratch.previous_models_scratch.len(),
            capacity: self.scratch.previous_models_scratch.capacity(),
            elem_size_bytes: size_of::<scene_buffer::GpuPreviousModel>(),
        });
        rows.push(ScratchRow {
            name: "moved_surface_ids_scratch",
            len: self.scratch.moved_surface_ids_scratch.len(),
            capacity: self.scratch.moved_surface_ids_scratch.capacity(),
            elem_size_bytes: size_of::<u32>(),
        });
        rows.push(ScratchRow {
            name: "batches_scratch",
            len: self.scratch.batches_scratch.len(),
            capacity: self.scratch.batches_scratch.capacity(),
            elem_size_bytes: size_of::<frame_params::DrawBatch>(),
        });
        // #4610 — the `draw_idx -> ssbo_idx` map (#4193). Sized to the frame's
        // draw count like `batches_scratch`, so it grows with the same scenes.
        rows.push(ScratchRow {
            name: "instance_map_scratch",
            len: self.scratch.instance_map_scratch.len(),
            capacity: self.scratch.instance_map_scratch.capacity(),
            elem_size_bytes: size_of::<Option<u32>>(),
        });
        // #2486 / D5-01 — the two rigid-motion history maps are members of
        // the same per-frame scratch cluster (`clear` + `reserve` + shrink),
        // so they belong in the same report. Like the `skin_dispatch_seen`
        // HashSet row above, `capacity × elem_size` under-counts a hash
        // table's real footprint (no control bytes / load-factor slack);
        // it is a proportional signal, not an allocator-accurate figure.
        for (name, map) in [
            ("previous_rigid_models", &self.history.previous_rigid_models),
            (
                "current_rigid_models_scratch",
                &self.scratch.current_rigid_models_scratch,
            ),
        ] {
            rows.push(ScratchRow {
                name,
                len: map.len(),
                capacity: map.capacity(),
                elem_size_bytes: size_of::<(u32, [f32; 16])>(),
            });
        }
        rows.push(ScratchRow {
            name: "indirect_draws_scratch",
            len: self.scratch.indirect_draws_scratch.len(),
            capacity: self.scratch.indirect_draws_scratch.capacity(),
            elem_size_bytes: size_of::<vk::DrawIndexedIndirectCommand>(),
        });
        rows.push(ScratchRow {
            name: "terrain_tile_scratch",
            len: self.scratch.terrain_tile_scratch.len(),
            capacity: self.scratch.terrain_tile_scratch.capacity(),
            elem_size_bytes: size_of::<scene_buffer::GpuTerrainTile>(),
        });
        // #1133 — skin-path scratches. The HashSet's heap footprint
        // isn't directly measurable through the public API; report
        // its `len` against `capacity` for what we can see.
        rows.push(ScratchRow {
            name: "skin_dispatch_seen_scratch",
            len: self.scratch.skin_dispatch_seen_scratch.len(),
            capacity: self.scratch.skin_dispatch_seen_scratch.capacity(),
            elem_size_bytes: size_of::<byroredux_core::ecs::storage::EntityId>(),
        });
        rows.push(ScratchRow {
            name: "skin_dispatches_scratch",
            len: self.scratch.skin_dispatches_scratch.len(),
            capacity: self.scratch.skin_dispatches_scratch.capacity(),
            elem_size_bytes: size_of::<(
                byroredux_core::ecs::storage::EntityId,
                super::super::skin_compute::SkinPushConstants,
                vk::Buffer,
                u32,
                u32,
            )>(),
        });
        rows.push(ScratchRow {
            name: "skin_first_sight_builds_scratch",
            len: self.scratch.skin_first_sight_builds_scratch.len(),
            capacity: self.scratch.skin_first_sight_builds_scratch.capacity(),
            elem_size_bytes: size_of::<(
                byroredux_core::ecs::storage::EntityId,
                vk::Buffer,
                u32,
                vk::Buffer,
                u32,
            )>(),
        });
        // #4611 — the palette dispatch plan, made persistent alongside its row.
        rows.push(ScratchRow {
            name: "palette_plan_scratch",
            len: self.scratch.palette_plan_scratch.len(),
            capacity: self.scratch.palette_plan_scratch.capacity(),
            elem_size_bytes: size_of::<super::super::skin_compute::SkinPalettePushConstants>(),
        });
        rows.push(ScratchRow {
            name: "skin_built_this_frame_scratch",
            len: self.scratch.skin_built_this_frame_scratch.len(),
            capacity: self.scratch.skin_built_this_frame_scratch.capacity(),
            elem_size_bytes: size_of::<byroredux_core::ecs::storage::EntityId>(),
        });
        if let Some(accel) = &self.accel_manager {
            let (len, capacity) = accel.tlas_instances_scratch_telemetry();
            rows.push(ScratchRow {
                name: "tlas_instances_scratch",
                len,
                capacity,
                elem_size_bytes: size_of::<vk::AccelerationStructureInstanceKHR>(),
            });
            // #3693 — the two sibling `AccelerationManager` scratches next
            // to `tlas_instances_scratch` that never got a row.
            let (len, capacity) = accel.tlas_addresses_scratch_telemetry();
            rows.push(ScratchRow {
                name: "tlas_addresses_scratch",
                len,
                capacity,
                elem_size_bytes: size_of::<u64>(),
            });
            for (name, (len, capacity)) in [
                (
                    "tlas_entity_ids_scratch",
                    accel.tlas_entity_ids_scratch_telemetry(),
                ),
                (
                    "tlas_entity_ids_cache",
                    accel.tlas_entity_ids_cache_telemetry(),
                ),
            ] {
                rows.push(ScratchRow {
                    name,
                    len,
                    capacity,
                    elem_size_bytes: size_of::<byroredux_core::ecs::storage::EntityId>(),
                });
            }
            let (len, capacity) = accel.tlas_missing_samples_scratch_telemetry();
            rows.push(ScratchRow {
                name: "tlas_missing_samples_scratch",
                len,
                capacity,
                elem_size_bytes: size_of::<String>(),
            });
        } else {
            rows.push(ScratchRow {
                name: "tlas_instances_scratch",
                len: 0,
                capacity: 0,
                elem_size_bytes: size_of::<vk::AccelerationStructureInstanceKHR>(),
            });
            rows.push(ScratchRow {
                name: "tlas_addresses_scratch",
                len: 0,
                capacity: 0,
                elem_size_bytes: size_of::<u64>(),
            });
            for name in ["tlas_entity_ids_scratch", "tlas_entity_ids_cache"] {
                rows.push(ScratchRow {
                    name,
                    len: 0,
                    capacity: 0,
                    elem_size_bytes: size_of::<byroredux_core::ecs::storage::EntityId>(),
                });
            }
            rows.push(ScratchRow {
                name: "tlas_missing_samples_scratch",
                len: 0,
                capacity: 0,
                elem_size_bytes: size_of::<String>(),
            });
        }
        // #3061 / dim_2 converted this to `FxHashSet` for its hasher; #3693
        // is the telemetry half that was never added alongside it. Same
        // len/capacity-only caveat as the other hash-container rows above.
        rows.push(ScratchRow {
            name: "blend_seen_scratch",
            len: self.scratch.blend_seen_scratch.len(),
            capacity: self.scratch.blend_seen_scratch.capacity(),
            elem_size_bytes: size_of::<(u8, u8, bool, crate::vulkan::pipeline::BlendGBuffer)>(),
        });
        if let Some(water) = &self.water {
            let (len, capacity) = water.param_scratch_telemetry();
            rows.push(ScratchRow {
                name: "water_param_scratch",
                len,
                capacity,
                elem_size_bytes: size_of::<super::super::water::GpuWaterParams>(),
            });
        } else {
            rows.push(ScratchRow {
                name: "water_param_scratch",
                len: 0,
                capacity: 0,
                elem_size_bytes: size_of::<super::super::water::GpuWaterParams>(),
            });
        }
        // #4922 — the ground-cover model tier's per-frame record / shape lists.
        let [records, shapes] = self
            .exterior.groundcover_models
            .as_ref()
            .map(|tier| tier.scratch_telemetry())
            .unwrap_or([(0, 0, 0); 2]);
        rows.push(ScratchRow {
            name: "groundcover_model_records_scratch",
            len: records.0,
            capacity: records.1,
            elem_size_bytes: records.2,
        });
        rows.push(ScratchRow {
            name: "groundcover_model_shapes_scratch",
            len: shapes.0,
            capacity: shapes.1,
            elem_size_bytes: shapes.2,
        });
    }

    /// Snapshot the skinned-BLAS coverage counters from the last
    /// `draw_frame` invocation. Filled into the
    /// [`byroredux_core::ecs::SkinCoverageStats`] resource each frame by
    /// the engine binary, alongside `fill_scratch_telemetry`, and
    /// surfaced by the `skin.coverage` console command.
    ///
    /// The `failed_entity_ids` snapshot caps at 16 IDs to keep the
    /// resource cheap to copy; the full count is in `slots_failed`. IDs
    /// are sampled in HashSet iteration order (non-deterministic) — fine
    /// for diagnostic spot-checks via `byro-dbg`, not a stable
    /// regression key.
    pub fn fill_skin_coverage_stats(&self, stats: &mut byroredux_core::ecs::SkinCoverageStats) {
        apply_skin_coverage_frame(stats, &self.skin.last_skin_coverage_frame);
        // #1194 — GPU timer snapshot. Zeros when timer unavailable
        // (driver lacks timestamp support) or first pipelined cycle
        // hasn't completed.
        if let Some(ref timers) = self.gpu_timers {
            let snap = timers.last_snapshot();
            stats.gpu_skin_dispatch_ms = snap.skin_dispatch_ms;
            stats.gpu_skin_palette_ms = snap.skin_palette_ms;
            stats.gpu_skin_blas_refit_ms = snap.skin_blas_refit_ms;
            stats.gpu_taa_ms = snap.taa_ms;
            stats.gpu_main_render_ms = snap.main_render_ms;
            stats.gpu_tlas_build_ms = snap.tlas_build_ms;
            stats.gpu_cluster_cull_ms = snap.cluster_cull_ms;
            stats.gpu_svgf_ms = snap.svgf_ms;
            stats.gpu_spatial_stage_ms = snap.spatial_stage_ms;
            stats.gpu_fire_candidates_ms = snap.fire_candidates_ms;
            stats.gpu_composite_ms = snap.composite_ms;
            stats.gpu_ssao_ms = snap.ssao_ms;
            stats.gpu_bloom_ms = snap.bloom_ms;
            stats.gpu_caustic_splat_ms = snap.caustic_splat_ms;
            stats.gpu_volumetrics_ms = snap.volumetrics_ms;
            stats.volumetrics_state = snap.volumetrics_state;
            stats.gpu_upscale_ms = snap.upscale_ms;
            stats.gpu_presentation_ms = snap.presentation_ms;
            stats.gpu_depth_history_copy_ms = snap.depth_history_copy_ms;
            stats.gpu_sky_cube_ms = snap.sky_cube_ms;
            stats.gpu_groundcover_scatter_ms = snap.groundcover_scatter_ms;
            stats.gpu_exposure_meter_ms = snap.exposure_meter_ms;
            stats.gpu_groundcover_models_ms = snap.groundcover_models_ms;
            stats.gpu_volumetrics_inject_ms = snap.volumetrics_inject_ms;
            stats.gpu_volumetrics_integrate_ms = snap.volumetrics_integrate_ms;
            stats.gpu_volumetrics_local_sim_ms = snap.volumetrics_local_sim_ms;
            stats.gpu_shadow_filter_ms = snap.shadow_filter_ms;
            stats.gpu_far_sun_ms = snap.far_sun_ms;
            stats.gpu_cache_update_ms = snap.cache_update_ms;
            stats.gpu_cache_resolve_ms = snap.cache_resolve_ms;
            stats.gpu_terrain_patch_ms = snap.terrain_patch_ms;
            stats.gpu_terrain_patch_blas_ms = snap.terrain_patch_blas_ms;
            stats.gpu_cloud_shadow_ms = snap.cloud_shadow_ms;
            // #2513 / REN-D20-NEW-03 — copy the "did this bracket actually
            // run" flags too, closing the gap #2278 opened at the producer
            // but nothing downstream ever read.
            stats.gpu_skin_dispatch_active = snap.skin_dispatch_active;
            stats.gpu_skin_palette_active = snap.skin_palette_active;
            stats.gpu_skin_blas_refit_active = snap.skin_blas_refit_active;
            stats.gpu_taa_active = snap.taa_active;
            stats.gpu_main_render_active = snap.main_render_active;
            stats.gpu_tlas_build_active = snap.tlas_build_active;
            stats.gpu_cluster_cull_active = snap.cluster_cull_active;
            stats.gpu_svgf_active = snap.svgf_active;
            stats.gpu_spatial_stage_active = snap.spatial_stage_active;
            stats.gpu_fire_candidates_active = snap.fire_candidates_active;
            stats.gpu_composite_active = snap.composite_active;
            stats.gpu_ssao_active = snap.ssao_active;
            stats.gpu_bloom_active = snap.bloom_active;
            stats.gpu_caustic_splat_active = snap.caustic_splat_active;
            stats.gpu_volumetrics_active = snap.volumetrics_active;
            stats.gpu_upscale_active = snap.upscale_active;
            stats.gpu_presentation_active = snap.presentation_active;
            stats.gpu_depth_history_copy_active = snap.depth_history_copy_active;
            stats.gpu_sky_cube_active = snap.sky_cube_active;
            stats.gpu_groundcover_scatter_active = snap.groundcover_scatter_active;
            stats.gpu_exposure_meter_active = snap.exposure_meter_active;
            stats.gpu_groundcover_models_active = snap.groundcover_models_active;
            stats.gpu_volumetrics_inject_active = snap.volumetrics_inject_active;
            stats.gpu_volumetrics_integrate_active = snap.volumetrics_integrate_active;
            stats.gpu_volumetrics_local_sim_active = snap.volumetrics_local_sim_active;
            stats.gpu_shadow_filter_active = snap.shadow_filter_active;
            stats.gpu_far_sun_active = snap.far_sun_active;
            stats.gpu_cache_update_active = snap.cache_update_active;
            stats.gpu_cache_resolve_active = snap.cache_resolve_active;
            stats.gpu_terrain_patch_active = snap.terrain_patch_active;
            stats.gpu_terrain_patch_blas_active = snap.terrain_patch_blas_active;
            stats.gpu_cloud_shadow_active = snap.cloud_shadow_active;
        } else {
            stats.gpu_skin_dispatch_ms = 0.0;
            stats.gpu_skin_palette_ms = 0.0;
            stats.gpu_skin_blas_refit_ms = 0.0;
            stats.gpu_taa_ms = 0.0;
            stats.gpu_main_render_ms = 0.0;
            stats.gpu_tlas_build_ms = 0.0;
            stats.gpu_cluster_cull_ms = 0.0;
            stats.gpu_svgf_ms = 0.0;
            stats.gpu_spatial_stage_ms = 0.0;
            stats.gpu_fire_candidates_ms = 0.0;
            stats.gpu_composite_ms = 0.0;
            stats.gpu_ssao_ms = 0.0;
            stats.gpu_bloom_ms = 0.0;
            stats.gpu_caustic_splat_ms = 0.0;
            stats.gpu_volumetrics_ms = 0.0;
            stats.volumetrics_state = Default::default();
            stats.gpu_upscale_ms = 0.0;
            stats.gpu_presentation_ms = 0.0;
            stats.gpu_depth_history_copy_ms = 0.0;
            stats.gpu_sky_cube_ms = 0.0;
            stats.gpu_groundcover_scatter_ms = 0.0;
            stats.gpu_exposure_meter_ms = 0.0;
            stats.gpu_groundcover_models_ms = 0.0;
            stats.gpu_volumetrics_inject_ms = 0.0;
            stats.gpu_volumetrics_integrate_ms = 0.0;
            stats.gpu_volumetrics_local_sim_ms = 0.0;
            stats.gpu_shadow_filter_ms = 0.0;
            stats.gpu_far_sun_ms = 0.0;
            stats.gpu_cache_update_ms = 0.0;
            stats.gpu_cache_resolve_ms = 0.0;
            stats.gpu_terrain_patch_ms = 0.0;
            stats.gpu_terrain_patch_blas_ms = 0.0;
            stats.gpu_cloud_shadow_ms = 0.0;
            // No `GpuPerFrameTimers` at all (driver lacks timestamp
            // support) — every bracket is inactive, not just zero.
            stats.gpu_skin_dispatch_active = false;
            stats.gpu_skin_palette_active = false;
            stats.gpu_skin_blas_refit_active = false;
            stats.gpu_taa_active = false;
            stats.gpu_main_render_active = false;
            stats.gpu_tlas_build_active = false;
            stats.gpu_cluster_cull_active = false;
            stats.gpu_svgf_active = false;
            stats.gpu_spatial_stage_active = false;
            stats.gpu_fire_candidates_active = false;
            stats.gpu_composite_active = false;
            stats.gpu_ssao_active = false;
            stats.gpu_bloom_active = false;
            stats.gpu_caustic_splat_active = false;
            stats.gpu_volumetrics_active = false;
            stats.gpu_upscale_active = false;
            stats.gpu_presentation_active = false;
            stats.gpu_depth_history_copy_active = false;
            stats.gpu_sky_cube_active = false;
            stats.gpu_groundcover_scatter_active = false;
            stats.gpu_exposure_meter_active = false;
            stats.gpu_groundcover_models_active = false;
            stats.gpu_volumetrics_inject_active = false;
            stats.gpu_volumetrics_integrate_active = false;
            stats.gpu_volumetrics_local_sim_active = false;
            stats.gpu_shadow_filter_active = false;
            stats.gpu_far_sun_active = false;
            stats.gpu_cache_update_active = false;
            stats.gpu_cache_resolve_active = false;
            stats.gpu_terrain_patch_active = false;
            stats.gpu_terrain_patch_blas_active = false;
            stats.gpu_cloud_shadow_active = false;
        }
        stats.slots_active = self.skin.slots.len() as u32;
        stats.slot_pool_capacity = if self.skin.compute.is_some() {
            SKIN_MAX_SLOTS
        } else {
            0
        };
        stats.slots_failed = self.skin.failed_skin_slots.len() as u32;
        // #4049 — cumulative count, not a per-frame gauge: the upload can
        // fail on frame N and succeed on frame N+1 without the pool being
        // reallocated, unlike `failed_skin_slots`'s "cleared on eviction"
        // shape, so there is no natural point to zero this at.
        stats.bind_inverse_upload_failures = self.skin.bind_inverse_upload_failure_count;
        let (morph_slots, morph_bytes) = self.morph_memory_usage();
        stats.morph_slots = morph_slots;
        stats.morph_bytes = morph_bytes;
        stats.failed_entity_ids.clear();
        for &eid in self.skin.failed_skin_slots.iter().take(16) {
            stats.failed_entity_ids.push(eid);
        }
    }

    /// HAIR-SHD-008: the count `hair.walk` prints.
    pub fn fill_hair_walk_stats(&self, stats: &mut byroredux_core::ecs::HairWalkStats) {
        stats.sampled = self.frame_counter > 0;
        stats.exhausted = self.diag.hair_walk_exhausted;
    }

    /// RCG-DBG-003: the ray budget's cache words and the last RT-LOD telemetry read-back, for `gi.cache`.
    pub fn fill_gi_cache_stats(&self, stats: &mut byroredux_core::ecs::GiCacheStats) {
        let budget = self
            .scene_buffers
            .current_ray_budget(self.renderer_config.rt_test_ray_quality_tier);
        stats.sampled = self.frame_counter > 0;
        stats.ray_quality_tier = budget.quality_tier;
        stats.update_stride = budget.cache_update_stride;
        stats.telemetry = self.diag.rt_lod_sample.map(|sample| byroredux_core::ecs::GiCacheTelemetry {
            fragments: sample.fragments,
            gi_traced: sample.gi_traced,
            gi_lod_culled: sample.gi_lod_culled,
            cache_resolved: sample.cache_resolved,
            cache_misses: sample.cache_misses,
        });

        // Radiance cache (RCG PRD): allocated + fixed-size + level scheme +
        // read-back occupancy/evictions (RCG-MEM-001/-002, RCG-DBG-003).
        use crate::vulkan::radiance_cache::RadianceCachePipeline as RcPipeline;
        stats.cache_allocated = true;
        stats.cache_entry_count = RcPipeline::cache_entry_count();
        stats.cache_level_count = RcPipeline::cache_level_count();
        stats.cache_size_mib = RcPipeline::cache_size_mib();
        stats.cache_voxel_edges = RcPipeline::cache_voxel_edges();
        stats.cache_occupancy = Some(self.radiance_cache.latest_occupancy());
        stats.cache_evictions = Some(self.radiance_cache.latest_evictions());
    }

    /// Join the last frame's RT publication, TLAS membership, and clustered
    /// light capacity counters into the engine's durable integrity resource.
    pub fn fill_rt_integrity_stats(&self, stats: &mut byroredux_core::ecs::RtIntegrityStats) {
        let tlas = self
            .accel_manager
            .as_ref()
            .map(super::super::acceleration::AccelerationManager::integrity_snapshot)
            .unwrap_or_default();
        let cluster = self
            .cluster_cull
            .as_ref()
            .map(super::super::compute::ClusterCullPipeline::latest_telemetry)
            .unwrap_or_default();
        let (lights_submitted, lights_uploaded) = self.scene_buffers.light_upload_counts();

        stats.frame = tlas.frame;
        stats.sampled = self.frame_counter > 0;
        stats.rt_supported = self.device_caps.ray_query_supported;
        stats.rt_flag = self.rt_flag_last_frame;
        stats.tlas_build_succeeded = self.tlas_built_this_frame;
        stats.tlas_eligible = tlas.eligible;
        stats.tlas_emitted = tlas.emitted;
        stats.missing_skinned_blas = tlas.missing_skinned_blas;
        stats.missing_rigid_blas = tlas.missing_rigid_blas;
        stats.missing_ssbo_instance = tlas.missing_ssbo_instance;
        stats.non_finite_transform = tlas.non_finite_transform;
        stats.lights_submitted = lights_submitted;
        stats.lights_uploaded = lights_uploaded;
        stats.lights_dropped = lights_submitted.saturating_sub(lights_uploaded);
        // #6493 — the shadow-history mover list's overflow, read instead of a
        // per-frame warn.
        (stats.moved_surfaces_submitted, stats.moved_surfaces_kept) =
            self.scene_buffers.moved_surface_counts();
        stats.cluster_sampled = cluster.sampled;
        stats.cluster_overflowed = cluster.overflowed_clusters;
        stats.cluster_dropped = cluster.dropped_lights;
        stats.cluster_max_lights = cluster.max_lights;

        // #3999 — BLAS residency + the deferred-destroy backlog. The
        // acceleration manager already computed all five; each sat behind a
        // `pub` accessor with no caller, so the exact overshoot
        // `REN-2026-09-06-D1-01` describes was undiagnosable in the field.
        // Read through the accessors rather than the fields so this is a
        // genuine consumer of the documented surface, not a second path
        // around it.
        if let Some(accel) = self.accel_manager.as_ref() {
            stats.blas_total_bytes = accel.total_blas_bytes();
            stats.blas_static_bytes = accel.static_blas_bytes();
            stats.blas_pending_destroy_bytes = accel.pending_destroy_static_bytes();
            stats.blas_pending_destroy_count = accel.pending_destroy_blas_count() as u32;
            stats.scratch_pending_destroy_count = accel.pending_destroy_scratch_count() as u32;
        }
        // #4117 — the texture-side deferred-destroy backlog, read the same way.
        stats.texture_pending_destroy_count = self.texture_registry.pending_destroy_count() as u32;
    }

    /// #3305 — publish the shadow-mask census from the last TLAS gather.
    ///
    /// Kept separate from [`Self::fill_rt_integrity_stats`] rather than
    /// folded into it: the two answer different questions (did every
    /// eligible draw reach the TLAS, versus which visibility bucket did the
    /// ones that arrived land in), and a missing-BLAS investigation and a
    /// mask investigation want to read them independently.
    pub fn fill_shadow_mask_census(&self, census: &mut byroredux_core::ecs::ShadowMaskCensus) {
        let Some(accel) = self.accel_manager.as_ref() else {
            return;
        };
        let snapshot = accel.shadow_mask_snapshot();
        census.frame = snapshot.frame;
        census.sampled = self.frame_counter > 0;
        census.architecture = snapshot.architecture;
        census.static_prop = snapshot.static_prop;
        census.dynamic_actor = snapshot.dynamic_actor;
        census.foliage = snapshot.foliage;
        census.effect = snapshot.effect;
        census.glass = snapshot.glass;
        census.actor_layer_total = snapshot.actor_layer_total;
        census.actor_diverted_glass = snapshot.actor_diverted_glass;
        // #4518 wrote a longer note here about a pending field removal;
        // #4581 retired it: the blend divert itself was removed with the
        // mask_divert_cause rework (`f97775ca8`, #4576 — only Refractive
        // Glass / EffectShader / FireRefraction causes remain) and the
        // `actor_diverted_alpha_blend` census field is gone from both the
        // renderer census and core `ShadowMaskCensus`. Nothing is pending.
        census.actor_diverted_effect_shader = snapshot.actor_diverted_effect_shader;
        census.actor_diverted_fire_refraction = snapshot.actor_diverted_fire_refraction;
    }
}

/// The CPU-side counters of one frame's [`SkinCoverageFrame`] copied into the
/// `SkinCoverageStats` resource: the dispatch / first-sight / refit counts, the
/// work denominators `dispatch_vertices` and `refit_triangles` (#7150), and the host
/// chain cost (#2803, same-frame, not fence-lagged like the GPU brackets). Pure so a
/// test can pin the mapping without a device (#7383).
pub(super) fn apply_skin_coverage_frame(
    stats: &mut byroredux_core::ecs::SkinCoverageStats,
    f: &super::super::skin_compute::SkinCoverageFrame,
) {
    stats.dispatches_total = f.dispatches_total;
    stats.dispatches_skipped = f.dispatches_skipped;
    stats.first_sight_attempted = f.first_sight_attempted;
    stats.first_sight_succeeded = f.first_sight_succeeded;
    stats.refits_attempted = f.refits_attempted;
    stats.refits_succeeded = f.refits_succeeded;
    stats.dispatch_vertices = f.dispatch_vertices;
    stats.refit_triangles = f.refit_triangles;
    stats.cpu_skin_chain_ms = f.cpu_skin_chain_ns as f32 / 1.0e6;
}

#[cfg(test)]
mod skin_coverage_mapping_tests {
    use super::apply_skin_coverage_frame;
    use crate::vulkan::skin_compute::SkinCoverageFrame;
    use byroredux_core::ecs::SkinCoverageStats;

    /// #7383 — every counter reaches the resource under its own name; distinct values so a
    /// crossed pair (e.g. `dispatch_vertices` read from `refit_triangles`) cannot pass.
    #[test]
    fn every_skin_coverage_counter_reaches_its_stat() {
        let frame = SkinCoverageFrame {
            dispatches_total: 11,
            dispatches_skipped: 3,
            first_sight_attempted: 5,
            first_sight_succeeded: 4,
            refits_attempted: 9,
            refits_succeeded: 8,
            dispatch_vertices: 123_456,
            refit_triangles: 7_890,
            cpu_skin_chain_ns: 2_500_000,
        };
        let mut stats = SkinCoverageStats::default();
        apply_skin_coverage_frame(&mut stats, &frame);
        assert_eq!(
            (
                stats.dispatches_total,
                stats.dispatches_skipped,
                stats.first_sight_attempted,
                stats.first_sight_succeeded,
                stats.refits_attempted,
                stats.refits_succeeded,
            ),
            (11, 3, 5, 4, 9, 8)
        );
        assert_eq!(stats.dispatch_vertices, 123_456);
        assert_eq!(stats.refit_triangles, 7_890);
        assert!((stats.cpu_skin_chain_ms - 2.5).abs() < 1e-6);
    }
}
