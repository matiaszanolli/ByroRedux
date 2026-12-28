//! Per-frame telemetry mirrored from the application and renderer.

use byroredux_core::ecs::{DebugStats, RtIntegrityStats, ScratchRow, ScratchTelemetry, ShadowMaskCensus, SkinCoverageStats};
use byroredux_renderer::VulkanContext;
use std::time::Instant;

use crate::App;

/// `GroundCoverCollectScratch`'s containers, named `<App field>.<its field>`
/// (#4610). Split out of `about_to_wait` (#5096).
fn groundcover_collect_scratch_rows(
    gc: &crate::render::groundcover::GroundCoverCollectScratch,
) -> [ScratchRow; 10] {
    [
        vec_row("groundcover.collect_scratch.resident_cells", &gc.resident_cells),
        vec_row("groundcover.collect_scratch.candidates", &gc.candidates),
        map_row("groundcover.collect_scratch.emitted", &gc.emitted),
        vec_row("groundcover.collect_scratch.disturber_found", &gc.disturber_found),
        vec_row("groundcover.collect_scratch.disturber_entities", &gc.disturber_entities),
        vec_row("groundcover.collect_scratch.layout_order", &gc.layout_order),
        // #4906 — the model tier's per-cell cover masks and the cover's record
        // FormID index.
        vec_row("groundcover.collect_scratch.cell_covers", &gc.cell_covers),
        vec_row("groundcover.collect_scratch.cover_form_ids", &gc.cover_form_ids),
        // The view wedge's grow-in policy: the resident-cell sets of the
        // previous and the current frame.
        set_row("groundcover.collect_scratch.previous_cells", &gc.previous_cells),
        set_row("groundcover.collect_scratch.current_cells", &gc.current_cells),
    ]
}

/// One [`ScratchRow`] for a `Vec`. The element type is inferred from the field,
/// so a row cannot report a size for a type the field no longer has.
#[allow(clippy::ptr_arg)] // `capacity()` is the whole point; a slice has none.
fn vec_row<T>(name: &'static str, vec: &Vec<T>) -> ScratchRow {
    ScratchRow {
        name,
        len: vec.len(),
        capacity: vec.capacity(),
        elem_size_bytes: std::mem::size_of::<T>(),
    }
}

/// [`vec_row`] for a hash map. Like the renderer's own hash-container rows,
/// `capacity x elem_size` under-counts a hash table's real footprint (no
/// control bytes, no load-factor slack): a proportional signal, not an
/// allocator-exact figure.
fn map_row<K, V, S>(name: &'static str, map: &std::collections::HashMap<K, V, S>) -> ScratchRow {
    ScratchRow {
        name,
        len: map.len(),
        capacity: map.capacity(),
        elem_size_bytes: std::mem::size_of::<(K, V)>(),
    }
}

/// [`map_row`] for a hash set.
fn set_row<K, S>(name: &'static str, set: &std::collections::HashSet<K, S>) -> ScratchRow {
    ScratchRow {
        name,
        len: set.len(),
        capacity: set.capacity(),
        elem_size_bytes: std::mem::size_of::<K>(),
    }
}

pub(super) fn record_about_to_wait_timings(
    world: &byroredux_core::ecs::World,
    atw_pre_ns: u64,
    atw_scheduler_ns: u64,
    atw_post_t0: Instant,
) {
    const NS_TO_MS: f32 = 1.0e-6;
    let mut cpu_t = world.resource_mut::<byroredux_core::ecs::CpuFrameTimings>();
    cpu_t.atw_pre_ms = atw_pre_ns as f32 * NS_TO_MS;
    cpu_t.atw_scheduler_ms = atw_scheduler_ns as f32 * NS_TO_MS;
    cpu_t.atw_post_ms = atw_post_t0.elapsed().as_nanos() as f32 * NS_TO_MS;
}

