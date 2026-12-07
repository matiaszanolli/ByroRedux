//! `App::render_one_frame` — the one-frame render driver, split out of
//! `main.rs` under #2731 (TD1-2026-08-12-01) when that file crossed the
//! 2000-LOC threshold.
//!
//! This is the *render* half of the frame: collect draw data, run the
//! upload/BLAS/TLAS work, present, and record the per-phase CPU timings.
//! Its siblings are [`crate::app_step`] (the per-tick streaming and
//! cell-transition steppers) and [`crate::app_events`] (the winit
//! `ApplicationHandler` translation that calls into both). `App` itself,
//! its fields, and its construction stay in `main.rs`.
//!
//! Moved verbatim: the split is a relocation, not a rewrite, so a
//! regression here would have to come from the module boundary rather than
//! from edited logic.

use byroredux_core::ecs::components::groundcover::{GroundCoverDimmer, WindField};
use byroredux_core::ecs::{DebugStats, DeltaTime, ScratchTelemetry};
use byroredux_renderer::shader_constants::GROUNDCOVER_DETAIL_ATLAS_EDGE;
use byroredux_renderer::vulkan::context::FrameInputs;
use byroredux_renderer::ImageSpaceModifier;
use byroredux_ui::{HostClass, MAX_DISTINCT_HOST_METHOD_NAMES};
use std::time::Instant;
use winit::event_loop::ActiveEventLoop;

use crate::helpers::world_resource_set;
use crate::render::{RenderScene, build_render_data};
use crate::streaming;
use crate::systems::compute_underwater_frame;
use crate::App;
use crate::{
    apply_debug_ui_outputs, build_debug_ui_snapshot, build_interaction_prompt, setting_bool,
};

fn host_method_diagnostic_key(menu_name: &str, method: &str) -> (String, String) {
    (menu_name.to_owned(), method.to_owned())
}

/// M48 GUI-HOST-004 — what an H3 / H4 diagnostic says about the call's class: H3 with the
/// method's Phase 0 target (and the canonical API an H1 target acts through, or the H2 reason),
/// H4 as absent from the profile's catalog.
fn host_class_diagnostic(call: &byroredux_ui::ScaleformHostCall) -> String {
    let catalog = byroredux_ui::ScaleformHostCatalog::for_profile(call.profile);
    match (call.class, catalog.behaviour(&call.method)) {
        (HostClass::Unserved, Some(behaviour)) => {
            let why = match behaviour.target {
                HostClass::Placeholder => behaviour.reason,
                _ => behaviour.canonical_api,
            };
            format!("{} {} (Phase 0 target {}: {why})", call.class.code(), call.class.label(), behaviour.target.code())
        }
        (HostClass::Unknown, _) => format!("{} {}: not in the {:?} catalog", call.class.code(), call.class.label(), call.profile),
        (class, _) => format!("{} {}", class.code(), class.label()),
    }
}

/// M48 GUI-OPS-002 — mirror the open movies' host-call reports for `ui.host`.
fn mirror_host_reports(
    world: &byroredux_core::ecs::World,
    reports: &std::collections::HashMap<String, (String, byroredux_ui::HostCallReport)>,
) {
    if let Some(mut mirror) = world.try_resource_mut::<crate::menu_stack::ScaleformHostReports>() {
        mirror.0 = reports.iter().map(|(menu, (_, report))| (menu.clone(), report.clone())).collect();
    }
}

/// M39 — the live `render.texture_streaming` mode; the registry default
/// stands in for a world with no settings registry.
pub(crate) fn texture_streaming_mode(
    world: &byroredux_core::ecs::World,
) -> byroredux_core::settings::builtin::TextureStreamingMode {
    use byroredux_core::settings::builtin::{TextureStreamingMode, TEXTURE_STREAMING_DEFAULT};
    let choice = crate::setting_choice(world, byroredux_debug_ui::TEXTURE_STREAMING_SETTING_ID);
    choice
        .and_then(|choice| TextureStreamingMode::from_choice(&choice))
        .unwrap_or(TEXTURE_STREAMING_DEFAULT)
}

/// M39 — the texture streaming mode; the re-reads promotions asked for
/// (landed into the promotion queue, new ones started); then this frame's
/// queued promotions. Runs before `draw_frame`, so the new images'
/// descriptor writes reach this frame's slot at `begin_frame`. The streamer
/// is created the first frame a texture has been installed at its floor, so
/// `Auto` costs a game with no BA2 DX10 textures nothing. Extracted from
/// `render_one_frame` per the #5096 size-pin discipline.
fn push_texture_streaming(
    world: &byroredux_core::ecs::World,
    streamer: &mut Option<crate::texture_streamer::TextureStreamer>,
    ctx: &mut byroredux_renderer::VulkanContext,
    draws: &[byroredux_renderer::DrawCommand],
    frame: &crate::render::RenderFrameView,
) {
    let mode = texture_streaming_mode(world);
    let build_provider = || crate::asset_provider::build_texture_provider(&crate::cli_args::effective_args());
    if mode.enabled() && streamer.is_none() && ctx.texture_registry.has_streamed_textures() {
        *streamer = Some(crate::texture_streamer::TextureStreamer::new(build_provider()));
    }
    // #7144 — the streamer's provider outlives cell transitions; rebuild it once an archive was
    // replaced on disk, so its promotions and the floors read the same file.
    let generation = crate::asset_provider::archive_replacements();
    if let Some(streamer) = streamer.as_mut()
        && streamer.refresh_provider(generation, build_provider)
    {
        log::info!(
            "texture streamer: an archive was replaced on disk; its provider was rebuilt, and \
             textures floored from the old file keep the levels they hold"
        );
    }
    // #7380 — compare the generation of the floor's provider with the generation of the
    // streamer's provider. A replacement discovered during that rebuild can move the counter.
    // No floor is recorded while a provider has an unstable archive snapshot.
    let promotable_generation = streamer.as_ref().map_or(Some(generation), |streamer| streamer.provider_generation());
    ctx.texture_registry
        .set_source_generation_counter(crate::asset_provider::archive_replacement_counter());
    ctx.texture_registry.set_promotable_generation(
        promotable_generation.unwrap_or(byroredux_renderer::TextureRegistry::UNSTABLE_SOURCE_GENERATION),
    );
    let budget_override_mib =
        crate::setting_number(world, byroredux_debug_ui::TEXTURE_BUDGET_MIB_SETTING_ID, 0.0)
            .max(0.0) as u64;
    // The budget before the pass that spends it (TXS-BUD-008).
    ctx.prepare_texture_streaming(mode, budget_override_mib);
    if let Some(streamer) = streamer.as_mut() {
        if mode.enabled() {
            streamer.update_wanted(draws, ctx, frame.camera_pos, frame.camera_fov_y);
        }
        streamer.step(&mut ctx.texture_registry, &world.resource::<crate::worker_pool::WorkerPool>());
    }
    ctx.flush_texture_streaming();
    if let Some(streamer) = streamer.as_mut() {
        let pose = (frame.camera_pos, frame.cam_forward, frame.camera_fov_y);
        streamer.observe_settle(&ctx.texture_registry, pose);
    }
}

/// #6197 — publish the terrain parallax settings to every live LAND tile:
/// the metre settings, converted to world units here and nowhere else.
/// Either setting at 0 turns the effect off (depth 0 on the GPU). Extracted
/// from `render_one_frame` per the #5096 size-pin discipline.
fn push_terrain_parallax(
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::VulkanContext,
) {
    use byroredux_core::lighting::BETHESDA_UNITS_PER_METER as UNITS_PER_M;
    use byroredux_debug_ui::{
        TERRAIN_PARALLAX_DEPTH_DEFAULT_M, TERRAIN_PARALLAX_DEPTH_SETTING_ID,
        TERRAIN_PARALLAX_RANGE_DEFAULT_M, TERRAIN_PARALLAX_RANGE_SETTING_ID,
    };
    let depth_m = crate::setting_number(
        world,
        TERRAIN_PARALLAX_DEPTH_SETTING_ID,
        TERRAIN_PARALLAX_DEPTH_DEFAULT_M,
    );
    let range_m = crate::setting_number(
        world,
        TERRAIN_PARALLAX_RANGE_SETTING_ID,
        TERRAIN_PARALLAX_RANGE_DEFAULT_M,
    );
    let on = depth_m > 0.0 && range_m > 0.0;
    ctx.set_terrain_parallax(
        if on { depth_m * UNITS_PER_M } else { 0.0 },
        0.5 * range_m * UNITS_PER_M,
        range_m * UNITS_PER_M,
    );
}

/// #4052 — EXAL ground cover §11.1. Stand the harness up on the first frame
/// with a device, then publish this frame's resident exterior terrain cells.
/// Both are no-ops without `--bench-groundcover-sampling`. (Extracted from
/// `render_one_frame` to keep it inside its size pin, #5096 / #6143.)
fn drive_groundcover_bench(
    config: Option<crate::bench::GroundcoverBenchConfig>,
    started: &mut bool,
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::VulkanContext,
) {
    let Some(config) = config else {
        return;
    };
    if !*started {
        *started = true;
        if let Err(error) =
            ctx.enable_groundcover_bench(config.samples_per_thread, config.blades_per_chunk)
        {
            log::error!("--bench-groundcover-sampling: setup failed: {error:#}");
        }
    }
    ctx.set_groundcover_bench_cells(collect_groundcover_bench_cells(world));
}

/// Mirror the material table's per-frame counters into `ScratchTelemetry`.
///
/// #1428 added a `debug_assert_eq!` on the overflow count to catch any frame
/// that silently degraded over-cap materials to slot 0. #2795 removed it:
/// exceeding `MAX_MATERIALS` is a supported, documented degrade —
/// `MaterialTable::intern_by_hash` already fires a `Once`-gated `log::warn!` on
/// first overflow and routes every over-cap material to the neutral-default
/// slot 0 for the rest of the session (see `docs/engine/memory-budget.md`) —
/// not a bug to crash a debug build over. `MAX_INSTANCES` made the same call
/// for the same reason (#956/#992, also documented there). The `ctx.scratch`
/// console command and this telemetry still surface the per-frame overflow
/// count in every build.
fn publish_material_table_telemetry(
    world: &byroredux_core::ecs::World,
    material_table: &byroredux_renderer::MaterialTable,
) {
    let mut tlm = world.resource_mut::<ScratchTelemetry>();
    tlm.materials_unique = material_table.unique_user_count();
    tlm.materials_interned = material_table.interned_count();
    tlm.materials_overflow = material_table.overflow_count();
}

/// Push the terrain distance-softening reach onto every live tile. The setting
/// (0 = off) moves the point of full softening inward from the full-detail
/// ring's edge — about `radius_load + 0.5` cells from the camera — so a higher
/// value starts the fade earlier. No exterior streaming session → off.
fn push_terrain_lod_soften(
    world: &byroredux_core::ecs::World,
    streaming: Option<&crate::streaming::WorldStreamingState>,
    ctx: &mut byroredux_renderer::VulkanContext,
) {
    use byroredux_core::math::coord::EXTERIOR_CELL_UNITS;
    use byroredux_debug_ui::{TERRAIN_LOD_SOFTEN_DEFAULT, TERRAIN_LOD_SOFTEN_SETTING_ID};
    let amount = crate::setting_number(
        world,
        TERRAIN_LOD_SOFTEN_SETTING_ID,
        TERRAIN_LOD_SOFTEN_DEFAULT,
    )
    .clamp(0.0, 1.0);
    let end = match streaming {
        Some(state) if amount > 0.0 => {
            let ring_edge = (state.radius_load as f32 + 0.5) * EXTERIOR_CELL_UNITS;
            terrain_lod_soften_end(ring_edge, amount)
        }
        _ => 0.0,
    };
    ctx.set_terrain_lod_soften_end(end);
}

/// How far inward from the ring edge full softening moves at setting 1, as a
/// fraction of the ring edge. At setting 1 the near terrain is fully softened
/// at `1 - this` = 0.65 of the ring edge, and (the shader ramping up from
/// `TERRAIN_LOD_SOFTEN_ONSET_FRACTION` of that) starts softening at ~0.325 of
/// it. A starting point to tune by eye, not a measured property.
const TERRAIN_LOD_SOFTEN_REACH_SHRINK: f32 = 0.35;

/// The camera distance of full softening for a `0..=1` setting `amount` and a
/// full-detail `ring_edge` distance (the setting-to-distance mapping the shader
/// reads as `terrainTile.lodSoftenEnd`).
fn terrain_lod_soften_end(ring_edge: f32, amount: f32) -> f32 {
    ring_edge * (1.0 - TERRAIN_LOD_SOFTEN_REACH_SHRINK * amount)
}

