//! Free-function helpers for the per-frame cell-streaming chain — split
//! out of `main.rs` to stay below the 2000-LOC ceiling (TD9-NEW-01 /
//! #1267). These functions intentionally take their dependencies as
//! arguments rather than `&mut self` on `App` so the caller can
//! split-borrow `&mut self.world` / `&mut self.streaming` / `&mut
//! self.renderer` without aliasing — an `App::foo(&mut self)` method
//! signature can't express that.

use crate::cell_loader::{
    canonical_model_path_key, FrameTimeBudget, LodReconcileInput, LodWorkBudget, ObjectLodBlock,
    PlacementLodBlock,
};
use crate::streaming::{LodBlock, LodWaterPlane};
use crate::{cell_loader, streaming};
use std::collections::{HashMap, HashSet};

/// Cell-streaming SVGF/TAA recovery window — bumps both pipelines'
/// elevated-α / history-reset windows when a cell loads or unloads,
/// so trail ghosting on freshly-streamed geometry is washed out in
/// this many frames instead of 30+ at the steady-state α=0.2 floor.
/// At 60 FPS that's ~130 ms of recovery, comparable to TAA history-
/// reset windows. See #801 / STRM-N1.
pub const SVGF_TAA_STREAMING_RECOVERY_FRAMES: u32 = 8;

/// Result of reconciling all game-specific distant-LOD providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LodReconcileProgress {
    /// Every desired coordinate is resident or a known asset miss.
    pub complete: bool,
    /// Archive/import/upload attempts charged across all three providers.
    pub attempted: usize,
    /// LOD uploads this call that the global geometry pool refused at its
    /// capacity limit (#6054). A ring can be `complete` — nothing left to try —
    /// while part of it was turned away, so completeness alone is not
    /// "settled": see [`lod_settle_verdict`].
    pub rejected_for_capacity: u64,
    /// #6092 — distant-LOD candidates the rings held back because the pool was
    /// closed to uploads: refused attempts and the quads never attempted
    /// behind them. They are not resident and not misses (nothing was cached),
    /// so a later reconcile retries them once admission reopens.
    pub held_back: u64,
}

/// How a finished LOD reconcile should be reported (#6054).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LodSettleVerdict {
    /// Work remains (budget or deadline ran out first): keep reconciling.
    Pending,
    /// Every desired quad is resident or a known asset miss.
    Settled,
    /// Nothing is left to try, but `n` quads were refused or held back because
    /// the geometry pool is at capacity: the distant ring is incomplete.
    Starved(u64),
}

/// Fold completeness and capacity refusals into one verdict. A starved
/// ring still stops reconciling (`complete`: admission is latched closed until
/// a cell unload compacts the pool, so retrying every idle frame would only
/// re-decode and re-reject), but it must not be announced as settled. The
/// reconcile is armed again when the pool reopens (#6092,
/// [`crate::cell_loader::lod_should_rearm_after_starvation`]).
pub(crate) fn lod_settle_verdict(progress: &LodReconcileProgress) -> LodSettleVerdict {
    if !progress.complete {
        LodSettleVerdict::Pending
    } else if progress.held_back > 0 || progress.rejected_for_capacity > 0 {
        LodSettleVerdict::Starved(progress.held_back.max(progress.rejected_for_capacity))
    } else {
        LodSettleVerdict::Settled
    }
}

/// Decide whether and how much deferred LOD work belongs in this frame.
///
/// Full-detail cell spawns win the main-thread budget. A boundary crossing
/// requests an unbounded per-provider attempt count (`usize::MAX`) so the
/// caller can attempt every newly-exposed LOD footprint atomically before the
/// next frame renders — but the CALLER (`app_step.rs`) is responsible for
/// pairing that with a deadline; this function only decides the attempt
/// count, not the time bound (#3823 / REN-WD-D15-02). Everywhere else, new
/// LOD work waits for the next idle frame.
pub(crate) fn lod_reconcile_budget_for_frame(
    reconcile_pending: bool,
    cells_spawned: usize,
    grid_changed: bool,
    residency_changed: bool,
    idle_attempts_per_provider: usize,
) -> Option<usize> {
    if !reconcile_pending {
        None
    } else if grid_changed {
        // A boundary crossing has already removed the outgoing full cells,
        // but the frame has not rendered yet. Attempt every newly-exposed LOD
        // footprint now so the next presented frame switches atomically from
        // full detail to LOD instead of showing a budget-shaped empty strip.
        // #3823 (REN-WD-D15-02) — unbounded ATTEMPT COUNT here is fine and
        // intentional; it is the caller's paired deadline that keeps a
        // pathological ring from hanging the frame, not this cap.
        Some(usize::MAX)
    } else if cells_spawned == 0 {
        Some(idle_attempts_per_provider)
    } else if residency_changed {
        Some(0)
    } else {
        None
    }
}

/// Whether `update_lod_coverage` needs recomputing this call (#3688). It
/// reads `state.lod_blocks` / `object_lod_blocks` / `loaded` / the VWD REFR
/// query — any of them changing invalidates the last sample, and the first
/// call ever (`!coverage_sampled`) always needs one regardless.
pub(crate) fn should_resample_lod_diagnostics(
    lod_ring_changed: bool,
    loaded_residency_changed: bool,
    coverage_sampled: bool,
) -> bool {
    lod_ring_changed || loaded_residency_changed || !coverage_sampled
}

/// Whether `update_terrain_seam_stats` needs recomputing this call (#3688).
/// Its only input is `state.loaded`'s key set — a boundary crossing that
/// changed the LOD rings but not the full-detail cell set leaves every
/// adjacent-pair verdict exactly as it was.
pub(crate) fn should_resample_terrain_seam(
    loaded_residency_changed: bool,
    seam_sampled: bool,
) -> bool {
    loaded_residency_changed || !seam_sampled
}

/// #5518 — whether the #5222 authored-LOD-quad index should be scanned
/// for `game`. Keys on EITHER family table: the terrain layout and the
/// object scheme are independent per-title decisions, and the object
/// ring consumes the same index under its own table — a title (or mod
/// profile) selecting `FalloutLegacyBlocks` objects without
/// `FalloutLegacy` terrain must still scan, or the ring's
/// `unwrap_or_default()` selects nothing, silently (the
/// "authored path in one ring, nothing in the other" split #5423 set
/// out to remove).
pub(crate) fn should_scan_legacy_lod_quads(
    game: byroredux_plugin::esm::reader::GameKind,
) -> bool {
    matches!(
        crate::env_translate::terrain_lod_layout(game),
        crate::env_translate::TerrainLodLayout::FalloutLegacy
    ) || matches!(
        cell_loader::object_lod_scheme(game),
        Some(cell_loader::ObjectLodScheme::FalloutLegacyBlocks)
    )
}

/// Reconcile terrain, baked-object, and placement-object LOD through one
/// shared policy boundary. Each provider gets its own allowance so a large
/// terrain ring cannot starve the active game-specific object scheme.
///
/// Reclaims are always immediate inside the provider functions. The budget
/// covers only potentially expensive archive/import/upload attempts. Passing
/// `usize::MAX` preserves the deterministic full-radius bootstrap contract
/// for the one-time world-setup caller (untimed there); the per-frame
/// boundary-crossing caller also passes `usize::MAX` but pairs it with a
/// deadline, which `make_budget` below honors regardless of attempt count
/// (#3823 / REN-WD-D15-02).
pub(crate) fn reconcile_lod_rings(
    world: &mut byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::VulkanContext,
    state: &mut streaming::WorldStreamingState,
    player_grid: (i32, i32),
    max_attempts_per_provider: usize,
    deadline: Option<std::time::Instant>,
) -> LodReconcileProgress {
    let tex_provider = state.tex_provider.clone();
    let wctx = state.wctx.clone();
    // #2586 — the authored `lodsettings\<ws>.lod` cell, read once per
    // streaming state like the legacy index below (the archive set and the
    // worldspace never change under it).
    let lod_grid_origin = *state.lod_grid_origin.get_or_insert_with(|| {
        cell_loader::resolve_lod_grid_origin(wctx.as_ref(), |path| {
            tex_provider.extract_mesh_exact(path)
        })
    });
    // #5222 — scan the Fallout-legacy authored-quad index once per
    // streaming state (the opened archive set never changes under it);
    // every other game never pays the name-table walk.
    if state.legacy_lod_quads.is_none()
        && should_scan_legacy_lod_quads(wctx.record_index.game)
    {
        state.legacy_lod_quads = Some(cell_loader::LegacyLodQuadIndex::scan(tex_provider.as_ref()));
    }
    // DLOD-BAND-003 — the FO3/FNV `.dlodsettings` of the LOD source worldspace, read once per streaming state
    // like `lodsettings\<ws>.lod` above; only the legacy family authors one.
    if state.legacy_lod_descriptor.is_none() {
        let descriptor = should_scan_legacy_lod_quads(wctx.record_index.game)
            .then(|| {
                let path = cell_loader::dlodsettings_path(&wctx.lod_worldspace_key().to_ascii_lowercase());
                tex_provider.extract_mesh_exact(&path).and_then(|bytes| cell_loader::parse_dlodsettings(&bytes))
            })
            .flatten();
        // DLOD-BAND-004 (#7583) — a cross-check, logged once: where every authored quad tiles on the descriptor's
        // SW cell the selection already has one residue class per level, so the descriptor is never an input.
        if let (Some(descriptor), Some(index)) = (descriptor, state.legacy_lod_quads.as_ref()) {
            let key = wctx.lod_worldspace_key().to_ascii_lowercase();
            log::debug!(
                "DLOD-BAND-004: {key} descriptor SW cell {:?} {} every authored quad (cross-check only)",
                descriptor.sw,
                if index.descriptor_tiles(&key, &descriptor) { "tiles" } else { "does not tile" },
            );
        }
        state.legacy_lod_descriptor = Some(descriptor);
    }
    let resident_full_cells: HashSet<_> = state.loaded.keys().copied().collect();
    let input = LodReconcileInput {
        tex_provider: tex_provider.as_ref(),
        wctx: wctx.as_ref(),
        player_grid,
        lod_grid_origin,
        legacy_lod_quads: state.legacy_lod_quads.as_ref(),
        resident_full_cells: &resident_full_cells,
        full_detail_radius: state.radius_unload,
    };
    // Every provider draws on its own attempt allowance (so a large terrain
    // ring cannot starve the active object scheme) but shares ONE wall-clock
    // deadline with the rest of the frame's streaming work — the attempt
    // count bounds fairness, the deadline bounds the frame (EX-07 / #2376).
    //
    // #3823 (REN-WD-D15-02) — `max_attempts_per_provider == usize::MAX` and
    // "untimed" are INDEPENDENT axes, not implied by each other. The
    // one-time world-setup bootstrap (`scene/world_setup.rs`) passes
    // `(usize::MAX, None)` and is deliberately untimed — it runs once before
    // the first frame. The per-frame boundary-crossing caller
    // (`app_step.rs`) passes `(usize::MAX, Some(deadline))` — unbounded
    // attempts is still the right shape (every newly-exposed LOD footprint
    // should settle atomically), but it MUST still honor a caller-supplied
    // deadline as a safety ceiling against a pathological ring. See
    // `LodWorkBudget::for_reconcile`'s doc for the bug this replaced (an
    // `(usize::MAX, _)` match arm that discarded any deadline outright).
    let make_budget = || LodWorkBudget::for_reconcile(max_attempts_per_provider, deadline);
    let rejections_before = ctx.mesh_registry.scene_geometry_admission_rejections();

    let mut terrain_budget = make_budget();
    let terrain_complete = cell_loader::stream_lod_blocks(
        world,
        ctx,
        &input,
        Some(&mut state.mat_provider),
        &mut state.lod_blocks,
        &mut state.lod_missing_blocks,
        &mut state.lod_terrain_available,
        &mut terrain_budget,
    );

    let mut object_budget = make_budget();
    let object_complete = cell_loader::stream_object_lod_blocks(
        world,
        ctx,
        &input,
        &mut state.object_lod_blocks,
        &mut state.lod_object_available,
        &mut object_budget,
    );

    let mut placement_budget = make_budget();
    let placement_complete = cell_loader::stream_placement_lod_blocks(
        world,
        ctx,
        &input,
        &mut state.placement_lod_blocks,
        &mut placement_budget,
    );

    // #4913 — Skyrim's distant tree billboards ride their own allowance too.
    let mut tree_budget = make_budget();
    let tree_complete = cell_loader::stream_tree_lod_blocks(
        world,
        ctx,
        &input,
        &mut state.tree_lod,
        &mut tree_budget,
    );
    // #6638 — Oblivion's `.lod` TREE groups and Fallout 3's `.dtl` files: the other tree containers, on
    // their own allowance (DLOD-PERF-002).
    let mut legacy_tree_budget = make_budget();
    let legacy_tree_complete = cell_loader::stream_legacy_tree_lod_blocks(
        world,
        ctx,
        &input,
        &mut state.legacy_tree_lod,
        &mut legacy_tree_budget,
    );

    let attempted = terrain_budget.spent()
        + object_budget.spent()
        + placement_budget.spent()
        + tree_budget.spent()
        + legacy_tree_budget.spent();
    let held_back = (terrain_budget.held_back()
        + object_budget.held_back()
        + placement_budget.held_back()
        + tree_budget.held_back()
        + legacy_tree_budget.held_back()) as u64;
    if attempted > 0 {
        flush_pending_lod_textures(ctx);
    }

    let complete = terrain_complete
        && object_complete
        && placement_complete
        && tree_complete
        && legacy_tree_complete;
    // #3688 — `update_lod_coverage` and `update_terrain_seam_stats` recompute
    // from scratch (two O(n²) rect scans between them) even on frames where
    // nothing they read changed; their only two console-command readers
    // can't tell the difference. Gate both on whether anything that could
    // change their answer actually moved this call — see
    // `should_resample_lod_diagnostics` / `should_resample_terrain_seam`.
    let lod_ring_changed = attempted > 0;
    let coverage_sampled = world
        .resource::<byroredux_core::ecs::LodCoverageStats>()
        .sampled;
    // #6093 — a ring held back at a closed pool is `complete` (nothing left to
    // try) but its horizon lost quads, so it is not "settled" for the gate.
    let settled = complete && held_back == 0;
    if should_resample_lod_diagnostics(
        lod_ring_changed,
        state.loaded_residency_changed,
        coverage_sampled,
    ) {
        update_lod_coverage(world, state, settled, player_grid);
    } else {
        // `settled` still needs the per-frame write — it tracks whether
        // *this* reconcile call left outstanding work, independent of
        // whether residency changed.
        let mut coverage = world.resource_mut::<byroredux_core::ecs::LodCoverageStats>();
        coverage.settled = settled;
    }
    world
        .resource_mut::<byroredux_core::ecs::LodCoverageStats>()
        .held_back = u32::try_from(held_back).unwrap_or(u32::MAX);
    let seam_sampled = world
        .resource::<byroredux_core::ecs::TerrainSeamStats>()
        .sampled;
    if should_resample_terrain_seam(state.loaded_residency_changed, seam_sampled) {
        update_terrain_seam_stats(world, state);
    }
    state.loaded_residency_changed = false;

    LodReconcileProgress {
        complete,
        attempted,
        rejected_for_capacity: ctx
            .mesh_registry
            .scene_geometry_admission_rejections()
            .saturating_sub(rejections_before),
        held_back,
    }
}

