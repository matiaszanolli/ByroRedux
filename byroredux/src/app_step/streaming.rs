//! Pool admission, boundary dispatch and LOD reporting for the exterior streaming step.

use crate::cell_loader;
use crate::streaming::{self, WorldStreamingState};
use crate::streaming_helpers::{
    LodReconcileProgress, LodSettleVerdict, SVGF_TAA_STREAMING_RECOVERY_FRAMES, lod_settle_verdict,
};
use byroredux_core::{ecs::world::World, math::Vec3};
use byroredux_renderer::VulkanContext;
use std::time::{Duration, Instant};

pub(super) fn service_pool_admission(
    world: &mut World,
    ctx: &mut VulkanContext,
    state: &mut WorldStreamingState,
    player_grid: (i32, i32),
) {
    // #6092 — a starved LOD reconcile stopped because the geometry pool was
    // closed; nothing else tells the rings it reopened (a compaction after a
    // cell unload does it), so this is the edge that restarts them. The
    // stricter prop query: object / tree / placement LOD starve at the prop
    // tier's reserve-reduced ceiling while the essential tier is still
    // open, and re-arming on the essential tier alone would restart them
    // every frame. It is closed whenever either tier is.
    // #6106 — held while a refused full-detail cell is waiting for its retry: the rings would
    // take the reopened space first and the retry would never get it.
    if state.refusal_retry.is_idle()
        && cell_loader::lod_should_rearm_after_starvation(
            state.lod_starved,
            ctx.mesh_registry.prop_geometry_admission_open(),
        )
    {
        state.lod_starved = false;
        state.lod_reconcile_pending = true;
        log::info!("Geometry pool admission reopened — retrying the held-back LOD quads");
    }
    // #6106 — a cell whose full-detail meshes the pool refused is re-run once there is room:
    // unloaded when admission is open and nothing is loading, queued again after the
    // ordinary between-batch compaction has reclaimed its spans (`streaming/refusal_retry.rs`).
    let retry_pool = streaming::PoolState {
        batch_in_progress: state.geometry_batch_in_progress(),
        admission_open: ctx.mesh_registry.prop_geometry_admission_open(),
        geometry_settled: !ctx.mesh_registry.is_geometry_dirty()
            && !ctx.mesh_registry.geometry_rebuild_in_progress(),
    };
    let retry_center = state.last_player_grid.unwrap_or(player_grid);
    let retry_radius = state.radius_load;
    let retry = state.refusal_retry.plan(
        retry_pool,
        |coord| state.loaded.contains_key(&coord),
        |coord| {
            (coord.0 - retry_center.0)
                .abs()
                .max((coord.1 - retry_center.1).abs())
                <= retry_radius
        },
    );
    match retry {
        streaming::RefusalRetry::None => {}
        streaming::RefusalRetry::Unload(coords) => {
            let roots = coords
                .iter()
                .filter_map(|coord| state.loaded.remove(coord).map(|slot| slot.cell_root))
                .collect::<Vec<_>>();
            if !roots.is_empty() {
                // Exterior streaming unload: pass true for is_exterior
                cell_loader::unload_cells(world, ctx, &roots);
                cell_loader::ensure_persistent_actor_stubs(
                    world,
                    &state.wctx,
                    &coords,
                    state.persistent_root,
                );
                // No LOD reconcile here: it would fill the space the reload needs and hold the
                // compaction off. The reload's own completion re-runs it.
                state.loaded_residency_changed = true;
                ctx.signal_temporal_discontinuity(SVGF_TAA_STREAMING_RECOVERY_FRAMES);
                log::info!(
                    "Geometry pool admission reopened — unloading {} cell(s) whose meshes it \
                     refused, to load them again once the pool compacts: {coords:?} (#6106)",
                    roots.len(),
                );
            }
        }
        streaming::RefusalRetry::Reload(coords) => {
            let cached_keys = world
                .resource::<cell_loader::NifImportRegistry>()
                .snapshot_keys();
            let queued = state.queue_loads(
                coords.iter().copied(),
                cached_keys,
                cell_loader::references::preview_snapshot(world),
            );
            state.telemetry.record_queued_cells(queued);
            log::info!("Reloading {queued} cell(s) the geometry pool refused: {coords:?} (#6106)");
        }
    }
    // #6527 — the actor tier's own latch had no reader: a closed tier refuses NPC and
    // player bodies at spawn (they warn per mesh, but nothing said why or when it ended).
    match cell_loader::actor_tier_edge(
        state.actor_tier_closed,
        ctx.mesh_registry.actor_geometry_admission_open(),
    ) {
        Some(cell_loader::ActorTierEdge::Closed) => {
            state.actor_tier_closed = true;
            log::warn!(
                "Geometry pool actor tier closed — NPC and player bodies uploaded from now on \
                 are refused until a cell unload compacts the pool"
            );
        }
        Some(cell_loader::ActorTierEdge::Reopened) => {
            state.actor_tier_closed = false;
            log::info!("Geometry pool actor tier reopened");
        }
        None => {}
    }
}