/// Ensure the terrain-side Tier-3 detail atlas represents the active engine
/// blade palette. It is a persistent bindless allocation whose image is
/// replaced in place when a worldspace changes palette; terrain tiles receive
/// the handle through their existing SSBO row.
fn publish_groundcover_detail_atlas(
    world: &byroredux_core::ecs::World,
    atlas_state: &mut Option<(u32, u64)>,
    ctx: &mut byroredux_renderer::VulkanContext,
) {
    // #4609 — signature first, O(species): the steady-state frame reuses
    // the published image in place and never builds the pixel buffer (and
    // its per-texel `powf` calls) just to compare a signature against it.
    let (signature, species_count) =
        crate::render::groundcover::groundcover_detail_atlas_signature(world);
    if let Some((handle, cached)) = *atlas_state
        && cached == signature {
            ctx.set_groundcover_detail_atlas(handle, species_count);
            return;
        }
    let atlas = crate::render::groundcover::build_groundcover_detail_atlas(world);
    let edge = GROUNDCOVER_DETAIL_ATLAS_EDGE;
    let height = edge * atlas.species_count.max(1);
    if ctx.allocator.is_none() {
        return;
    }
    let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
    let handle = match *atlas_state {
        Some((handle, signature)) if signature == atlas.signature => handle,
        Some((handle, _)) => {
            match ctx
                .texture_registry
                .update_rgba(upload_ctx, handle, edge, height, &atlas.pixels)
            {
                Ok(()) => {
                    *atlas_state = Some((handle, atlas.signature));
                    handle
                }
                Err(error) => {
                    log::warn!(target: "engine::groundcover", "failed to refresh Tier-3 detail atlas: {error:#}");
                    return;
                }
            }
        }
        None => match ctx
            .texture_registry
            .register_rgba(upload_ctx, edge, height, &atlas.pixels)
        {
            Ok(handle) => {
                *atlas_state = Some((handle, atlas.signature));
                handle
            }
            Err(error) => {
                log::warn!(target: "engine::groundcover", "failed to create Tier-3 detail atlas: {error:#}");
                return;
            }
        },
    };
    ctx.set_groundcover_detail_atlas(handle, atlas.species_count);
}