/// Refresh [`byroredux_core::ecs::LodCoverageStats`] from this reconcile's
/// post-state (EX-10/11 / #2371, #2371 VWD follow-up). The checks are cheap
/// key-set diffs/pair scans over residency counts the ring radius already
/// bounds to the tens, not a rescan of the world (the one exception, the VWD
/// REFR query below, is likewise bounded — VWD-flagged placements are a
/// sparse minority and only resident ones are visited) — but two of them are
/// still O(n²) rect scans, so `reconcile_lod_rings` (#3688) skips this call
/// entirely on frames where neither the LOD rings nor `state.loaded` changed
/// since the last sample; only `settled` gets a per-frame write on those
/// skipped frames.
///
/// Placement LOD (Oblivion's per-cell `_far.nif` scheme) is deliberately
/// excluded from the overlap/churn checks: it has no quad-footprint concept
/// to overlap with (`placement_lod_blocks` is keyed by bare cell, one
/// instanced-mesh list per cell, not a banded quadtree), so `find_overlaps`'
/// footprint model does not apply to it. `complete` still folds its
/// settledness in, upstream of this function.
fn update_lod_coverage(
    world: &mut byroredux_core::ecs::World,
    state: &mut streaming::WorldStreamingState,
    settled: bool,
    player_grid: (i32, i32),
) {
    let terrain_keys: Vec<(i32, i32, i32)> = state.lod_blocks.keys().copied().collect();
    // #7434 — the object ring also holds an empty "nothing here" sentinel for a quad that drew nothing. As in
    // the tree rings, residency and the overlap counts take the drawn quads only; the moat takes every
    // resolved one.
    let object_resolved_keys: Vec<(i32, i32, i32)> = state.object_lod_blocks.keys().copied().collect();
    let object_keys_with_holes: Vec<((i32, i32, i32), u16)> = state
        .object_lod_blocks
        .iter()
        .filter(|(_, block)| block.drew())
        .map(|(key, block)| (*key, block.hole_mask))
        .collect();
    let object_keys: Vec<(i32, i32, i32)> = object_keys_with_holes.iter().map(|&(key, _)| key).collect();
    let full_cells: Vec<(i32, i32)> = state.loaded.keys().copied().collect();

    // DLOD-GATE-001/-003/-004 — the tree ring is keyed by south-west cell (every file is a level-4 quad),
    // so it joins the overlap and churn checks as `(level, x, y)` footprints.
    let mut tree_keys: Vec<(i32, i32, i32)> = state.tree_lod.resident_keys();
    // #6638 — the Oblivion / Fallout 3 tree units join the same tree checks (their footprints are cells or
    // `.dtl` quads, so the overlap and churn arithmetic is unchanged).
    tree_keys.extend(state.legacy_tree_lod.resident_keys());
    let overlaps = cell_loader::find_overlaps(&terrain_keys)
        + cell_loader::find_overlaps(&object_keys)
        + cell_loader::find_overlaps(&tree_keys);
    let terrain_keys_with_holes: Vec<((i32, i32, i32), u16)> = state
        .lod_blocks
        .iter()
        .map(|(key, block)| (*key, block.hole_mask))
        .collect();
    // DLOD-OBJ-002 / DLOD-TREE-008 — a baked level-4 object quad and a tree quad that straddle the resident
    // boundary are drawn minus the resident cells (their hole masks), so they are counted like the terrain
    // ring's holed finest blocks: only a cell that is both resident and still drawn is an overlap.
    let tree_keys_with_holes: Vec<((i32, i32, i32), u16)> = state.tree_lod.resident_keys_with_holes();
    // #7431 — the legacy `.dtl` quads are mostly level 8, past what a `u16` mask holds, so that ring counts
    // its own overlaps against the cells each unit was built without.
    let full_detail_overlaps =
        cell_loader::find_terrain_full_detail_overlaps(&terrain_keys_with_holes, &full_cells)
            + cell_loader::find_terrain_full_detail_overlaps(&object_keys_with_holes, &full_cells)
            + cell_loader::find_terrain_full_detail_overlaps(&tree_keys_with_holes, &full_cells)
            + state.legacy_tree_lod.full_detail_overlaps(&full_cells);

    // EXAL §5.2's VWD culling rule, checked live rather than only by
    // construction: a resident `VisibleWhenDistant` full REFR's cell must
    // never fall inside a resident object-LOD quad's footprint (that quad's
    // `.bto` already bakes the object in — both drawing it is the z-fight
    // the rule exists to prevent). `find_terrain_full_detail_overlaps`
    // answers exactly this shape of question (does a LOD quad footprint
    // intersect a given cell, net of its hole mask); a VWD REFR's cell is that same kind of
    // "still-resident full-detail" input, just gathered from a different
    // source than `state.loaded`. Terrain LOD is deliberately excluded —
    // VWD culls against the *object* scheme only (EXAL §5.2), terrain LOD
    // has no discrete-object concept to conflict with.
    let vwd_cells = resident_vwd_refr_cells(world);
    let vwd_full_model_overlaps =
        cell_loader::find_terrain_full_detail_overlaps(&object_keys_with_holes, &vwd_cells);

    // Only compare settled snapshots. During a reconcile the finest terrain
    // blocks can be temporarily removed while their resident-cell hole masks
    // are rebuilt; treating that in-flight gap as eviction reports false
    // churn even though the settled ring never flaps.
    if settled {
        state.terrain_lod_churn.observe(&state.lod_blocks);
        state.object_lod_churn.observe(&state.object_lod_blocks);
        state.tree_lod_churn.observe_keys(tree_keys.iter().copied().collect());
    }

    // DLOD-GATE-005 — the moat each ring leaves at the resident boundary. Only the finest-quad edge (4 cells)
    // reaches beyond a resident cell, so that is the candidate band. A cell with no authored object quad at any
    // ladder level (#7582: one level missing says nothing, another can hold the cell; FO3/FNV read that from
    // their authored index) and a cell outside every authored `.btt` quad are not moat.
    let resident_full: std::collections::HashSet<(i32, i32)> = full_cells.iter().copied().collect();
    let game = state.wctx.record_index.game;
    const FINEST_QUAD_EDGE: i32 = cell_loader::QUAD_EDGE_CELLS;
    let object_moat_cells = match (cell_loader::object_ring_cells(game), cell_loader::object_lod_scheme(game)) {
        (Some(ring), Some(scheme)) => {
            let grid_origin = state.lod_grid_origin.unwrap_or_default();
            let tex_provider = state.tex_provider.clone();
            let wctx = state.wctx.clone();
            let available_cache = &mut state.lod_object_available;
            // FO3/FNV select from the archive's authored index, whose quads sit on lattices no single origin
            // reproduces, so the index answers instead of a lattice probe. Without an index (the scan never ran,
            // and the ring warns) nothing draws, and every cell stays countable.
            let legacy_authored = matches!(scheme, cell_loader::ObjectLodScheme::FalloutLegacyBlocks).then(|| {
                state
                    .legacy_lod_quads
                    .as_ref()
                    .map(|index| index.objects_for(wctx.lod_worldspace_key()))
            });
            cell_loader::count_moat_cells(
                &resident_full,
                &object_resolved_keys,
                player_grid,
                ring,
                FINEST_QUAD_EDGE,
                |cx, cy| match &legacy_authored {
                    Some(Some(authored)) => cell_loader::cell_outside_authored_quads(cx, cy, authored),
                    Some(None) => false,
                    None => cell_loader::object_cell_unauthored(cx, cy, grid_origin, |level, qx, qy| {
                        // The descent's own memo (same path, same answer), so a probe is paid once.
                        *available_cache.entry((level, qx, qy)).or_insert_with(|| {
                            tex_provider.has_mesh(&cell_loader::object_lod_archive_path(
                                scheme,
                                wctx.lod_worldspace_key(),
                                level,
                                qx,
                                qy,
                            ))
                        })
                    }),
                },
            )
        }
        _ => 0,
    };
    // A game has the `.btt` ring or a legacy tree container, never both, so one of these two terms is 0.
    let legacy_tree_moat_cells =
        state.legacy_tree_lod.moat_cells(game, &resident_full, player_grid, state.radius_unload);
    let btt_tree_moat_cells = match (cell_loader::tree_load_cells(game), state.tree_lod.authored_quads()) {
        (Some(ring), Some(quads)) => cell_loader::count_moat_cells(
            &resident_full,
            &state.tree_lod.resolved_keys(),
            player_grid,
            ring,
            FINEST_QUAD_EDGE,
            |cx, cy| {
                !quads
                    .iter()
                    .any(|&(qx, qy)| cx >= qx && cx < qx + FINEST_QUAD_EDGE && cy >= qy && cy < qy + FINEST_QUAD_EDGE)
            },
        ),
        _ => 0,
    };

    let mut coverage = world.resource_mut::<byroredux_core::ecs::LodCoverageStats>();
    coverage.sampled = true;
    coverage.settled = settled;
    coverage.overlaps = overlaps;
    coverage.full_detail_overlaps = full_detail_overlaps;
    coverage.vwd_full_model_overlaps = vwd_full_model_overlaps;
    coverage.terrain_churn = state.terrain_lod_churn.churned();
    coverage.object_churn = state.object_lod_churn.churned();
    coverage.tree_churn = state.tree_lod_churn.churned();
    coverage.terrain_resident = terrain_keys.len() as u32;
    coverage.object_resident = object_keys.len() as u32;
    coverage.tree_resident = tree_keys.len() as u32;
    coverage.placement_resident = state
        .placement_lod_blocks
        .values()
        .filter(|block| !block.entities.is_empty())
        .count() as u32;
    coverage.object_moat_cells = object_moat_cells;
    coverage.tree_moat_cells = btt_tree_moat_cells + legacy_tree_moat_cells;
}