pub(super) fn dispatch_boundary_crossing(
    world: &mut World,
    ctx: &mut VulkanContext,
    state: &mut WorldStreamingState,
    player_grid: (i32, i32),
    player_pos: Vec3,
) {
    let dispatch_started = Instant::now();
    state.last_player_grid = Some(player_grid);
    // EX-09/17 item 4 — keep the save-visible identity mirror
    // current as the player walks; `begin_exterior_streaming`
    // only stamps it at session start, so without this a save
    // taken mid-walk would reload back at the *arrival* grid
    // cell instead of wherever the player actually is now.
    if let Some(mut ectx) = world.try_resource_mut::<cell_loader::CurrentExteriorContext>() {
        ectx.grid = player_grid;
    }
    state.lod_reconcile_pending = true;
    // A crossing before the initial radius finished keeps the session's mark,
    // so the crossing's settle reports the initial load's growth too.
    if !std::mem::take(&mut state.initial_load_open) {
        state.memory_at_boundary = crate::memory_report::MemoryMark::now();
    }
    state
        .telemetry
        .begin_boundary(player_grid, dispatch_started);
    log::info!(
        "Player crossed cell boundary → grid ({},{}) (world {:.0},{:.0},{:.0})",
        player_grid.0,
        player_grid.1,
        player_pos.x,
        player_pos.y,
        player_pos.z,
    );

    let deltas = streaming::compute_streaming_deltas(
        &state.loaded,
        player_grid,
        state.radius_load,
        state.radius_unload,
    );

    // Unload first to free GPU resources before kicking new loads —
    // cuts peak VRAM at the boundary crossing.
    let unload_started = Instant::now();
    let unloads = deltas
        .to_unload
        .into_iter()
        .filter_map(|coord| {
            state
                .loaded
                .remove(&coord)
                .map(|slot| (coord, slot.cell_root))
        })
        .collect::<Vec<_>>();
    let unloaded_count = unloads.len();
    let unloaded_any = !unloads.is_empty();
    if unloaded_any {
        // #3688 — invalidates `reconcile_lod_rings`' diagnostics gate.
        state.loaded_residency_changed = true;
    }
    let unload_timings = if unloaded_any {
        let roots = unloads.iter().map(|(_, root)| *root).collect::<Vec<_>>();
        // Exterior streaming unload: pass true for is_exterior
        let timings = cell_loader::unload_cells(world, ctx, &roots);
        // #6076 — the persistent actors those tiles owned go back to
        // logical stubs.
        let coords = unloads.iter().map(|(coord, _)| *coord).collect::<Vec<_>>();
        cell_loader::ensure_persistent_actor_stubs(
            world,
            &state.wctx,
            &coords,
            state.persistent_root,
        );
        for (coord, root) in unloads {
            log::info!("Unloaded cell ({},{}) (root {})", coord.0, coord.1, root);
        }
        Some(timings)
    } else {
        None
    };
    state
        .telemetry
        .record_unload_slice(unload_started.elapsed(), unloaded_count);
    if let Some(timings) = unload_timings {
        state.telemetry.record_unload_phases(timings);
    }
    // #2113 / D7-01 — a cell can have an in-flight worker request
    // (tracked only in `pending`, not yet in `loaded`) that the
    // `to_unload` diff above never sees. Drop any such request whose
    // coord has left the unload radius so the payload classifies as
    // `PayloadDecision::StaleNoPending` and is discarded on arrival
    // instead of paying a full spawn one boundary crossing too late.
    for coord in streaming::stale_pending_coords(&state.pending, player_grid, state.radius_unload) {
        state.pending.remove(&coord);
    }
    // Cell unload despawns instances and forces a TLAS rebuild on
    // the next frame; the SVGF/TAA history is now stale for the
    // pixels those instances covered. Bump the recovery window so
    // ghosting is washed out in ~8 frames instead of 30+ at the
    // steady-state α. See #801 / STRM-N1.
    if unloaded_any {
        ctx.signal_temporal_discontinuity(SVGF_TAA_STREAMING_RECOVERY_FRAMES);
    }

    // Dispatch new loads — non-blocking send, worker picks them up
    // off-thread. Snapshot cached NIF keys once per crossing so the
    // whole request batch shares one cache view (#862).
    let cached_keys = world
        .resource::<cell_loader::NifImportRegistry>()
        .snapshot_keys();
    let queued = state.queue_loads(
        deltas.to_load,
        cached_keys,
        cell_loader::references::preview_snapshot(world),
    );
    state.telemetry.record_queued_cells(queued);
    state.telemetry.observe_pending(state.pending.len());
    state
        .telemetry
        .record_dispatch_slice(dispatch_started.elapsed());
}