impl App {
    /// Phase 14 — pulled out of the original `WindowEvent::RedrawRequested`
    /// arm so the game loop can call it directly from `about_to_wait`
    /// instead of routing through `request_redraw()` → wait for the
    /// compositor's frame-callback → `RedrawRequested`. On Wayland +
    /// winit 0.30, that round-trip gates the engine at the
    /// compositor's pace (~18 FPS in the observed Sleeping Giant Inn
    /// reading) regardless of `ControlFlow::Poll`. Drawing from
    /// `about_to_wait` bypasses the gate; combined with MAILBOX
    /// present mode the compositor still vsyncs presentation but
    /// the render loop runs uncapped.
    pub(crate) fn render_one_frame(&mut self, event_loop: &ActiveEventLoop) {
        // Phase 15 — bracket render_one_frame in three phases
        // so the egui Metrics panel can pin which one of
        // pre-draw / draw_frame call / post-draw is hiding the
        // ~30 ms we still can't see (Phase-14 surfaced
        // render_one_frame's total wall as ~47 ms while the
        // GPU + per-call CPU brackets sum to ~18 ms).
        let rof_pre_t0 = Instant::now();
        // #3674 (PERF-D9-2026-08-30-01) — captured HERE, at the true start
        // of the frame, not re-derived later after `draw_frame` has already
        // run. `between_frames_ms` is documented as the wall time between
        // frames — "if `acquire_ms` is small but this is large, the
        // bottleneck is outside the engine's render path" — which only
        // holds if the sample is taken before this frame's own render work
        // starts. Re-reading `last_redraw_end.elapsed()` after `draw_frame`
        // returns (the pre-fix site) silently folded `rof_pre_draw` +
        // `rof_draw_call` into the "outside the engine" bucket every frame.
        let between_frames_ns = self
            .last_redraw_end
            .map(|t| t.elapsed().as_nanos() as u64)
            .unwrap_or(0);
        let mut rof_pre_draw_ns: u64 = 0;
        let mut rof_draw_call_ns: u64 = 0;
        // Phase 4 — populate the panel snapshot from the
        // World, run egui (gets `PanelOutputs` back), apply
        // those outputs, then stash the FullOutput +
        // egui::Context for the renderer to consume.
        //
        // #1376: build_debug_ui_snapshot deep-clones two BTreeMaps +
        // a Vec of Strings every frame. Gate those diagnostics on
        // `visible`; while the operator overlay is hidden only the player
        // HUD fields are populated (interaction prompt, HUD settings,
        // vitals, objectives). #4612: the objective list is lent from
        // `objective_hud_cache` and handed back after the UI pass.
        if let Some(visible) = crate::studio_host::take_overlay_request(&self.world)
            && let Some(ui) = self.debug_ui.as_mut() {
                ui.set_visible(visible);
            }
        self.present_modal_pages();
        self.step_fallout_level_up();
        self.step_skyrim_console();
        // M48 Phase 1 — UI extent, the console's ui.open / ui.close, the registry.
        self.step_loading_movie();
        self.step_loading_document();
        self.step_menus();
        let document_items_open = self.ui.menu_documents.iter().any(|document| {
            document.oblivion_items.is_some() || document.fallout_inventory.is_some() || document.fallout_container.is_some() || document.fallout_barter.is_some() || document.fallout_recipe.is_some() || document.fallout_vats.is_some()
        });
        let items_menu_open = document_items_open || self.ui.skyrim_items.is_some() || self.ui.fo4_container.is_some();
        let level_up_open = self.ui.menu_documents.iter().any(|document| document.fallout_level_up.is_some());
        let pause_open = self.ui.menu_documents.iter().any(|document| document.name == crate::menuxml_pause::MENU);
        let mut snapshot = if self
            .debug_ui
            .as_ref()
            .is_some_and(|ui| ui.visible || ui.game_menu_visible())
        {
            let include_inventory = self
                .debug_ui
                .as_ref()
                .is_some_and(byroredux_debug_ui::DebugUiState::inventory_menu_visible);
            let include_dialogue = self
                .debug_ui
                .as_ref()
                .is_some_and(byroredux_debug_ui::DebugUiState::dialogue_menu_visible);
            build_debug_ui_snapshot(
                &self.world,
                self.debug_ui_refresh_entities,
                include_inventory,
                include_dialogue,
            )
        } else {
            hud_only_snapshot(&self.world, &mut self.ui.objective_hud_cache)
        };
        // Benchmark screenshots are renderer evidence rather than gameplay
        // captures, so the HUD stays out of them — but only while the
        // finite bench window is actually open. `harness_active` follows
        // the summary latch (the `--screenshot` capture path fires before
        // it flips, so those PNGs keep their established HUD-free look),
        // and a `--bench-hold` interactive tail is an inspection session
        // by bench.rs's own contract — there the HUD, like the interaction
        // prompt (which was never gated), is legitimate smoke evidence.
        // Without the target check this would suppress the HUD in every
        // ordinary non-bench session too, since `harness_active` only
        // means "the summary hasn't printed".
        let bench_window_open = self.bench.frames_target.is_some()
            && crate::bench::harness_active(self.bench.summary_printed);
        if bench_window_open {
            strip_gameplay_hud(&mut snapshot, &mut self.ui.objective_hud_cache);
        }
        self.debug_ui_refresh_entities = false;
        if !self.ui.loading_movie.as_ref().is_some_and(|movie| movie.ready)
            && !self.ui.menu_documents.iter().any(|doc| doc.code == crate::menuxml_loading::CODE)
        {
            snapshot.game.loading_tip = self.loading_screen.tip().map(str::to_owned);
        }
        if self.loading_screen.active() || items_menu_open || pause_open || level_up_open {
            strip_gameplay_hud(&mut snapshot, &mut self.ui.objective_hud_cache);
            snapshot.game.interaction_prompt = None;
        }

        self.present_player_messages(level_up_open);

        let (egui_frame, outputs) =
            if let (Some(ref mut ui), Some(win)) = (self.debug_ui.as_mut(), self.window.as_ref()) {
                let outputs = ui.run(win, &snapshot);
                let frame = ui.take_output().map(|out| (ui.egui_ctx.clone(), out));
                (frame, outputs)
            } else {
                (None, byroredux_debug_ui::PanelOutputs::default())
            };
        self.ui.objective_hud_cache
            .give_back(snapshot.game.objectives.take());

        let (resume_game, quit_game) = apply_debug_ui_outputs(
            &mut self.world,
            outputs,
            &mut self.debug_ui_refresh_entities,
            self.debug_ui.as_mut(),
        );
        if resume_game {
            self.resume_from_game_menu();
        }
        if quit_game {
            self.shutdown_discarding_egui_frame(event_loop, egui_frame);
            return;
        }

        let camera_position = self.interpolated_camera_position();
        self.prepare_actor_interpolation();
        if let Some(ref mut ctx) = self.renderer {
            if let Some((egui_ctx, output)) = egui_frame {
                ctx.submit_egui_frame(egui_ctx, output);
            }
            let is_benching = self.bench.frames_target.is_some();

            let brd_t0 = Instant::now();
            let mut frame = build_render_data(
                RenderScene {
                    world: &self.world,
                    camera_position,
                    actor_offsets: self.fixed_simulation.as_ref().and_then(|clock| clock.actor_offsets()),
                },
                &mut self.draw_commands,
                &mut self.groundcover.cover_template_draws,
                &mut self.water_commands,
                &mut self.gpu_lights,
                &mut self.light_ids,
                &mut self.gpu_fog_volumes,
                &mut self.light_sort_scratch,
                &mut self.bone_world,
                &mut self.skin_offsets,
                &mut self.skin_slot_pool,
                &mut self.material_table,
                ctx.particle_quad_handle,
            );
            if is_benching {
                self.bench.build_render_ns += brd_t0.elapsed().as_nanos() as u64;
            }
            // #3231/#3244 — stage this frame's morph weights for every live
            // `MorphSlot`; draw_frame publishes them after its fence wait.
            // Independent of
            // `build_render_data` above (see `render::update_morph_weights`'s
            // doc) — needs `&mut ctx`, which `build_render_data` doesn't take.
            crate::render::update_morph_weights(&self.world, ctx);
            // #6195 — bind terrain height maps that finished generating.
            crate::terrain_height::apply_ready_heights(&self.world, ctx);
            crate::worker_pool::sample_frame(&self.world);

            // #4052 — EXAL ground cover §11.1; no-ops without `--bench-groundcover-sampling`.
            drive_groundcover_bench(
                self.groundcover.bench,
                &mut self.groundcover.bench_started,
                &self.world,
                ctx,
            );
            publish_material_table_telemetry(&self.world, &self.material_table);

            // Defer the rebuild while a streaming batch is in progress — but only
            // for a bounded time, or a long load (FO4's default radius 12) keeps
            // the ground and water masked for its whole duration.
            let batch_in_progress = self
                .streaming
                .as_ref()
                .is_some_and(streaming::WorldStreamingState::geometry_batch_in_progress);
            if batch_in_progress && ctx.mesh_registry.is_geometry_dirty() {
                self.geometry_deferred_since
                    .get_or_insert_with(std::time::Instant::now);
            } else {
                self.geometry_deferred_since = None;
            }
            let defer_geometry_rebuild = crate::streaming_helpers::defer_geometry_rebuild(
                batch_in_progress,
                self.geometry_deferred_since.map(|since| since.elapsed()),
            );
            // #3298 — an already-running chunked rebuild must keep advancing
            // every frame regardless of `defer_geometry_rebuild`: that gate
            // only decides whether to *start* a new rebuild once the current
            // streaming transaction settles, not whether one already in
            // flight should keep copying. Gating the advance call on it too
            // would stall an in-flight copy indefinitely the moment another
            // streaming transaction (e.g. a second boundary crossing) begins
            // before the first rebuild's chunks finish.
            let rebuild_in_progress = ctx.mesh_registry.geometry_rebuild_in_progress();
            if rebuild_in_progress
                || (ctx.mesh_registry.is_geometry_dirty() && !defer_geometry_rebuild)
            {
                // Only a rebuild that starts here consults the headroom, so
                // read it fresh then and skip the query while one advances.
                let live_budget = if rebuild_in_progress {
                    None
                } else {
                    ctx.live_memory_budget()
                };
                if let Err(e) = ctx.mesh_registry.rebuild_geometry_ssbo(
                    &ctx.device,
                    ctx.allocator.as_ref().unwrap(),
                    &ctx.graphics_queue,
                    ctx.transfer_pool,
                    ctx.device_caps.ray_query_supported,
                    live_budget,
                ) {
                    log::warn!("Failed to rebuild geometry SSBO: {e}");
                }
            }
            if ctx.mesh_registry.is_geometry_dirty() {
                // Cell/LOD application appends CPU-side global geometry a few
                // meshes at a time. Until the coherent batched rebuild lands,
                // keep those tail ranges out of raster and TLAS; otherwise the
                // old bound SSBO is indexed past its end. Existing resident
                // meshes keep rendering while the transaction progresses.
                for command in &mut self.draw_commands {
                    if !ctx.mesh_registry.is_geometry_resident(command.mesh_handle) {
                        command.in_raster = false;
                        command.in_tlas = false;
                    }
                }
                self.water_commands
                    .retain(|command| ctx.mesh_registry.is_geometry_resident(command.mesh_handle));
            }

            // #7152 — TSD-4.1 terrain patches for this frame's compute pass.
            // #7562 — after the rebuild step: the compute reads each base
            // cell's vertices from the bound buffer, so a cell the rebuild has
            // not reached stages no patch.
            crate::terrain_patches::push_terrain_patches(&self.world, ctx, &mut self.draw_commands);

            // Creation-era loading cover (Skyrim/FO4 LSCR model): the
            // stage owns the frame while the cover is up — only its
            // meshes draw, under its own fixed camera, while the
            // destination cell streams in invisibly behind it. The legacy
            // image cover composites differently (a fullscreen UI quad)
            // and never enters this branch.
            if let Some(stage) = self.loading_screen.active_stage() {
                stage.filter_frame_draws(&mut self.draw_commands, &mut self.water_commands);
                // #5055 — the identity vec is filtered with the lights so the
                // two stay parallel; a plain `retain` cannot touch both, so
                // compact by index (order-preserving, `GpuLight` is `Copy`).
                debug_assert_eq!(self.gpu_lights.len(), self.light_ids.len());
                let mut kept = 0usize;
                for reader in 0..self.gpu_lights.len() {
                    if stage.keeps_light(&self.gpu_lights[reader]) {
                        self.gpu_lights[kept] = self.gpu_lights[reader];
                        self.light_ids[kept] = self.light_ids[reader];
                        kept += 1;
                    }
                }
                self.gpu_lights.truncate(kept);
                self.light_ids.truncate(kept);
                self.gpu_fog_volumes.clear();
                stage.apply_to_frame(&mut frame);
            }

            // #4180 — static-BLAS recovery no longer runs here. It was two
            // fence-waited one-time submits per batch inside the render driver;
            // it is now `App::step_static_blas_restore`, a between-frames step
            // under the streaming deadline. It reads the `draw_commands` this
            // frame leaves behind, after the residency filter above has run.

            world_resource_set::<DebugStats>(&self.world, |s| {
                s.draw_command_count = self.draw_commands.len() as u32;
                s.raster_draw_command_count = frame.raster_draw_count;
            });
            // #4053 — the bench summary prints from `about_to_wait`, long
            // after `frame` is gone, so the TLAS-membership verdicts have to
            // be carried out of it here.
            self.tlas_policy = frame.tlas_policy;

            // #4054 / #4055 — EXAL ground cover. Collected here rather than in
            // `build_render_data` because the chunk records carry
            // `GpuInstance.vertex_offset`, which only the live `MeshRegistry`
            // can resolve, and #4052 settled that it must be resolved every
            // frame (the registry compacts).
            // While the loading stage owns the frame there is no world camera to
            // collect against, so ground cover stages nothing, as in an interior.
            // Skipping `prepare` instead re-dispatches the last exterior frame's
            // chunks over the destination's rebuilt SSBO: a GPU hang (#6608). The
            // bench feature and the cover are incompatible by construction.
            let groundcover_off =
                self.groundcover.off || self.loading_screen.active_stage().is_some();
            collect_and_prepare_groundcover(
                &self.world,
                ctx,
                &frame,
                GroundCoverScratch {
                    residency: &mut self.groundcover.residency,
                    collect: &mut self.groundcover.collect_scratch,
                    cells: &mut self.groundcover.cells,
                    chunks: &mut self.groundcover.chunks,
                    species: &mut self.groundcover.species,
                    species_table: &mut self.groundcover.species_table,
                    species_table_signature: &mut self.groundcover.species_table_signature,
                    disturbers: &mut self.groundcover.disturbers,
                    detail_atlas: &mut self.groundcover.detail_atlas,
                    truncation_logged: &mut self.groundcover.truncation_logged,
                    debug_points: self.groundcover.debug_points,
                    off: groundcover_off,
                },
            );

            // #4413 — the authored-model tier, fed the template draws
            // `build_render_data` just built (their materials are interned in
            // this frame's table, which `draw_frame` has not uploaded yet).
            prepare_groundcover_models(
                &self.world,
                ctx,
                &mut self.groundcover.cover_template_draws,
                &mut self.groundcover.model_records,
                &mut self.groundcover.model_selection,
                &self.groundcover.collect_scratch.cell_covers,
                &mut self.groundcover.model_records_key,
                groundcover_off,
            );

            // Tick and render the UI overlay. The Oblivion MenuXml HUD
            // (M48.4) owns the overlay when live; otherwise this is the
            // Ruffle SWF player.
            let ui_t0 = Instant::now();
            let loading = self.loading_screen.active();
            let loading_layer = self.ui.loading_movie.as_ref().map(|movie| movie.layer.as_str());
            let mut ui_textures: Vec<u32> = if let Some(movie) = self.video.tick(ctx, &self.world) {
                vec![movie]
            } else if loading && loading_layer.is_none() {
                self.loading_screen.texture().into_iter().collect()
            } else if !loading && (document_items_open || pause_open || level_up_open) {
                Vec::new()
            } else if !loading && let Some(hud) = self.ui.hud.as_mut() {
                // The HUD control resource is copied out first, keeping the
                // tick function parameter-clean (`self.world` and `self.ui`
                // are disjoint fields).
                let control = self
                    .world
                    .try_resource::<crate::hud::HudControl>()
                    .map(|control| *control)
                    .unwrap_or_default();
                tick_hud_overlay(hud, &self.world, ctx, frame.cam_forward, &control)
                    .into_iter()
                    .collect()
            } else {
                tick_ui_overlay(
                    &self.world,
                    ctx,
                    &mut self.ui.manager,
                    frame.cam_forward,
                    self.ui.scaleform_hud.as_mut().filter(|_| !loading),
                    UiOverlayState {
                        only_layer: loading_layer,
                        hide_gameplay_hud: items_menu_open,
                        dropped_host_calls: &mut self.ui.dropped_host_calls,
                        host_reports: &mut self.ui.host_reports,
                        movie_calls: &mut self.ui.movie_calls,
                        reported_host_methods: &mut self.ui.reported_host_methods,
                        reported_host_methods_capped: &mut self.ui.reported_host_methods_capped,
                    },
                )
            };
            // M48 GUI-PAGE-004 — the dialogue document (S2) composites over the HUD / movies.
            let video = self.video.active();
            crate::menuxml_document::composite(
                &mut self.ui.menu_documents,
                ctx,
                |document| !video && (!loading || document.code == crate::menuxml_loading::CODE),
                &mut ui_textures,
            );
            if is_benching {
                self.bench.ui_ns += ui_t0.elapsed().as_nanos() as u64;
            }

            let is_interior = self
                .world
                .try_resource::<crate::components::CellLightingRes>()
                .is_some_and(|l| l.is_interior);
            let clear_color = if is_interior || self.loading_screen.active_stage().is_some() {
                // The stage cover renders its model on plain black, the
                // same treatment an interior gets.
                [0.0, 0.0, 0.0, 1.0]
            } else {
                byroredux_core::types::Color::CORNFLOWER_BLUE.as_array()
            };
            let render_t0 = Instant::now();
            let mut frame_timings = Some(byroredux_renderer::FrameTimings::default());
            let (pending_with_data, mut pending_for_requeue) =
                drain_skin_slot_uploads(&self.world, &mut self.skin_slot_pool);
            // Phase 15 — close pre-draw bracket, open draw-call.
            rof_pre_draw_ns = rof_pre_t0.elapsed().as_nanos() as u64;
            let rof_draw_call_t0 = Instant::now();
            let dof = byroredux_renderer::DofView {
                aperture: frame.aperture,
                focus_dist: frame.focus_dist,
                cam_right: frame.cam_right,
                cam_up: frame.cam_up,
                cam_forward: frame.cam_forward,
                proj_mat: frame.proj_mat,
                camera_near: frame.camera_near,
                camera_far: frame.camera_far,
                camera_fov_y: frame.camera_fov_y,
            };
            apply_pending_debug_requests(&self.world, ctx);
            // REND-#1451 — push live point/spot attenuation tuning
            // (LightTuning resource, mutated by the `light.atten`
            // console command) into the renderer so the controlled
            // bench can sweep the knee / A/B the legacy model without a
            // rebuild. Absent resource → renderer keeps its defaults.
            if let Some(lt) = self.world.try_resource::<crate::components::LightTuning>() {
                ctx.light_atten_knee = lt.knee_frac;
                ctx.light_atten_legacy = lt.legacy;
            }
            // #6196 — the terrain height-blend band, from the settings
            // slider, onto every live tile (no-op upload when unchanged).
            ctx.set_terrain_height_blend_band(crate::setting_number(
                &self.world,
                byroredux_debug_ui::TERRAIN_HEIGHT_BLEND_BAND_SETTING_ID,
                byroredux_debug_ui::TERRAIN_HEIGHT_BLEND_BAND_DEFAULT,
            ));
            // #6197 — terrain parallax settings onto every live tile.
            push_terrain_parallax(&self.world, ctx);
            // M39 — texture streaming (before `draw_frame`).
            push_texture_streaming(
                &self.world,
                &mut self.texture_streamer,
                ctx,
                &self.draw_commands,
                &frame,
            );
            // Terrain distance softening: the camera distance at which the
            // full-detail terrain is fully softened toward the LOD look.
            push_terrain_lod_soften(&self.world, self.streaming.as_ref(), ctx);
            // Stage 1 — same push pattern for the color pipeline
            // (ExposureTuning, mutated by `exposure` / `tonemap`). Absent
            // resource → renderer keeps its config-seeded state.
            if let Some(exposure) = self
                .world
                .try_resource::<crate::components::ExposureTuning>()
            {
                ctx.post_state.exposure_auto = exposure.auto;
                ctx.post_state.exposure_fixed = exposure.fixed_exposure;
                ctx.post_state.exposure_compensation_stops = exposure.compensation_stops;
                ctx.post_state.exposure_adaptation_seconds = exposure.adaptation_seconds;
                ctx.post_state.tonemap = if exposure.agx {
                    byroredux_renderer::TonemapOp::Agx
                } else {
                    byroredux_renderer::TonemapOp::Aces
                };
            }
            // The Creation-era loading cover pins its exposure instead of
            // adapting: the cover frame is ~95% pure black behind one lit
            // model, and the auto meter (geometric-mean EV100) reads that
            // as near-darkness and rides its ceiling clamp, blowing the
            // model out into a bloom blob. The original menus meter their
            // load screens themselves; `STAGE_EXPOSURE_LINEAR` is this
            // backend's pinned equivalent. This override sits AFTER the
            // ExposureTuning push so the cover wins for exactly the cover
            // frames; auto adaptation resumes (0.5 s τ) on the first
            // destination frame.
            if self.loading_screen.active_stage().is_some() {
                ctx.post_state.exposure_auto = false;
                ctx.post_state.exposure_fixed = crate::loading_screen::STAGE_EXPOSURE_LINEAR;
            }
            let frame_time_delta_ms = self
                .world
                .try_resource::<DeltaTime>()
                .map_or(1000.0 / 60.0, |delta| delta.0 * 1000.0);
            // The same canonical EXAL/WTHR wind that drives foliage and water
            // now drives combustion advection. Keep the source contract in
            // world units here; the shader adds it to local fire/smoke flow
            // during backtracing instead of integrating weather repeatedly
            // into the transported velocity image.
            let wind = self
                .world
                .try_resource::<WindField>()
                .map(|wind| *wind)
                .unwrap_or_default();
            let wind = if wind.is_well_formed() {
                wind
            } else {
                WindField::CALM
            };
            let wind_params = [
                wind.direction[0],
                wind.direction[1],
                wind.speed.max(0.0),
                wind.gust_amplitude.max(0.0),
            ];
            let wind_gust = [wind.gust_frequency.max(0.0), 0.0, 0.0, 0.0];
            // #3861 — one type now, so this is a read, not a 14-field copy.
            // It used to spell out every field from the scripting struct into
            // the renderer struct; a fifteenth IMAD field added to both
            // definitions but forgotten here would simply never reach the GPU,
            // with nothing to fail.
            let image_space_modifier = self
                .world
                .try_resource::<byroredux_scripting::CinematicPresentationState>()
                .map_or_else(ImageSpaceModifier::default, |state| {
                    state.image_space_modifier_frame
                });
            let frame_before_draw = ctx.frame_counter;
            let draw_result = ctx.draw_frame(FrameInputs {
                interior_cell_root: self.world
                    .try_resource::<crate::cell_loader::CurrentCellRoot>()
                    .and_then(|root| root.0),
                clear_color,
                view_proj: &frame.view_proj,
                draw_commands: &self.draw_commands,
                lights: &self.gpu_lights,
                light_ids: &self.light_ids,
                fog_volumes: &self.gpu_fog_volumes,
                bone_world: &self.bone_world,
                skin_offsets: &self.skin_offsets,
                skin_slot_bound_bones: self.skin_slot_pool.slot_bound_bones(),
                bind_inverse_pending_uploads: &pending_with_data,
                materials: self.material_table.materials(),
                has_effect_soft_material: frame.has_effect_soft_material,
                camera_pos: frame.camera_pos,
                render_origin: frame.render_origin,
                ambient_color: frame.ambient,
                fog_color: frame.fog_color,
                fog_near: frame.fog_near,
                fog_far: frame.fog_far,
                // Base-fog strength (`crate::fog::BASE_FOG_STRENGTH`) — the
                // single place the world's fitted medium becomes the
                // renderer's fog inputs, so every producer (XCLL ramp fit,
                // weather blend, FO4/FO76 authored height profiles, cell
                // transitions) scales identically.
                fog_extinction_per_meter: frame.fog_medium.extinction_per_meter
                    * crate::fog::BASE_FOG_STRENGTH,
                fog_single_scatter_albedo: frame.fog_medium.single_scatter_albedo,
                fog_coverage: frame.fog_medium.coverage,
                // #3956 — already carries the engine default when the weather
                // authored no height profile, so the renderer never branches.
                fog_scale_height_meters: frame.fog_medium.scale_height_meters,
                fog_clip: frame.fog_clip,
                fog_power: frame.fog_power,
                fog_height_reference: frame.fog_height_reference,
                wind_params,
                wind_gust,
                ui_texture_handles: &ui_textures,
                sky_params: &frame.sky,
                dof,
                frame_time_delta_ms,
                timings: frame_timings.as_mut(),
                water_commands: &self.water_commands,
                underwater: compute_underwater_frame(&self.world),
                image_space_modifier,
                pose_dirty: self.skin_slot_pool.pose_dirty(),
            });
            // #1796 / D6-02 — `draw_frame`'s two early-return `Ok` guards
            // (empty framebuffers, `ERROR_OUT_OF_DATE_KHR`) are
            // indistinguishable from a frame that actually reached the skin
            // dispatch section. The CPU-side pose hash commit already ran
            // (in `build_render_data`, before `ctx.draw_frame` was called),
            // so an early return here means that commit needs undoing or the
            // next frame's dirty gate reads "clean" against a dispatch that
            // never happened.
            //
            // #1791 / D6-01 — the same guards also precede the
            // `bind_inverses` SSBO upload (draw.rs ~2654-2676), which sits
            // strictly before the `record_skinned_blas_refit` call that
            // flips `skin_dispatch_ran` true — so this flag is exactly the
            // right signal for both bugs. `pending` was already irrevocably
            // drained from the pool above (before this call), so an early
            // return here means those first-sight `bind_inverses` were about
            // to be lost for good: the slot stays resident in
            // `entity_to_slot` (never re-queued by `allocate`), so the
            // persistent SSBO region for it is never written, corrupting the
            // entity's skinning palette for its remaining lifetime in the
            // cell.
            //
            // #2522 / PERF-D6-NEW-01 — `draw_frame` can also return `Err`
            // (fence wait, command-buffer reset/begin, FSR parameter build —
            // all execute before `record_skinned_blas_refit`, i.e. while
            // `skin_dispatch_ran` is still `false`), so this check must run
            // unconditionally on the `Result`, not only inside the `Ok` arm.
            //
            // #3569 / D9-01 — `skin_dispatch_ran` alone misses the case
            // where `draw_frame` reaches the first-sight `bind_inverses`
            // upload and the upload itself fails: `record_skinned_blas_refit`
            // still runs afterward and flips `skin_dispatch_ran` true, so
            // the rollback below must also fire on `bind_inverse_upload_failed`.
            //
            // #3991 — the first half now reads `skin_state_submitted`, the
            // SUBMIT-time flag, rather than `skin_dispatch_ran`, the RECORD-time
            // one. `skin_dispatch_ran` is set at the top of
            // `record_skinned_blas_refit`, which sits ABOVE `draw_frame`'s three
            // tail `Err` sites (`end_command_buffer`, `reset_fences`,
            // `queue_submit`) — on any of those the command buffer is discarded
            // and the dispatch this rollback protects never runs, yet the
            // record-time latch reads `true`. The submit-time flag subsumes the
            // old condition: it is only ever set on a frame that both reached
            // the skin section and submitted successfully.
            if !ctx.skin.state_submitted || ctx.skin.bind_inverse_upload_failed {
                self.skin_slot_pool.rollback_pending_pose_commits();
                self.skin_slot_pool
                    .requeue_pending(std::mem::take(&mut pending_for_requeue));
            }
            match draw_result {
                Ok(needs_recreate) => {
                    if !needs_recreate && ctx.frame_counter != frame_before_draw {
                        crate::commands::pose_probe::frame_presented(
                            &self.world, &self.draw_commands, &self.bone_world,
                        );
                        self.loading_screen.frame_presented(
                            !ctx.mesh_registry.is_geometry_dirty()
                                && ctx.texture_registry.pending_dds_upload_count() == 0,
                        );
                    }
                    let last_draw_stats = ctx.last_draw_call_stats;
                    world_resource_set::<DebugStats>(&self.world, |s| {
                        s.batch_count = last_draw_stats.batch_count;
                        s.indirect_call_count = last_draw_stats.indirect_call_count;
                    });
                    if let Some(ref ft) = frame_timings {
                        const NS_TO_MS: f32 = 1.0e-6;
                        let mut cpu_t = self
                            .world
                            .resource_mut::<byroredux_core::ecs::CpuFrameTimings>();
                        cpu_t.fence_wait_ms = ft.fence_wait_ns as f32 * NS_TO_MS;
                        cpu_t.tlas_build_ms = ft.tlas_build_ns as f32 * NS_TO_MS;
                        cpu_t.ssbo_build_ms = ft.ssbo_build_ns as f32 * NS_TO_MS;
                        cpu_t.pipeline_compile_ms = ft.pipeline_compile_ns as f32 * NS_TO_MS;
                        cpu_t.parameter_upload_ms = ft.parameter_upload_ns as f32 * NS_TO_MS;
                        cpu_t.fog_cluster_ms = ft.fog_cluster_ns as f32 * NS_TO_MS;
                        cpu_t.post_present_ms = ft.post_present_ns as f32 * NS_TO_MS;
                        cpu_t.geometry_rebuild_ms = ft.geometry_rebuild_ns as f32 * NS_TO_MS;
                        cpu_t.cmd_record_ms = ft.cmd_record_ns as f32 * NS_TO_MS;
                        cpu_t.submit_present_ms = ft.submit_present_ns as f32 * NS_TO_MS;
                        cpu_t.acquire_ms = ft.acquire_ns as f32 * NS_TO_MS;
                        // #3674 — the gap captured at `rof_pre_t0`
                        // (this frame's true start), not re-sampled here
                        // after `draw_frame` has already run.
                        cpu_t.between_frames_ms = between_frames_ns as f32 * NS_TO_MS;
                    }
                    if is_benching {
                        self.bench.render_ns += render_t0.elapsed().as_nanos() as u64;
                        if let Some(ft) = frame_timings {
                            let b = &mut self.bench.frame_timings;
                            b.fence_wait_ns += ft.fence_wait_ns;
                            b.tlas_build_ns += ft.tlas_build_ns;
                            b.ssbo_build_ns += ft.ssbo_build_ns;
                            b.pipeline_compile_ns += ft.pipeline_compile_ns;
                            b.parameter_upload_ns += ft.parameter_upload_ns;
                            b.fog_cluster_ns += ft.fog_cluster_ns;
                            b.post_present_ns += ft.post_present_ns;
                            b.geometry_rebuild_ns += ft.geometry_rebuild_ns;
                            b.cmd_record_ns += ft.cmd_record_ns;
                            b.submit_present_ns += ft.submit_present_ns;
                        }
                        if self.bench.start.is_none() {
                            self.bench.start = Some(Instant::now());
                        }
                        self.bench.frames_count += 1;
                    }
                    if needs_recreate
                        && let Some(ref win) = self.window {
                            let size = win.inner_size();
                            if size.width > 0 && size.height > 0
                                && let Err(e) = ctx.recreate_swapchain([size.width, size.height]) {
                                    log::error!("Swapchain recreate failed: {e:#}");
                                    event_loop.exit();
                                }
                        }
                }
                Err(e) => {
                    log::error!("Draw failed: {e:#}");
                    event_loop.exit();
                }
            }
            // Phase 15 — close draw-call bracket. Post-draw
            // includes the remaining work in this scope plus
            // the `last_redraw_end` stamp below.
            rof_draw_call_ns = rof_draw_call_t0.elapsed().as_nanos() as u64;
        }
        // Phase 9 — stamp end-of-frame. Next `render_one_frame`
        // call computes `now() - last_redraw_end` as
        // `between_frames_ms` (compositor wait + scheduler.run +
        // about_to_wait host work). Set unconditionally even if
        // the inner `if let Some(ref mut ctx)` branch was skipped,
        // so the metric remains continuous across renderer-down
        // frames.
        self.last_redraw_end = Some(Instant::now());
        // Phase 15 — close post-draw bracket and fold the
        // three-phase split into CpuFrameTimings. atw_post
        // surfaces render_one_frame's WALL total; this split
        // shows which phase inside it dominates.
        const NS_TO_MS: f32 = 1.0e-6;
        let rof_post_draw_ns = rof_pre_t0
            .elapsed()
            .as_nanos()
            .saturating_sub((rof_pre_draw_ns + rof_draw_call_ns) as u128)
            as u64;
        let mut cpu_t = self
            .world
            .resource_mut::<byroredux_core::ecs::CpuFrameTimings>();
        cpu_t.rof_pre_draw_ms = rof_pre_draw_ns as f32 * NS_TO_MS;
        cpu_t.rof_draw_call_ms = rof_draw_call_ns as f32 * NS_TO_MS;
        cpu_t.rof_post_draw_ms = rof_post_draw_ns as f32 * NS_TO_MS;
        drop(cpu_t);
        // M51 PTR-VAL-004 — `--export-mitsuba DIR`, once a frame has rendered.
        self.advance_mitsuba_export();
        self.sample_bench_rt_tier(); // M-LIGHT RLT-PERF-005
    }

