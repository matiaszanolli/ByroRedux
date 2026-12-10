//! Cell teardown — despawn entities + free GPU resources.

use byroredux_core::ecs::components::{CellRoot, CellFormId, Children, Inventory, ItemInstanceId, Parent};
use byroredux_core::ecs::resources::ItemInstancePool;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::{ActiveCamera, AnimatedTextureFlip, MeshHandle, ParticleEmitter, TextureHandle, World};
use byroredux_renderer::VulkanContext;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use byroredux_physics::register_pending_newcomers;
use crate::components::{
    CellRootIndex, CinematicReAdoption, LoadedCellIndex, MaterialTextureHandles, NormalMapHandle,
    TerrainTileSlot, WaterNoiseMapHandles,
};

/// Active native vehicle chains have crossed their source cell boundary by
/// design. Promote their roots and complete render hierarchies out of cell
/// ownership so exterior streaming cannot despawn a moving cinematic.
/// #5513 — the subtree closure goes through the shared guarded collector
/// (visited set + traversal budget), one call per seed.
fn cinematic_retained_entities(world: &World) -> HashSet<EntityId> {
    let mut seeds = HashSet::new();
    if let Some(tethers) = world.query::<byroredux_scripting::HorseTetherState>() {
        for (cart, tether) in tethers.iter() {
            seeds.insert(cart);
            seeds.insert(tether.horse);
        }
    }
    if let Some(states) = world.query::<byroredux_scripting::ActorCinematicState>() {
        for (actor, state) in states.iter() {
            if let Some(vehicle) = state.vehicle {
                seeds.insert(actor);
                seeds.insert(vehicle);
            }
        }
    }
    seeds
        .iter()
        .flat_map(|seed| byroredux_core::ecs::collect_subtree(world, *seed))
        .collect()
}

/// #5483 defence in depth — the player rig must never be a cell-teardown
/// victim, whatever stamped it into a cell's range.
///
/// The player body is intentionally not cell-owned (see `PlayerEntity`'s
/// doc): it and the camera survive live cell reloads by design. A stamp
/// producer that wrongly adopts them (the pre-#5483 persistent-apply
/// cursor was the live one; #5379's cinematic re-adoption another) would
/// otherwise have `drain_cell_victims` hand them to the despawn batch,
/// and `PlayerEntity` / `ActiveCamera` / `PlayerBodyRootEntity` would
/// name dead ids for the rest of the session. Same shape as
/// [`cinematic_retained_entities`]: the set is tiny and only consulted
/// when non-empty.
fn player_owned_entities(world: &World) -> HashSet<EntityId> {
    let mut protected = HashSet::new();
    if let Some(entity) = crate::components::PlayerEntity::get(world) {
        protected.insert(entity);
    }
    if let Some(camera) = world.try_resource::<ActiveCamera>() {
        protected.insert(camera.0);
    }
    if let Some(body) = world.try_resource::<crate::player_body::PlayerBodyRootEntity>()
        && let Some(root) = body.0 {
            // #5713 — the shared cycle-safe subtree collector (the same
            // one `cinematic_retained_entities` routes through).
            for entity in byroredux_core::ecs::collect_subtree(world, root) {
                protected.insert(entity);
            }
        }
    protected
}

/// Drop every live `ActorCinematicState` / `HorseTetherState` row, emptying
/// [`cinematic_retained_entities`] for the teardown that follows, and
/// release the `CinematicReAdoption` pending list's convoys through the
/// canonical [`release_entities`] teardown — released convoy entities
/// waiting for a cell to load under them carry no `CellRoot`, so the
/// teardown's `CellRootIndex` walk cannot see them (#5379).
///
/// #5056 — session-replacement loads (save load, debug load) tear down and
/// re-spawn the whole world. Both components carry session-local `EntityId`s
/// (`vehicle` / `horse`) that the fresh population cannot honour — entity ids
/// are never reused, and the reloaded cell spawns fresh ids for the same
/// REFR/ACHR records — and neither is a `MUTABLE_DELTA_COLUMNS` save-delta
/// column, so no load path ever re-derives or clears them. Left in place
/// across a load they do triple damage:
///
/// 1. the retention above keeps the cart, horse, every rider and their
///    subtrees out of the teardown (stripping `CellRoot` instead), so the
///    convoy survives the load as a ghost;
/// 2. the reload spawns fresh copies of the same REFR/ACHR records, and
///    ghost + fresh share a `FormIdPair` — `build_form_id_remap`'s
///    `HashMap` collect keeps one arbitrarily, so saved deltas can land on
///    the ghost;
/// 3. `vehicle_attachment_system` re-pins the player (Transform + kinematic
///    body) to the ghost vehicle every frame, defeating `apply_player_pose`.
///
/// Callers must run this only where the session is genuinely being replaced
/// (after the load preflights have passed, before the first teardown call):
/// an aborted load must keep the live session intact, and ordinary cell
/// transitions (door walks, radius streaming) must NOT purge — retention
/// there is the by-design cross-boundary mechanism (#3254, #3817).
pub(crate) fn purge_cinematic_retention_state(world: &mut World, ctx: &mut VulkanContext) {
    detach_cinematic_state_rows(world);
    // #5379 — released convoy entities still waiting for a cell to load
    // under them sit on `CinematicReAdoption.pending` with NO `CellRoot`,
    // so the teardown below cannot enumerate them (it walks
    // `CellRootIndex` victims). Un-purged they survive the load, the
    // reload spawns fresh copies of the same REFR/ACHR, and ghost +
    // fresh share a `FormIdPair` — #5056's hazard (2) reopened through
    // the #3817 path.
    //
    // #5490 — the list holds PARENTLESS roots only (#5384), whose render
    // subtrees lost their `CellRoot` to `strip_retained_cell_root` and are
    // therefore unreachable too. A bare `despawn_batch` of the roots left
    // those children pointing at a dead `Parent` (frozen ghost geometry,
    // and `validate_world` refusing every later save) and skipped the GPU /
    // item-instance / Rapier release `release_entities` owns. Hand the
    // whole `Children` closure to that canonical path instead.
    let victims = take_pending_readoption_victims(world);
    if !victims.is_empty() {
        release_entities(
            world,
            ctx,
            &victims,
            "session replace: pending cinematic re-adoption (#5379/#5490)",
        );
    }
}

/// The #5056 half of the purge: drop every `ActorCinematicState` /
/// `HorseTetherState` row so [`cinematic_retained_entities`] is empty for
/// the teardown that follows.
fn detach_cinematic_state_rows(world: &mut World) {
    let detached = remove_all::<byroredux_scripting::ActorCinematicState>(world)
        + remove_all::<byroredux_scripting::HorseTetherState>(world);
    if detached > 0 {
        log::info!(
            "session replace: detached {detached} cinematic/tether state row(s) so the \
             teardown despawns the convoy instead of retaining it (#5056)"
        );
    }
}

/// Drain [`CinematicReAdoption`] and return the full `Children` closure of
/// its roots (#5490), minus anything the #5483 player-protection set
/// names. Pure over the `World` — no GPU — so the closure contract is
/// unit-testable; [`purge_cinematic_retention_state`] feeds the result to
/// [`release_entities`].
fn take_pending_readoption_victims(world: &mut World) -> Vec<EntityId> {
    let pending: Vec<EntityId> = world
        .try_resource_mut::<CinematicReAdoption>()
        .map(|mut pending| std::mem::take(&mut pending.pending))
        .unwrap_or_default();
    if pending.is_empty() {
        return Vec::new();
    }
    let protected = player_owned_entities(world);
    let mut victims: Vec<EntityId> = pending
        .iter()
        .flat_map(|root| byroredux_core::ecs::collect_subtree(world, *root))
        .filter(|entity| !protected.contains(entity))
        .collect();
    victims.sort_unstable();
    victims.dedup();
    log::info!(
        "session replace: releasing {} pending cinematic re-adoption root(s) and their \
         {} subtree entit(y/ies) the teardown could not enumerate (#5379/#5490)",
        pending.len(),
        victims.len(),
    );
    victims
}

/// Remove every instance of one component. Read-then-write: the query guard
/// is dropped before the mutable query is taken (lock-order hygiene — never
/// nest a `T` read inside a `T` write scope).
fn remove_all<T: byroredux_core::ecs::Component>(world: &mut World) -> usize {
    let Some(holders) = world
        .query::<T>()
        .map(|q| q.iter().map(|(entity, _)| entity).collect::<Vec<_>>())
    else {
        return 0;
    };
    if holders.is_empty() {
        return 0;
    }
    let Some(mut q) = world.query_mut::<T>() else {
        return 0;
    };
    holders
        .iter()
        .filter(|&&entity| q.remove(entity).is_some())
        .count()
}