impl App {
    /// Mirror the per-frame engine and renderer telemetry into the resources the
    /// console, the debug server and the bench summary read: frame-time and
    /// handle-count stats, scratch-Vec rows, image health, skin / RT / shadow /
    /// upscaler counters and the live GPU memory budget. Runs before the
    /// scheduler, so every sample is the previous frame's. (#6143, split out of
    /// `about_to_wait`.)
    pub(super) fn refresh_frame_telemetry(&mut self, wall_dt: f32, dt: f32) {
        // Update debug stats.
        //
        // #637 / FNV-D5-02 — `mesh_count` / `texture_count` are
        // registry-wide and don't drop on cell unload. The new
        // `meshes_in_use` / `textures_in_use` counts walk the ECS
        // `MeshHandle` / `TextureHandle` queries and dedupe non-zero
        // handles, so a regression that retains a registry entry past
        // the last live consumer shows up as `registry > in_use`. Done
        // in two scopes because the queries need an immutable world
        // borrow that can't coexist with `resource_mut::<DebugStats>`.
        //
        // PERF-D1-NEW-01 / #1801 — this walk used to run unconditionally
        // every frame, but both consumers (the `stats` console command
        // and the debug-server entity evaluator) are on-demand, not
        // per-frame; `log_stats_system` doesn't print these fields
        // either. Throttled to the same once-per-wall-clock-second
        // boundary `log_stats_system` already uses for its own summary
        // line, so a console/debug-server read is at most ~1 second
        // stale — indistinguishable from before for a human operator,
        // for a cost paid once/second instead of every frame.
        let total = self.world.resource::<byroredux_core::ecs::TotalTime>().0;
        let should_refresh_handle_counts = crate::systems::crosses_one_second_boundary(total, dt);
        if should_refresh_handle_counts {
            // #1584 — reuse persistent scratch sets (clear() keeps the
            // allocation, drops the contents) so this dedup walk does
            // zero steady-state heap allocations.
            self.in_use_mesh_scratch.clear();
            if let Some(q) = self.world.query::<byroredux_core::ecs::MeshHandle>() {
                for (_, h) in q.iter() {
                    if h.0 != 0 {
                        self.in_use_mesh_scratch.insert(h.0);
                    }
                }
            }
            self.in_use_tex_scratch.clear();
            if let Some(q) = self.world.query::<byroredux_core::ecs::TextureHandle>() {
                for (_, h) in q.iter() {
                    if h.0 != 0 {
                        self.in_use_tex_scratch.insert(h.0);
                    }
                }
            }
        }
        // #2689 — read before the `DebugStats` write-lock block opens
        // (not nested inside it) so this stays a plain sequential pair of
        // resource acquisitions rather than a `DebugStats` write held
        // across a second, independent resource read.
        let (anim_clip_count, anim_clip_stub_count) = {
            let registry = self
                .world
                .resource::<byroredux_core::animation::AnimationClipRegistry>();
            (
                registry.len() as u32,
                registry.stub_slot_count() as u32,
            )
        };
        {
            let mut stats = self.world.resource_mut::<DebugStats>();
            // Wall clock, not the simulation `dt`: a finite bench fixes `dt`
            // at 1/60 s (and a loading screen holds it at 0), which made the
            // FPS readouts claim 60 and hid every bench hitch from the
            // SLOW FRAME warning — the frames it exists to catch.
            stats.push_frame_time(wall_dt);
            stats.entity_count = self.world.next_entity_id();
            // Off-cadence frames keep the previous values (still fresh to
            // within ~1 second) rather than stale-to-zero.
            if should_refresh_handle_counts {
                stats.meshes_in_use = self.in_use_mesh_scratch.len() as u32;
                stats.textures_in_use = self.in_use_tex_scratch.len() as u32;
            }
            if let Some(ref ctx) = self.renderer {
                stats.mesh_count = ctx.mesh_registry.len() as u32;
                stats.texture_count = ctx.texture_registry.len() as u32;
                // #4920 — the model tier's truncation, visible without
                // `--bench-*`.
                let models = ctx.groundcover_model_stats().unwrap_or_default();
                stats.groundcover_model_demanded = models.demanded;
                stats.groundcover_model_emitted = models.emitted;
            }
            // #1284 — mirror SkinSlotPool telemetry into DebugStats so
            // `log_stats_system` (ECS, no App access) can surface it.
            stats.skin_pool_live = self.skin_slot_pool.live_slot_count();
            stats.skin_pool_max = self.skin_slot_pool.max_slot();
            stats.skin_pool_overflow_attempts = self.skin_slot_pool.overflow_attempt_count();
            // Bone-palette packing PRD, BPP-TEL-001…003: what the palette
            // reserves against what skinned entities bind, split live /
            // copied this frame, and the spills by cause. This refresh runs
            // before the frame's draw, so the copy figures are the previous
            // frame's, read together with the pool state that frame drew from.
            stats.skin_pool_overflow_budget = self
                .skin_slot_pool
                .overflow_count(byroredux_core::ecs::resources::SkinSpillCause::BudgetExhausted);
            stats.skin_pool_overflow_no_span = self
                .skin_slot_pool
                .overflow_count(byroredux_core::ecs::resources::SkinSpillCause::NoFreeSpan);
            stats.skin_bound_bones_live = self.skin_slot_pool.live_bound_bones();
            stats.skin_reserved_bones_live = self.skin_slot_pool.live_reserved_bones();
            let (mut bound_dirty, mut reserved_dirty, mut copy_bytes) = (0u32, 0u32, 0u64);
            if let Some(ref ctx) = self.renderer {
                for (start, _end) in ctx.bone_world_copy_ranges() {
                    if let Some((bound, reserved)) = self.skin_slot_pool.span_at(start) {
                        bound_dirty += bound;
                        reserved_dirty += reserved;
                    }
                }
                copy_bytes = ctx.bone_world_copy_bytes();
            }
            stats.skin_bound_bones_dirty = bound_dirty;
            stats.skin_reserved_bones_dirty = reserved_dirty;
            stats.skin_bone_world_copy_bytes = copy_bytes;
            // #2689 (SAFE-D8-01) — surface the AnimationClipRegistry's
            // permanently-stranded stub-slot count so the `stats` console
            // command makes the evict/reload leak observable.
            stats.anim_clip_count = anim_clip_count;
            stats.anim_clip_stub_count = anim_clip_stub_count;
        }

        // Refresh renderer-side scratch-Vec telemetry (R6). Reuses the
        // resource's `rows` Vec so this is amortized to ~zero allocs
        // after the first frame; capacity stabilises at the count of
        // declared scratches in `VulkanContext::fill_scratch_telemetry`.
        if let Some(ref ctx) = self.renderer {
            let mut tlm = self.world.resource_mut::<ScratchTelemetry>();
            ctx.fill_scratch_telemetry(&mut tlm.rows);
            tlm.renderer_row_count = tlm.rows.len();

            // #3694 — the engine binary's own `build_render_data` scratches
            // (`render/mod.rs`'s own doc names this set as "owned by the
            // caller and cleared on entry"). Appended after
            // `fill_scratch_telemetry`'s rows rather than folded into it:
            // that function only ever sees renderer-owned fields, and
            // `draw_commands` in particular is the quantity five of its
            // own rows (`gpu_instances_scratch`, `previous_models_scratch`,
            // `batches_scratch`, both rigid-motion maps) are `reserve()`d
            // against, so it belongs in the same report even though it
            // lives on `App`, not `VulkanContext`.
            //
            // #4610 — every container field of `App` is either a row here or
            // named, with its reason, in `app_scratch_telemetry_coverage_tests`
            // at the bottom of this file, which derives that set from
            // `main.rs`. The ground-cover collectors, the ground-cover model
            // tier and the handle-dedup sets used to have no row at all.
            let gc = &self.groundcover.collect_scratch;
            tlm.rows.extend([
                vec_row("draw_commands", &self.draw_commands),
                vec_row("groundcover.cover_template_draws", &self.groundcover.cover_template_draws),
                vec_row("groundcover.model_records", &self.groundcover.model_records),
                vec_row("groundcover.model_selection", &self.groundcover.model_selection),
                vec_row("water_commands", &self.water_commands),
                vec_row("gpu_lights", &self.gpu_lights),
                vec_row("light_ids", &self.light_ids),
                vec_row("gpu_fog_volumes", &self.gpu_fog_volumes),
                vec_row("light_sort_scratch", &self.light_sort_scratch),
                vec_row("bone_world", &self.bone_world),
                map_row("skin_offsets", &self.skin_offsets),
                vec_row("groundcover.cells", &self.groundcover.cells),
                vec_row("groundcover.chunks", &self.groundcover.chunks),
                vec_row("groundcover.species", &self.groundcover.species),
                vec_row("groundcover.species_table", &self.groundcover.species_table),
                vec_row("groundcover.disturbers", &self.groundcover.disturbers),
                // `GroundCoverCollectScratch`'s containers, one row each.
                // They live in `groundcover_collect_scratch_rows` so
                // `about_to_wait` stays inside its size pin (#5096).
                set_row("in_use_mesh_scratch", &self.in_use_mesh_scratch),
                set_row("in_use_tex_scratch", &self.in_use_tex_scratch),
            ]);
            tlm.rows.extend(groundcover_collect_scratch_rows(gc));
        }

        // EX-05 / #2736 — mirror the pre-tonemap non-finite pixel counters so
        // the console and bench summary can read them without renderer access.
        if let Some(ref ctx) = self.renderer {
            let ((last_rgb, last_alpha), (total_rgb, total_alpha)) = ctx.image_health();
            let mut health = self
                .world
                .resource_mut::<byroredux_core::ecs::ImageHealth>();
            health.last_non_finite_rgb = last_rgb;
            health.last_non_finite_alpha = last_alpha;
            health.total_non_finite_rgb = total_rgb;
            health.total_non_finite_alpha = total_alpha;
        }

        // EX-08 / #2374 — refresh the cross-subsystem ownership snapshot on the
        // same throttled cadence as the handle counts above. It reuses the
        // scratch sets those already populated rather than re-walking the ECS,
        // so the added per-sample cost is a handful of `len()` calls; off-
        // cadence frames keep the previous sample. The collider census walks
        // every collider, so this sample leaves it out and the readers that
        // want it take it live (#7961).
        if should_refresh_handle_counts {
            let snapshot = crate::ownership_sample::sample_cadence(
                &self.world,
                self.renderer.as_ref(),
                self.in_use_mesh_scratch.len(),
                self.in_use_tex_scratch.len(),
            );
            self.world
                .resource_mut::<byroredux_core::ecs::OwnershipTelemetry>()
                .current = snapshot;
        }

        // Refresh skinned-BLAS coverage stats — captures last frame's
        // dispatches / first-sight / refit counters from the renderer
        // so `skin.coverage` reflects the just-drawn frame. Mirrors the
        // scratch-telemetry pattern; the `failed_entity_ids` Vec is
        // bounded to 16 entries inside `fill_skin_coverage_stats`.
        if let Some(ref ctx) = self.renderer {
            let mut cov = self.world.resource_mut::<SkinCoverageStats>();
            ctx.fill_skin_coverage_stats(&mut cov);
        }
        let live_vulkan_memory = self
            .renderer
            .as_mut()
            .and_then(VulkanContext::sample_live_memory_budget);
        if let Some((usage_bytes, budget_bytes)) = live_vulkan_memory {
            self.world
                .resource_mut::<byroredux_renderer::vulkan::allocator::GpuMemoryBudget>()
                .update_live(usage_bytes, budget_bytes);
        }
        if let Some(ref ctx) = self.renderer {
            let mut integrity = self.world.resource_mut::<RtIntegrityStats>();
            ctx.fill_rt_integrity_stats(&mut integrity);
        }
        if let Some(ref ctx) = self.renderer {
            let mut census = self.world.resource_mut::<ShadowMaskCensus>();
            ctx.fill_shadow_mask_census(&mut census);
        }
        if let Some(ref ctx) = self.renderer {
            ctx.fill_gi_cache_stats(&mut self.world.resource_mut::<byroredux_core::ecs::GiCacheStats>());
            ctx.fill_hair_walk_stats(&mut self.world.resource_mut::<byroredux_core::ecs::HairWalkStats>());
        }

        // Refresh the upscaler line `ctx.upscaler` prints — the FSR provider
        // version and the SDK's own GPU reservation, which live outside
        // `gpu-allocator` and so never appear in `ctx.memory`.
        if let Some(ref ctx) = self.renderer {
            let mut telemetry = self
                .world
                .resource_mut::<byroredux_core::ecs::UpscalerTelemetry>();
            ctx.fill_upscaler_telemetry(&mut telemetry);
        }
        // M39 — what `tex.residency` prints (TXS-TEL-001).
        if let Some(ref mut ctx) = self.renderer {
            let mut telemetry = self
                .world
                .resource_mut::<byroredux_core::ecs::TextureResidencyTelemetry>();
            ctx.fill_texture_residency_telemetry(&mut telemetry);
        }
    }
}