    /// Put objective transitions ahead of other notifications (#5153).
    /// While Fallout's level-up menu is open, retain them in the console
    /// so the XP and reward notices leave the menu's first row visible.
    fn present_player_messages(&mut self, level_up_open: bool) {
        let objective_messages = crate::objectives::drain_transition_notifications(&self.world);
        let mut player_messages = crate::notifications::drain(&self.world);
        if !objective_messages.is_empty() {
            player_messages.splice(..0, objective_messages);
        }
        if let Some(ui) = self.debug_ui.as_mut()
            && !player_messages.is_empty()
        {
            if level_up_open {
                for line in player_messages {
                    ui.push_console_line(line);
                }
            } else {
                ui.push_player_message(player_messages.join("\n"));
            }
        }
    }

    /// The pause menu's Quit, taken mid-frame: the egui frame built this
    /// tick is never rendered. egui 0.36 debug-asserts that a dropped
    /// `TexturesDelta` was drained, so its uploads are discarded explicitly
    /// before shutting down.
    fn shutdown_discarding_egui_frame(
        &mut self,
        event_loop: &ActiveEventLoop,
        egui_frame: Option<(
            byroredux_debug_ui::egui::Context,
            byroredux_debug_ui::egui::FullOutput,
        )>,
    ) {
        if let Some((_, output)) = egui_frame {
            // egui 0.36 debug-asserts that a dropped `TexturesDelta` was
            // drained — discard through the sanctioned drop, not a bare
            // `textures_delta.clear()` on a value that then drops.
            output.drop_without_applying_deltas();
        }
        self.shutdown(event_loop);
    }