/// Strip `CellRoot` from the subset of `victims` that are currently
/// cinematic-retained — NOT the world's whole retained set.
///
/// #3254 (ECS-2026-08-24-06): the pre-fix strip ran world-wide, once per
/// unload batch, against every currently-retained entity regardless of
/// which cell (if any) was actually unloading. `HorseTetherState` is
/// never removed anywhere in production code, so the retention predicate
/// can never become false on its own — the moment `cinematic_retained_
/// entities` first returns non-empty, the very next unload *anywhere in
/// the world* stripped `CellRoot` from the tethered cart, its horse, its
/// rider, and their whole render hierarchy, with no path that ever
/// re-adds it. That cart became a permanent orphan (rendered forever,
/// GPU handles held forever) even though the unloading cell had nothing
/// to do with it.
///
/// Scoping the strip to `victims ∩ retained` — this cell's own victims
/// that happen to be retained — means a retained entity keeps its
/// `CellRoot`, and stays fully reversible if its tether/cinematic state
/// ends first (nothing to undo — it was never touched), right up until
/// its own home cell actually tries to reclaim it. #3817 closed that
/// narrower case: the route system now releases the tether at the
/// authored route's terminal marker and re-adopts stripped entities via
/// the streaming step, so retention is reversible end to end.
fn strip_retained_cell_root(world: &mut World, victims: &[EntityId], retained: &HashSet<EntityId>) {
    if retained.is_empty() {
        return;
    }
    if let Some(mut roots) = world.query_mut::<CellRoot>() {
        for &entity in victims {
            if retained.contains(&entity) {
                roots.remove(entity);
            }
        }
    }
}

/// Bounded phase timings for one logical cell-unload batch.
///
/// Exterior streaming records these in its existing constant-memory latency
/// summaries. Keeping the phases here makes the ownership/GPU boundary
/// explicit and lets the live benchmark identify the next resumable unit
/// without changing teardown order merely to profile it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnloadPhaseTimings {
    /// #7962 — registering collision entities that have no `RapierHandles`
    /// yet (#6632): a second transform propagation and the newcomer scan,
    /// ahead of every other phase.
    pub physics_register: Duration,
    pub ownership_index: Duration,
    /// #4616 — the two per-victim capture passes (actor stream snapshots +
    /// reference state). They sat between the `ownership_index` and
    /// `handle_collection` phases, so their cost landed in no bucket at
    /// all.
    pub snapshot_capture: Duration,
    pub handle_collection: Duration,
    pub gpu_release: Duration,
    pub owned_state_release: Duration,
    pub despawn: Duration,
    pub finalization: Duration,
}

impl UnloadPhaseTimings {
    fn absorb(&mut self, other: Self) {
        self.physics_register = self.physics_register.saturating_add(other.physics_register);
        self.ownership_index = self.ownership_index.saturating_add(other.ownership_index);
        self.snapshot_capture = self
            .snapshot_capture
            .saturating_add(other.snapshot_capture);
        self.handle_collection = self
            .handle_collection
            .saturating_add(other.handle_collection);
        self.gpu_release = self.gpu_release.saturating_add(other.gpu_release);
        self.owned_state_release = self
            .owned_state_release
            .saturating_add(other.owned_state_release);
        self.despawn = self.despawn.saturating_add(other.despawn);
        self.finalization = self.finalization.saturating_add(other.finalization);
    }
}

/// Tear down a cell: despawn every entity owned by `cell_root` and
/// release the mesh/BLAS/texture GPU resources they referenced.
///
/// A dropped slot is never given to a different mesh or texture, so a
/// dangling `GpuInstance.mesh_id` / `texture_index` can't reappear
/// pointing at something else. A texture slot is filled again only by the
/// same texture (#7724). Entity IDs grow monotonically (see
/// `World::despawn` docs). See #372.
///
/// Texture handles are refcounted (#524): each `resolve_texture` acquisition
/// bumps the `TextureEntry.ref_count` inside the registry, and this
/// function batch-drops one reference per entity-held handle. Shared
/// textures across still-resident cells survive an unload because the
/// remaining holders keep the refcount positive. M40 doorwalking needs
/// this — without it, cell A's unload would flip cell B's shared
/// clutter textures to the checkerboard.
#[tracing::instrument(name = "unload_cell", skip_all, fields(cell_root = ?cell_root))]
pub fn unload_cell(world: &mut World, ctx: &mut VulkanContext, cell_root: EntityId) {
    let retained = cinematic_retained_entities(world);
    let protected = player_owned_entities(world);
    let _ = unload_cell_inner(world, ctx, cell_root, &retained, &protected, false);
    let _ = finish_unload_batch(world, ctx);
}

/// Tear down several cells as one boundary batch.
///
/// Per-cell ownership release remains identical to [`unload_cell`], while the
/// global sparse-storage compaction and BLAS scratch shrink run once after the
/// final victim set. Exterior hysteresis normally evicts three cells at once;
/// repeating those global passes per cell only multiplies the boundary hitch.
///
/// The cinematic-retention set (see [`cinematic_retained_entities`]) and the
/// #5483 player-protection set (see [`player_owned_entities`]) are
/// whole-world properties that can't change across this batch's roots, so
/// they are computed once here — not once per root — per #3690. What each
/// root does with them (strip `CellRoot` only from *its own* retained
/// victims, #3254) still happens per root, inside [`unload_cell_inner`].
///
/// If `is_exterior` is true, the cell is part of an exterior streaming unload
/// and the reference release will be logged as "exterior" (MRS-IDX-006).
#[tracing::instrument(name = "unload_cells", skip_all, fields(cell_count = cell_roots.len()))]
pub fn unload_cells(
    world: &mut World,
    ctx: &mut VulkanContext,
    cell_roots: &[EntityId],
    is_exterior: bool,
) -> UnloadPhaseTimings {
    let mut timings = UnloadPhaseTimings::default();
    if cell_roots.is_empty() {
        return timings;
    }
    // #6632 — ensure all collision entities have RapierHandles before unload so
    // release_victim_rapier_bodies can find them. This runs the registration
    // pass that physics_sync_system would run on the next frame, but we need
    // it now because unload happens before that next frame's scheduler run.
    // #7962 — timed, and without the whole-set query refresh: the victims'
    // bodies are released next, so no scene query runs against the new leaves
    // (they stay queued for the next step).
    let physics_started = Instant::now();
    let _ = register_pending_newcomers(world);
    timings.physics_register = physics_started.elapsed();
    let phase_started = Instant::now();
    let retained = cinematic_retained_entities(world);
    let protected = player_owned_entities(world);
    timings.ownership_index = phase_started.elapsed();
    for &cell_root in cell_roots {
        timings.absorb(unload_cell_inner(world, ctx, cell_root, &retained, &protected, is_exterior));
    }
    timings.finalization = finish_unload_batch(world, ctx);
    timings
}

/// Take `cell_root`'s entity list out of the [`CellRootIndex`] as a
/// duplicate-free victim set.
///
/// The index half of `stamp_cell_root_range` is a plain
/// `entry.extend(first..last)` — no dedup, no `contains` check — so the
/// list is only as distinct as its producers are disciplined about
/// stamping disjoint ranges. #3379 was one producer that wasn't, and the
/// consequences landed here: `unload_cell_inner` hands this vector
/// verbatim to five consumers, two of which count occurrences rather
/// than membership. `mesh_registry.drop_meshes` and
/// `texture_registry.drop_textures` decrement once per pushed handle, so
/// a repeated victim over-drops its meshes and textures — the handle
/// reaches zero while a still-resident cell is drawing it, and the
/// `rc == c` test that decides which BLAS to drop fails, retaining an
/// acceleration structure over a buffer already queued for destruction.
///
/// Deduping once, here, makes that a property of the reclaim path rather
/// than of every producer: any future stamp-site bug costs wasted work
/// instead of GPU-lifetime corruption. Sorting is incidental (it is how
/// the dedup is done) but harmless — every consumer is order-independent
/// and `despawn_batch` sorts again anyway.
///
/// Returns empty when the resource isn't registered (test fixtures that
/// drive reduced setups) or the cell isn't tracked — `unload_cell` is
/// idempotent, and that was the pre-#791 behaviour for a cell whose
/// query found no rows.
pub(super) fn drain_cell_victims(world: &mut World, cell_root: EntityId) -> Vec<EntityId> {
    let mut victims: Vec<EntityId> = world
        .try_resource_mut::<CellRootIndex>()
        .and_then(|mut idx| idx.map.remove(&cell_root))
        .unwrap_or_default();
    victims.sort_unstable();
    victims.dedup();
    victims
}

/// `retained`: the whole-world cinematic-retention set (see
/// [`cinematic_retained_entities`]) for the current unload batch. Callers
/// compute it once per batch, not once per cell (#3690); applying it —
/// via [`strip_retained_cell_root`], scoped to each cell's own victims
/// (#3254) — still happens once per root, here.
///
/// `protected`: the #5483 player-protection set (see
/// [`player_owned_entities`]), same batch-once discipline. A victim in it
/// is released from cell ownership and spared from the despawn batch, with
/// a warn naming it — the player rig landing in a victim list is always a
/// producer bug, and the warn is how the next one gets found.
fn unload_cell_inner(
    world: &mut World,
    ctx: &mut VulkanContext,
    cell_root: EntityId,
    retained: &HashSet<EntityId>,
    protected: &HashSet<EntityId>,
    is_exterior: bool,
) -> UnloadPhaseTimings {
    let mut timings = UnloadPhaseTimings::default();

    // MRS-IDX-006 — release the plugin's held references for this cell
    // before the cell's entities are despawned. Get the cell FormID from
    // the cell_root's CellFormId component.
    if let Some(cell_form_id) = world.get::<CellFormId>(cell_root).map(|c| c.0) {
        // Try to get mutable access to the EsmIndex via LoadedCellIndex.
        // This succeeds for interior unload (no other Arc holders).
        // For exterior, the streaming worker holds another Arc, so get_mut fails.
        // In that case we log and skip — references will be cleaned on next load.
        if let Some(mut loaded_index) = world.try_resource_mut::<LoadedCellIndex>() {
            if let Some(index) = loaded_index.get_mut() {
                let released = index.cells.release_cell_references_by_form_id(cell_form_id);
                if released > 0 {
                    let kind = if is_exterior { "exterior" } else { "interior" };
                    log::debug!("Released {} plugin references for cell {:#08X} ({})", released, cell_form_id, kind);
                }
            } else {
                let kind = if is_exterior { "exterior (shared)" } else { "interior (shared)" };
                log::warn!("Could not release cell {:#08X} references: EsmIndex is shared ({})", cell_form_id, kind);
            }
        } else {
            log::warn!("Could not release cell {:#08X} references: LoadedCellIndex not found", cell_form_id);
        }
    }

    let victims = prepare_cell_eviction(world, cell_root, retained, protected, &mut timings);
    let victim_count = victims.len();
    let (mesh_drops, freed_meshes, texture_drops) =
        release_entities_timed(world, ctx, victims, &mut timings);

    log::info!(
        "Cell unload: {} entities, {} mesh refs ({} freed), {} texture refs released (cell_root {})",
        victim_count,
        mesh_drops,
        freed_meshes,
        texture_drops,
        cell_root,
    );
    timings
}