/// Refresh [`byroredux_core::ecs::TerrainSeamStats`] from the currently
/// resident exterior tiles (EX-10/11 item 7, #2371) — the live consumer of
/// `cell_loader::terrain_seam::check_seam`.
///
/// Walks `state.loaded`'s key set for east/north neighbor pairs that are
/// BOTH resident, so a boundary pair is checked exactly once (not twice,
/// once from each side). `LandscapeData` for both sides is looked up
/// straight from `state.wctx.record_index` — no retention cache needed;
/// see `terrain_seam.rs`'s module doc for why the original plan's "needs a
/// new cache" premise was wrong. A pair where either side lacks LAND (or
/// isn't in the exterior cell map at all — shouldn't happen for a resident
/// tile, but a missing lookup fails soft here rather than panicking) is
/// silently skipped, not counted as checked.
///
/// Cost: at most `2 × state.loaded.len()` neighbor lookups plus one
/// `O(33)` `check_seam_edges` call per actually-adjacent pair, plus one LAND
/// decode (`CellData::terrain()` inflates the stored record, ~46 µs on FNV)
/// for each cell that landed since the last pass — #7959: the pass used to
/// decode both cells of every pair, 59 ms at the default radius 12. Each
/// cell's sides stay in `state.seam_edges` until it unloads. `state.loaded`'s key set (not LOD ring state) is the only input
/// — a pair's verdict cannot change until the resident set does — so
/// `reconcile_lod_rings` (#3688) only calls this on a `loaded_residency_changed`
/// frame, settled or not; the LOD-only frames `update_lod_coverage` still
/// recomputes for have nothing here that could have moved.
fn update_terrain_seam_stats(
    world: &mut byroredux_core::ecs::World,
    state: &mut streaming::WorldStreamingState,
) {
    let Some(cells) = state
        .wctx
        .record_index
        .cells
        .exterior_cells
        .get(&state.wctx.worldspace_key)
    else {
        return;
    };

    // #7959 — `CellData::terrain()` inflates and decodes the stored LAND
    // record on every call, so take each resident cell's sides once and keep
    // them while it stays resident. A pass then decodes only the cells that
    // landed since the last one, not two records per pair.
    let loaded = &state.loaded;
    state.seam_edges.retain(|grid, _| loaded.contains_key(grid));
    for grid in loaded.keys() {
        state.seam_edges.entry(*grid).or_insert_with(|| {
            cells
                .get(grid)
                .and_then(|c| c.terrain())
                .map(|land| cell_loader::SeamEdges::of(&land))
        });
    }
    let seam_edges = &state.seam_edges;

    let mut pairs_checked = 0u32;
    let mut pairs_dirty = 0u32;
    let mut height_mismatch_vertices = 0u32;
    let mut normal_mismatch_pairs = 0u32;
    // #6458 — `note_dirty_pair` keeps the list sorted, so it is independent of
    // `state.loaded`'s iteration order.
    let mut dirty_pairs = byroredux_core::ecs::TerrainSeamStats::default();

    let mut check_pair = |a: (i32, i32), b: (i32, i32), direction: cell_loader::SeamDirection| {
        let (Some(Some(edges_a)), Some(Some(edges_b))) = (seam_edges.get(&a), seam_edges.get(&b))
        else {
            return;
        };
        let report = cell_loader::check_seam_edges(edges_a, edges_b, direction);
        pairs_checked += 1;
        // #2371 live-data finding (2026-08-26): `pairs_dirty` — the field
        // `TerrainSeamStats::verdict()` fails on — is deliberately
        // height-only, not `!report.is_clean()`. A live FO4 Commonwealth
        // grid-cross run measured height agreement at shared edges
        // (3 mismatched vertices across 17 checked pairs) but VNML
        // raw-normal-byte disagreement at 15/17 pairs — heights are the
        // real geometric-crack signal (authored terrain shares
        // byte-identical LAND height payloads at seams, so *any*
        // difference there is a real authoring/merge defect), but a
        // per-vertex boundary normal computed one-sidedly by each cell's
        // own authoring pass is a plausible, benign per-game convention
        // (see FO4's `_msn`-vs-Skyrim's-`_n` LOD-normal precedent
        // elsewhere in this codebase) — not confirmed to produce any
        // visible lighting seam. Making every FO4 boundary run hard-fail
        // on that unconfirmed signal would be noise, not a gate. Reported
        // via `normal_mismatch_pairs` below regardless, so a future
        // session with visual-inspection or RenderDoc time can confirm or
        // correct this and fold it back into `pairs_dirty` if warranted.
        if !report.height_mismatches.is_empty() {
            pairs_dirty += 1;
            dirty_pairs.note_dirty_pair(a, b);
        }
        height_mismatch_vertices += report.height_mismatches.len() as u32;
        if report.normal_bytes_differ == Some(true) {
            normal_mismatch_pairs += 1;
        }
    };

    for &(gx, gy) in state.loaded.keys() {
        if state.loaded.contains_key(&(gx + 1, gy)) {
            check_pair((gx, gy), (gx + 1, gy), cell_loader::SeamDirection::EastWest);
        }
        if state.loaded.contains_key(&(gx, gy + 1)) {
            check_pair(
                (gx, gy),
                (gx, gy + 1),
                cell_loader::SeamDirection::NorthSouth,
            );
        }
    }

    let mut stats = world.resource_mut::<byroredux_core::ecs::TerrainSeamStats>();
    stats.sampled = true;
    stats.pairs_checked = pairs_checked;
    stats.pairs_dirty = pairs_dirty;
    stats.height_mismatch_vertices = height_mismatch_vertices;
    stats.normal_mismatch_pairs = normal_mismatch_pairs;
    stats.dirty_pairs = dirty_pairs.dirty_pairs;
}

/// Distinct grid cells containing at least one resident
/// [`crate::components::VisibleWhenDistant`]-flagged full REFR — the live
/// input side of the VWD culling audit above.
///
/// Deduplicated the same way `state.loaded.keys()` already is: a cell with
/// several VWD statics is one overlap incident, not one per REFR. The
/// marker is a sparse ZST (most placements aren't VWD-flagged), so querying
/// it first and looking up `GlobalTransform` per hit is cheaper than a
/// joint query would be over the far larger `GlobalTransform` set. Both
/// read queries are hoisted so each storage lock is acquired once.
fn resident_vwd_refr_cells(world: &byroredux_core::ecs::World) -> Vec<(i32, i32)> {
    type Vwd = crate::components::VisibleWhenDistant;
    type GlobalTransform = byroredux_core::ecs::GlobalTransform;
    // Keep the TypeId-sorted acquisition order used by multi-component
    // queries; these two read locks span the sparse marker iteration.
    let (vwd_query, transform_query) = if std::any::TypeId::of::<Vwd>()
        < std::any::TypeId::of::<GlobalTransform>()
    {
        let Some(vwd) = world.query::<Vwd>() else {
            return Vec::new();
        };
        let Some(transform) = world.query::<GlobalTransform>() else {
            return Vec::new();
        };
        (vwd, transform)
    } else {
        let Some(transform) = world.query::<GlobalTransform>() else {
            return Vec::new();
        };
        let Some(vwd) = world.query::<Vwd>() else {
            return Vec::new();
        };
        (vwd, transform)
    };
    let mut cells = rustc_hash::FxHashSet::default();
    for (entity, _) in vwd_query.iter() {
        if let Some(t) = transform_query.get(entity) {
            cells.insert(streaming::world_pos_to_grid(
                t.translation.x,
                t.translation.z,
            ));
        }
    }
    cells.into_iter().collect()
}

/// LOD texture resolution happens after normal cell-load texture flushing.
/// Flush those deferred DDS uploads at the same boundary that owns the LOD
/// work so a static camera never leaves the ring bound to checker slots.
fn flush_pending_lod_textures(ctx: &mut byroredux_renderer::VulkanContext) {
    let Some(allocator) = ctx.allocator.as_ref() else {
        return;
    };
    let pending = ctx.texture_registry.pending_dds_upload_count();
    if pending == 0 {
        return;
    }
    if let Err(e) = ctx.texture_registry.flush_pending_uploads(
        &ctx.device,
        allocator,
        &ctx.graphics_queue,
        ctx.transfer_pool,
        &ctx.transfer_fence,
    ) {
        log::warn!("LOD texture flush failed ({pending} pending): {e}");
    }
}

/// Per-cell pool cost of the ground, measured at FO4 radius 4 with the
/// geometry census (`BYROREDUX_GEOMETRY_CENSUS=1`, nothing refused): 81 terrain
/// meshes = 88 209 vertices (33 x 33 = 1089 each) and 497 664 indices (32 x 32 x
/// 6 = 6144 each); 12 water planes = 27 234 vertices (336 per cell) and 40 848
/// indices (504 per cell).
const GROUND_VERTICES_PER_CELL: usize = 1089 + 336;
const GROUND_INDICES_PER_CELL: usize = 6144 + 504;
/// Room for the distant terrain LOD ring (FO4 `.btr` blocks are ~1 100 vertices;
/// ~250 blocks across the ladder) — bounded, independent of the radius.
const TERRAIN_LOD_VERTICES: usize = 300_000;
const TERRAIN_LOD_INDICES: usize = 1_200_000;
/// Room for actors beyond what props may use: 415 181 vertices / 1 771 239
/// indices at FO4 radius 4 (427 skinned meshes), with headroom for a larger ring.
const ACTOR_VERTICES: usize = 600_000;
const ACTOR_INDICES: usize = 2_600_000;

/// The geometry-pool reserve an exterior session streaming out to
/// `radius_unload` needs: the ground (terrain + water for every cell the
/// hysteresis ring can hold, the terrain LOD ring, and the renderer's
/// terrain-patch pool) must always fit, then actors, before props take what is
/// left. The renderer holds each reserve back only until its own tier fills it
/// (#7433), so everything admitted as ground has to be counted here. A fixed percentage starved terrain at
/// FO4's default radius 12 (625 cells = ~680 k terrain vertices against a 350 k
/// reserve): 178 terrain cells, the water planes and the whole LOD terrain ring
/// were refused, which drew as a void.
pub(crate) fn exterior_pool_reserve(
    radius_unload: i32,
    game: byroredux_plugin::esm::reader::GameKind,
) -> byroredux_renderer::PoolReserve {
    let side = 2 * radius_unload.max(0) as usize + 1;
    let cells = side * side;
    // The props' bound covers the load ring it was measured on; the unload
    // ring's extra row is resident only through a crossing (`radius_unload`
    // is `radius_load + 1`), and sizing over it would claim the whole pool at
    // New Vegas's radius 12, where props alone hold 4.58 M of 7 M vertices.
    let load_side = 2 * (radius_unload - 1).max(0) as usize + 1;
    let load_cells = load_side * load_side;
    let (prop_vertices_per_cell, prop_indices_per_cell) = prop_bound_per_cell(game);
    use byroredux_renderer::vulkan::terrain_patch::{
        TERRAIN_PATCH_POOL_INDICES, TERRAIN_PATCH_POOL_VERTICES,
    };
    byroredux_renderer::PoolReserve {
        ground_vertices: cells * GROUND_VERTICES_PER_CELL
            + TERRAIN_LOD_VERTICES
            + TERRAIN_PATCH_POOL_VERTICES,
        ground_indices: cells * GROUND_INDICES_PER_CELL
            + TERRAIN_LOD_INDICES
            + TERRAIN_PATCH_POOL_INDICES,
        actor_vertices: ACTOR_VERTICES,
        actor_indices: ACTOR_INDICES,
        prop_vertices: load_cells * prop_vertices_per_cell,
        prop_indices: load_cells * prop_indices_per_cell,
    }
}