    /// The world-raised modal pages, once per frame ahead of the snapshot.
    fn present_modal_pages(&mut self) {
        // P4 blocker 2 — open the native dialogue surface once per applied
        // selection: the Late selection system bumps the serial; the app
        // layer owns the open (focus transfer + modal state), watermarking
        // against `opened_serial` so it re-opens on every fresh selection.
        let fresh_selection = self
            .world
            .try_resource::<crate::systems::npc_dialogue::DialogueSurfaceState>()
            .is_some_and(|surface| surface.serial != surface.opened_serial);
        if fresh_selection {
            if let Some(mut surface) = self
                .world
                .try_resource_mut::<crate::systems::npc_dialogue::DialogueSurfaceState>()
            {
                surface.opened_serial = surface.serial;
            }
            self.open_dialogue_menu();
        }
        self.close_dialogue_menu_if_goodbye_ended();
        // M48 GUI-PAGE-004 — the dialogue movie's / document's requests and the conversation
        // they present.
        self.step_dialogue_movie();
        self.step_dialogue_document();
        self.step_skyrim_items();
        self.step_fo4_container();
        self.step_message_box();
        self.open_inventory_on_injected_press();
        self.step_oblivion_items(crate::menuxml_inventory::INVENTORY_CODE);
        self.step_oblivion_items(crate::menuxml_container::CONTAINER_CODE);
        self.step_fallout_inventory();
        self.step_fallout_container();
        self.step_fallout_barter();
        self.step_fallout_recipes();
        self.step_fallout_pause();
        crate::systems::npc_dialogue::finish_service_dialogue_line(&self.world);
        self.present_barter_menu();
        self.present_crafting_menu();
        self.present_script_messages();
        self.present_chargen();
        self.present_rest();
        self.present_book_menu();
        self.step_player_body_rebuild();
    }

    /// A character-creation screen a script asked for opens on the native page once nothing
    /// else is up, one at a time; without a native UI there is no one to answer it, so it closes
    /// unchanged, as an unanswerable message box does.
    fn present_chargen(&mut self) {
        // Answered from the console: apply it, and close the page as its own button would.
        if let Some(rebuild) = crate::chargen::apply_console_answer(&mut self.world) {
            if rebuild {
                self.world.resource_mut::<crate::player_body::PlayerBodyRebuildRequest>().0 = true;
            }
            if self.debug_ui.as_ref().is_some_and(byroredux_debug_ui::DebugUiState::chargen_menu_visible) {
                self.resume_from_game_menu();
            }
        }
        let opened = self.world.try_resource_mut::<crate::chargen::ChargenSession>().is_some_and(|mut session| {
            session.open().is_some() || session.open_next()
        });
        if !opened {
            return;
        }
        match self.debug_ui.as_mut() {
            Some(ui) if ui.chargen_menu_visible() => {}
            Some(ui) if !ui.game_menu_visible() => {
                ui.open_chargen_menu();
                self.release_world_input_for_ui();
            }
            Some(_) => {}
            None => crate::chargen::dismiss(&self.world),
        }
    }

    /// The player's sex or race changed: assemble the body again from the new record.
    fn step_player_body_rebuild(&mut self) {
        let requested = self
            .world
            .try_resource_mut::<crate::player_body::PlayerBodyRebuildRequest>()
            .is_some_and(|mut request| std::mem::take(&mut request.0));
        if !requested {
            return;
        }
        if let Some(ctx) = self.renderer.as_mut() {
            crate::player_body::rebuild_player_body(&mut self.world, ctx);
        }
    }

    /// M43 — a bench the player activated: the crafting surface replaces any open page (ending an open
    /// conversation, as the Inventory key does).
    fn present_crafting_menu(&mut self) {
        // CRFT-UI-003 — a station that is gone or disabled closes its page and returns input to gameplay.
        if let Some(reason) = crate::crafting::lost_station(&self.world) {
            if self.debug_ui.as_ref().is_some_and(byroredux_debug_ui::DebugUiState::crafting_menu_visible) {
                self.resume_from_game_menu();
            } else {
                crate::crafting::end_crafting(&self.world);
            }
            crate::notifications::push(&self.world, reason);
        }
        let Some(station) = crate::crafting::take_crafting_request(&self.world) else {
            return;
        };
        self.leave_open_dialogue();
        match crate::crafting::begin_crafting(&self.world, station) {
            Ok(()) => {
                // Q1 — New Vegas's own recipe document (S2); the native page is the fallback.
                if self.open_fallout_recipes() {
                    return;
                }
                if let Some(ui) = self.debug_ui.as_mut() {
                    ui.open_crafting_menu();
                    self.release_world_input_for_ui();
                } else {
                    crate::crafting::end_crafting(&self.world);
                }
            }
            Err(reason) => crate::notifications::push(&self.world, reason),
        }
    }

    /// M47.2 — a script's `ShowBarterMenu`: the barter page replaces any
    /// open page (ending an open conversation, as the Inventory key does).
    fn present_barter_menu(&mut self) {
        let Some(request) = byroredux_scripting::menus::take_barter_request(&self.world) else {
            return;
        };
        self.leave_open_dialogue();
        self.close_skyrim_items();
        self.close_menu_document(crate::menuxml_barter::BARTER_CODE);
        match crate::barter::begin_barter(&mut self.world, request.vendor, request.discount) {
            Ok(()) => {
                if self.open_fallout_barter() || self.open_skyrim_barter() {
                    return;
                }
                if let Some(ui) = self.debug_ui.as_mut() {
                    ui.open_barter_menu();
                    self.release_world_input_for_ui();
                } else {
                    crate::barter::end_barter(&mut self.world);
                }
            }
            Err(reason) => log::info!("ShowBarterMenu declined: {reason}"),
        }
    }

    /// M47.2 — route this frame's script messages: notifications join the
    /// frame's player feedback; a message box waits for whatever page is
    /// open to close, then opens the message-box page until answered.
    fn present_script_messages(&mut self) {
        // The last box was answered somewhere other than the page's own
        // buttons (`ui.answer`): close the page as its button would have.
        if self
            .debug_ui
            .as_ref()
            .is_some_and(byroredux_debug_ui::DebugUiState::message_box_menu_visible)
            && !crate::notifications::message_box_waiting(&self.world)
        {
            self.resume_from_game_menu();
        }
        if !crate::notifications::route_script_messages(&self.world) {
            return;
        }
        // #7772 — the box counts as a menu from here. `step_menus` published before it was taken,
        // so publish again, or the next tick's `GameMode` blocks would run with it unanswered.
        self.publish_menu_registry();
        // LMC-UI-002 — the Mod Configuration page shows a box itself (its snapshot carries the front
        // one and its buttons answer it); another surface would sit under the page or wait unseen.
        if self.debug_ui.as_ref().is_some_and(byroredux_debug_ui::DebugUiState::mod_configuration_visible) {
            return;
        }
        if self.ui.rest_movie.is_some()
            || self.ui.menu_documents.iter().any(|document| {
                document.name == crate::menuxml_pause::MENU
                    || document.fallout_vats.is_some()
                    || crate::menuxml_rest::is_rest_document(document.code)
            })
        {
            return;
        }
        // M48 Q1 — the game's own message box surface when it has one (Skyrim's movie, FO3 / FNV's
        // document); the native page otherwise.
        if self.open_message_box_surface() {
            // One surface per box: a native page that took it on an earlier frame closes.
            if let Some(ui) = self.debug_ui.as_mut().filter(|ui| ui.message_box_menu_visible()) {
                ui.close_game_menu();
            }
            self.release_world_input_for_ui();
            return;
        }
        match self.debug_ui.as_mut() {
            Some(ui) if !ui.game_menu_visible() => {
                log::info!("the message box opens on the native page (no surface of its own)");
                ui.open_message_box_menu();
                self.release_world_input_for_ui();
            }
            Some(_) => {}
            // No native UI to answer on: the boxes are dismissed.
            None => while crate::notifications::answer_message_box(&self.world, None) {},
        }
    }

    /// #5367 Phase L — a spoken Goodbye line ended its conversation (the
    /// Late system already ran OnEnd + cleared the selection); this is
    /// the page-close half, reaching the same modal teardown the page's
    /// own Close button does. Extracted from `render_one_frame` per the
    /// #5096 size-pin discipline.
    fn close_dialogue_menu_if_goodbye_ended(&mut self) {
        let goodbye_close = self
            .world
            .try_resource::<crate::systems::npc_dialogue::DialogueSurfaceState>()
            .is_some_and(|surface| surface.close_requested);
        if !goodbye_close {
            return;
        }
        if let Some(mut surface) = self
            .world
            .try_resource_mut::<crate::systems::npc_dialogue::DialogueSurfaceState>()
        {
            surface.close_requested = false;
        }
        self.close_dialogue_menu();
    }
}

/// The ground-cover scratch `render_one_frame` lends to
/// [`collect_and_prepare_groundcover`], as disjoint borrows of `App`'s own
/// fields.
///
/// #4342 — a bundle rather than ten parameters: the collection runs inside
/// `if let Some(ref mut ctx) = self.renderer`, so the helper cannot take
/// `&mut self`, and ten separate `&mut` arguments would exceed the
/// argument-count lint. Regrouping these onto `App` itself is #3736's
/// subject, not this one's.
struct GroundCoverScratch<'a> {
    residency: &'a mut crate::render::groundcover::GroundCoverResidency,
    collect: &'a mut crate::render::groundcover::GroundCoverCollectScratch,
    cells: &'a mut Vec<byroredux_renderer::vulkan::groundcover::GpuGroundCoverCell>,
    chunks: &'a mut Vec<byroredux_renderer::vulkan::groundcover::GpuGroundCoverChunk>,
    species: &'a mut Vec<byroredux_renderer::vulkan::groundcover::GpuGroundCoverSpecies>,
    species_table: &'a mut Vec<u32>,
    species_table_signature: &'a mut u64,
    disturbers: &'a mut Vec<byroredux_renderer::vulkan::groundcover::GpuGroundCoverDisturber>,
    detail_atlas: &'a mut Option<(u32, u64)>,
    truncation_logged: &'a mut bool,
    debug_points: bool,
    off: bool,
}

/// #4413 — hand the ground-cover model tier this frame's records, selection
/// table and template shapes. Runs every frame the tier exists, so a frame
/// without authored cover (an interior, `--groundcover-off`) clears it.
// One caller (render_one_frame) handing its own locals through; the
// arguments are the frame's mutable ground-cover state in slot order and
// a struct would only rename them (#5849).
#[allow(clippy::too_many_arguments)]
fn prepare_groundcover_models(
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
    template_draws: &mut [(u32, byroredux_renderer::vulkan::context::DrawCommand)],
    records: &mut Vec<byroredux_renderer::vulkan::groundcover_models::GpuGroundCoverModelRecord>,
    table: &mut Vec<u32>,
    cell_covers: &[crate::render::groundcover::CellCoverMasks],
    records_key: &mut Option<crate::render::groundcover::GroundCoverModelRecordsKey>,
    off: bool,
) {
    use byroredux_renderer::vulkan::groundcover_models::GroundCoverModelFrame;
    if ctx.exterior.groundcover_models.is_none() {
        return;
    }
    let spacing = if off {
        records.clear();
        table.clear();
        *records_key = None;
        None
    } else {
        // #4922 — re-derived only when the installed cover changes;
        // #4906 — or when the placeable set changes (shapes streamed in or
        // a model failed), because the selection table weights by it.
        crate::render::groundcover::collect_groundcover_model_records(
            world,
            template_draws,
            records,
            table,
            records_key,
        )
    };
    // #4906 — `table` is the tier's selection buffer: the per-record weights
    // (cached with the records) then this frame's per-cell cover masks, in
    // `gcCells[]` order. Rebuilt past the weights every frame, because the
    // resident cell set is not part of the records' key.
    table.truncate(byroredux_renderer::shader_constants::GROUNDCOVER_MODEL_COVER_REGION as usize);
    if spacing.is_some() {
        for masks in cell_covers {
            table.extend_from_slice(masks);
        }
    }
    // Shapes grouped by record, each record's shapes in spawn order. Passed
    // to the tier as is — no per-frame adapter Vec (#4922).
    template_draws.sort_unstable_by_key(|(record, draw)| (*record, draw.entity_id));
    ctx.prepare_groundcover_models(&GroundCoverModelFrame {
        records,
        selection: table,
        shapes: if spacing.is_some() { template_draws } else { &[] },
        grid_spacing: spacing.unwrap_or(0.0),
        // #6027 — authored texture→grass links put the densities in the
        // affinities already: the field must not apply them a second time.
        authored_density_in_pick: crate::render::groundcover::authored_cover_is_localised(world),
    });
}