/// Drain cell ownership and park gameplay state before releasing the entities and their resources.
pub(super) fn prepare_cell_eviction(
    world: &mut World,
    cell_root: EntityId,
    retained: &HashSet<EntityId>,
    protected: &HashSet<EntityId>,
    timings: &mut UnloadPhaseTimings,
) -> Vec<EntityId> {
    let phase_started = Instant::now();
    // Drain victims from the `CellRootIndex` inverted map (#791). Pre-#791
    // this filtered the entire `CellRoot` SparseSet to find victims of a
    // single cell, scaling O(total resident entities); the index makes
    // lookup O(victims). If the resource is absent (test fixtures that
    // don't register it) or the cell isn't tracked, fall through with
    // an empty victim set — `unload_cell` is idempotent.
    let mut victims: Vec<EntityId> = drain_cell_victims(world, cell_root);
    if !retained.is_empty() {
        // #3254 — strip CellRoot only from THIS cell's own victims that
        // are retained, not the world's whole retained set. See
        // `strip_retained_cell_root`'s doc for why the world-wide version
        // was wrong.
        strip_retained_cell_root(world, &victims, retained);
        victims.retain(|entity| !retained.contains(entity));
    }
    if !protected.is_empty() {
        // #5483 — strip the wrong CellRoot off the spared victims so the
        // ownership layer heals too (GetInCell resolves through it), not
        // just the despawn batch.
        strip_retained_cell_root(world, &victims, protected);
        let before = victims.len();
        victims.retain(|entity| !protected.contains(entity));
        if victims.len() != before {
            log::warn!(
                "Cell unload refused {} player-owned victim(s) stamped into cell_root {} — \
                 the player/camera survived, but a stamp producer claimed them (#5483)",
                before - victims.len(),
                cell_root,
            );
        }
    }
    timings.ownership_index = phase_started.elapsed();

    // #3299 / EX-16 item 4 — carry the small set of actor state that must
    // survive an ordinary radius-streaming eviction (position, active
    // package, Travel progress, seat) across the despawn below. Keyed by
    // FormID, so the restore never depends on an `EntityId` that respawn
    // will not reissue. Actors with nothing accumulated produce no row.
    // #4616 — timed as its own phase: these two per-victim passes used to
    // sit between `ownership_index` and the next `phase_started`, so a
    // radius-3 crossing's 7-cell capture cost was invisible to every
    // UnloadPhaseTimings bucket.
    let phase_started = Instant::now();
    // XCT-OFF-001 — an actor walking to a load door when its cell unloads
    // goes on offscreen.
    crate::cell_loader::relocated::depart_unwatched(world, &victims);
    crate::cell_loader::stream_snapshot::capture_actor_snapshots(world, &victims);
    crate::cell_loader::reference_state::capture(world, &victims);
    // M47.2 — the scripts of the references about to despawn hear
    // `OnCellDetach` / `OnUnload`.
    byroredux_scripting::raise_unload_events(world, &victims);
    // #5870 — the unloaded actors' reported packages go with them.
    byroredux_scripting::retire_active_packages(world, &victims);
    timings.snapshot_capture = phase_started.elapsed();
    victims
}


/// #5028 — release an arbitrary victim set the way cell teardown does:
/// collect every GPU handle they hold, drop meshes/BLAS/textures with the
/// refcount rules `unload_cell_inner` documents, queue skin/morph slot
/// evictions, free item instances and Rapier bodies, then despawn the
/// entities. Extracted verbatim from `unload_cell_inner` so the player's
/// mid-life gear roots (never stamped into a cell range) can leave through
/// the same path when their item leaves the inventory — the phases above
/// (retention stripping, actor snapshots) are cell-eviction concerns and
/// stay behind.
fn release_entities_timed(
    world: &mut World,
    ctx: &mut VulkanContext,
    victims: Vec<EntityId>,
    timings: &mut UnloadPhaseTimings,
) -> (usize, usize, usize) {
    // Collect every GPU handle the victims hold (mesh / texture /
    // terrain-tile slot) in one fan-out walk, then release them below.
    // Extracted into a pure fn over the `World` so its handle-coverage
    // contract — every texture-handle component type must be swept —
    // is unit-testable without a `VulkanContext` (#1341). Mirrors the
    // `release_victim_item_instances` (#896) extraction.
    let fallback_tex = ctx.texture_registry.fallback();
    let phase_started = Instant::now();
    let (mesh_drops, mut texture_drops, terrain_tile_slots) =
        collect_victim_gpu_handles(world, &victims, fallback_tex);
    timings.handle_collection = phase_started.elapsed();

    // `SkyParamsRes` / `CellLightingRes` / `WeatherDataRes` /
    // `WeatherTransitionRes` and the bindless texture handles on
    // `SkyParamsRes::texture_indices()` are worldspace-scoped — acquired
    // once by `apply_worldspace_weather` (scene/world_setup.rs) at
    // streaming bootstrap, not per cell load. The pre-#1199 pattern
    // released them on every cell unload, expecting cell-load to
    // re-acquire; `load_one_exterior_cell` never did. The first
    // cell-out-of-range event over-released the texture refcount
    // (bindless slot redirected to the fallback checkerboard) and
    // wiped `WeatherDataRes`, silently freezing exterior lighting for
    // the rest of the session. Their lifetime now matches the World; a
    // future door-walking worldspace transition will release them at
    // the boundary. See #1199.

    // Free terrain tile slots FIRST — late frames-in-flight reading the
    // SSBO then see either stale-but-valid data (if the slot was
    // reallocated) or the same data (no reuse this frame), rather than
    // undefined. See #470.
    //
    // Each slot owns 8 layer texture refcounts that `resolve_texture`
    // bumped via `acquire_by_path` at allocation time. The slot itself
    // isn't an ECS component, so the per-victim `TextureHandle` sweep
    // above can't reach those refs; capture them from the freed slot
    // and add them to `texture_drops` so the GPU release loop below
    // hands them off to `texture_registry.drop_texture`. Without this,
    // a 7×7 WastelandNV reload leaks ~150 texture refcounts (#627).
    let phase_started = Instant::now();
    for &slot in &terrain_tile_slots {
        if let Some(tile) = ctx.free_terrain_tile(slot) {
            for idx in tile.texture_indices() {
                // Same skip rule as `collect_victim_gpu_handles`'
                // `push_tex_drop`: never drop the placeholder (0) or the
                // shared registry fallback slot.
                if idx != 0 && idx != fallback_tex {
                    texture_drops.push(idx);
                }
            }
        }
    }

    // Free GPU resources. With refcounted mesh dedup (#879), a handle
    // shared across N placements must receive N drops before its
    // VkBuffer is freed. Identify the handles whose refcount will
    // reach zero after this cell releases its share — those are the
    // ones whose BLAS we drop. Cross-cell shared handles (refcount >
    // count) keep their BLAS so the resident cell still renders.
    //
    // Order matters: BLAS must be detached from any TLAS before its
    // mesh's VkBuffer is queued for destruction — both use the same
    // MAX_FRAMES_IN_FLIGHT countdown, which covers the overlap. We
    // keep the original (drop_blas, then drop_mesh) order; the pre-
    // pass tells us *which* handles to drop_blas without yet mutating
    // the mesh refcounts.
    let mut handle_drop_count: HashMap<u32, u32> = HashMap::new();
    for &mh in &mesh_drops {
        *handle_drop_count.entry(mh).or_insert(0) += 1;
    }
    let freed_meshes: Vec<u32> = handle_drop_count
        .iter()
        .filter_map(|(&h, &c)| match ctx.mesh_registry.refcount(h) {
            Some(rc) if rc == c => Some(h),
            _ => None,
        })
        .collect();
    if let Some(ref mut accel) = ctx.accel_manager {
        for &mh in &freed_meshes {
            accel.drop_blas(mh);
        }
    }
    // One drop per holder. Batch release keeps duplicate handles (one
    // decrement per placement) but purges the path cache once after every
    // zero-ref slot is known, avoiding O(freed × cache) unload work.
    let freed_mesh_count = ctx.mesh_registry.drop_meshes(&mesh_drops);
    debug_assert_eq!(freed_mesh_count, freed_meshes.len());

    // #1003 / #1004 — skin slot + failed-slot cache cleanup on cell
    // unload. Pre-fix the per-frame eviction pass at the top of
    // `draw_frame` was the only path that reclaimed SkinSlots (after
    // ~3 idle frames) and cleared `failed_skin_slots` (only when an
    // active slot was evicted). Cell unload without a subsequent
    // render tick — headless smoke tests, paused world, or
    // `draw_frame` early-return — silently retained both forever.
    // Queue victims here for the eviction pass to drain post-fence-
    // wait (deferred because `destroy_slot` is synchronous and cell
    // unload runs outside the per-frame fence boundary).
    queue_skin_unload_victims(
        &victims,
        |eid| ctx.skin.slots.contains_key(&eid),
        &mut ctx.skin.pending_skin_unload_victims,
        &mut ctx.skin.failed_skin_slots,
    );
    // #3231 — same leak this cell-unload-without-a-render-tick fix
    // closed for `skin_slots` (#1003) applies to `morph_slots`: it has
    // no lazy retry cache to reconcile, so a direct filter+push is
    // enough (no `queue_skin_unload_victims` reuse needed).
    for &eid in &victims {
        if ctx.skin.morph_slots.contains_key(&eid) {
            ctx.skin.pending_morph_unload_victims.push(eid);
        }
    }
    // Same cache-shape fix for textures. Descriptor fallback writes still run
    // once per texture that actually reaches zero; holder refcounts and
    // deferred GPU destruction are unchanged.
    ctx.texture_registry
        .drop_textures(&ctx.device, &texture_drops);
    timings.gpu_release = phase_started.elapsed();

    // #896 DROP — release per-ItemStack `ItemInstancePool` slots so
    // they return to the free-list ahead of the entity despawn. The
    // common stack-only case (`instance: None` — stimpaks, ammo) is a
    // no-op; only stacks that allocated divergent state (named items,
    // modded weapons, partial-condition armor) reach the release call.
    // Skipped silently when the pool resource isn't registered (test
    // fixtures); production registers it at App init. Without this
    // wiring the pool's `instances` Vec grows monotonically across
    // cell crossings, defeating the bounded-arena guarantee that's
    // the whole point of the M45 save-shape design.
    let phase_started = Instant::now();
    release_victim_item_instances(world, &victims);

    // #1520 DROP — remove each victim's Rapier body + colliders from the
    // `PhysicsWorld` before the despawn loop drops the `RapierHandles`
    // ECS row. `World::despawn` frees only the component row; the body
    // and colliders it points at have no Drop tied to the ECS, so without
    // this they accumulate in `RigidBodySet` / `ColliderSet` (and the
    // broad-phase / query-pipeline BVH) on every cell crossing — an
    // unbounded leak, worst under exterior radius streaming which never
    // resets the PhysicsWorld. Skipped silently when the resource isn't
    // registered (loose-NIF demo / test fixtures that opt out of physics).
    release_victim_rapier_bodies(world, &victims);
    timings.owned_state_release = phase_started.elapsed();

    // Remove every surviving component row for the victim entities.
    let victim_count = victims.len();
    let phase_started = Instant::now();
    // #5310 — a partial-subtree release (the #5028 gear path: the player
    // body root survives, the released gear root was its child) must
    // detach victims from parents that survive the despawn. `despawn_batch`
    // frees component rows only — it never edits another entity's
    // `Children` (its doc pins that as by-design for whole-chain cell
    // teardown) — so without this step every equip → drop cycle left the
    // despawned root's id in the body root's `Children`, growing a
    // dangling entry that propagation and the child-reference budget walk
    // forever (entity ids are never recycled, so nothing aliases; the
    // leak is per-release and process-lifetime). Whole-chain teardowns are
    // unaffected: a victim's parent is itself a victim and is skipped.
    detach_victims_from_surviving_parents(world, &victims);
    world.despawn_batch(victims);
    if victim_count > 0 {
        // Quest-alias bindings may point at actor candidates owned by this
        // cell. Rebuild lazily on the next scene tick so stale EntityIds
        // cannot survive an interior transition or exterior stream-out.
        byroredux_scripting::mark_scene_actor_bindings_dirty(world);
        // #3256 — NAVM tiles ride this same victim sweep, so any cell
        // teardown may have changed navmesh residency. Bump unconditionally
        // rather than proving a `NavmeshTile` was among the victims: the
        // rows are already gone by here, and over-bumping costs at most one
        // repath per pathing actor while under-bumping is the stale-cache
        // bug itself.
        crate::components::bump_navmesh_residency(world);
    }
    timings.despawn = phase_started.elapsed();
    (mesh_drops.len(), freed_meshes.len(), texture_drops.len())
}