/// The props' bound per exterior cell, in vertices and indices: the room
/// generated `.spt` trees must leave them (TREE-GEN-032, the owner's per-game
/// choice of 2026-12-05). Each row is the game's densest tree fixture at
/// radius 12 with the preview off (`docs/engine/exal-trees.md` §4.5): the
/// prop tier's live use (placed models plus object and tree LOD, which share
/// the tier) divided by the 625 cells loaded, rounded up. Measured 2026-12-05
/// (`geometry-census-trees`): Oblivion `tamriel` −8,6 751 341 vertices /
/// 2 143 095 indices; New Vegas `wastelandnv` 2,7 4 579 835 / 10 251 729;
/// Fallout 3 `wasteland` −4,9 3 473 385 / 7 713 249. Fallout 3 and New Vegas
/// share one game kind, so their row is the larger of the two, New Vegas's. A
/// game with no row of its own takes the largest.
fn prop_bound_per_cell(game: byroredux_plugin::esm::reader::GameKind) -> (usize, usize) {
    use byroredux_plugin::esm::reader::GameKind;
    const OBLIVION: (usize, usize) = (1_203, 3_429);
    const FALLOUT_3_NV: (usize, usize) = (7_328, 16_403);
    match game {
        GameKind::Oblivion => OBLIVION,
        GameKind::Fallout3NV => FALLOUT_3_NV,
        _ => (OBLIVION.0.max(FALLOUT_3_NV.0), OBLIVION.1.max(FALLOUT_3_NV.1)),
    }
}

/// Drain every rootless distant-LOD owner out of a worldspace-streaming state,
/// returning the resident blocks and worldspace water plane so the caller can
/// hand each to its canonical reclaim fn (`unload_lod_block` /
/// `unload_object_lod_block` / `unload_placement_lod_block` /
/// `unload_lod_water_plane`). Pure over the containers (no `World` /
/// `VulkanContext`) so the "LOD blocks are part of the worldspace-drain
/// reclaim set" contract is unit-testable without a GPU device — these
/// blocks carry no `CellRoot`, so the only thing that proves they're
/// reclaimed on a mid-session transition is this collection step (#1536).
///
/// Mirrors the `collect_victim_gpu_handles` (#1341) extraction in
/// `cell_loader::unload`. `placement_lod_blocks` (#1726) and
/// `object_lod_blocks` are mutually exclusive per game, but both are drained
/// unconditionally so the reclaim set is game-agnostic. LOD water belongs in
/// this same transaction: it has no `CellRoot`, so collecting it separately
/// would leave the transition's water-ownership invariant outside the tested
/// reclaim boundary.
pub(crate) fn drain_lod_reclaim_targets(
    lod_blocks: &mut HashMap<(i32, i32, i32), LodBlock>,
    object_lod_blocks: &mut HashMap<(i32, i32, i32), ObjectLodBlock>,
    placement_lod_blocks: &mut HashMap<(i32, i32), PlacementLodBlock>,
    lod_water: &mut Option<LodWaterPlane>,
) -> (
    Vec<LodBlock>,
    Vec<ObjectLodBlock>,
    Vec<PlacementLodBlock>,
    Option<LodWaterPlane>,
) {
    (
        lod_blocks.drain().map(|(_, b)| b).collect(),
        object_lod_blocks.drain().map(|(_, b)| b).collect(),
        placement_lod_blocks.drain().map(|(_, b)| b).collect(),
        lod_water.take(),
    )
}

pub fn drain_streaming_state(
    world: &mut byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::VulkanContext,
    streaming_slot: &mut Option<streaming::WorldStreamingState>,
) {
    let Some(mut state) = streaming_slot.take() else {
        return;
    };
    cancel_active_streaming_apply(world, ctx, &mut state);
    // #3377 — the persistent CELL's own in-flight apply drives the same
    // `ReferenceLoadJob` through the same `load_references_budgeted` as
    // the streamed tiles, so it stages clip handles in
    // `accum.pending_clip_handles` that are only committed to
    // `NifImportRegistry` at end-of-cell. Dropping the job with the
    // struct — which is all this function used to do — skipped the
    // `#863` release, pinning one `AnimationClip` per cache-miss REFR
    // with an embedded clip for the process lifetime, once per drain.
    // The entity half needs nothing extra here: `unload_cell` on
    // `persistent_root` below reclaims them, because the job stamps its
    // range on every yield.
    if let Some(job) = state.persistent_apply.take() {
        job.cancel(world);
    }
    // #7710 — the snapshot store is deliberately left alone. It used to be cleared
    // here, but the unload batch below captures a row for every resident actor with
    // package state, so the clear emptied nothing that outlived this function. The
    // rows that batch writes are what keeps a persistent-root actor (a companion, a
    // quest NPC: freed from radius streaming but drained at every worldspace
    // crossing) from losing its Travel / Escort progress on each door round trip;
    // a row is consumed by the restore that claims it, and a save load removes the
    // whole store (`reference_state.rs`).
    let cells: Vec<_> = state.loaded.drain().collect();
    let persistent_root = state.persistent_root.take();
    // #6076 — the window names the root being unloaded; a crossing that
    // preserves the root took it out of the state first, so keeps it.
    if persistent_root.is_some() {
        world.remove_resource::<cell_loader::PersistentCellWindow>();
    }
    // #4413 — the authored ground-cover templates are worldspace-scoped: a
    // pseudo cell root, reclaimed in the same batch as the streamed cells.
    let authored_cover_root = state.authored_cover_root.take();
    world.remove_resource::<byroredux_core::ecs::components::groundcover::AuthoredCover>();
    // #1536 — LOD blocks (terrain + object) carry no `CellRoot`, so
    // `unload_cell`'s `CellRootIndex` victim walk can't reach them; their
    // ONLY reclaim path is `unload_{,object_}lod_block`. Pre-fix
    // `drain_streaming_state` iterated only `state.loaded`, so an
    // exterior→interior door-walk mid-session leaked the entire resident LOD
    // ring (up to ~hundreds of blocks: a global-geometry SSBO range + base
    // ground texture refcount + ECS row each). Collect both rings via the
    // pure `drain_lod_reclaim_targets` (unit-tested without a GPU) and feed
    // each through its canonical reclaim fn.
    // #3385 — the availability memo is keyed by quad within this
    // worldspace and archive set; a drain ends that lifetime, so it is
    // cleared alongside the rings it mirrors.
    state.lod_terrain_available.clear();
    state.lod_object_available.clear();

    let tree_lod_blocks = state.tree_lod.drain();
    let (legacy_tree_blocks, legacy_tree_atlas) = state.legacy_tree_lod.drain();
    let (lod_blocks, object_lod_blocks, placement_lod_blocks, lod_water) =
        drain_lod_reclaim_targets(
            &mut state.lod_blocks,
            &mut state.object_lod_blocks,
            &mut state.placement_lod_blocks,
            &mut state.lod_water,
        );
    log::info!(
        "Cell transition: draining {} streamed cells + {} persistent worldspace CELL + {} terrain-LOD + {} object-LOD + {} placement-LOD blocks before swap",
        cells.len(),
        usize::from(persistent_root.is_some()),
        lod_blocks.len(),
        object_lod_blocks.len(),
        placement_lod_blocks.len(),
    );
    // #3386 — one batch, not one call per cell. `unload_cell` is
    // `unload_cell_inner` *plus* `finish_unload_batch`, whose
    // `world.shrink_storages()` + `shrink_blas_scratch_to_fit` are
    // whole-engine passes: the scratch shrink walks the entire
    // mesh-handle-indexed `blas_entries` table, which never reuses a
    // slot and so grows monotonically across a session. This drain tears
    // down the *whole* resident set — 49 cells at `--radius 3`, 121 at
    // `DEFAULT_TRANSITION_RADIUS` — where the boundary eviction ring
    // that motivated `unload_cells` handles three. Per-cell semantics
    // are identical between the two; only the finalization count
    // differs.
    let roots: Vec<_> = cells
        .into_iter()
        .map(|((_gx, _gy), slot)| slot.cell_root)
        .chain(persistent_root)
        .chain(authored_cover_root)
        .collect();
    // Full drain of streaming state: exterior unload
    let unload_timings = cell_loader::unload_cells(world, ctx, &roots);
    // Logged rather than fed to `TelemetryState::record_unload_phases`:
    // that records the steady-state eviction ring's per-boundary
    // histograms, and a one-off whole-resident-set teardown would skew
    // every percentile it reports. This is the only visibility the
    // drain's cost has.
    log::info!(
        "Cell transition: {} roots unloaded in one batch — physics {:?}, index {:?}, handles {:?}, gpu {:?}, owned {:?}, despawn {:?}, finalize {:?}",
        roots.len(),
        unload_timings.physics_register,
        unload_timings.ownership_index,
        unload_timings.handle_collection,
        unload_timings.gpu_release,
        unload_timings.owned_state_release,
        unload_timings.despawn,
        unload_timings.finalization,
    );
    for block in &lod_blocks {
        cell_loader::unload_lod_block(world, ctx, block);
    }
    for block in &object_lod_blocks {
        cell_loader::unload_object_lod_block(world, ctx, block);
    }
    for block in &placement_lod_blocks {
        cell_loader::unload_placement_lod_block(world, ctx, block);
    }
    // #4913 — the tree billboards carry no `CellRoot` either.
    for block in &tree_lod_blocks {
        cell_loader::unload_object_lod_block(world, ctx, block);
    }
    // #6638 — the legacy tree units, then the atlas they all sampled (the ring owns its one reference).
    for block in &legacy_tree_blocks {
        cell_loader::unload_legacy_tree_block(world, ctx, block);
    }
    cell_loader::release_legacy_tree_atlas(ctx, legacy_tree_atlas);
    // #2449 / EXAL-01 — the worldspace-wide LOD water quad carries no
    // `CellRoot` either (same reclaim gap `lod_blocks` had pre-#1536); its
    // only teardown path is here.
    if let Some(plane) = lod_water {
        cell_loader::unload_lod_water_plane(world, ctx, &plane);
    }
    // Mirrors the CloseRequested path — release per-queue Arc
    // clones explicitly before tearing down the rest of the
    // streaming state.
    ctx.flush_pending_destroys();
    state.shutdown(std::time::Duration::from_secs(1));
    // EX-09/17 item 4 — this is the single choke point every streaming
    // teardown funnels through (Exterior→Interior, Exterior→Exterior,
    // save-load reload), so it's the right place to clear the exterior
    // identity mirror — same posture as `unload_current_interior` owning
    // `clear_current_interior_identity`.
    cell_loader::clear_current_exterior_identity(world);
}

/// Result of applying one worker payload through the canonical exterior
/// main-thread boundary.
pub enum StreamingPayloadOutcome {
    /// The payload no longer matches an in-flight request: its cell spawn
    /// was discarded before any ECS or GPU mutation. Its parsed NIF
    /// entries are still salvaged into the import cache (#5512) — the
    /// worker's skip filters assume they landed — so a later request for
    /// a shared model applies without a main-thread parse fallback.
    DroppedStale,
    /// The request was current and its main-thread apply path ran. `center`
    /// is present when the coordinate resolved to a real exterior cell; it is
    /// absent for worldspace holes and failed cell spawns.
    Applied {
        coord: (i32, i32),
        center: Option<byroredux_core::math::Vec3>,
    },
}

fn finish_streaming_import(
    world: &mut byroredux_core::ecs::World,
    mat_provider: &mut crate::asset_provider::MaterialProvider,
    has_texture: &dyn Fn(&str) -> bool,
    model_path: String,
    partial_opt: Option<streaming::PartialNifImport>,
) {
    match partial_opt {
        Some(partial) => {
            cell_loader::finish_partial_import(
                world,
                Some(mat_provider),
                &model_path,
                partial,
                // #4636 — the streaming state carries the texture
                // provider alongside the material one; route the merge's
                // dead-path probe through it.
                has_texture,
            );
        }
        None => {
            let cache_key = canonical_model_path_key(&model_path);
            let freed = {
                let mut reg = world.resource_mut::<cell_loader::NifImportRegistry>();
                reg.insert(cache_key, None)
            };
            // #863 — negative cache inserts can evict a parsed entry carrying
            // an animation clip, so release those slots just like the
            // synchronous payload path.
            if !freed.is_empty() {
                let mut clip_reg =
                    world.resource_mut::<byroredux_core::animation::AnimationClipRegistry>();
                for h in freed {
                    clip_reg.release(h);
                }
            }
        }
    }
}