/// EXAL ground cover (#4054/#4055): collect this frame's chunks, species,
/// disturbers and wind, then hand the scatter its input.
///
/// Extracted from `render_one_frame` under #4342. Kept in this file because
/// five `include_str!("app_frame.rs")` scans — plus two more in
/// `crates/ui` — read the frame driver's source; moving it would leave them
/// scanning a file the code had left.
fn collect_and_prepare_groundcover(
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
    frame: &crate::render::RenderFrameView,
    gc: GroundCoverScratch<'_>,
) {
    if ctx.exterior.groundcover.is_some() && !gc.off {
        let groundcover_dt = world.try_resource::<DeltaTime>().map_or(0.0, |dt| dt.0);
        // The horizontal half field of view the view wedge is cut from:
        // `tan(h/2) = tan(v/2) * aspect`.
        let (render_width, render_height) = ctx.swapchain_extent();
        let aspect = render_width as f32 / (render_height as f32).max(1.0);
        let half_fov_x = ((frame.camera_fov_y * 0.5).tan() * aspect).atan();
        let chunks_truncated = crate::render::groundcover::collect_groundcover_frame(
            world,
            &ctx.mesh_registry,
            byroredux_core::math::Vec3::from_array(frame.camera_pos),
            byroredux_core::math::Vec3::from_array(frame.cam_forward),
            half_fov_x,
            groundcover_dt,
            gc.residency,
            gc.collect,
            gc.cells,
            gc.chunks,
        );
        if chunks_truncated != 0 {
            if !*gc.truncation_logged {
                log::warn!(
                    target: "engine::groundcover",
                    "ground-cover cell table overflow: {chunks_truncated} resident chunks were not published; \
                     this is a capacity fault, not normal residency-ring fill-in"
                );
                *gc.truncation_logged = true;
            }
        } else {
            *gc.truncation_logged = false;
        }
        // #4057 — the per-weather grass dimmer, read live each frame
        // from the slot `weather_system` writes it into. Absent (every
        // non-Oblivion game, and any frame before weather resolves) is
        // neutral, not zero.
        let dimmer = world
            .try_resource::<GroundCoverDimmer>()
            .map(|d| *d)
            .unwrap_or(GroundCoverDimmer::NEUTRAL);
        publish_groundcover_detail_atlas(world, gc.detail_atlas, ctx);
        crate::render::groundcover::collect_groundcover_species(
            world,
            dimmer,
            gc.species,
        );
        // §7 — built from the same palette, in the same order and
        // truncation, so every entry names a species just collected.
        // #4609 — the table changes only with the palette or climate, so
        // the weights + sort rebuild run only when the O(species)
        // signature moves, not every frame (interiors included).
        let table_signature =
            crate::render::groundcover::groundcover_species_table_signature(world);
        if *gc.species_table_signature != table_signature {
            crate::render::groundcover::collect_groundcover_species_table(
                world,
                gc.species_table,
            );
            *gc.species_table_signature = table_signature;
        }
        // #4058 — §12.4's disturbers. Collected here rather than in
        // `build_render_data` for the same reason the chunks are: this
        // is where the frame's camera position is settled, and the
        // list is culled and sorted against it.
        crate::render::groundcover::collect_groundcover_disturbers(
            world,
            byroredux_core::math::Vec3::from_array(frame.camera_pos),
            gc.collect,
            gc.disturbers,
        );
        let frame_dt = world.try_resource::<DeltaTime>().map_or(0.0, |dt| dt.0);
        let wind = world
            .try_resource::<WindField>()
            .map(|w| *w)
            .unwrap_or(WindField::CALM);
        let time_seconds = world
            .try_resource::<byroredux_core::ecs::TotalTime>()
            .map_or(0.0, |t| t.0);
        // §6 keys blade widening to *projected pixel size*, not
        // distance: a blade narrower than a pixel flickers rather than
        // antialiasing, and thin high-contrast geometry is the case
        // TAA handles worst. That makes the widening resolution- and
        // FOV-dependent, so the factor has to come from the live
        // projection — a constant would be correct at exactly one
        // setting and shimmer at every other.
        let (_, render_height) = ctx.swapchain_extent();
        let pixels_per_unit_at_unit_depth =
            render_height as f32 * 0.5 / (frame.camera_fov_y * 0.5).tan().max(1.0e-4);
        let input = byroredux_renderer::vulkan::groundcover::GroundCoverFrame {
            cells: gc.cells,
            chunks: gc.chunks,
            species: gc.species,
            species_table: gc.species_table,
            camera_pos: frame.camera_pos,
            render_origin: frame.render_origin,
            wind: [
                wind.direction[0],
                wind.direction[1],
                wind.speed,
                wind.gust_amplitude,
            ],
            gust_frequency: wind.gust_frequency,
            time_seconds,
            pixels_per_unit_at_unit_depth,
            debug_points: gc.debug_points,
            disturbers: gc.disturbers,
            delta_seconds: frame_dt,
            chunks_truncated,
        };
        ctx.prepare_groundcover(&input);
    } else if ctx.exterior.groundcover.is_some() {
        // `--groundcover-off`. An empty chunk list is what `prepare`
        // already treats as "nothing to scatter", so the off switch is
        // the same code path an interior takes — no second branch in
        // the renderer that could drift from the live one.
        gc.cells.clear();
        gc.chunks.clear();
        gc.residency.clear();
        *gc.truncation_logged = false;
        gc.species.clear();
        let input = byroredux_renderer::vulkan::groundcover::GroundCoverFrame {
            cells: gc.cells,
            chunks: gc.chunks,
            species: gc.species,
            species_table: gc.species_table,
            camera_pos: frame.camera_pos,
            render_origin: frame.render_origin,
            wind: [0.0, 0.0, 0.0, 0.0],
            gust_frequency: 0.0,
            time_seconds: 0.0,
            pixels_per_unit_at_unit_depth: 1.0,
            debug_points: false,
            // `--groundcover-off` also stops the interaction field, so
            // the off switch really is off — no compute dispatch, no
            // trail decaying behind a feature that is not drawing.
            disturbers: &[],
            delta_seconds: 0.0,
            chunks_truncated: 0,
        };
        ctx.prepare_groundcover(&input);
    }
}

/// The Scaleform overlay's latches and diagnostic sets, as disjoint borrows
/// of `App`'s fields.
struct UiOverlayState<'a> {
    only_layer: Option<&'a str>,
    hide_gameplay_hud: bool,
    dropped_host_calls: &'a mut std::collections::HashMap<String, (u64, String)>,
    host_reports: &'a mut std::collections::HashMap<String, (String, byroredux_ui::HostCallReport)>,
    /// Per movie layer a driver serves, its drained host calls (GUI-PAGE-004, Q1).
    movie_calls: &'a mut std::collections::HashMap<String, Vec<byroredux_ui::ScaleformHostCall>>,
    reported_host_methods: &'a mut std::collections::HashSet<(String, String)>,
    reported_host_methods_capped: &'a mut bool,
}