/// #5310 — before a despawn sweep, detach every victim whose `Parent`
/// survives the sweep: drop the victim's id from that parent's `Children`
/// (and the `Parent` row itself, which the despawn would remove anyway).
/// Whole-chain teardowns (cell unload) pay one `Parent` read guard and a
/// binary-search membership test per victim (#5418 — the old shape took
/// a per-victim `world.get::<Parent>`, one full read-lock round-trip
/// each, and built a `HashSet` of every victim unconditionally);
/// partial-subtree releases (#5028's gear release) leave no dangling
/// child id behind.
pub(super) fn detach_victims_from_surviving_parents(world: &mut World, victims: &[EntityId]) {
    if victims.is_empty() {
        return;
    }
    // Pass 1 — the victims' Parent rows under ONE read guard (dropped at
    // the end of this scope, before any Children write, per the
    // TypeId-sorted acquisition contract: Parent before Children).
    // Membership is a binary search over a sorted copy of the sweep —
    // callers are free to pass unsorted slices (`release_entities`'s
    // gear path), so the sort is local and defensive.
    let mut sorted_victims: Vec<EntityId> = victims.to_vec();
    sorted_victims.sort_unstable();
    let mut detach: Vec<(EntityId, EntityId)> = Vec::new();
    if let Some(parents) = world.query::<Parent>() {
        for &victim in victims {
            let Some(parent) = parents.get(victim).map(|p| p.0) else {
                continue;
            };
            if sorted_victims.binary_search(&parent).is_ok() {
                // The parent dies in the same sweep — `despawn_batch`
                // clears both sides; no edit needed (and none would be
                // safe).
                continue;
            }
            detach.push((parent, victim));
        }
    }
    if detach.is_empty() {
        return;
    }
    // The Children storage may not exist at all in a world that never
    // parented anything — same guard `add_child` uses before its
    // `query_mut`.
    if world.query::<Children>().is_none() {
        return;
    }
    // Pass 2 — one Children write scope for every surviving parent.
    let mut cq = world.query_mut::<Children>().unwrap();
    for (parent, victim) in detach {
        let Some(children) = cq.get_mut(parent) else {
            continue;
        };
        children.0.retain(|child| *child != victim);
    }
}

/// XCT-ROUTE-002 / XCT-ROUTE-007 — take one actor out of the cell it is in,
/// as a cell unload takes its actors: its parked state (inventory, equipment,
/// script variables) is captured by FormID, its scripts hear `OnUnload`, its
/// package is retired, and every entity of its subtree (body parts, skeleton,
/// bone colliders) and any collider it owns outside it is released through
/// the GPU-safe path. Its stream snapshot is deliberately not taken: the
/// actor comes back at its ledger pose in another cell, not where it stood.
pub(crate) fn evict_actor(world: &mut World, ctx: &mut VulkanContext, actor: EntityId) {
    let mut victims = byroredux_core::ecs::collect_subtree(world, actor);
    let owned: Vec<EntityId> = world
        .query::<byroredux_physics::ActorColliderOwner>()
        .map(|owners| {
            owners
                .iter()
                .filter(|(_, owner)| owner.0 == actor)
                .map(|(entity, _)| entity)
                .collect()
        })
        .unwrap_or_default();
    for entity in owned {
        if !victims.contains(&entity) {
            victims.push(entity);
        }
    }
    crate::cell_loader::reference_state::capture(world, &victims);
    byroredux_scripting::raise_unload_events(world, &victims);
    byroredux_scripting::retire_active_packages(world, &victims);
    release_entities(world, ctx, &victims, "relocated actor");
}

/// #5028 — [`release_entities_timed`] plus the same global finishing pass
/// (`finish_unload_batch`: sparse-tail handback + BLAS scratch shrink) that
/// `unload_cell` runs after its victims, so a gear-root release leaves the
/// world in the identical post-teardown state. Timings are internal here —
/// gear release is a per-user-action event, not a streaming boundary the
/// benchmark reports.
pub(crate) fn release_entities(
    world: &mut World,
    ctx: &mut VulkanContext,
    victims: &[EntityId],
    label: &str,
) {
    if victims.is_empty() {
        return;
    }
    let mut timings = UnloadPhaseTimings::default();
    let (mesh_refs, freed_meshes, texture_refs) =
        release_entities_timed(world, ctx, victims.to_vec(), &mut timings);
    let _ = finish_unload_batch(world, ctx);
    // #5193 — the log label is a parameter now: the loading-cover stage
    // release routes through this same path and must not masquerade as a
    // gear release in the log.
    log::info!(
        "{label}: {} entities, {} mesh refs ({} freed), {} texture refs released",
        victims.len(),
        mesh_refs,
        freed_meshes,
        texture_refs,
    );
}