/// #5512 — finish a stale payload's parsed entries into the NIF import
/// cache instead of discarding them with the payload.
///
/// Both of the worker's skip filters — the request's frozen
/// `cached_keys` snapshot and the #3670 dispatch-batch memo — assume a
/// key the worker skipped is resident in `NifImportRegistry` when a
/// later apply needs it. Before this salvage a key emitted only in a
/// stale-dropped payload never landed (the drop preceded any cache
/// mutation), so the next request sharing the model — another cell, or
/// the same coordinate re-requested at a newer generation — skipped it
/// as a duplicate and its apply hit a main-thread parse fallback inside
/// the frame budget. The imports themselves are valid regardless of the
/// cell spawn's staleness; only the spawn was dead. Salvaging them also
/// repairs the memo's stated premise (see `pre_parse.rs`: the memo is
/// cleared when the queue empties, which under a sustained backlog it
/// never does).
///
/// This is the **synchronous** primitive: it finishes every entry before it
/// returns. The frame loop never calls it with a whole payload (#5715) — it
/// queues the entries and finishes them one budget unit at a time through
/// [`salvage_one_queued_import`]. It stays whole for the untimed paths:
/// [`consume_streaming_payload`], the deterministic bootstrap that has no frame
/// to protect.
fn salvage_stale_imports<I>(
    world: &mut byroredux_core::ecs::World,
    mat_provider: &mut crate::asset_provider::MaterialProvider,
    has_texture: &dyn Fn(&str) -> bool,
    telemetry: &mut streaming::StreamingTelemetry,
    entries: I,
) -> usize
where
    I: IntoIterator<Item = (String, Option<streaming::PartialNifImport>)>,
{
    let mut salvaged = 0usize;
    for (model_path, partial) in entries {
        finish_streaming_import(world, mat_provider, has_texture, model_path, partial);
        salvaged += 1;
    }
    telemetry.worker_stale_salvaged_imports = telemetry
        .worker_stale_salvaged_imports
        .saturating_add(salvaged as u64);
    salvaged
}

/// Finish at most ONE import from the owed-salvage queue (#5715), returning
/// whether it did. The unit of work the frame budget charges: the caller yields
/// between calls, so a stale payload's hundreds of imports spread across frames
/// instead of running back to back inside one.
fn salvage_one_queued_import(
    world: &mut byroredux_core::ecs::World,
    mat_provider: &mut crate::asset_provider::MaterialProvider,
    has_texture: &dyn Fn(&str) -> bool,
    telemetry: &mut streaming::StreamingTelemetry,
    queue: &mut std::collections::VecDeque<(String, Option<streaming::PartialNifImport>)>,
) -> bool {
    let Some(entry) = queue.pop_front() else {
        return false;
    };
    salvage_stale_imports(world, mat_provider, has_texture, telemetry, [entry]);
    true
}

/// `salvage` is whether a cancel mid-FinishImports still owes the registry the
/// payload's remaining imports. A boundary cancel on the frame loop does (the
/// worker lives on); a worldspace drain does not — the state, worker and its
/// skip filters die with it, so there is nothing left whose premise a salvage
/// would repair (#5715).
fn cancel_streaming_apply_job(
    world: &mut byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::VulkanContext,
    state: &mut streaming::WorldStreamingState,
    job: streaming::StreamingCellApplyJob,
    salvage: bool,
) {
    // #5512 — a cancel mid-FinishImports still owes the registry the
    // payload's remaining imports (the skip-filter residency premise);
    // only the cell spawn is cancelled. A mid-Spawn cancel cannot lose
    // imports — they all finished before BeginExterior ran. #5715 — queued, so
    // they finish under the frame budget rather than in this call.
    match job.phase {
        streaming::StreamingCellApplyPhase::FinishImports(imports) => {
            if salvage {
                state.stale_salvage.extend(imports);
            }
        }
        streaming::StreamingCellApplyPhase::Spawn(cell_job) => {
            cell_job.cancel(world, ctx);
            // #6076 — a cancel after the tile promoted its persistent actors
            // must hand them back their stubs.
            cell_loader::ensure_persistent_actor_stubs(
                world,
                &state.wctx,
                &[job.coord],
                state.persistent_root,
            );
        }
        _ => {}
    }
}

/// Cancel and reclaim the partially-applied cell, if any.
///
/// Used by worldspace drains; normal boundary cancellation happens
/// automatically when the active job's generation no longer exists in
/// `pending`.
pub(crate) fn cancel_active_streaming_apply(
    world: &mut byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::VulkanContext,
    state: &mut streaming::WorldStreamingState,
) {
    if let Some(job) = state.active_apply.take() {
        state.pending.remove(&job.coord);
        // The worldspace drain: the state is about to be thrown away (#5715).
        cancel_streaming_apply_job(world, ctx, state, job, false);
        end_apply_texture_prefetch(state);
    }
}

/// Queue background reads for the textures of the model just finished into
/// the import cache under `cache_key`. Its external materials are merged,
/// so the slot paths are the ones this cell's spawn slices will resolve;
/// reading them now on the worker pool takes that archive read + inflate
/// off the main thread (41% of apply time on FO4 before this).
fn prefetch_import_textures(
    world: &byroredux_core::ecs::World,
    ctx: &byroredux_renderer::VulkanContext,
    state: &mut streaming::WorldStreamingState,
    cache_key: &str,
) {
    let entry = {
        let reg = world.resource::<cell_loader::NifImportRegistry>();
        match reg.get(cache_key) {
            Some(Some(entry)) => std::sync::Arc::clone(entry),
            _ => return,
        }
    };
    let paths = {
        let pool = world.resource::<byroredux_core::string::StringPool>();
        entry.texture_prefetch_paths(&pool, &state.tex_provider)
    };
    let mut seen = HashSet::new();
    let keys = paths
        .iter()
        .map(|path| crate::asset_provider::canonical_texture_key(path))
        .filter(|key| seen.insert(key.clone()) && !state.tex_provider.texture_resident(ctx, key));
    let floors = state.tex_provider.streams_floors(ctx.texture_registry.streaming());
    let queued = crate::asset_provider::prefetch_textures(
        &state.tex_provider,
        &state.pool,
        keys,
        floors,
    );
    state
        .telemetry
        .record_texture_prefetch(queued, state.tex_provider.prefetch_stats());
}

/// The apply that queued the staged texture reads is over (complete,
/// cancelled, or dropped): snapshot the store's stats and discard whatever
/// no resolve took, so staged bytes never outlive their cell.
fn end_apply_texture_prefetch(state: &mut streaming::WorldStreamingState) {
    state
        .telemetry
        .record_texture_prefetch(0, state.tex_provider.prefetch_stats());
    state.tex_provider.clear_prefetch();
}

/// Advance steady-state main-thread cell application under one shared
/// deadline. Stale payloads are discarded for free; current work proceeds
/// through NIF finalization, exterior setup, then one-or-more placed REFRs.
pub(crate) fn advance_streaming_apply(
    world: &mut byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::VulkanContext,
    state: &mut streaming::WorldStreamingState,
    budget: &mut FrameTimeBudget,
) -> bool {
    if let Some(job) = state.persistent_apply.take() {
        let wctx = state.wctx.clone();
        match job.advance(
            wctx.as_ref(),
            world,
            ctx,
            state.tex_provider.as_ref(),
            Some(&mut state.mat_provider),
            budget,
        ) {
            cell_loader::PersistentCellApplyProgress::Pending(job) => {
                state.persistent_apply = Some(job);
                return budget.completed_units() > 0;
            }
            cell_loader::PersistentCellApplyProgress::Complete => {
                ctx.signal_temporal_discontinuity(SVGF_TAA_STREAMING_RECOVERY_FRAMES);
            }
        }
    }

    loop {
        if budget.should_yield() {
            return budget.completed_units() > 0;
        }

        // #5715 — one owed salvage import per iteration, ahead of the next
        // payload: the registry owes these keys to requests already in flight,
        // and a unit at a time lets the yield check above bound the frame.
        if salvage_one_queued_import(
            world,
            &mut state.mat_provider,
            &|p| state.tex_provider.has_texture(p),
            &mut state.telemetry,
            &mut state.stale_salvage,
        ) {
            budget.complete_unit();
            continue;
        }

        if state.active_apply.is_none() {
            let mut payload = loop {
                let Ok(payload) = state.payload_rx.try_recv() else {
                    return budget.completed_units() > 0;
                };
                state.telemetry.record_worker(payload.timings.clone());
                let coord = (payload.gx, payload.gy);
                match streaming::classify_payload(&state.pending, coord, payload.generation) {
                    streaming::PayloadDecision::Apply => break payload,
                    streaming::PayloadDecision::StaleNewerPending { .. }
                    | streaming::PayloadDecision::StaleNoPending => {
                        log::debug!(
                            "Dropping stale streaming payload ({},{}) gen={}",
                            payload.gx,
                            payload.gy,
                            payload.generation
                        );
                        // #5512 — the payload's imports are valid work even
                        // though its cell spawn is dead; they must still be
                        // finished so the worker's skip filters keep their
                        // residency premise. #5715 — queued and finished one
                        // per budget unit at the top of this loop: finishing
                        // them here ran every import of the payload before the
                        // yield check could see the clock, and only charged
                        // the frame afterwards.
                        state.stale_salvage.extend(payload.parsed);
                    }
                }
            };
            // TREE-GEN-014 — the worker's variants wait here for the cell's
            // placements; one apply runs at a time, so this replaces the last.
            world.insert_resource(cell_loader::references::GrownTreeVariants::new(std::mem::take(
                &mut payload.grown_trees,
            )));
            state.active_apply = Some(streaming::StreamingCellApplyJob::from_payload(payload));
        }

        let mut job = state
            .active_apply
            .take()
            .expect("active apply was populated above");
        if !matches!(
            streaming::classify_payload(&state.pending, job.coord, job.generation),
            streaming::PayloadDecision::Apply
        ) {
            log::debug!(
                "Cancelling stale partial streaming apply ({},{}) gen={}",
                job.coord.0,
                job.coord.1,
                job.generation,
            );
            cancel_streaming_apply_job(world, ctx, state, job, true);
            end_apply_texture_prefetch(state);
            continue;
        }

        // #6106 — charge this cell only for the refusals its own apply work causes.
        let rejections_before = ctx.mesh_registry.scene_geometry_admission_rejections();
        let refused_since = |ctx: &byroredux_renderer::VulkanContext| {
            ctx.mesh_registry.scene_geometry_admission_rejections().saturating_sub(rejections_before)
        };
        match job.phase {
            streaming::StreamingCellApplyPhase::FinishImports(mut imports) => {
                if let Some((model_path, partial)) = imports.next() {
                    let cache_key = canonical_model_path_key(&model_path);
                    finish_streaming_import(
                        world,
                        &mut state.mat_provider,
                        &|p| state.tex_provider.has_texture(p),
                        model_path,
                        partial,
                    );
                    prefetch_import_textures(world, ctx, state, &cache_key);
                    budget.complete_unit();
                    job.phase = streaming::StreamingCellApplyPhase::FinishImports(imports);
                    job.geometry_refusals += refused_since(ctx);
                    state.active_apply = Some(job);
                } else {
                    job.phase = streaming::StreamingCellApplyPhase::BeginExterior;
                    state.active_apply = Some(job);
                }
            }
            streaming::StreamingCellApplyPhase::BeginExterior => {
                let wctx = state.wctx.clone();
                match cell_loader::ExteriorCellApplyJob::begin(
                    wctx.as_ref(),
                    job.coord.0,
                    job.coord.1,
                    world,
                    ctx,
                    state.tex_provider.as_ref(),
                    Some(&mut state.mat_provider),
                    None,
                    job.cell_references.take(),
                    budget,
                ) {
                    Ok(Some(cell_job)) => {
                        job.phase = streaming::StreamingCellApplyPhase::Spawn(cell_job);
                        job.geometry_refusals += refused_since(ctx);
                        state.active_apply = Some(job);
                    }
                    Ok(None) => {
                        state.pending.remove(&job.coord);
                        end_apply_texture_prefetch(state);
                    }
                    Err(e) => {
                        state.pending.remove(&job.coord);
                        end_apply_texture_prefetch(state);
                        log::warn!(
                            "Streaming cell ({},{}) setup failed after pre-parse: {:#}",
                            job.coord.0,
                            job.coord.1,
                            e
                        );
                    }
                }
            }
            streaming::StreamingCellApplyPhase::Spawn(cell_job) => {
                let wctx = state.wctx.clone();
                match cell_job.advance(
                    wctx.as_ref(),
                    world,
                    ctx,
                    state.tex_provider.as_ref(),
                    Some(&mut state.mat_provider),
                    budget,
                ) {
                    cell_loader::ExteriorCellApplyProgress::Pending(cell_job) => {
                        job.phase = streaming::StreamingCellApplyPhase::Spawn(cell_job);
                        job.geometry_refusals += refused_since(ctx);
                        state.active_apply = Some(job);
                    }
                    cell_loader::ExteriorCellApplyProgress::Complete(info) => {
                        state
                            .refusal_retry
                            .note_applied(job.coord, job.geometry_refusals + refused_since(ctx));
                        state.pending.remove(&job.coord);
                        end_apply_texture_prefetch(state);
                        state.loaded.insert(
                            job.coord,
                            streaming::LoadedCell {
                                cell_root: info.cell_root,
                            },
                        );
                        // Full detail became authoritative here. Reconcile
                        // resident LOD in this same frame before rendering.
                        state.loaded_residency_changed = true;
                        state.lod_reconcile_pending = true;
                        ctx.signal_temporal_discontinuity(SVGF_TAA_STREAMING_RECOVERY_FRAMES);
                    }
                }
            }
        }
    }
}