/// The snapshot of a frame with the overlay and the game menu hidden: only the HUD's always-live
/// layers (the player's `game` half), built without the pages' or the operator panels' data.
fn hud_only_snapshot(
    world: &byroredux_core::ecs::World,
    objective_cache: &mut crate::objectives::ObjectiveHudCache,
) -> byroredux_debug_ui::PanelSnapshot {
    byroredux_debug_ui::PanelSnapshot {
        game: byroredux_native_ui::PageSnapshot {
            interaction_prompt: build_interaction_prompt(world),
            show_crosshair: setting_bool(
                world,
                byroredux_debug_ui::SHOW_CROSSHAIR_SETTING_ID,
                true,
            ),
            show_prompts: setting_bool(
                world,
                byroredux_debug_ui::SHOW_PROMPTS_SETTING_ID,
                true,
            ),
            show_vitals: setting_bool(
                world,
                byroredux_debug_ui::SHOW_VITALS_SETTING_ID,
                true,
            ),
            vitals: crate::inventory::vitals_snapshot(world),
            show_objectives: setting_bool(
                world,
                byroredux_debug_ui::SHOW_OBJECTIVES_SETTING_ID,
                true,
            ),
            objectives: objective_cache.lend(world),
            stealth_indicator: crate::detection::indicator_view(world),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Strip the gameplay HUD layer (crosshair, vitals, detection indicator,
/// objectives) from a frame's snapshot — the bench capture window and the
/// loading screen — handing the objective lines back to their cache.
fn strip_gameplay_hud(
    snapshot: &mut byroredux_debug_ui::PanelSnapshot,
    objective_cache: &mut crate::objectives::ObjectiveHudCache,
) {
    snapshot.game.show_crosshair = false;
    snapshot.game.vitals = None;
    snapshot.game.stealth_indicator = None;
    objective_cache.give_back(snapshot.game.objectives.take());
}

/// Tick the MenuXml HUD (Oblivion M48.4 / FO3-FNV M48.5): push engine
/// state into the menu's trait overrides, rasterize, and upload through
/// the same overlay texture the Scaleform path uses. `None` (hidden)
/// stops the UI quad — the same contract as [`tick_ui_overlay`]'s
/// `UiFrame::Hidden` arm.
fn tick_hud_overlay(
    hud: &mut crate::hud::MenuXmlHud,
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
    cam_forward: [f32; 3],
    control: &crate::hud::HudControl,
) -> Option<u32> {
    if !control.visible {
        return None;
    }
    // #4608 — render + upload in one call: the raster crosses through the
    // HUD's persistent upload buffer instead of a fresh swapchain-sized
    // Vec per changed tick (the old `.to_vec()` here), and the staging
    // upload's pool-return is fixed at the overwrite site.
    let changed = hud.render_and_upload(ctx, world, cam_forward, control);
    match changed {
        // Unchanged — keep compositing the previously uploaded buffer of
        // the rotation; changed — the handle render_and_upload advanced to.
        None => Some(hud.current_texture()),
        Some(handle) => Some(handle),
    }
}

/// Tick the Ruffle overlay, drain what each open movie asked of the host, and
/// upload the frames they produced. Returns the texture handles `draw_frame`
/// should composite, one per visible layer, bottom to top (M48 GUI-REG-001);
/// empty when no movie is up — which is what stops the UI quad being emitted
/// at all (#2972).
///
/// `scaleform_hud` carries the M48.6 Skyrim `--hud` driver: when live it
/// rides this same branch (the player must keep ticking/draining either
/// way) and feeds `hudmenu.swf` engine state between the drain and the
/// render, so a push marks the surface dirty and lands in the same
/// frame's upload.
fn tick_ui_overlay(
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
    ui_manager: &mut Option<byroredux_ui::UiManager>,
    cam_forward: [f32; 3],
    mut scaleform_hud: Option<&mut crate::scaleform_hud::ScaleformHudDriver>,
    ui_state: UiOverlayState<'_>,
) -> Vec<u32> {
    let mut ui_textures = Vec::new();
    let Some(manager) = ui_manager.as_mut() else {
        ui_state.dropped_host_calls.clear();
        if !ui_state.host_reports.is_empty() {
            ui_state.host_reports.clear();
            mirror_host_reports(world, ui_state.host_reports);
        }
        return ui_textures;
    };
    let dt = world
        .try_resource::<DeltaTime>()
        .map(|d| d.0 as f64)
        .unwrap_or(1.0 / 60.0);
    let (ui_w, ui_h) = (manager.width, manager.height);
    if let Some(menu) = ui_state.only_layer {
        manager.tick_layer(menu, dt);
    } else {
        manager.tick(dt);
    }
    // A closed movie's latch goes with it.
    ui_state
        .dropped_host_calls
        .retain(|menu, _| manager.layer(menu).is_some());
    let reports_before = ui_state.host_reports.len();
    ui_state.host_reports.retain(|menu, _| manager.layer(menu).is_some());
    let mut reports_changed = reports_before != ui_state.host_reports.len();

    for ui in manager.layers_mut().iter_mut().filter(|layer| {
        ui_state.only_layer.is_none_or(|name| layer.menu_name() == name)
    }) {
        // Consume what the menu asked of the host (#2714). The bridge
        // is drain-based by design and had no consumer outside its own
        // tests, so every ActionScript call was retained for the life
        // of the menu. Draining here is what keeps the queue at its
        // natural depth; `MAX_QUEUED_CALLS` is only the backstop for
        // when this does not run.
        //
        // Acting on the calls is M48 work — routing them into quest /
        // inventory / player state needs those systems' menu contracts
        // to exist first. What the engine can honestly do today is
        // consume them and say which ones it cannot answer, which
        // turns the bridge's `unknown_methods()` set from a test-only
        // observation into a live one.
        let host_calls = ui.drain_host_calls();
        // #2969 — `drain_calls`' own contract: a batch must be read
        // together with the eviction counter, because it may not be
        // contiguous. Latched per movie, so the warning tracks increases
        // rather than repeating every frame for the life of the menu.
        let dropped = ui.dropped_host_calls();
        // #3772 — `host_call_gap_for_menu` resets the latch EXPLICITLY
        // when the layer under this menu name is a different player
        // (`menu#id`) from the one it was latched against, rather than
        // relying on `host_call_gap`'s decrease guard to infer it.
        let menu_name = ui.menu_name().to_owned();
        let layer_key = format!("{menu_name}#{}", ui.id());
        let (latched, latched_key) = ui_state
            .dropped_host_calls
            .get(&menu_name)
            .map_or((0, None), |(count, key)| (*count, Some(key.as_str())));
        if let Some(lost) = crate::host_call_gap_for_menu(latched, latched_key, &layer_key, dropped) {
            log::warn!(
                "Scaleform menu '{}' lost {lost} host call(s) to the \
                 {}-entry bridge cap since the last drain ({dropped} \
                 total for this menu) — the {} call(s) drained this \
                 frame are not a contiguous record of what the menu \
                 asked for",
                menu_name,
                byroredux_ui::MAX_QUEUED_CALLS,
                host_calls.len(),
            );
        }
        ui_state.dropped_host_calls.insert(menu_name.clone(), (dropped, layer_key.clone()));

        // M48 GUI-OPS-002 — this movie's report; a different player under the name starts afresh.
        let report = ui_state.host_reports.entry(menu_name.clone()).or_insert_with(|| {
            reports_changed = true;
            (layer_key.clone(), byroredux_ui::HostCallReport::default())
        });
        if report.0 != layer_key {
            *report = (layer_key.clone(), byroredux_ui::HostCallReport::default());
            reports_changed = true;
        }
        reports_changed |= !host_calls.is_empty();
        if let Some(served) = ui_state.movie_calls.get_mut(&menu_name) {
            served.extend(host_calls.iter().cloned());
        }

        for call in host_calls {
            report.1.record(&call);
            log::debug!(
                "Scaleform host call #{} {} -> {} ({:?}, {} arg(s))",
                call.sequence,
                call.transport_method,
                call.method,
                call.dispatch,
                call.arguments.len(),
            );
            // #2964 — bounded the same way the bridge's own
            // movie-keyed diagnostic sets are: menu/method strings are
            // chosen by untrusted ActionScript content, so this set
            // needs the same cap `host.rs::MAX_DISTINCT_HOST_METHOD_NAMES`
            // gives `unknown_methods`/`unanswered_methods` upstream,
            // or a menu calling a distinct unimplemented name every
            // frame would grow this HashSet without limit.
            //
            // M48 GUI-HOST-004 — one diagnostic per (menu, method) for an H3 (cataloged, nothing
            // serves it) or H4 (uncataloged) call, naming the class; neither is ever answered with
            // a made-up value.
            let diagnostic_key = host_method_diagnostic_key(&menu_name, &call.method);
            if matches!(call.class, HostClass::Unserved | HostClass::Unknown)
                && !ui_state.reported_host_methods.contains(&diagnostic_key)
            {
                if ui_state.reported_host_methods.len() >= MAX_DISTINCT_HOST_METHOD_NAMES {
                    if !*ui_state.reported_host_methods_capped {
                        *ui_state.reported_host_methods_capped = true;
                        log::error!(
                            "Scaleform unimplemented-host-method diagnostic hit the \
                             {MAX_DISTINCT_HOST_METHOD_NAMES}-entry cap; further \
                             distinct methods are neither recorded nor logged"
                        );
                    }
                } else {
                    ui_state.reported_host_methods.insert(diagnostic_key);
                    log::warn!(
                        "Scaleform menu '{}' called host method '{}' ({:?}): {} — \
                         no engine handler is registered, so the menu received Null",
                        menu_name,
                        call.method,
                        call.dispatch,
                        host_class_diagnostic(&call),
                    );
                }
            }
        }
    }

    if reports_changed {
        mirror_host_reports(world, ui_state.host_reports);
    }

    // M48.6 — feed the Scaleform HUD (if live) after the drain: the
    // driver's pushes mark the surface dirty, so the render below
    // uploads them this frame, and any GameDelegate calls the movie
    // makes in response are drained next tick.
    if let Some(driver) = scaleform_hud.as_deref_mut() {
        let layer = manager.layer_mut(driver.menu());
        driver.tick(world, layer, cam_forward);
    }

    let hud_menu = scaleform_hud.as_ref().map(|driver| driver.menu());
    for ui in manager.layers_mut() {
        if ui_state.only_layer.is_some_and(|name| ui.menu_name() != name)
            || (ui_state.hide_gameplay_hud && hud_menu == Some(ui.menu_name()))
        {
            continue;
        }
        let texture = ui.texture();
        // #2972 — three-state, so "hidden" and "unchanged" no longer
        // share one `None`. A hidden layer contributes no texture, which
        // is what stops `draw_frame` compositing it; previously a hidden
        // overlay fell into the `Unchanged` arm and kept compositing its
        // last uploaded frame over the world indefinitely.
        match ui.render() {
            byroredux_ui::UiFrame::Fresh(pixels) => {
                if let Some(handle) = texture {
                    let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
                    // GUI-REG-008 — the extent is the manager's current one,
                    // so the first frame after a resize replaces the image.
                    if let Err(e) = ctx
                        .texture_registry
                        .update_rgba(upload_ctx, handle, ui_w, ui_h, pixels)
                    {
                        log::error!("UI texture update failed: {e:#}");
                    }
                    ui_textures.push(handle);
                }
            }
            byroredux_ui::UiFrame::Unchanged => {
                ui_textures.extend(texture);
            }
            byroredux_ui::UiFrame::Hidden => {}
        }
    }
    ui_textures
}

/// Drain the skin-slot pool's first-sight `bind_inverses` uploads.
///
/// Returns `(uploads, requeue_mirror)`: the padded palettes for
/// `draw_frame`, and the `(slot, entity)` pairs kept alive so an early
/// return can requeue exactly what was about to be uploaded (#1791/D6-01).
/// An entry filtered out here — its `SkinnedMesh` is already gone — must
/// stay dropped, which is why the mirror is not the raw drain.
/// The padded bind-inverse palettes `draw_frame` uploads this frame, keyed
/// by skin slot.
type BindInversePalettes = Vec<(u32, Vec<[[f32; 4]; 4]>)>;

/// The `(slot, entity)` mirror kept alive so a `draw_frame` early return can
/// requeue exactly what was about to be uploaded (#1791 / D6-01).
type PendingSkinRequeue = Vec<(u32, byroredux_core::ecs::EntityId)>;

fn drain_skin_slot_uploads(
    world: &byroredux_core::ecs::World,
    pool: &mut byroredux_core::ecs::resources::SkinSlotPool,
) -> (BindInversePalettes, PendingSkinRequeue) {
    let pending = pool.drain_pending(
        byroredux_renderer::vulkan::scene_buffer::MAX_PENDING_BIND_INVERSE_UPLOADS_PER_FRAME,
    );
    // #1791 / D6-01 — mirror of `pending_with_data`'s (slot, entity)
    // pairs, kept alive so a `draw_frame` early return (see the
    // `skin_dispatch_ran` check below) can requeue exactly what was
    // about to be uploaded. Deliberately NOT the raw `pending` drain:
    // an entry filtered out here (its `SkinnedMesh` is already gone)
    // must stay dropped, not come back through the requeue path.
    let mut pending_for_requeue: Vec<(u32, byroredux_core::ecs::EntityId)> =
        Vec::with_capacity(pending.len());
    let pending_with_data: Vec<(u32, Vec<[[f32; 4]; 4]>)> = pending
        .into_iter()
        .filter_map(|(slot, entity)| {
            world
                .get::<byroredux_core::ecs::SkinnedMesh>(entity)
                .map(|skin| {
                    // BPP-UPL-002 — the bound bones only. The renderer fills
                    // the rest of the slot with identity on the device.
                    let bound: Vec<[[f32; 4]; 4]> = skin
                        .bind_inverses
                        .iter()
                        .take(byroredux_core::ecs::components::MAX_BONES_PER_MESH)
                        .map(|m| m.to_cols_array_2d())
                        .collect();
                    pending_for_requeue.push((slot, entity));
                    (slot, bound)
                })
        })
        .collect();
    (pending_with_data, pending_for_requeue)
}

/// Apply the frame-boundary debug-view / bounded-ray requests the console
/// deferred, then harvest any fence-lagged probe result from the prior
/// frame slot. Console execution never reaches into the Vulkan context
/// directly.
fn apply_pending_debug_requests(
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
) {
    // Apply deferred named debug-view / bounded-ray requests at the
    // frame boundary, then harvest any fence-lagged result from the
    // prior frame slot. Console execution never reaches into the
    // Vulkan context directly.
    let (pending_debug_mode, pending_debug_flags, pending_shadow_filter, pending_probe_pixel) =
        world
            .try_resource_mut::<crate::components::RenderDebugControl>()
            .map_or((None, None, None, None), |mut control| {
                (
                    control.pending_mode.take(),
                    control.pending_flags.take(),
                    control.pending_shadow_filter.take(),
                    control.pending_probe_pixel.take(),
                )
            });
    if let Some(enabled) = pending_shadow_filter {
        ctx.set_shadow_filter_enabled(enabled);
    }
    if let Some(mode) = pending_debug_mode {
        ctx.set_render_debug_mode(mode);
    }
    if let Some(op) = pending_debug_flags {
        ctx.set_render_debug_flags(op.apply(ctx.render_debug_flags()));
    }
    let probe_request_result = pending_probe_pixel.map(|pixel| {
        ctx.request_selected_ray_probe(pixel)
            .map(|generation| (pixel, generation))
    });
    // #4978 — the renderer resolves `committed_hit_entity_id` at readback
    // against the map of the frame the probe was traced in.
    let completed_probe = ctx.take_selected_ray_probe_result();
    if let Some(mut control) = world.try_resource_mut::<crate::components::RenderDebugControl>() {
        control.active_mode = ctx.render_debug_mode();
        control.active_flags = ctx.render_debug_flags();
        control.shadow_filter_state = ctx.shadow_filter_state();
        if let Some(result) = probe_request_result {
            match result {
                Ok((_pixel, generation)) => {
                    control.pending_probe_generation = Some(generation);
                    control.last_error = None;
                }
                Err(error) => {
                    control.pending_probe_generation = None;
                    control.last_error = Some(error);
                }
            }
        }
        if let Some(probe) = completed_probe {
            if control.pending_probe_generation == Some(probe.generation) {
                control.pending_probe_generation = None;
            }
            control.last_probe = Some(probe);
        }
    }
}

/// #3674 (PERF-D9-2026-08-30-01) — `between_frames_ns` must be captured
/// at `render_one_frame`'s true start, before `draw_frame` runs, not
/// re-derived at the `CpuFrameTimings` assignment site after this
/// frame's own render work has already elapsed — otherwise the metric
/// silently folds `rof_pre_draw` + `rof_draw_call` into what's supposed
/// to be the "outside the engine" bucket every frame. A live `App` test
/// is impractical here for the same reason the sibling modules above
/// give (a real `VulkanContext` has 70+ loader fields with no safe
/// test defaults) — a static source assertion pins the ordering
/// instead.
#[cfg(test)]
mod between_frames_capture_ordering_tests {
    #[test]
    fn between_frames_is_captured_before_draw_frame_runs() {
        // Scoped to the PRODUCTION portion of the file, ending at this
        // test module's own opening line — the file-top comment on the
        // sibling test modules above warns exactly about this trap: an
        // unscoped `find` over the whole file (via `include_str!`) can
        // match a needle inside the test module's own source (its
        // `.find("...")` argument strings are themselves substrings of
        // the file), silently pinning nothing rather than failing when
        // the real production site is missing. This needle is
        // particularly exposed to it: the assignment-line search string
        // is byte-identical to this call's own argument, so an unscoped
        // search would ALWAYS find a match, even with the production
        // site deleted outright.
        let full_src = include_str!("app_frame.rs");
        let module_start = full_src
            .find("mod between_frames_capture_ordering_tests")
            .expect("this test module must still exist under its own name");
        let src = &full_src[..module_start];

        let capture_pos = src
            .find("let between_frames_ns = self")
            .expect("render_one_frame must capture between_frames_ns near its true start (#3674)");
        let draw_call_pos = src
            .find("let draw_result = ctx.draw_frame(FrameInputs {")
            .expect("render_one_frame must call draw_frame and capture its Result (#2522)");
        let assignment_pos = src
            .find("cpu_t.between_frames_ms = between_frames_ns as f32 * NS_TO_MS;")
            .expect(
                "CpuFrameTimings::between_frames_ms must be assigned from the \
                 pre-captured between_frames_ns local, not re-derived from \
                 last_redraw_end.elapsed() at the assignment site (#3674)",
            );

        assert!(
            capture_pos < draw_call_pos,
            "between_frames_ns must be captured BEFORE draw_frame runs — capturing \
             it after would fold this frame's own render-path cost \
             (rof_pre_draw + rof_draw_call) into the 'outside the engine' \
             metric, exactly the #3674 defect this test exists to prevent."
        );
        assert!(
            draw_call_pos < assignment_pos,
            "sanity: the CpuFrameTimings assignment happens after draw_frame \
             returns, which is exactly why it must read a pre-captured value \
             rather than sampling elapsed() again at that point."
        );
    }
}

#[cfg(test)]
mod host_method_diagnostic_tests {
    use super::host_method_diagnostic_key;

    #[test]
    fn same_unknown_method_is_reportable_once_per_menu() {
        let hud = host_method_diagnostic_key("HUDMenu", "ShowTutorial");
        let pipboy = host_method_diagnostic_key("PipboyMenu", "ShowTutorial");
        assert_ne!(hud, pipboy);
        assert_eq!(hud, host_method_diagnostic_key("HUDMenu", "ShowTutorial"));
    }
}

// Moved here with `render_one_frame` itself (#2731). The needles below are
// searched in *this* file: left pointing at `main.rs` after the split, each
// `find` would have matched the needle literal inside the test module and
// passed while pinning nothing.
/// Regression for #2522 / PERF-D6-NEW-01. `draw_frame` can return `Err`
/// from at least four sites (fence wait, command-buffer reset/begin, FSR
/// parameter build) that all execute before `record_skinned_blas_refit` —
/// the call that flips `skin_dispatch_ran` true. The `skin_dispatch_ran`
/// rollback check must therefore run unconditionally on the `Result`, not
/// nested inside the `Ok` match arm, or an early `Err` silently loses the
/// #1791/#1796 first-sight-upload/pose-hash rollback. A live `App`/
/// `VulkanContext` test is impractical here for the same reason
/// `skin_dispatch_ran_ordering_tests` in `draw.rs` gives (70+ Vulkan-loader
/// fields, no safe defaults) — a static source assertion pins the ordering
/// instead, mirroring that sibling test's technique on the caller side.
#[cfg(test)]
mod skin_dispatch_ran_rollback_scope_tests {
    /// #6608 — `record_scatter` re-dispatches whatever `prepare` last staged, so
    /// a loading-stage frame has to stage nothing rather than skip `prepare`:
    /// skipping it kept the last exterior frame's chunks and vertex-SSBO binding
    /// dispatching across the destination's geometry rebuild, and that hung the
    /// GPU on Skyrim's exterior to interior door.
    #[test]
    fn a_loading_stage_frame_takes_the_groundcover_off_path() {
        let src = byroredux_core::source_scan::production_text(include_str!("app_frame.rs"));
        assert!(
            src.contains("self.groundcover.off || self.loading_screen.active_stage().is_some()"),
            "the loading stage must drive ground cover's off path"
        );
        assert!(
            src.contains("off: groundcover_off,"),
            "the scatter must read the frame's off decision, not the bare CLI switch"
        );
        assert!(
            !src.contains("if self.loading_screen.active_stage().is_none() {"),
            "ground-cover prepare must not be gated away while the stage owns the frame"
        );
        let models = src
            .split("&mut self.groundcover.model_records_key,")
            .nth(1)
            .expect("the model tier's prepare must stay in render_one_frame");
        assert!(
            models.trim_start().starts_with("groundcover_off,"),
            "the model tier must read the same off decision as the scatter"
        );
    }

    #[test]
    fn rollback_check_runs_before_the_ok_err_match_not_inside_the_ok_arm() {
        let src = include_str!("app_frame.rs");

        let draw_call_pos = src
            .find("let draw_result = ctx.draw_frame(FrameInputs {")
            .expect("render_one_frame must call draw_frame and capture its Result (#2522)");
        let rollback_check_pos = src
            .find("if !ctx.skin.state_submitted || ctx.skin.bind_inverse_upload_failed {")
            .expect(
                "render_one_frame must check skin_state_submitted for rollback (#1791/#1796/#3991)",
            );
        let match_pos = src
            .find("match draw_result {")
            .expect("render_one_frame must match on the captured draw_result (#2522)");
        let ok_arm_pos = src
            .find("Ok(needs_recreate) => {")
            .expect("draw_result match must have an Ok(needs_recreate) arm");

        assert!(
            draw_call_pos < rollback_check_pos,
            "the skin-state rollback check must come AFTER the draw_frame \
             call, so it observes this frame's outcome. (#2522)"
        );
        assert!(
            rollback_check_pos < match_pos,
            "the skin-state rollback check must come BEFORE the match on \
             draw_result — i.e. outside and above both arms — or the Err(e) \
             arm would skip it entirely, silently losing the #1791/#1796 \
             rollback on any of draw_frame's early-Err paths. (#2522)"
        );
        assert!(
            match_pos < ok_arm_pos,
            "sanity: the Ok(needs_recreate) arm must be part of the \
             draw_result match this test is reasoning about."
        );
    }
}

/// Regression for #3569 / D9-01. `skin_dispatch_ran` alone misses the case
/// where `draw_frame` reaches the first-sight `bind_inverses` upload and
/// the upload itself fails: `record_skinned_blas_refit` still runs
/// afterward and flips `skin_dispatch_ran` true, so the rollback check
/// must also widen to `bind_inverse_upload_failed`, or those drained
/// pool entries are lost for good.
#[cfg(test)]
mod bind_inverse_upload_failed_rollback_tests {
    #[test]
    fn rollback_check_also_fires_on_bind_inverse_upload_failed() {
        let src = include_str!("app_frame.rs");

        assert!(
            src.contains("if !ctx.skin.state_submitted || ctx.skin.bind_inverse_upload_failed {"),
            "the rollback check must widen to bind_inverse_upload_failed \
             alongside the skin-state flag, or a failed first-sight \
             bind_inverses upload is never requeued. (#3569)"
        );
    }
}

/// Regression for #3991 / REN-2026-09-06-D4-01. The gate must read the
/// **submit-time** flag, not the record-time one.
///
/// `skin_dispatch_ran` is set at the top of `record_skinned_blas_refit`, which
/// sits ABOVE `draw_frame`'s three tail `Err` sites (`end_command_buffer`,
/// `reset_fences`, `queue_submit`). On any of those the command buffer is
/// discarded and the dispatch this rollback exists to protect never runs — yet
/// the record-time latch reads `true`, so the rollback did not fire and the
/// pool's pose-hash baseline stayed advanced past a dispatch that never
/// happened.
#[cfg(test)]
mod skin_state_submitted_rollback_tests {
    #[test]
    fn rollback_reads_the_submit_time_flag_not_the_record_time_latch() {
        let src = include_str!("app_frame.rs");
        // Assembled at runtime, not written as one literal: the needle would
        // otherwise appear in this very file and match itself, pinning nothing.
        // The module doc above `skin_dispatch_ran_rollback_scope_tests` records
        // that exact trap for the sibling test.
        let stale = format!("if !ctx.{} ||", "skin_dispatch_ran");
        assert!(
            !src.contains(&stale),
            "the rollback must not gate on the RECORD-time `skin_dispatch_ran` \
             — it reads `true` on a frame whose command buffer was discarded by \
             one of draw_frame's three tail Err sites (#3991)"
        );
        assert!(
            src.contains("if !ctx.skin.state_submitted || ctx.skin.bind_inverse_upload_failed {"),
            "the rollback must gate on the SUBMIT-time `skin_state_submitted` \
             (#3991)"
        );
    }
}

/// #2795 — `MAX_MATERIALS` overflow is a supported, documented degrade:
/// `MaterialTable::intern_by_hash` fires a `Once`-gated `log::warn!` and
/// routes every over-cap material to the neutral-default slot 0 for the
/// rest of the session (`docs/engine/memory-budget.md`, matching the call
/// `MAX_INSTANCES` already made under #956/#992). The `#1428`
/// `debug_assert_eq!` here contradicted that by panicking a debug build on
/// exactly this condition — reachable per this project's own recorded
/// Skyrim radius-3 measurement (4000+ unique materials). A live `App` test
/// is impractical here (same reason as the sibling test module above), so
/// this pins the removal at the source level instead.
#[cfg(test)]
mod material_overflow_no_panic_tests {
    #[test]
    fn render_one_frame_does_not_assert_on_material_overflow_count() {
        let src = include_str!("app_frame.rs");
        assert!(
            src.contains("tlm.materials_overflow = self.material_table.overflow_count();"),
            "sanity: the per-frame overflow count must still be read into \
             ScratchTelemetry — that's the supported, non-panicking way to \
             surface it (via the `ctx.scratch` console command)"
        );
        assert!(
            !src.contains(
                "debug_assert_eq!(\n                self.material_table.overflow_count(),"
            ),
            "#2795: no code in this file may `debug_assert_eq!` on \
             MaterialTable::overflow_count() being zero — a nonzero count \
             is the documented, already-degraded (warn-once + slot 0) \
             over-cap path, not a bug. Read the count for telemetry only, \
             never assert it."
        );
    }
}

/// Resident exterior terrain cells for the §11.1 sampling bench (#4052).
///
/// This IS path A's "chunk-to-instance association" on the host side: a
/// ground-cover chunk finds its terrain vertices through the covering cell's
/// `GpuInstance.vertex_offset`, and nothing recorded which exterior cell a
/// terrain entity covered until `TerrainCellOrigin` landed. The mesh handle
/// travels rather than a resolved offset — `MeshRegistry` compacts, so the
/// renderer resolves it at dispatch time against the live registry.
///
/// Sorted by origin so the chunk records (and therefore path B's array
/// layers) are stable frame to frame: an unsorted ECS iteration order would
/// re-key the layers whenever the resident set changed, forcing a re-bake
/// that measured nothing but the shuffle.
fn collect_groundcover_bench_cells(
    world: &byroredux_core::ecs::World,
) -> Vec<byroredux_renderer::vulkan::context::GroundcoverBenchCellHandle> {
    use byroredux_core::ecs::MeshHandle;
    use byroredux_renderer::vulkan::context::GroundcoverBenchCellHandle;

    let Some(origin_q) = world.query::<crate::components::TerrainCellOrigin>() else {
        return Vec::new();
    };
    let Some(mesh_q) = world.query::<MeshHandle>() else {
        return Vec::new();
    };
    let mut cells: Vec<GroundcoverBenchCellHandle> = origin_q
        .iter()
        .filter_map(|(entity, origin)| {
            mesh_q.get(entity).map(|mesh| GroundcoverBenchCellHandle {
                origin_xz: origin.origin_xz,
                mesh_id: mesh.0,
            })
        })
        .collect();
    cells.sort_by(|a, b| {
        a.origin_xz[0]
            .total_cmp(&b.origin_xz[0])
            .then(a.origin_xz[1].total_cmp(&b.origin_xz[1]))
    });
    cells
}

#[cfg(test)]
mod terrain_lod_soften_tests {
    use super::*;
    use byroredux_renderer::shader_constants::TERRAIN_LOD_SOFTEN_ONSET_FRACTION;

    /// The setting's documented reach: 0 leaves the ring edge, 1 fully softens
    /// at 0.65 of it and starts at about a third (not a fifth, #6455).
    #[test]
    fn the_setting_maps_to_the_documented_distances() {
        let ring_edge = 1000.0;
        assert_eq!(terrain_lod_soften_end(ring_edge, 0.0), ring_edge);
        let full = terrain_lod_soften_end(ring_edge, 1.0);
        assert!((full - 650.0).abs() < 1e-3, "full softening at 0.65 of the edge, got {full}");
        let onset = TERRAIN_LOD_SOFTEN_ONSET_FRACTION * full;
        assert!((onset - 325.0).abs() < 1e-3, "onset at 0.325 of the edge, got {onset}");
        // A higher setting starts the fade earlier.
        assert!(terrain_lod_soften_end(ring_edge, 0.75) < terrain_lod_soften_end(ring_edge, 0.25));
    }
}

/// #7417 — the texture budget must be in force before the wanted-mip pass. A
/// pass without one asks for every promotion unchecked, and on the first frame
/// the host took four of them, which landed past a tight budget (Skyrim
/// `WhiterunBanneredMare` at 30 MiB peaked at 1.06 times it). The order is
/// between two calls that need a live `VulkanContext`, so it is pinned from
/// the source.
#[cfg(test)]
mod texture_budget_ordering_tests {
    #[test]
    fn the_budget_is_set_before_the_wanted_pass_and_changes_flush_after_the_reads() {
        let src = byroredux_core::source_scan::production_text(include_str!("app_frame.rs"));
        let at = |needle: &str| {
            src.find(needle)
                .unwrap_or_else(|| panic!("`{needle}` not found in app_frame.rs"))
        };
        assert!(
            at("ctx.prepare_texture_streaming(") < at("streamer.update_wanted("),
            "the wanted pass hands out reads: it needs this frame's budget"
        );
        assert!(
            at("streamer.step(") < at("ctx.flush_texture_streaming("),
            "reads that landed this frame upload this frame"
        );
    }
}