fn finish_unload_batch(world: &mut World, ctx: &mut VulkanContext) -> Duration {
    let started = Instant::now();
    // #2148 / ECS-2507-02 — hand back dead sparse-index pages after every victim
    // set in this logical boundary has been despawned. Running this after each
    // of the usual three exterior cells repeats the backwards scan and may
    // reallocate a storage that the next cell immediately mutates again.
    world.shrink_storages();

    // #495 — shrink the shared BLAS scratch buffer against the final post-drop
    // peak once per logical unload.
    if let (Some(accel), Some(allocator)) = (ctx.accel_manager.as_mut(), ctx.allocator.as_ref()) {
        // SAFETY: `ctx.device`/`allocator` are the same pair that allocated the
        // current scratch buffer (both come from this same `&mut VulkanContext`).
        // Retiring the old scratch allocation is deferred for frames-in-flight by
        // AccelerationManager (#1782), so this is safe from the about_to_wait
        // streaming path.
        unsafe {
            accel.shrink_blas_scratch_to_fit(&ctx.device, allocator);
        }
    }
    started.elapsed()
}

/// Collect every GPU handle the cell's `victims` hold so [`unload_cell`]
/// can pair each with its release. Pure over the `World` — no
/// `VulkanContext` — so the handle-coverage contract is unit-testable
/// (see `unload_greyscale_lut_tests`), mirroring the
/// [`release_victim_item_instances`] (#896) extraction.
///
/// Returns `(mesh_drops, texture_drops, terrain_tile_slots)`:
/// - `mesh_drops` — one `MeshHandle` per holder (refcounted dedup #879:
///   each holder contributes one decrement so the registry frees the GPU
///   buffers exactly when the last placement releases).
/// - `texture_drops` — the base [`TextureHandle`], specialized water
///   [`NormalMapHandle`], and every secondary role in
///   [`MaterialTextureHandles`], and every frame of every
///   [`AnimatedTextureFlip`] flipbook. Handle `0` and `fallback_tex` are skipped —
///   those are
///   the shared placeholder / neutral-fallback slots that are never
///   per-cell refcounted.
/// - `terrain_tile_slots` — `TerrainTileSlot` IDs; the caller frees each
///   slot's 8 layer refcounts via `free_terrain_tile` (#627).
///
/// # Adding a texture-handle component
/// Every component that carries a `resolve_texture`-acquired bindless
/// handle MUST be swept here or its refcount leaks on cell unload (the
/// #1341 / D3-05 bug was exactly such an omission — the greyscale LUT
/// was attached at spawn but never collected). The unit test pins every
/// semantic role in the common set; extend it when adding a new role.
pub(crate) fn collect_victim_gpu_handles(
    world: &World,
    victims: &[EntityId],
    fallback_tex: u32,
) -> (Vec<u32>, Vec<u32>, HashSet<u32>) {
    let mut mesh_drops: Vec<u32> = Vec::new();
    let mut texture_drops: Vec<u32> = Vec::new();
    let mut terrain_tile_slots: HashSet<u32> = HashSet::new();
    let push_tex_drop = |handle: u32, sink: &mut Vec<u32>| {
        if handle != 0 && handle != fallback_tex {
            sink.push(handle);
        }
    };
    // #883 / CELL-PERF-06 — single victim walk that fans out to every
    // per-component lookup. Pre-fix this was independent `for &eid in
    // victims` loops, each re-acquiring a read lock on a different
    // SparseSet header. The per-victim inner cost is unchanged (one hash
    // lookup per component), but the SparseSet header walk happens once.
    //
    // The caller holds `&mut World`, so no concurrent writer can exist and
    // this walk cannot deadlock. But read guards held together are still
    // lock-order edges (std's RwLock queues a reader behind a waiting
    // writer, and the lock-order detector records read→read edges): each
    // guard taken while the earlier ones are held records `earlier → it`.
    // #6209 — `ParticleEmitter` closed cycles that way (the particle render
    // pass takes `ParticleEmitter → TextureHandle`), so its LUT is
    // collected in a pass of its own below, under that guard alone. A new
    // storage joins the joint walk only if nothing takes it before one of
    // these seven elsewhere.
    let mq = world.query::<MeshHandle>();
    let tq = world.query::<TextureHandle>();
    let nq = world.query::<NormalMapHandle>();
    let wnq = world.query::<WaterNoiseMapHandles>();
    let mtq = world.query::<MaterialTextureHandles>();
    let ttq = world.query::<TerrainTileSlot>();
    for &eid in victims {
        if let Some(mq) = &mq
            && let Some(mh) = mq.get(eid) {
                mesh_drops.push(mh.0);
            }
        if let Some(tq) = &tq
            && let Some(th) = tq.get(eid) {
                push_tex_drop(th.0, &mut texture_drops);
            }
        if let Some(nq) = &nq
            && let Some(nh) = nq.get(eid) {
                push_tex_drop(nh.0, &mut texture_drops);
            }
        if let Some(wnq) = &wnq
            && let Some(handles) = wnq.get(eid) {
                for &handle in &handles.0 {
                    push_tex_drop(handle, &mut texture_drops);
                }
            }
        if let Some(mtq) = &mtq
            && let Some(handles) = mtq.get(eid) {
                let maps = &handles.textures;
                // Base color is released through TextureHandle above. Every
                // secondary semantic role was independently acquired.
                for &handle in maps.secondary_values() {
                    push_tex_drop(handle, &mut texture_drops);
                }
            }
        if let Some(ttq) = &ttq
            && let Some(slot) = ttq.get(eid) {
                terrain_tile_slots.insert(slot.0);
            }
    }
    drop((mq, tq, nq, wnq, mtq, ttq));
    // #4427 — flipbook frames are acquired once per frame per placement by
    // `attach_animation_sinks`, independently of the static roles. CONC-5 —
    // its own pass, like #6209's below: the static-mesh render collect takes
    // `AnimatedTextureFlip` before `MaterialTextureHandles` / `TerrainTileSlot`,
    // so holding it after them in the joint walk closed a cycle.
    if let Some(ftq) = world.query::<AnimatedTextureFlip>() {
        for &eid in victims {
            if let Some(flip) = ftq.get(eid) {
                for handle in flip.all_handles() {
                    push_tex_drop(handle, &mut texture_drops);
                }
            }
        }
    }
    // #6109 — an emitter's greyscale palette LUT is a `resolve_texture` ref
    // the spawn took and stored in a plain `u32`; without this the ref was
    // never given back (`0`, its "no LUT" sentinel, is skipped by
    // `push_tex_drop`). The sprite is the entity's `TextureHandle`, above.
    // #6209 — its own pass, under the `ParticleEmitter` guard alone.
    if let Some(peq) = world.query::<ParticleEmitter>() {
        for &eid in victims {
            if let Some(emitter) = peq.get(eid) {
                push_tex_drop(emitter.greyscale_lut_index, &mut texture_drops);
            }
        }
    }
    // Every query guard has dropped before the caller's GPU registry
    // mutations, keeping the lock-hold window scoped to the walks.
    (mesh_drops, texture_drops, terrain_tile_slots)
}

/// Walk `victims` for [`Inventory`] components and release every
/// `ItemStack.instance: Some(_)` slot back to the [`ItemInstancePool`]
/// free-list. Called from [`unload_cell`] before the victim despawn
/// loop runs (#896 DROP completeness check).
///
/// Two-phase to satisfy the lock-order invariant: read the Inventory
/// SparseSet first (collecting instance IDs into a scratch Vec), drop
/// the query guard, then take the resource write-lock and release.
/// Holding both simultaneously would cross-lock a SparseSet read and a
/// Resource write — not deadlocking per the TypeId-sort rule (different
/// kinds of storage), but the collect-first pattern is what the rest of
/// `unload_cell` already uses and keeps the lock-hold window short.
pub(crate) fn release_victim_item_instances(world: &mut World, victims: &[EntityId]) {
    let mut to_release: Vec<ItemInstanceId> = Vec::new();
    {
        let Some(inv_q) = world.query::<Inventory>() else {
            return;
        };
        for &eid in victims {
            let Some(inv) = inv_q.get(eid) else { continue };
            for stack in &inv.items {
                if let Some(id) = stack.instance {
                    to_release.push(id);
                }
            }
        }
    }
    if to_release.is_empty() {
        return;
    }
    let Some(mut pool) = world.try_resource_mut::<ItemInstancePool>() else {
        return;
    };
    for id in to_release {
        pool.release(id);
    }
}