/// Apply a single worker-pre-parsed [`streaming::LoadCellPayload`]:
/// stale-generation gate, finish-import every entry into the NIF
/// cache, then synchronously call
/// [`cell_loader::load_one_exterior_cell`] (which now hits cache for
/// every NIF — the slow parse path is skipped).
///
/// Free function (not an `App` method) so the caller can split-borrow
/// `&mut self.world` / `&mut self.streaming.as_mut().unwrap()` /
/// `&mut self.renderer.as_mut().unwrap()` without aliasing — `App`
/// method signatures take `&mut self` whole, which conflicts with the
/// drain loop's `&mut self.renderer` borrow.
#[tracing::instrument(
    name = "consume_streaming_payload",
    skip_all,
    fields(gx = payload.gx, gy = payload.gy, generation = payload.generation),
)]
/// Returns an explicit outcome so both progressive bootstrap and steady-state
/// bootstrap modes can distinguish a current payload from a cheap stale drop.
/// Steady-state streaming uses [`advance_streaming_apply`] instead so the same
/// work can yield between NIFs and placed references.
pub fn consume_streaming_payload(
    world: &mut byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::VulkanContext,
    state: &mut streaming::WorldStreamingState,
    mut payload: streaming::LoadCellPayload,
) -> StreamingPayloadOutcome {
    let coord = (payload.gx, payload.gy);
    // Stale-load gate via the testable `classify_payload` helper.
    match streaming::classify_payload(&state.pending, coord, payload.generation) {
        streaming::PayloadDecision::Apply => {
            state.pending.remove(&coord);
        }
        streaming::PayloadDecision::StaleNewerPending { .. }
        | streaming::PayloadDecision::StaleNoPending => {
            log::debug!(
                "Dropping stale streaming payload ({},{}) gen={}",
                payload.gx,
                payload.gy,
                payload.generation
            );
            // #5512 — the imports are valid work; salvage them into the
            // registry so the worker's skip filters keep their residency
            // premise (see `salvage_stale_imports`).
            salvage_stale_imports(
                world,
                &mut state.mat_provider,
                &|p| state.tex_provider.has_texture(p),
                &mut state.telemetry,
                payload.parsed,
            );
            return StreamingPayloadOutcome::DroppedStale;
        }
    }

    // TREE-GEN-014 — the worker's `.spt` variants, for the cell's placements.
    world.insert_resource(cell_loader::references::GrownTreeVariants::new(std::mem::take(
        &mut payload.grown_trees,
    )));
    // Finish-import every pre-parsed entry into the cache. Subsequent
    // load_one_exterior_cell calls now hit cache for every NIF.
    let wctx = state.wctx.clone();
    for (model_path, partial_opt) in payload.parsed {
        finish_streaming_import(
            world,
            &mut state.mat_provider,
            &|p| state.tex_provider.has_texture(p),
            model_path,
            partial_opt,
        );
    }

    // Spawn pass — every NIF lookup hits cache (slow parse path skipped).
    let rejections_before = ctx.mesh_registry.scene_geometry_admission_rejections();
    let center = match cell_loader::load_one_exterior_cell(
        wctx.as_ref(),
        payload.gx,
        payload.gy,
        world,
        ctx,
        state.tex_provider.as_ref(),
        Some(&mut state.mat_provider),
        None,
        payload.cell_references.take(),
    ) {
        Ok(Some(info)) => {
            state.refusal_retry.note_applied(
                coord,
                ctx.mesh_registry.scene_geometry_admission_rejections().saturating_sub(rejections_before),
            );
            state.loaded.insert(
                coord,
                streaming::LoadedCell {
                    cell_root: info.cell_root,
                },
            );
            // Full detail became authoritative here. Reconcile resident LOD
            // before rendering the newly-populated coordinate.
            state.loaded_residency_changed = true;
            state.lod_reconcile_pending = true;
            // Newly-spawned instances mean a TLAS rebuild + fresh
            // pixels with no history. Bump the SVGF/TAA recovery
            // window so the ghosting transient on the just-streamed
            // geometry is washed out in ~8 frames instead of 30+ at
            // the steady-state α. See #801 / STRM-N1.
            ctx.signal_temporal_discontinuity(SVGF_TAA_STREAMING_RECOVERY_FRAMES);
            Some(info.center)
        }
        Ok(None) => {
            // Worldspace hole — common at edges; pending entry already
            // cleared above.
            None
        }
        Err(e) => {
            log::warn!(
                "Streaming cell ({},{}) spawn failed after pre-parse: {:#}",
                payload.gx,
                payload.gy,
                e
            );
            None
        }
    };
    StreamingPayloadOutcome::Applied { coord, center }
}

/// Longest a dirty global geometry buffer may be left un-rebuilt while a
/// streaming batch is still in progress.
///
/// The rebuild is deferred during a batch so a crossing (a few seconds of
/// appends) does not become dozens of 600-900 MiB copies, and the appended
/// ranges are masked from raster and TLAS until it lands. That is right for a
/// crossing and wrong for a long load: FO4's default radius 12 (625 cells) keeps
/// a batch in progress for ten minutes or more, so the buffer built at start
/// (44 664 vertices) was never rebuilt, ~7 500 later meshes stayed masked, and
/// the ground and water — which draw only from the rebuilt buffer — never
/// appeared. Past this bound the rebuild runs even though streaming is busy.
pub(crate) const GEOMETRY_REBUILD_MAX_DEFER: std::time::Duration =
    std::time::Duration::from_secs(15);

/// Whether the frame driver should still defer starting a geometry rebuild:
/// only while a streaming batch is in progress and the geometry has not been
/// waiting for [`GEOMETRY_REBUILD_MAX_DEFER`] yet. `dirty_for` is how long the
/// buffer has been dirty and deferred (`None` = not deferred yet).
pub(crate) fn defer_geometry_rebuild(
    batch_in_progress: bool,
    dirty_for: Option<std::time::Duration>,
) -> bool {
    batch_in_progress && dirty_for.is_none_or(|waited| waited < GEOMETRY_REBUILD_MAX_DEFER)
}

#[cfg(test)]
mod tests {
    use byroredux_plugin::esm::reader::GameKind;

    /// #6054 — a ring with nothing left to try is "settled" only if nothing it
    /// asked for was refused at the geometry pool's capacity limit.
    #[test]
    fn a_capacity_starved_lod_reconcile_is_not_reported_settled() {
        let progress = |complete, rejected_for_capacity| LodReconcileProgress {
            complete,
            attempted: 5,
            rejected_for_capacity,
            held_back: 0,
        };
        assert_eq!(lod_settle_verdict(&progress(true, 0)), LodSettleVerdict::Settled);
        assert_eq!(
            lod_settle_verdict(&progress(true, 352)),
            LodSettleVerdict::Starved(352),
            "the radius-12 door exit: 352 rejected uploads must not read as settled"
        );
        // Work still outstanding stays pending whether or not some uploads bounced.
        assert_eq!(lod_settle_verdict(&progress(false, 0)), LodSettleVerdict::Pending);
        assert_eq!(lod_settle_verdict(&progress(false, 9)), LodSettleVerdict::Pending);
    }

    /// #6092 — a ring that was held back at a closed pool without a single
    /// refusal this call (admission was already closed on entry, so nothing was
    /// attempted) is still starved, not settled.
    #[test]
    fn a_held_back_ring_is_starved_even_with_no_fresh_rejection() {
        let progress = LodReconcileProgress {
            complete: true,
            attempted: 0,
            rejected_for_capacity: 0,
            held_back: 12,
        };
        assert_eq!(lod_settle_verdict(&progress), LodSettleVerdict::Starved(12));
    }

    use super::*;

    /// #5518 — the legacy-index scan gate keys on either family table.
    /// FO3/FNV select legacy on both; every other title selects it on
    /// neither today. The OR is the pin: a future title adopting one
    /// table's legacy family without the other's still scans, and the
    /// object ring's `legacy_lod_quads == None` warn stays the
    /// divergence tripwire.
    #[test]
    fn legacy_lod_scan_gate_keys_on_either_family_table() {
        use byroredux_plugin::esm::reader::GameKind;
        assert!(
            should_scan_legacy_lod_quads(GameKind::Fallout3NV),
            "FO3/FNV select the legacy family on both tables"
        );
        for game in [
            GameKind::Oblivion,
            GameKind::Skyrim,
            GameKind::Fallout4,
            GameKind::Fallout76,
            GameKind::Starfield,
        ] {
            assert!(
                !should_scan_legacy_lod_quads(game),
                "{game:?} selects the legacy family on neither table"
            );
        }
    }

    /// #5512 — a stale-dropped payload's imports must still land in the
    /// registry: both worker skip filters (the request's `cached_keys`
    /// snapshot and the #3670 dispatch-batch memo) assume a key the
    /// worker skipped is resident when a later apply needs it. Pre-fix,
    /// a key emitted only in a dropped payload never reached the
    /// registry and the later apply's cache miss hit the main-thread
    /// parse fallback inside the frame budget.
    #[test]
    fn stale_payload_imports_are_salvaged_into_the_registry() {
        let mut world = byroredux_core::ecs::World::new();
        world.insert_resource(cell_loader::NifImportRegistry::new());
        let mut mat_provider = crate::asset_provider::build_material_provider(&[]);
        let mut telemetry = streaming::StreamingTelemetry::default();
        let salvaged = salvage_stale_imports(
            &mut world,
            &mut mat_provider,
            &|_| false,
            &mut telemetry,
            [
                ("clutter\\salvaged.nif".to_string(), None),
                ("meshes\\clutter\\rooted.nif".to_string(), None),
            ],
        );
        assert_eq!(salvaged, 2, "both parsed entries finish");
        assert_eq!(telemetry.worker_stale_salvaged_imports, 2);
        let reg = world.resource::<cell_loader::NifImportRegistry>();
        // Canonicalised keys — the bare name gains the `meshes\` root,
        // the rooted one keeps it; both lowercase (negative entries are
        // `Some(None)`, which is residency as far as the skip filters
        // are concerned).
        assert!(
            reg.get("meshes\\clutter\\salvaged.nif").is_some(),
            "a later request's BatchDuplicate skip must find the salvaged key"
        );
        assert!(reg.get("meshes\\clutter\\rooted.nif").is_some());
    }

    /// #5715 — the owed salvage drains ONE import per call, so the frame loop's
    /// yield check sits between imports instead of after all of them.
    #[test]
    fn queued_salvage_finishes_one_import_per_call() {
        let mut world = byroredux_core::ecs::World::new();
        world.insert_resource(cell_loader::NifImportRegistry::new());
        let mut mat_provider = crate::asset_provider::build_material_provider(&[]);
        let mut telemetry = streaming::StreamingTelemetry::default();
        let mut queue: std::collections::VecDeque<_> = (0..5)
            .map(|i| (format!("clutter\\queued_5715_{i}.nif"), None))
            .collect();

        for done in 1..=5u64 {
            assert!(salvage_one_queued_import(
                &mut world,
                &mut mat_provider,
                &|_| false,
                &mut telemetry,
                &mut queue,
            ));
            assert_eq!(telemetry.worker_stale_salvaged_imports, done, "one import per call");
            assert_eq!(queue.len() as u64, 5 - done);
        }
        assert!(
            !salvage_one_queued_import(&mut world, &mut mat_provider, &|_| false, &mut telemetry, &mut queue),
            "an empty queue does no work and charges no unit"
        );
        let reg = world.resource::<cell_loader::NifImportRegistry>();
        for i in 0..5 {
            assert!(
                reg.get(&format!("meshes\\clutter\\queued_5715_{i}.nif")).is_some(),
                "every queued key must still land in the registry (#5512)"
            );
        }
    }