pub(super) fn report_lod_settle(
    state: &mut WorldStreamingState,
    player_grid: (i32, i32),
    elapsed: Duration,
    progress: &LodReconcileProgress,
) {
    state
        .telemetry
        .record_lod_slice(elapsed, progress.attempted);
    match lod_settle_verdict(progress) {
        LodSettleVerdict::Pending => {}
        LodSettleVerdict::Settled => {
            state.lod_reconcile_pending = false;
            log::info!(
                "Exterior LOD rings settled around ({},{}); {} attempts in final slice",
                player_grid.0,
                player_grid.1,
                progress.attempted,
            );
            if let Some((grid, elapsed)) = state.telemetry.settle_lod(Instant::now()) {
                log::info!(
                    "Exterior LOD settled around ({}, {}) in {:.2} ms",
                    grid.0,
                    grid.1,
                    elapsed.as_secs_f64() * 1000.0,
                );
            }
        }
        // #6054 — nothing is left to retry (admission stays latched closed
        // until a cell unload compacts the pool), but part of the distant
        // ring was turned away: say so instead of "settled".
        //
        // #6092 — the quads are held back, not cached as misses: the
        // reconcile is armed again when pool admission reopens, so the horizon
        // fills in once a cell unload frees space.
        // #6093 — and the boundary closes as starved, so the bench clock
        // and the settled/unsettled telemetry do not wait on a reconcile
        // that will not run.
        LodSettleVerdict::Starved(held_back) => {
            state.lod_reconcile_pending = false;
            state.lod_starved = true;
            if let Some(grid) = state.telemetry.starve_lod() {
                log::warn!(
                    "Exterior LOD boundary ({}, {}) closed starved ({held_back} quad(s) held back)",
                    grid.0,
                    grid.1,
                );
            }
            log::warn!(
                "Exterior LOD rings stopped around ({},{}) with the geometry pool at \
                 capacity: {held_back} distant-LOD quad(s) held back; the horizon is \
                 incomplete until a cell unload frees pool space, when the rings retry. \
                 Lower the exterior radius to leave room for the LOD rings.",
                player_grid.0,
                player_grid.1,
            );
        }
    }
}