/// Walk `victims` for [`RapierHandles`] **and** [`Ragdoll`] components and
/// remove each entity's rigid bodies + attached colliders + multibody
/// joints from the [`PhysicsWorld`] before the victim despawn loop runs
/// (#1520 / #1531 DROP completeness check).
///
/// Two component classes feed the solver and must both be swept:
/// - `RapierHandles` — the single character/physics-sync body+collider
///   pair registered by `physics_sync_system` (#1520).
/// - `Ragdoll` — the N-body humanoid ragdoll the `ragdoll <id>` command
///   attaches via `build_ragdoll`, whose bodies/colliders/multibody joints
///   are inserted directly into the solver sets, *not* through
///   `RapierHandles`. Without this branch a cell unloading with a
///   ragdolling actor in it orphaned every ragdoll body+collider+joint in
///   the Rapier sets and broad-phase / query-pipeline BVH — the exact
///   unbounded-leak shape #1520 closed, re-introduced for the new
///   component (#1531). `PhysicsWorld::remove_ragdoll` cascades the
///   colliders + joints out via `remove_body`.
///
/// Same two-phase shape as [`release_victim_item_instances`]: read the
/// component SparseSets first (collecting handles into scratch Vecs), drop
/// the query guards, then take the `PhysicsWorld` resource write-lock and
/// remove. Keeps the lock-hold window short and avoids holding a component
/// read lock across the resource write.
///
/// No-op (returns early) when no victim carries a `RapierHandles` or
/// `Ragdoll` row, or when the `PhysicsWorld` resource isn't registered (the
/// loose-NIF demo path opts out of physics — see `byroredux_physics` crate
/// docs).
///
/// **`victims` may repeat; removal is idempotent** (#3380). A repeated
/// entity collects its handle twice and issues a second `remove_body` on
/// an already-freed slot, which rapier absorbs via its generational
/// handles — the arena stays correct, only the work is wasted. Stated
/// here because the property was previously inherited from a dependency
/// with nothing in our code or tests holding it: the sibling
/// `release_victim_item_instances` path is explicitly hardened against
/// duplicates while `collect_victim_gpu_handles` is deliberately *not*
/// (it counts occurrences, one refcount decrement per placement), so a
/// caller cannot infer the convention from its neighbours.
/// [`drain_cell_victims`] is the production producer and dedups, so this
/// tolerance is a safety net rather than a licence.
pub(crate) fn release_victim_rapier_bodies(world: &mut World, victims: &[EntityId]) {
    use byroredux_physics::{PhysicsWorld, Ragdoll, RapierHandles};

    let mut to_remove: Vec<RapierHandles> = Vec::new();
    let mut ragdolls: Vec<Ragdoll> = Vec::new();
    {
        if let Some(handles_q) = world.query::<RapierHandles>() {
            for &eid in victims {
                if let Some(h) = handles_q.get(eid) {
                    to_remove.push(*h);
                }
            }
        }
        if let Some(ragdoll_q) = world.query::<Ragdoll>() {
            for &eid in victims {
                if let Some(r) = ragdoll_q.get(eid) {
                    ragdolls.push(r.clone());
                }
            }
        }
    }
    if to_remove.is_empty() && ragdolls.is_empty() {
        return;
    }
    let Some(mut pw) = world.try_resource_mut::<PhysicsWorld>() else {
        return;
    };
    for h in to_remove {
        pw.remove_body(h.body);
    }
    for r in &ragdolls {
        pw.remove_ragdoll(r);
    }
}

/// Queue cell-unload victims for skin-slot teardown and prune the
/// `failed_skin_slots` host-side cache. Extracted from `unload_cell`
/// so the host-side state transformation is unit-testable without a
/// Vulkan device. See #1003 / #1004.
///
/// - `victims`: every entity owned by the unloading cell root.
/// - `slot_present`: predicate over EntityId — `true` when the entity
///   has a live `SkinSlot` (passed in this shape so tests can fake the
///   HashMap without depending on `VulkanContext`).
/// - `pending`: `VulkanContext::pending_skin_unload_victims` queue,
///   drained by the renderer's eviction pass next frame.
/// - `failed`: `VulkanContext::failed_skin_slots` set; entries for
///   victim EntityIds removed in place. Host-side state only — safe
///   to mutate without GPU sync.
pub(super) fn queue_skin_unload_victims<F>(
    victims: &[EntityId],
    slot_present: F,
    pending: &mut Vec<EntityId>,
    // #3061 — `FxHashSet`, matching `VulkanContext::failed_skin_slots`. The
    // set is probed once per skinned entity per frame on the renderer side;
    // this unload path only mutates it, but the type is the renderer's.
    failed: &mut rustc_hash::FxHashSet<EntityId>,
) where
    F: Fn(EntityId) -> bool,
{
    for &eid in victims {
        if slot_present(eid) {
            pending.push(eid);
        }
    }
    if failed.is_empty() {
        return;
    }
    let victim_set: rustc_hash::FxHashSet<EntityId> = victims.iter().copied().collect();
    failed.retain(|eid| !victim_set.contains(eid));
}

#[cfg(test)]
mod cinematic_retention_tests {
    use super::*;
    use byroredux_core::math::{Quat, Vec3};
    use byroredux_scripting::{ActorCinematicState, HorseTetherState};

    #[test]
    fn active_tether_retains_horse_cart_rider_and_hierarchy() {
        let mut world = World::new();
        world.register::<Children>();
        world.register::<HorseTetherState>();
        world.register::<ActorCinematicState>();
        let horse = world.spawn();
        let bone = world.spawn();
        let cart = world.spawn();
        let rider = world.spawn();
        let unrelated = world.spawn();
        world.insert(horse, Children(vec![bone]));
        world.insert(
            cart,
            HorseTetherState {
                horse,
                horse_local_translation: Vec3::ZERO,
                horse_local_rotation: Quat::IDENTITY,
                route_target_form_id: None,
            },
        );
        world.insert(
            rider,
            ActorCinematicState {
                vehicle: Some(cart),
                ..Default::default()
            },
        );

        let retained = cinematic_retained_entities(&world);
        assert!(retained.contains(&horse));
        assert!(retained.contains(&bone));
        assert!(retained.contains(&cart));
        assert!(retained.contains(&rider));
        assert!(!retained.contains(&unrelated));
    }

    /// #3254 — `strip_retained_cell_root` scopes the strip to `victims`,
    /// not the whole `retained` set. A retained entity that IS one of
    /// this cell's own victims still loses its `CellRoot`; a non-retained
    /// victim is untouched.
    #[test]
    fn strip_removes_cell_root_only_from_retained_victims_of_this_cell() {
        let mut world = World::new();
        world.register::<CellRoot>();
        let retained_entity = world.spawn();
        let other_entity = world.spawn();
        let some_root = world.spawn();
        world.insert(retained_entity, CellRoot(some_root));
        world.insert(other_entity, CellRoot(some_root));

        let retained: HashSet<EntityId> = [retained_entity].into_iter().collect();
        let victims = vec![retained_entity, other_entity];
        strip_retained_cell_root(&mut world, &victims, &retained);

        let roots = world.query::<CellRoot>().expect("CellRoot registered");
        assert!(
            roots.get(retained_entity).is_none(),
            "a retained entity that IS a victim of this cell must lose its CellRoot"
        );
        assert!(
            roots.get(other_entity).is_some(),
            "a non-retained victim must keep its CellRoot"
        );
    }

    /// #3254 (ECS-2026-08-24-06) — the regression this issue's own
    /// completeness checklist asks for: a retained entity that is NOT a
    /// victim of the cell currently unloading (its own home cell is
    /// unaffected — e.g. a cart tethered near a wholly different part of
    /// the worldspace) must be left alone. Pre-fix, the strip ran against
    /// the world's whole retained set on every unload anywhere, so this
    /// entity would have lost its `CellRoot` the instant ANY cell
    /// unloaded — permanently, since nothing ever re-adds it.
    #[test]
    fn strip_leaves_a_retained_entity_untouched_when_it_is_not_a_victim_of_this_cell() {
        let mut world = World::new();
        world.register::<CellRoot>();
        let elsewhere_retained_entity = world.spawn();
        let some_root = world.spawn();
        world.insert(elsewhere_retained_entity, CellRoot(some_root));

        // This entity IS globally retained (e.g. a tethered cart), but it
        // is not among the victims of the cell unloading right now.
        let retained: HashSet<EntityId> = [elsewhere_retained_entity].into_iter().collect();
        let victims_of_an_unrelated_cell: Vec<EntityId> = vec![];
        strip_retained_cell_root(&mut world, &victims_of_an_unrelated_cell, &retained);

        let roots = world.query::<CellRoot>().expect("CellRoot registered");
        assert!(
            roots.get(elsewhere_retained_entity).is_some(),
            "an unrelated cell's unload must not touch a retained entity that \
             isn't one of its own victims — see #3254"
        );
    }

    /// The universal case (no active cinematic) must be a true no-op: no
    /// `CellRoot` query at all, so it costs nothing on every ordinary
    /// unload. Observable half of that contract: an empty retained set
    /// leaves every `CellRoot` in place.
    #[test]
    fn strip_is_a_no_op_for_an_empty_retained_set() {
        let mut world = World::new();
        world.register::<CellRoot>();
        let entity = world.spawn();
        let some_root = world.spawn();
        world.insert(entity, CellRoot(some_root));

        strip_retained_cell_root(&mut world, &[entity], &HashSet::new());

        let roots = world.query::<CellRoot>().expect("CellRoot registered");
        assert!(roots.get(entity).is_some());
    }