    /// #5715 — the frame-loop sites queue; they never finish a payload inline.
    /// Only the untimed bootstrap (`consume_streaming_payload`) keeps the
    /// synchronous primitive, and the worldspace drain skips salvage outright.
    #[test]
    fn frame_loop_salvage_is_queued_not_synchronous() {
        let src = include_str!("streaming_helpers.rs");
        let production = byroredux_core::source_scan::production_text_or_whole(src);
        let advance = production
            .split_once("pub(crate) fn advance_streaming_apply(")
            .expect("advance_streaming_apply exists")
            .1
            .split_once("pub fn consume_streaming_payload(")
            .map(|(body, _)| body)
            .unwrap_or("");
        assert!(
            advance.contains("state.stale_salvage.extend(payload.parsed)"),
            "the stale-payload arm must queue its imports"
        );
        assert!(
            !advance.contains("salvage_stale_imports("),
            "advance_streaming_apply must not finish a payload's imports inline"
        );
        assert!(advance.contains("salvage_one_queued_import("), "the loop drains the queue");
        let cancel = production
            .split_once("fn cancel_streaming_apply_job(")
            .expect("cancel exists")
            .1
            .split_once("/// Cancel and reclaim the partially-applied cell")
            .expect("cancel is followed by cancel_active_streaming_apply")
            .0;
        assert!(cancel.contains("state.stale_salvage.extend(imports)"));
        assert!(!cancel.contains("salvage_stale_imports("));
        assert!(
            production.contains("cancel_streaming_apply_job(world, ctx, state, job, false)"),
            "the worldspace drain skips salvage"
        );
    }

    fn lod(entity: u32, mesh: u32) -> LodBlock {
        LodBlock {
            entity, // EntityId == u32
            mesh_handle: mesh,
            texture_handle: 0,
            normal_texture_handle: 0,
            hole_mask: 0,
            rim_mask: 0,
        }
    }

    /// #1536 / #1726 / #2449 — the worldspace drain must reclaim all three LOD
    /// rings and the rootless worldspace water plane in one transaction.
    /// The pure collector empties every map and returns every resident block
    /// so the caller's reclaim loop sees them (pre-fix the maps were never
    /// touched, leaking the whole ring on every exterior→interior transition).
    #[test]
    fn drain_collects_and_empties_all_lod_rings() {
        let mut terrain: HashMap<(i32, i32, i32), LodBlock> = HashMap::new();
        terrain.insert((4, 0, 0), lod(1, 10));
        terrain.insert((4, 4, 0), lod(2, 11));
        let mut objects: HashMap<(i32, i32, i32), ObjectLodBlock> = HashMap::new();
        objects.insert(
            (4, 0, 0), // (level, qx, qy) since #2371
            ObjectLodBlock {
                entities: vec![3],
                mesh_handles: vec![12, 13],
                texture_handle: 0,
                extra_texture_handles: Vec::new(),
                hole_mask: 0,
            },
        );
        let mut placements: HashMap<(i32, i32), PlacementLodBlock> = HashMap::new();
        placements.insert(
            (2, 0),
            PlacementLodBlock {
                entities: vec![4, 5],
                mesh_handles: vec![14],
                texture_handles: vec![20],
            },
        );
        let mut water = Some(LodWaterPlane {
            entity: 6,
            mesh_handle: Some(15),
            normal_map_handle: Some(21),
            noise_map_handles: [22, 23, 24],
            default_height: Some(-2300.0),
            center_grid: (0, 0),
            last_rebuilt: None,
            projection: Vec::new().into(),
        });

        let (terrain_out, object_out, placement_out, water_out) =
            drain_lod_reclaim_targets(&mut terrain, &mut objects, &mut placements, &mut water);

        assert_eq!(terrain_out.len(), 2, "both terrain LOD blocks collected");
        assert_eq!(object_out.len(), 1, "the object LOD quad collected");
        assert_eq!(placement_out.len(), 1, "the placement LOD cell collected");
        assert_eq!(water_out.expect("LOD water collected").mesh_handle, Some(15));
        assert!(
            terrain.is_empty(),
            "terrain ring drained — no leak left behind"
        );
        assert!(
            objects.is_empty(),
            "object ring drained — no leak left behind"
        );
        assert!(
            placements.is_empty(),
            "placement ring drained — no leak left behind"
        );
        assert!(
            water.is_none(),
            "LOD water drained — no stale ocean remains"
        );
        // Mesh handles that the reclaim loop will `drop_mesh` are preserved.
        let mut meshes: Vec<u32> = terrain_out.iter().map(|b| b.mesh_handle).collect();
        meshes.extend(
            object_out
                .iter()
                .flat_map(|b| b.mesh_handles.iter().copied()),
        );
        meshes.extend(
            placement_out
                .iter()
                .flat_map(|b| b.mesh_handles.iter().copied()),
        );
        meshes.sort_unstable();
        assert_eq!(meshes, vec![10, 11, 12, 13, 14]);
    }

    #[test]
    fn deferred_lod_uses_only_idle_main_thread_frames() {
        const CAP: usize = 2;
        assert_eq!(
            lod_reconcile_budget_for_frame(true, 0, false, false, CAP),
            Some(CAP),
            "an idle frame advances the ring"
        );
        assert_eq!(
            lod_reconcile_budget_for_frame(true, 1, false, false, CAP),
            None,
            "full-detail cell apply owns a normal frame"
        );
        assert_eq!(
            lod_reconcile_budget_for_frame(true, 1, true, false, CAP),
            Some(usize::MAX),
            "a crossing settles the handoff before the next rendered frame"
        );
        assert_eq!(
            lod_reconcile_budget_for_frame(true, 0, true, false, CAP),
            Some(usize::MAX),
            "crossing priority is independent of whether full-detail apply also worked"
        );
        assert_eq!(
            lod_reconcile_budget_for_frame(false, 0, true, false, CAP),
            None,
            "a settled ring does no steady-state work"
        );
        assert_eq!(
            lod_reconcile_budget_for_frame(true, 1, false, true, CAP),
            Some(0),
            "a completed full-detail cell remasks resident LOD immediately"
        );
    }

    // ── #3688: LOD-coverage / terrain-seam diagnostics resample gate ────

    /// Neither signal moved and the resource has already been sampled once
    /// — the idle-frame case the audit flagged, both diagnostics skip.
    #[test]
    fn diagnostics_skip_when_nothing_changed_and_already_sampled() {
        assert!(!should_resample_lod_diagnostics(false, false, true));
        assert!(!should_resample_terrain_seam(false, true));
    }

    /// A LOD-ring attempt (terrain/object/placement block work) invalidates
    /// coverage but not the seam stats — seam verdicts depend only on
    /// `state.loaded`, which didn't move.
    #[test]
    fn lod_ring_work_resamples_coverage_only() {
        assert!(should_resample_lod_diagnostics(true, false, true));
        assert!(!should_resample_terrain_seam(false, true));
    }

    /// A full-detail cell load/unload invalidates both — it's the one input
    /// the seam stats actually read.
    #[test]
    fn loaded_residency_change_resamples_both() {
        assert!(should_resample_lod_diagnostics(false, true, true));
        assert!(should_resample_terrain_seam(true, true));
    }

    /// The first-ever call (`sampled == false`) always resamples, even with
    /// both change signals false — the bootstrap escape hatch.
    #[test]
    fn unsampled_resource_always_resamples() {
        assert!(should_resample_lod_diagnostics(false, false, false));
        assert!(should_resample_terrain_seam(false, false));
    }

    /// Empty rings drain to empty vecs — the common interior→interior or
    /// no-LOD-resident transition is a clean no-op.
    #[test]
    fn drain_of_empty_rings_is_noop() {
        let mut terrain: HashMap<(i32, i32, i32), LodBlock> = HashMap::new();
        let mut objects: HashMap<(i32, i32, i32), ObjectLodBlock> = HashMap::new();
        let mut placements: HashMap<(i32, i32), PlacementLodBlock> = HashMap::new();
        let mut water = None;
        let (t, o, p, w) =
            drain_lod_reclaim_targets(&mut terrain, &mut objects, &mut placements, &mut water);
        assert!(t.is_empty() && o.is_empty() && p.is_empty() && w.is_none());
    }

    // ── resident_vwd_refr_cells (EX-10/11 VWD culling audit) ────────────

    use crate::components::VisibleWhenDistant;
    use byroredux_core::ecs::{GlobalTransform, World};
    use byroredux_core::math::{Quat, Vec3};

    fn spawn_at(world: &mut World, x: f32, z: f32, vwd: bool) {
        let e = world.spawn();
        world.insert(
            e,
            GlobalTransform::new(Vec3::new(x, 0.0, z), Quat::IDENTITY, 1.0),
        );
        if vwd {
            world.insert(e, VisibleWhenDistant);
        }
    }

    #[test]
    fn resident_vwd_refr_cells_is_empty_on_a_bare_world() {
        let world = World::new();
        assert!(resident_vwd_refr_cells(&world).is_empty());
    }

    #[test]
    fn resident_vwd_refr_cells_ignores_unflagged_entities() {
        let mut world = World::new();
        spawn_at(&mut world, 0.0, 0.0, false);
        assert!(resident_vwd_refr_cells(&world).is_empty());
    }

    #[test]
    fn resident_vwd_refr_cells_converts_world_position_to_grid() {
        let mut world = World::new();
        // 4096 units/cell (EXTERIOR_CELL_UNITS) — one cell east, two south of
        // the origin cell. Matches the same world_pos_to_grid contract
        // app_step.rs's player-position conversion already relies on.
        spawn_at(&mut world, 4096.0 * 1.5, -4096.0 * 2.5, true);
        assert_eq!(resident_vwd_refr_cells(&world), vec![(1, 2)]);
    }

    #[test]
    fn resident_vwd_refr_cells_dedupes_multiple_refrs_in_one_cell() {
        let mut world = World::new();
        // Two VWD statics sharing a cell is one overlap incident, not two —
        // matches how `state.loaded.keys()` already gives one entry per cell
        // regardless of the REFR count inside it. Negative Z so
        // `world_pos_to_grid`'s `-world_z` stays positive and both points
        // land in cell (0, 0), not (0, -1).
        spawn_at(&mut world, 10.0, -10.0, true);
        spawn_at(&mut world, 20.0, -20.0, true);
        assert_eq!(resident_vwd_refr_cells(&world), vec![(0, 0)]);
    }

    /// The hoisted version's own edges (#3142): a marker whose entity carries no
    /// transform is skipped rather than reported at the origin cell, and a world
    /// with the marker but no `GlobalTransform` storage at all answers empty
    /// instead of panicking on the second query handle.
    #[test]
    fn resident_vwd_refr_cells_skips_a_marker_with_no_transform() {
        let mut world = World::new();
        let orphan = world.spawn();
        world.insert(orphan, VisibleWhenDistant);
        assert!(
            resident_vwd_refr_cells(&world).is_empty(),
            "no GlobalTransform storage exists yet"
        );

        spawn_at(&mut world, 4096.0 * 3.0, 0.0, true); // cell (3, 0)
        assert_eq!(
            resident_vwd_refr_cells(&world),
            vec![(3, 0)],
            "the transform-less marker must not contribute cell (0, 0)"
        );
    }

    /// #3142 — `resident_vwd_refr_cells` runs on every LOD reconcile, hundreds of
    /// VWD placements deep. It must take the `GlobalTransform` storage lock once,
    /// through a hoisted query handle, and not re-acquire it per hit with
    /// `world.get` (a `TypeId` lookup, tracker scope and `RwLock` round trip per
    /// entity). The result is identical either way, so no behavioural test can see
    /// it; this pins the shape statically, like
    /// `app_step::scene_centroid_distance_acquires_global_transform_before_mesh_handle`.
    /// Scoped to the function body (to its closing brace at column 0) so a
    /// mention elsewhere in the file cannot produce a false pass, and it fails
    /// loudly rather than passing vacuously if the function is renamed or split.
    #[test]
    fn resident_vwd_refr_cells_hoists_its_storage_locks_out_of_the_loop() {
        let src = include_str!("streaming_helpers.rs");
        let fn_start = src
            .find("\nfn resident_vwd_refr_cells(")
            .expect("resident_vwd_refr_cells must still exist under this name");
        let body = &src[fn_start + 1..];
        let body = &body[..body
            .find("\n}\n")
            .expect("resident_vwd_refr_cells' closing brace (column 0) not found")];

        let loop_pos = body
            .find("for (entity, _) in")
            .expect("resident_vwd_refr_cells must still iterate the marker storage");
        let last_query = body
            .rfind("world.query::<")
            .expect("resident_vwd_refr_cells must acquire its queries via world.query");
        assert!(
            last_query < loop_pos,
            "every storage query must be acquired before the loop, not inside it (#3142)"
        );
        assert!(
            !body.contains("world.get::<") && !body.contains("world.get("),
            "a per-entity `world.get` re-acquires the storage lock for every VWD \
             placement on every LOD reconcile; look the transform up through the \
             hoisted query handle (#3142)"
        );
    }