    /// #5056 — the pre-teardown purge: a live convoy (tethered cart +
    /// horse + subtree + rider glued to the vehicle) must lose BOTH
    /// components, so `cinematic_retained_entities` returns empty and the
    /// session-replacement teardown despawns the convoy with everything
    /// else instead of retaining it as ghosts that the reload duplicates.
    #[test]
    fn purge_drops_every_retention_row_so_teardown_retains_nothing() {
        let mut world = World::new();
        world.register::<Children>();
        world.register::<HorseTetherState>();
        world.register::<ActorCinematicState>();
        let horse = world.spawn();
        let bone = world.spawn();
        let cart = world.spawn();
        let rider = world.spawn();
        let player = world.spawn();
        let unrelated = world.spawn();
        world.insert(
            unrelated,
            byroredux_core::ecs::Transform::from_translation(byroredux_core::math::Vec3::ONE),
        );
        world.insert(horse, Children(vec![bone]));
        world.insert(
            cart,
            HorseTetherState {
                horse,
                horse_local_translation: Vec3::ZERO,
                horse_local_rotation: Quat::IDENTITY,
                route_target_form_id: None,
            },
        );
        world.insert(
            rider,
            ActorCinematicState {
                vehicle: Some(cart),
                ..Default::default()
            },
        );
        // The process-lifetime player mid-ride: vehicle = Some(cart). The
        // issue's point 1 — this row is neither overlaid nor cleared by
        // any load path, so it must not survive the purge's call site.
        world.insert(
            player,
            ActorCinematicState {
                vehicle: Some(cart),
                ..Default::default()
            },
        );

        detach_cinematic_state_rows(&mut world);

        let retained = cinematic_retained_entities(&world);
        assert!(
            retained.is_empty(),
            "after the purge nothing may be cinematic-retained — the teardown \
             must despawn cart/horse/rider subtrees with the rest of the cell \
             (#5056), got {retained:?}"
        );
        assert!(
            world.query::<HorseTetherState>().is_none()
                || world
                    .query::<HorseTetherState>()
                    .unwrap()
                    .iter()
                    .count()
                    == 0,
            "HorseTetherState must be gone"
        );
        assert!(
            world.query::<ActorCinematicState>().is_none()
                || world
                    .query::<ActorCinematicState>()
                    .unwrap()
                    .iter()
                    .count()
                    == 0,
            "ActorCinematicState must be gone — including the player's, so no \
             `vehicle` survives the load to pin them to a ghost cart"
        );
        // Unrelated live entities are untouched by construction (the purge
        // removes exactly the two component types).
        assert!(world.query::<Children>().unwrap().get(horse).is_some());
        assert!(
            world
                .query::<byroredux_core::ecs::Transform>()
                .unwrap()
                .get(unrelated)
                .is_some(),
            "an entity with no cinematic involvement must be untouched"
        );
    }

    /// #5379 / #5490 — the purge must also release the
    /// `CinematicReAdoption` pending list: those released convoy entities
    /// carry no `CellRoot`, so the teardown's victim walk cannot enumerate
    /// them and they would survive the session replacement as `FormIdPair`
    /// ghost twins of the fresh spawns the reload creates. The list holds
    /// PARENTLESS roots only (#5384), so the victims are the roots' whole
    /// `Children` closure — a root-only despawn left the subtree pointing
    /// at a dead `Parent` (frozen ghost geometry, `validate_world`
    /// refusing every later save, un-released GPU/Rapier state).
    #[test]
    fn pending_readoption_victims_are_the_whole_subtree_closure() {
        use byroredux_core::ecs::components::{Children, Parent};
        let mut world = World::new();
        world.register::<Children>();
        world.register::<Parent>();
        let root = world.spawn();
        let child = world.spawn();
        let grandchild = world.spawn();
        let bystander = world.spawn();
        world.insert(root, Children(vec![child]));
        world.insert(child, Parent(root));
        world.insert(child, Children(vec![grandchild]));
        world.insert(grandchild, Parent(child));
        world.insert_resource(CinematicReAdoption { pending: vec![root] });

        let mut victims = take_pending_readoption_victims(&mut world);
        victims.sort_unstable();
        assert_eq!(
            victims,
            vec![root, child, grandchild],
            "the closure, not the roots alone — and not the bystander"
        );
        assert!(!victims.contains(&bystander));
        assert_eq!(
            world
                .try_resource::<CinematicReAdoption>()
                .map(|pending| pending.pending.clone()),
            Some(Vec::new()),
            "the pending list is drained"
        );

        // Despawning exactly this set leaves no child naming a dead parent
        // (the `validate_world` Hierarchy arm, SAVE-D4-2026-10-09-01).
        let victim_set: HashSet<EntityId> = victims.iter().copied().collect();
        world.despawn_batch(victims);
        let dangling = world
            .query::<Parent>()
            .map(|parents| {
                parents
                    .iter()
                    .filter(|(_, parent)| victim_set.contains(&parent.0))
                    .count()
            })
            .unwrap_or(0);
        assert_eq!(dangling, 0, "no surviving entity may keep a dead Parent");
    }

    /// #5490 / #5483 — the closure never includes the player rig, even if
    /// a pending root's subtree reaches it.
    #[test]
    fn pending_readoption_victims_spare_the_player_rig() {
        use byroredux_core::ecs::components::Children;
        let mut world = World::new();
        world.register::<Children>();
        let cart = world.spawn();
        let player = world.spawn();
        world.insert(cart, Children(vec![player]));
        world.insert_resource(crate::components::PlayerEntity(Some(player)));
        world.insert_resource(CinematicReAdoption { pending: vec![cart] });

        assert_eq!(take_pending_readoption_victims(&mut world), vec![cart]);
    }
}

/// #3690 — pins that the whole-world cinematic-retention scan and its
/// `CellRoot` release run once per unload batch, not once per victim cell.
/// `unload_cells`/`unload_cell_inner` need a live `VulkanContext` (no test
/// fixture exists for one in this crate), so — matching this crate's
/// established convention for that situation (e.g. `build_and_upload_
/// instances.rs`'s `batches_scratch_reserve_tests`) — this is a static
/// source-scan test rather than a live one.
#[cfg(test)]
mod retention_hoisting_tests {
    /// Scoped to the production portion of this file (everything before
    /// the first `#[cfg(test)]` module) so the search can't self-match its
    /// own needle literals the way #3674/#3675 discovered — this file's
    /// own tests reference `cinematic_retained_entities(` and
    /// `unload_cell_inner(` by name too.
    fn production_source() -> &'static str {
        byroredux_core::source_scan::production_text(include_str!("unload.rs"))
    }

    #[test]
    fn unload_cell_inner_does_not_recompute_the_retention_set() {
        let src = production_source();
        let fn_start = src
            .find("fn unload_cell_inner(")
            .expect("unload_cell_inner must still exist");
        let fn_end = src[fn_start..]
            .find("\nfn finish_unload_batch")
            .map(|rel| fn_start + rel)
            .expect("finish_unload_batch must still follow unload_cell_inner");
        let body = &src[fn_start..fn_end];
        assert!(
            !body.contains("cinematic_retained_entities("),
            "unload_cell_inner must take `retained` as a parameter, not \
             recompute the whole-world scan itself — see #3690"
        );
        assert!(
            body.contains("retained: &HashSet<EntityId>"),
            "unload_cell_inner must accept the shared retention set as a parameter"
        );
    }

    #[test]
    fn unload_cells_computes_the_retention_set_once_before_the_per_root_loop() {
        let src = production_source();
        let fn_start = src
            .find("pub fn unload_cells(")
            .expect("unload_cells must still exist");
        let fn_end = src[fn_start..]
            .find("\n/// Take `cell_root`'s entity list")
            .map(|rel| fn_start + rel)
            .expect("drain_cell_victims's doc comment must still follow unload_cells");
        let body = &src[fn_start..fn_end];

        let scan_pos = body
            .find("cinematic_retained_entities(")
            .expect("unload_cells must compute the retention set");
        let loop_pos = body
            .find("for &cell_root in cell_roots")
            .expect("unload_cells must still have its per-root loop");
        assert!(
            scan_pos < loop_pos,
            "the whole-world retention scan must run once, before the \
             per-root loop — not be recomputed inside it (#3690)"
        );
        assert_eq!(
            body.matches("cinematic_retained_entities(").count(),
            1,
            "unload_cells must call the whole-world scan exactly once per batch"
        );
    }

    /// #5418 — the detach pass keeps its single-guard shape: one
    /// `query::<Parent>()` scope for the whole sweep, membership by
    /// binary search over a sorted slice, and no per-victim
    /// `world.get::<Parent>` (each call is a full read-lock
    /// acquire/release including lock-tracker bookkeeping, O(victims) on
    /// every cell unload) and no rebuilt per-sweep `HashSet`.
    #[test]
    fn detach_victims_takes_one_parent_guard_for_the_whole_sweep() {
        let src = production_source();
        let fn_start = src
            .find("fn detach_victims_from_surviving_parents(")
            .expect("detach_victims_from_surviving_parents must still exist");
        let fn_end = src[fn_start..]
            .find("\n/// #5028")
            .map(|rel| fn_start + rel)
            .expect("release_entities's doc must still follow the detach pass");
        let body = &src[fn_start..fn_end];
        assert!(
            body.contains("world.query::<Parent>()"),
            "the detach pass must read every victim's Parent under one \
             query guard (#5418)"
        );
        assert!(
            !body.contains("world.get::<Parent>"),
            "a per-victim world.get::<Parent> crept back into the detach \
             pass — that is one full read-lock round-trip per victim per \
             cell unload, the exact class #5418 removed"
        );
        assert!(
            !body.contains("HashSet<EntityId>"),
            "the sweep-membership test is a binary search over a sorted \
             slice; rebuilding the per-sweep HashSet is the shape #5418 \
             removed"
        );
    }
}

/// #5056 — pins WHERE the pre-teardown purge is wired. The purge must run
/// on every session-replacement path (save-load interior/exterior reload,
/// both debug loads) strictly BEFORE the first teardown call, and must NOT
/// run on ordinary cell transitions — retention there is the by-design
/// cross-boundary mechanism. These call sites live in GPU-bound paths with
/// no test fixture, so — matching this crate's convention
/// (`retention_hoisting_tests` above) — the contract is a static source
/// scan. Unlike `retention_hoisting_tests`, no truncation at the first
/// `#[cfg(test)]`: `save_io/live_load.rs` (#5585, formerly `save_io.rs`)
/// carries a test module above the reload fns, and none of these needles
/// appear in that module's tests (they are all in this module, in
/// `unload.rs`).
#[cfg(test)]
mod purge_wiring_tests {
    fn source_of(path: &str) -> String {
        std::fs::read_to_string(format!(
            "{}/src/{}",
            env!("CARGO_MANIFEST_DIR"),
            path
        ))
        .expect("wired source file must exist")
    }

    /// The purge call must sit before the path's first teardown call —
    /// after the preflight (an aborted load keeps the session, cinematic
    /// state included) but before `drain_streaming_state` /
    /// `unload_current_interior` compute their retention sets.
    fn assert_purge_precedes_teardown(src: &str, label: &str) {
        let purge = src
            .find("purge_cinematic_retention_state(world, ctx)")
            .unwrap_or_else(|| {
                panic!("{label}: purge_cinematic_retention_state call missing — \
                        a session replacement that skips the purge retains a \
                        live convoy as ghosts and re-pins the player to one (#5056)")
            });
        let drain = src.find("drain_streaming_state(world");
        let unload = src.find("unload_current_interior(world");
        let first_teardown = drain
            .into_iter()
            .chain(unload)
            .min()
            .expect("the path must have a teardown call to precede");
        assert!(
            purge < first_teardown,
            "{label}: the purge must run BEFORE the first teardown call — \
             after it, the retention set is already computed and the convoy \
             is retained (#5056)"
        );
    }

    /// Slice `src` from `start_marker` to `end_marker` (both exclusive of
    /// the match), keeping the window to the named function so a purge
    /// wired into some *other* function can't satisfy this scan.
    fn fn_window<'a>(src: &'a str, start_marker: &str, end_marker: &str, label: &str) -> &'a str {
        let start = src
            .find(start_marker)
            .unwrap_or_else(|| panic!("{label} must still exist"));
        let end = src[start..]
            .find(end_marker)
            .map(|rel| start + rel)
            .unwrap_or(src.len());
        &src[start..end]
    }

    #[test]
    fn save_load_interior_reload_purges_before_teardown() {
        // #5585 — the reload fns moved from `save_io.rs` to
        // `save_io/live_load.rs`; the fn window keeps its shape.
        let src = source_of("save_io/live_load.rs");
        let body = fn_window(
            &src,
            "fn reload_interior_session(",
            "\nfn reload_exterior_session(",
            "reload_interior_session",
        );
        assert_purge_precedes_teardown(body, "reload_interior_session");
    }

    #[test]
    fn save_load_exterior_reload_purges_before_teardown() {
        // #5585 — the reload fns moved from `save_io.rs` to
        // `save_io/live_load.rs`; the fn window keeps its shape.
        let src = source_of("save_io/live_load.rs");
        let body = fn_window(
            &src,
            "fn reload_exterior_session(",
            "\npub fn execute_pending_save_loads(",
            "reload_exterior_session",
        );
        assert_purge_precedes_teardown(body, "reload_exterior_session");
    }

    #[test]
    fn debug_loads_purge_before_teardown() {
        let src = source_of("debug_load.rs");
        for (label, end_marker) in [
            ("exec_load_interior", "\nfn exec_load_exterior("),
            ("exec_load_exterior", "\nfn exec_debug_command"),
        ] {
            let body = fn_window(&src, &format!("fn {label}("), end_marker, label);
            assert_purge_precedes_teardown(body, label);
        }
    }

    /// The negative half: `app_step.rs` (door walks, radius streaming —
    /// every ordinary cell transition) must not purge anywhere — a convoy
    /// crossing cells mid-cinematic is retained by design, and #3817's
    /// termination question stays open. Scanned whole-file: a purge wired
    /// into a transition is a regression no matter which function hosts it.
    #[test]
    fn ordinary_cell_transitions_do_not_purge() {
        let src = source_of("app_step.rs");
        assert!(
            !src.contains("purge_cinematic_retention_state"),
            "ordinary cell transitions must not purge cinematic state — \
             cross-boundary retention is by design (#3254); only session \
             replacements (save/debug load) may purge (#5056)"
        );
    }
}

#[cfg(test)]
mod victim_drain_tests {
    use super::*;
    use crate::components::CellRootIndex;
    use byroredux_core::ecs::World;

    /// #3379 belt-and-braces — the reclaim path must not depend on every
    /// stamp producer keeping its ranges disjoint.
    ///
    /// `stamp_cell_root_range`'s index half is a bare
    /// `entry.extend(first..last)`, so a producer that re-stamps a range
    /// it already covered pushes the same entity twice. Two of the five
    /// victim consumers count occurrences instead of membership
    /// (`drop_meshes` / `drop_textures`, one refcount decrement per
    /// pushed handle), so a duplicate there is a GPU-lifetime bug, not
    /// wasted work. Deduping in the drain contains the whole class.
    #[test]
    fn drain_returns_each_victim_once() {
        let mut world = World::new();
        world.insert_resource(CellRootIndex::new());
        let root = world.spawn();
        let a = world.spawn();
        let b = world.spawn();
        {
            let mut idx = world.resource_mut::<CellRootIndex>();
            // The shape a three-slice re-stamping producer leaves behind.
            idx.map.insert(root, vec![a, b, a, b, a]);
        }

        let victims = drain_cell_victims(&mut world, root);

        assert_eq!(victims, vec![a, b], "victims must be a set, not a bag");
        assert!(
            !world.resource::<CellRootIndex>().map.contains_key(&root),
            "the drain must take the entry, not copy it",
        );
    }

    /// #5483 — the player-protection set the unload batch refuses to
    /// despawn must cover the three process-lifetime pointers: the
    /// `PlayerEntity` actor, the `ActiveCamera`, and the whole
    /// `PlayerBodyRootEntity` subtree (nested children included), and it
    /// must be empty in a world that registers none of them (the common
    /// fixture shape, so the guard is free).
    #[test]
    fn player_owned_entities_covers_the_rig_and_its_subtree() {
        use byroredux_core::ecs::components::{ActiveCamera, Children};
        use crate::components::PlayerEntity;
        use crate::player_body::PlayerBodyRootEntity;

        let bare = World::new();
        assert!(
            player_owned_entities(&bare).is_empty(),
            "no player resources registered — the guard must cost nothing",
        );

        let mut world = World::new();
        let player = world.spawn();
        let camera = world.spawn();
        let body_root = world.spawn();
        let body_part = world.spawn();
        let body_leaf = world.spawn();
        world.insert(body_root, Children(vec![body_part]));
        world.insert(body_part, Children(vec![body_leaf]));
        world.insert_resource(PlayerEntity(Some(player)));
        world.insert_resource(ActiveCamera(camera));
        world.insert_resource(PlayerBodyRootEntity(Some(body_root)));

        let protected = player_owned_entities(&world);
        for expected in [player, camera, body_root, body_part, body_leaf] {
            assert!(protected.contains(&expected), "{expected} must be protected");
        }
    }

    /// An unregistered resource or an untracked cell yields an empty set
    /// — `unload_cell` stays idempotent, which is what test fixtures
    /// with reduced setups depend on.
    #[test]
    fn drain_is_empty_for_an_untracked_cell() {
        let mut world = World::new();
        let root = world.spawn();
        assert!(drain_cell_victims(&mut world, root).is_empty());

        world.insert_resource(CellRootIndex::new());
        assert!(drain_cell_victims(&mut world, root).is_empty());
    }
}

#[cfg(test)]
mod detach_tests {
    use super::*;

    /// #5310 — a partial-subtree release (the #5028 gear path: the player
    /// body root survives, the released gear root was its child) must not
    /// leave the despawned root's id in the surviving parent's `Children`.
    /// `despawn_batch` never edits another entity's `Children`, so the
    /// detach step is what prunes it.
    #[test]
    fn partial_subtree_release_detaches_victims_from_surviving_parents() {
        let mut world = World::new();
        world.register::<Children>();
        world.register::<Parent>();
        let body = world.spawn();
        let gear_root = world.spawn();
        world.insert(body, Children(vec![gear_root]));
        world.insert(gear_root, Parent(body));

        detach_victims_from_surviving_parents(&mut world, &[gear_root]);

        let cq = world.query::<Children>().unwrap();
        assert!(
            !cq.get(body).unwrap().0.contains(&gear_root),
            "the surviving parent's Children must not keep the released root"
        );
    }

    /// Whole-chain teardown (cell unload): a victim whose parent also dies
    /// in the same sweep is skipped — `despawn_batch` clears both sides.
    #[test]
    fn whole_chain_release_skips_victims_whose_parent_also_dies() {
        let mut world = World::new();
        world.register::<Children>();
        world.register::<Parent>();
        let body = world.spawn();
        let gear = world.spawn();
        world.insert(body, Children(vec![gear]));
        world.insert(gear, Parent(body));

        // Only the detach step runs here (no despawn) — it must not edit
        // a parent that is itself a victim.
        detach_victims_from_surviving_parents(&mut world, &[body, gear]);

        let cq = world.query::<Children>().unwrap();
        assert!(
            cq.get(body).unwrap().0.contains(&gear),
            "a same-sweep parent is left untouched; the despawn clears it"
        );
    }

    /// A world that never parented anything (no `Children` storage at
    /// all) must detach no-op, not panic on a missing storage.
    #[test]
    fn detach_is_safe_in_a_world_without_children_storage() {
        let mut world = World::new();
        let victim = world.spawn();
        detach_victims_from_surviving_parents(&mut world, &[victim]);
        // Survival is the assertion.
    }
}