    #[test]
    fn resident_vwd_refr_cells_reports_every_distinct_occupied_cell() {
        let mut world = World::new();
        spawn_at(&mut world, 0.0, 0.0, true); // cell (0, 0)
        spawn_at(&mut world, 4096.0 * 3.0, 0.0, true); // cell (3, 0)
        spawn_at(&mut world, 0.0, 0.0, false); // unflagged, ignored
        let mut cells = resident_vwd_refr_cells(&world);
        cells.sort();
        assert_eq!(cells, vec![(0, 0), (3, 0)]);
    }

    /// The reserve is the ground's real demand at the radius, so it grows with
    /// it — FO4's default radius 12 needs ~1.3 M vertices for terrain, water and
    /// the LOD ring, far past the 350 k a fixed 5% held back — while the actor
    /// room is a fixed allowance.
    #[test]
    fn the_exterior_pool_reserve_scales_with_the_radius() {
        let r4 = exterior_pool_reserve(5, GameKind::Fallout3NV); // radius 4, unload ring 5
        let r12 = exterior_pool_reserve(13, GameKind::Fallout3NV); // default radius 12
        // 127 536: the terrain-patch pool, ground like the rest (#7433).
        assert_eq!(r4.ground_vertices, 121 * 1425 + 300_000 + 127_536);
        assert_eq!(r12.ground_vertices, 729 * 1425 + 300_000 + 127_536);
        assert!(r12.ground_vertices > 1_300_000, "radius 12's terrain alone is ~800 k");
        assert!(r12.ground_indices > r4.ground_indices);
        assert_eq!((r4.actor_vertices, r12.actor_vertices), (600_000, 600_000));
        // The old fixed 5% (350 k vertices of the 7 M pool) could not hold it.
        assert!(r12.ground_vertices > 7_000_000 / 100 * 5);
    }

    /// TREE-GEN-032 — at each tree game's densest fixture (radius 12, measured
    /// 2026-12-05) the props' bound leaves the generated trees the room they
    /// were measured to need with the preview on, so none falls back to its
    /// placeholder for want of room. `ceiling` is the tree tier's ceiling with
    /// no props' bound and `live` the pool's live vertices, both from that
    /// run's `geometry-census-trees` / `geometry-census` lines.
    #[test]
    fn the_props_bound_leaves_each_tree_fixture_its_trees() {
        let cases = [
            // (game, prop use, ceiling, live, tree vertices with the preview on)
            (GameKind::Oblivion, 751_341, 6_355_470, 2_173_172, 872_081),
            (GameKind::Fallout3NV, 4_579_835, 6_557_785, 6_203_981, 9_034),
            (GameKind::Fallout3NV, 3_473_385, 6_336_956, 4_876_702, 18_820),
        ];
        for (game, prop_use, ceiling, live, trees) in cases {
            let mut reg = byroredux_renderer::MeshRegistry::new();
            reg.set_pool_reserve(exterior_pool_reserve(13, game));
            let bound = reg.pool_reserve().prop_vertices;
            assert!(bound >= prop_use, "{game:?}: the bound covers the props measured");
            let room = ceiling - (bound - prop_use) - live;
            assert!(room >= trees, "{game:?}: {room} vertices of room for {trees} of trees");
        }
    }

    /// Sized for the radius the pool must still leave props the room they
    /// measurably need at radius 4 (5.77 M vertices: 3.10 M placed props +
    /// 2.67 M object LOD), or the distant-object fix of the 7 M caps regresses.
    #[test]
    fn radius_4_still_leaves_props_what_they_were_measured_to_need() {
        let mut reg = byroredux_renderer::MeshRegistry::new();
        reg.set_pool_reserve(exterior_pool_reserve(5, GameKind::Fallout3NV));
        let reserve = reg.pool_reserve();
        let prop_ceiling_vertices =
            byroredux_renderer::mesh::VERTEX_POOL_HARD_CAP - reserve.ground_vertices - reserve.actor_vertices;
        assert!(
            prop_ceiling_vertices >= 5_770_000,
            "props get {prop_ceiling_vertices} vertices at radius 4; they need ~5.77 M"
        );
    }

    /// A crossing finishes well inside the bound and keeps its single deferred
    /// rebuild; a load that outlasts it stops deferring, so appended ground and
    /// water get into the bound buffer. Nothing is deferred without a batch.
    #[test]
    fn the_geometry_rebuild_deferral_is_bounded() {
        use std::time::Duration;
        assert!(!defer_geometry_rebuild(false, None), "no batch, no deferral");
        assert!(!defer_geometry_rebuild(false, Some(Duration::from_secs(1))));
        assert!(defer_geometry_rebuild(true, None), "a fresh batch defers");
        assert!(
            defer_geometry_rebuild(true, Some(Duration::from_secs(5))),
            "a crossing's few seconds stay deferred (one rebuild at the end)"
        );
        assert!(
            !defer_geometry_rebuild(true, Some(GEOMETRY_REBUILD_MAX_DEFER)),
            "at the bound the rebuild is forced"
        );
        assert!(
            !defer_geometry_rebuild(true, Some(Duration::from_secs(600))),
            "a ten-minute radius-12 load must not stay masked"
        );
    }

    /// An FNV exterior session with no game data and one resident cell, (0, 0), holding `quads`
    /// in the object ring: `(key, drew)`, an undrawn quad being the ring's "nothing here"
    /// sentinel. Returns what `update_lod_coverage` samples from it.
    fn object_ring_coverage(quads: &[((i32, i32, i32), bool)]) -> (u32, u32, u32, u32) {
        object_ring_coverage_for(byroredux_plugin::esm::reader::GameKind::Fallout3NV, quads, None)
    }

    /// As [`object_ring_coverage`], for `game`, with `legacy_index` as the FO3/FNV authored-quad index.
    fn object_ring_coverage_for(
        game: byroredux_plugin::esm::reader::GameKind,
        quads: &[((i32, i32, i32), bool)],
        legacy_index: Option<cell_loader::LegacyLodQuadIndex>,
    ) -> (u32, u32, u32, u32) {
        let record_index = byroredux_plugin::esm::records::EsmIndex {
            game,
            ..Default::default()
        };
        let wctx = cell_loader::ExteriorWorldContext {
            record_index: std::sync::Arc::new(record_index),
            load_order: Default::default(),
            plugin_path: String::new(),
            plugin_paths: Vec::new(),
            worldspace_key: "wastelandnv".to_string(),
            climate: None,
            default_weather: None,
            default_weather_source: Default::default(),
            default_water_height: None,
            default_water_type_form: None,
        };
        let pool = crate::worker_pool::WorkerPool::default();
        let mut state = streaming::WorldStreamingState::new(
            wctx,
            crate::asset_provider::TextureProvider::new(),
            crate::asset_provider::MaterialProvider::new(),
            1,
            &pool,
        );
        state.loaded.insert((0, 0), streaming::LoadedCell { cell_root: 1 });
        state.legacy_lod_quads = legacy_index;
        for &(key, drew) in quads {
            let block = cell_loader::ObjectLodBlock {
                entities: if drew { vec![2] } else { Vec::new() },
                mesh_handles: Vec::new(),
                texture_handle: 0,
                extra_texture_handles: Vec::new(),
                hole_mask: 0,
            };
            state.object_lod_blocks.insert(key, block);
        }
        let mut world = byroredux_core::ecs::World::new();
        world.insert_resource(byroredux_core::ecs::LodCoverageStats::default());
        update_lod_coverage(&mut world, &mut state, true, (0, 0));
        let coverage = world.resource::<byroredux_core::ecs::LodCoverageStats>();
        (
            coverage.object_resident,
            coverage.overlaps,
            coverage.full_detail_overlaps,
            coverage.object_moat_cells,
        )
    }

    /// Two quads that overlap each other and the resident cell.
    const STACKED_QUADS: [(i32, i32, i32); 2] = [(4, 0, 0), (8, 0, 0)];

    /// #7434 / DLOD-GATE-006 — the object ring keeps an empty quad so it is not re-read, but it
    /// draws nothing: it is neither resident nor half of an overlap.
    #[test]
    fn an_object_ring_of_placeholders_has_nothing_resident() {
        let (resident, overlaps, full_detail, _) =
            object_ring_coverage(&STACKED_QUADS.map(|key| (key, false)));
        assert_eq!((resident, overlaps, full_detail), (0, 0, 0));
    }

    /// The control: the same two quads, drawn, are resident and counted by both overlap checks,
    /// and a placeholder beside them adds nothing.
    #[test]
    fn drawn_object_quads_are_resident_and_counted_for_overlaps() {
        let mut quads = STACKED_QUADS.map(|key| (key, true)).to_vec();
        quads.push(((4, 8, 8), false));
        let (resident, overlaps, full_detail, _) = object_ring_coverage(&quads);
        assert_eq!((resident, overlaps, full_detail), (2, 1, 2));
    }

    /// A resolved quad with nothing to draw is not a gap, as in the tree rings: the moat counts
    /// placeholders as covered.
    #[test]
    fn an_object_placeholder_still_covers_its_ground_for_the_moat() {
        let moat = |drew: bool| object_ring_coverage(&STACKED_QUADS.map(|key| (key, drew))).3;
        let empty_ring = object_ring_coverage(&[]).3;
        assert_eq!(moat(false), moat(true));
        assert!(moat(false) < empty_ring, "{} vs {empty_ring}", moat(false));
    }

    /// #7582 — on a `.bto` game the moat's "unauthored" test asks the archives about every ladder level, and
    /// memoizes the answers in the descent's own cache. With no archive holding any quad, no cell has content,
    /// so none is moat. FO3/FNV without an authored index (the scan never ran) keep counting every cell.
    #[test]
    fn a_bto_cell_with_no_quad_at_any_level_is_not_moat() {
        use byroredux_plugin::esm::reader::GameKind;
        assert_eq!(object_ring_coverage_for(GameKind::Fallout4, &[], None).3, 0);
        assert_eq!(object_ring_coverage_for(GameKind::Fallout3NV, &[], None).3, 9 * 9 - 1);
    }

    /// #7582 for FO3/FNV — the authored index decides which cells have content: only the cells under an
    /// authored quad of the session's worldspace, at any level, are moat when nothing resident covers them.
    #[test]
    fn a_legacy_cell_outside_every_authored_quad_is_not_moat() {
        use byroredux_plugin::esm::reader::GameKind;
        let index_with = |world: &str, quads: &[(i32, i32, i32)]| {
            let mut index = cell_loader::LegacyLodQuadIndex::default();
            index.objects.entry(world.to_string()).or_default().extend(quads.iter().copied());
            Some(index)
        };
        let moat = |index| object_ring_coverage_for(GameKind::Fallout3NV, &[], index).3;
        assert_eq!(moat(index_with("wastelandnv", &[])), 0, "no authored quad, no content");
        assert_eq!(moat(index_with("othernv", &[(4, 0, 0)])), 0, "another worldspace's quads say nothing");
        // A level-4 quad at the resident cell: its 15 other cells. An off-lattice level-8 quad south of it
        // (x -3..=4, y -8..=-1) adds the part inside the 9x9 band, y -4..=-1: 8 * 4 = 32.
        assert_eq!(moat(index_with("wastelandnv", &[(4, 0, 0)])), 15);
        assert_eq!(moat(index_with("wastelandnv", &[(4, 0, 0), (8, -3, -8)])), 15 + 32);
        // Resident, the level-4 quad covers its own cells.
        let covered = object_ring_coverage_for(
            GameKind::Fallout3NV,
            &[((4, 0, 0), true)],
            index_with("wastelandnv", &[(4, 0, 0)]),
        );
        assert_eq!(covered.3, 0);
    }
}
