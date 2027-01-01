//! Live-load drain: reload the saved session, restore resources,
//! overlay deltas (#5585, split from `save_io.rs`).
//!
//! [`execute_pending_save_loads`] runs between frames with
//! `&mut World + &mut VulkanContext` and is the whole load side of the
//! M45.1 contract. Its helpers preserve the order of teardown, restore,
//! and reconciliation.

use super::*;

/// Registered resource names safe to restore from a snapshot **before**
/// the cell/exterior reload that follows in [`execute_pending_save_loads`],
/// as opposed to only after it (the normal, safe default).
///
/// A resource belongs here only if some spawn-time code path consults it
/// while the reload is actively building the new cell/exterior — today
/// that's `ReferenceEnableState` (`cell_loader::spawn::placement_is_disabled`,
/// #3789/#3278) and `ReferenceLockState`
/// (`cell_loader::spawn::scripted_lock_override`, #4136) — both are
/// FormID-keyed ledgers the spawn path reads while the reload is
/// actively building the new cell, so a post-reload restore would
/// arrive after the placements they govern were already stamped. So does
/// `ActorRelocations` (XCT-LOC-002, #6852): `cell_loader::relocated::skipped_at_home`
/// leaves a relocated or journeying actor out of its home cell as the reload
/// builds it, so the ledger must already be the save's — the live one would
/// hide an actor the save keeps at home, or spawn one the save moved away. Its
/// teardown writer, `depart_unwatched`, is held off for the reload by
/// `reference_state::without_parked_state`. The same holds
/// for `ScriptedFactionChanges` (#5919): `stamp_quest_reference` replays it onto
/// each NPC as the reload re-spawns the cell, and nothing re-applies it to
/// actors already stamped (`FactionRanks` is re-derived, not saved), so a ledger
/// installed afterwards would leave every resident NPC on its record factions.
/// Everything else — most importantly `ItemInstancePool` —
/// must wait for the post-reload wholesale [`byroredux_save::restore_resources`]
/// call, because the reload's own teardown (`unload_cell` →
/// `release_victim_item_instances`) still needs the **live** value of
/// those resources to do its job. Restoring one of them here swaps in the
/// saved value first, so the teardown mutates the save being loaded
/// instead of the live session — see #4135, which is exactly this
/// mistake for `ItemInstancePool`, and is the reason this is an explicit
/// allowlist (mirroring [`MUTABLE_DELTA_COLUMNS`]'s pattern) rather than
/// "everything except a denylist".
pub(super) const PRE_RELOAD_RESOURCES: &[&str] = &[
    "ReferenceEnableState",
    "ReferenceLockState",
    "ReferenceScriptState",
    "ScriptedFactionChanges",
    // #6237 — `cell_loader::spawn::scripted_motion_type` reads it as each
    // collider is built.
    "ReferenceMotionTypeState",
    // XCT-LOC-002 — `cell_loader::relocated::skipped_at_home` reads it as each
    // home-cell reference is placed.
    "ActorRelocations",
    // #7811 — `cell_loader::leveled_actor::actor_base` reads it as each leveled
    // reference is placed.
    "LeveledActorPicks",
];

/// The live values of the [`PRE_RELOAD_RESOURCES`] ledgers, taken before the
/// pre-reload restore overwrites them with the save's (#6081).
///
/// The two `reload_*_session` helpers abort on a failed non-destructive
/// preflight (ESM moved, cell renamed, mod set changed) with "keeping the
/// current session"; by then the restore had already installed the *other
/// timeline's* ledgers, and the live session's own `Disable()` / lock /
/// once-only / faction entries were gone for good, governing the next cell
/// respawn and persisted by the next quicksave. An aborted load reinstates
/// these instead. One field per `PRE_RELOAD_RESOURCES` entry (a source
/// guard in `live_reload_tests.rs` keeps the two in step).
pub(super) struct LiveReloadLedgers {
    enable: Option<byroredux_scripting::ReferenceEnableState>,
    lock: Option<byroredux_scripting::ReferenceLockState>,
    script: Option<byroredux_scripting::ReferenceScriptState>,
    factions: Option<byroredux_scripting::ScriptedFactionChanges>,
    motion: Option<byroredux_scripting::ReferenceMotionTypeState>,
    relocations: Option<byroredux_scripting::ActorRelocations>,
    leveled: Option<crate::cell_loader::leveled_actor::LeveledActorPicks>,
}

impl LiveReloadLedgers {
    pub(super) fn capture(world: &World) -> Self {
        fn live<R: byroredux_core::ecs::Resource + Clone>(world: &World) -> Option<R> {
            world.try_resource::<R>().map(|guard| (*guard).clone())
        }
        Self {
            enable: live(world),
            lock: live(world),
            script: live(world),
            factions: live(world),
            motion: live(world),
            relocations: live(world),
            leveled: live(world),
        }
    }

    /// Put the captured values back. A ledger that was absent from the live
    /// world is removed again rather than left holding the save's value.
    pub(super) fn reinstate(self, world: &mut World) {
        fn put<R: byroredux_core::ecs::Resource>(world: &mut World, value: Option<R>) {
            match value {
                Some(value) => {
                    world.insert_resource(value);
                }
                None => {
                    world.remove_resource::<R>();
                }
            }
        }
        put(world, self.enable);
        put(world, self.lock);
        put(world, self.script);
        put(world, self.factions);
        put(world, self.motion);
        put(world, self.relocations);
        put(world, self.leveled);
    }
}

/// LMC-SAV-001 — log what differs between the profile the save was made with and the one the session was running
/// BEFORE the load (`before`, captured ahead of the reload: the reload installs the save's own plugin list and rebuilds
/// `SessionProfile` from it, so the resource can no longer say what the player had, #7349), one WARN line each
/// (`save.info` prints the same against the running session). The player's HUD gets nothing: the lines are operator
/// text (fingerprints, plugin hashes), which #6825 keeps in the log, and the one line the HUD has for a load is
/// [`LOAD_FAILED`], which a load that went through must never show (#7347: the summary was once pushed through
/// [`notify_player`], so a successful load with a changed plugin told the player it failed). Returns how many lines it
/// logged; none without a pre-load record.
pub(super) fn report_profile_difference(
    before: Option<&crate::profile_fingerprint::ProfileRecord>,
    snapshot: &byroredux_save::Snapshot,
) -> usize {
    let Some(before) = before else { return 0 };
    let lines = crate::profile_fingerprint::profile_lines_against(before, snapshot);
    for line in &lines {
        log::warn!("save load: {line}");
    }
    lines.len()
}

/// A load failed. Every caller has already logged the diagnostic (`log::error!`, the cell or
/// worldspace, the error chain); the player sees one short line instead of it (#6825: the
/// diagnostics are operator text, not the HUD's). Neither game authors a load-failure notice
/// to draw instead, so the line is engine text, listed in the native-page string inventory.
fn notify_player(world: &World, diagnostic: impl Into<String>) {
    let _logged_by_the_caller = diagnostic.into();
    crate::notifications::push(world, LOAD_FAILED);
}

/// The player's line for a failed load (see [`notify_player`]).
pub(crate) const LOAD_FAILED: &str = "Load failed.";

/// What a `reload_*_session` helper reports back to
/// [`execute_pending_save_loads`]'s shared tail (delta restore/apply,
/// validation, pose restore) once the world is repopulated.
struct ReloadOutcome {
    /// Human-readable location, for the shared tail's log lines —
    /// `"cell 'FooInterior01'"` or `"worldspace 'tamriel' @ (3,-2)"`.
    location_label: String,
    /// What got (re)populated — `"42 entities"` for an interior cell,
    /// `"9 cells streaming"` for an exterior worldspace. Deliberately not a
    /// single `entity_count: usize`: exterior streaming doesn't track a
    /// per-cell entity count the way `load_cell_with_masters`'s
    /// `CellLoadResult` does, and counting live entities under every
    /// just-loaded `CellRoot` post-hoc for a log line isn't worth the
    /// query — "N cells" is the honest number this path actually has.
    count_label: String,
}

/// Reload the saved interior cell (SAVE-D6-02 preflight → teardown →
/// `load_cell_with_masters`). Returns `None` (having already logged why)
/// on any failure — the caller's job is just to bail without running the
/// shared restore/apply tail.
fn reload_interior_session(
    world: &mut World,
    ctx: &mut byroredux_renderer::VulkanContext,
    streaming: &mut Option<crate::streaming::WorldStreamingState>,
    args: &[String],
    cell_ctx: &crate::cell_loader::CurrentCellContext,
) -> Option<ReloadOutcome> {
    // SAVE-D6-02 — pre-flight the reload BEFORE the destructive teardown.
    // `unload_current_interior` + `drain_streaming_state` are irreversible;
    // if the reload then fails (missing/corrupt ESM, renamed/absent cell
    // editor id) the old `Err => return` left the engine in an empty world
    // with the player stranded in the void. Both of those failure modes
    // surface in `validate_cell_loadable` (parse + cell lookup, the same
    // non-destructive prefix `load_cell_with_masters` runs first), so we can
    // catch them here and KEEP the current cell instead. The on-disk save is
    // untouched either way; this just preserves the live session.
    if let Err(e) = crate::cell_loader::validate_cell_loadable(
        &cell_ctx.masters,
        &cell_ctx.esm_path,
        &cell_ctx.cell_editor_id,
    ) {
        let message = format!(
            "save load ABORTED — cannot reload cell '{}'; keeping the current cell (on-disk save intact): {e:#}",
            cell_ctx.cell_editor_id
        );
        log::error!("{message}");
        notify_player(world, message);
        return None;
    }

    // #5056 — the preflight passed, so this session is genuinely being
    // replaced: drop the live cinematic/tether rows BEFORE the teardown
    // so the convoy (cart, horse, riders) despawns with the cell instead
    // of being retained as ghosts that duplicate the reload's fresh
    // REFR/ACHR spawns and keep the player glued to a dead vehicle. Must
    // stay after the preflight: an aborted load keeps the live session,
    // cinematic state included.
    crate::cell_loader::purge_cinematic_retention_state(world, ctx);

    // Tear down whatever's loaded, then reload the saved cell fresh.
    if streaming.is_some() {
        crate::streaming_helpers::drain_streaming_state(world, ctx, streaming);
    }
    crate::cell_loader::unload_current_interior(world, ctx);

    let tex_provider = crate::asset_provider::build_texture_provider(args);
    let mut mat_provider = crate::asset_provider::build_material_provider(args);
    let result = crate::cell_loader::load_cell_with_masters(
        &cell_ctx.masters,
        &cell_ctx.esm_path,
        &cell_ctx.cell_editor_id,
        world,
        ctx,
        &tex_provider,
        Some(&mut mat_provider),
    );
    match result {
        Ok(r) => {
            // Always called (not gated on `Some`) so a cell with no
            // `XCLL`/resolvable `LTMP` still gets the engine-default
            // interior fallback rather than a stale carry-over from
            // whatever cell was loaded before the load-apply (FNV-D1-01).
            crate::cell_loader::apply_interior_cell_lighting(
                world,
                r.lighting.as_ref(),
                r.show_sky,
                r.image_space,
            );
            ctx.signal_temporal_discontinuity(
                crate::streaming_helpers::SVGF_TAA_STREAMING_RECOVERY_FRAMES,
            );
            world.insert_resource(crate::cell_loader::LoadedPluginSet {
                masters: cell_ctx.masters.clone(),
                esm_path: cell_ctx.esm_path.clone(),
            });
            Some(ReloadOutcome {
                location_label: format!("cell '{}'", cell_ctx.cell_editor_id),
                count_label: format!("{} entities", r.entity_count),
            })
        }
        Err(e) => {
            let message = format!(
                "save load: failed to reload cell '{}': {e:#}",
                cell_ctx.cell_editor_id
            );
            log::error!("{message}");
            notify_player(world, message);
            None
        }
    }
}

/// Reload the saved exterior worldspace/grid (EX-09/17 item 4). Same
/// preflight-before-teardown posture as [`reload_interior_session`]:
/// `build_exterior_world_context` is the exterior equivalent of
/// `validate_cell_loadable` (it's the same ESM-parse-and-resolve work,
/// just with no separate validate-only variant), so it runs first and the
/// already-built context is threaded straight into
/// `scene::assemble_exterior_streaming` on success rather than paying a
/// second parse the way the interior path's separate validate+load calls
/// do.
///
/// In-flight-streaming-worker handling (the design decision the plan
/// flagged): whatever the current session has in flight is unconditionally
/// drained/cancelled, not waited-on or resumed — the same posture
/// `drain_streaming_state` already uses at every other exterior teardown
/// boundary (cell transitions, this same function's interior branch). A
/// discarded in-flight cell payload just means that cell isn't in `World`
/// yet; the fresh `WorldStreamingState` rebuilt below re-requests it from
/// scratch around the saved grid, so nothing is lost, only re-fetched.
/// Whether it's safe to run the saved-delta overlay (`build_form_id_remap`
/// and `apply_deltas` in [`execute_pending_save_loads`]) after a `FullRadius`
/// exterior bootstrap — #3499. `exterior_reload_bootstrap_mode()`'s whole
/// point is guaranteeing every saved cell is resident first, via
/// `bootstrap_waiting`'s `!pending.is_empty()` loop condition; but that
/// loop's one non-`pending`-driven exit (the streaming worker thread dying
/// mid-bootstrap) can return with cells still pending. Applying the overlay
/// in that state would silently drop every saved row belonging to a cell
/// that never arrived.
fn exterior_reload_overlay_is_safe(pending_after_bootstrap: usize) -> bool {
    pending_after_bootstrap == 0
}

fn reload_exterior_session(
    world: &mut World,
    ctx: &mut byroredux_renderer::VulkanContext,
    streaming: &mut Option<crate::streaming::WorldStreamingState>,
    args: &[String],
    ext_ctx: &crate::cell_loader::CurrentExteriorContext,
) -> Option<ReloadOutcome> {
    let wctx = match crate::cell_loader::build_exterior_world_context(
        &ext_ctx.masters,
        &ext_ctx.esm_path,
        ext_ctx.grid.0,
        ext_ctx.grid.1,
        ext_ctx.radius_load,
        Some(&ext_ctx.worldspace_key),
        world.try_resource::<byroredux_scripting::Globals>().as_deref(),
    ) {
        Ok(wctx) => wctx,
        Err(e) => {
            let message = format!(
                "save load ABORTED — cannot rebuild worldspace '{}'; keeping the current session (on-disk save intact): {e:#}",
                ext_ctx.worldspace_key
            );
            log::error!("{message}");
            notify_player(world, message);
            return None;
        }
    };

    // EX-14/15 item C2 (#2369) — deliberately NOT wired in here, despite
    // `docs/engine/stream-boundary-state-continuity.md` §6 naming this
    // reload path as one of three candidate sites. Skipping the
    // persistent-CELL rebuild would mean skipping its ONLY restore path
    // too: a save load's correctness model is "always rebuild fresh from
    // ESM, then restore" — the full per-component registry round-trip for
    // most components, plus `MUTABLE_DELTA_COLUMNS`'s targeted overlay
    // (`Transform`, `WanderState`, `TravelState`, `Traveled`, etc., all
    // FormID-keyed) for the rest. A preserved LIVE root would never pass
    // through either restore step, so its entities would silently keep
    // whatever state the CURRENT session left them in instead of the
    // state actually recorded in the save file being loaded — a real
    // save-fidelity regression, not an optimization, the first time this
    // session's persistent-cell state has drifted from the loaded save's
    // (any save older than "the same instant", i.e. every real load).
    // Item C2's identity-skip is scoped to the genuine still-in-session,
    // still-live worldspace crossing (`step_cell_transition`'s Exterior
    // arm) where there is no save file whose recorded state must win.

    // #5056 — same pre-teardown purge as the interior reload above, after
    // this path's own preflight (`build_exterior_world_context`) passed.
    crate::cell_loader::purge_cinematic_retention_state(world, ctx);

    // Tear down whatever's loaded, then rebuild the saved worldspace fresh.
    if streaming.is_some() {
        crate::streaming_helpers::drain_streaming_state(world, ctx, streaming);
    }
    crate::cell_loader::unload_current_interior(world, ctx);

    let tex_provider = crate::asset_provider::build_texture_provider(args);
    let mat_provider = crate::asset_provider::build_material_provider(args);
    let (state, _cam_center) = crate::scene::assemble_exterior_streaming(
        world,
        ctx,
        wctx,
        tex_provider,
        mat_provider,
        ext_ctx.grid,
        ext_ctx.radius_load,
        exterior_reload_bootstrap_mode(),
        // See the comment above `wctx`'s teardown for why item C2's
        // identity-skip is deliberately not used on the save-load path.
        None,
    );
    let location_label = format!(
        "worldspace '{}' @ ({},{})",
        ext_ctx.worldspace_key, ext_ctx.grid.0, ext_ctx.grid.1
    );
    let count_label = format!(
        "{} cells streaming ({} pending)",
        state.loaded.len(),
        state.pending.len()
    );
    world.insert_resource(crate::cell_loader::LoadedPluginSet {
        masters: ext_ctx.masters.clone(),
        esm_path: ext_ctx.esm_path.clone(),
    });
    // Re-stamp the identity mirror — `assemble_exterior_streaming` doesn't
    // (only `begin_exterior_streaming` does, and this path can't reuse that
    // without paying the second ESM parse it exists to avoid), and
    // `drain_streaming_state` above just cleared the stale one.
    world.insert_resource(crate::cell_loader::CurrentExteriorContext {
        worldspace_key: ext_ctx.worldspace_key.clone(),
        esm_path: ext_ctx.esm_path.clone(),
        masters: ext_ctx.masters.clone(),
        grid: ext_ctx.grid,
        radius_load: state.radius_load,
        radius_unload: state.radius_unload,
    });
    // #3499 — `exterior_reload_bootstrap_mode()` is `FullRadius` specifically
    // so this function's caller can safely run `build_form_id_remap` +
    // `apply_deltas` against a fully-resident world: `bootstrap_waiting`
    // loops until `state.pending` drains. But `stream_initial_radius`'s wait
    // loop has one exit that isn't `pending`-driven — the streaming worker
    // thread disconnecting mid-bootstrap — and on that path `pending` is
    // still non-empty here. Applying the delta overlay anyway would
    // silently drop every saved row belonging to a cell that never
    // arrived: the exact #3280 mechanism, on a narrower trigger. The fresh
    // ESM-only world is committed either way (nothing left to roll back —
    // the old session was already drained above), so abort only the
    // overlay: return `None` so the caller's `let Some(ReloadOutcome {..})
    // = outcome else { return; }` skips `build_form_id_remap`/`apply_deltas`
    // and everything after, the same posture `validate_snapshot_types` /
    // `validate_cell_loadable` already take for their own failure modes.
    let pending_after_bootstrap = state.pending.len();
    *streaming = Some(state);
    ctx.signal_temporal_discontinuity(crate::streaming_helpers::SVGF_TAA_STREAMING_RECOVERY_FRAMES);
    if !exterior_reload_overlay_is_safe(pending_after_bootstrap) {
        let message = format!(
            "save load: worldspace '{}' reloaded from ESM, but the streaming worker \
             disconnected mid-bootstrap with {pending_after_bootstrap} cell(s) still pending — \
             skipping the saved-delta overlay rather than silently dropping rows for cells that \
             never arrived. The session is now on fresh ESM state for this worldspace with NO \
             save-state overlay applied; reload the save again once the streaming worker issue \
             is resolved.",
            ext_ctx.worldspace_key
        );
        log::error!("{message}");
        notify_player(world, message);
        return None;
    }
    Some(ReloadOutcome {
        location_label,
        count_label,
    })
}

/// Live-load delta application is synchronous and runs immediately after the
/// exterior reload returns. The full radius must therefore be resident before
/// `build_form_id_remap` scans the world; foreground-first would permanently
/// drop saved rows belonging to still-pending peripheral cells (#3280).
pub(super) fn exterior_reload_bootstrap_mode() -> crate::scene::ExteriorBootstrapMode {
    crate::scene::ExteriorBootstrapMode::FullRadius
}

/// #5034 / #5255 — drop the player's mid-life gear handoff scratch
/// (both the equip-import queue #5034 and the release queue #5028)
/// before a reload's reconcile reads the restored slots.
///
/// Neither component is saved (runtime scratch), but both survive the
/// world replacement on the process-lifetime player body. Left alone:
/// a stale import would attach the pre-load session's gear after the
/// slots it responded to are gone, and — because the gear loader's
/// drain runs *after* `step_save_loads` in the frame — a release queued
/// before the load would despawn a gear root `reconcile_worn_gear` just
/// revealed for the loaded slots, with nothing re-importing it. The
/// restored `Inventory`/`EquipmentSlots` are the authority; the next
/// genuine equip/leaves transfer re-queues whichever half applies.
pub(super) fn clear_player_gear_handoff_scratch(
    world: &mut World,
    player: byroredux_core::ecs::EntityId,
) {
    world.remove::<crate::npc_spawn::PendingGearImport>(player);
    world.remove::<crate::npc_spawn::PendingGearRelease>(player);
}

/// #5435 — forget the outgoing session's CLOC location. The cursor is
/// session-local and unsaved; left alone across an in-process load it made
/// the loaded game's first CLOC carry the PRE-load session's LCTN as `L1`
/// (a different cell), or fire nothing at all (same cell), while a
/// fresh-process load fired with `L1 = None`. Resetting it makes every load
/// behave like a fresh boot: the first post-load frame raises one CLOC
/// whose `L1` is empty and `L2` is the loaded location — arriving in a
/// location by loading is a location change, and the loaded game was never
/// anywhere before it.
pub(super) fn reset_story_location_cursor(world: &World) {
    if let Some(mut cursor) =
        world.try_resource_mut::<byroredux_scripting::StoryLocationCursor>()
    {
        *cursor = byroredux_scripting::StoryLocationCursor::default();
    }
}

/// #5435 — discard Story Manager markers still pending from the outgoing
/// session. `StoryEvent` is a Pattern-B marker drained by the Update-stage
/// dispatcher, but Late-stage producers (`AHEL` from the dialogue selection,
/// drowning `KILL` from `water_damage_system`) stamp it after that drain, so
/// one can straddle the frame boundary this drain runs on. It carries
/// session-local `EntityId`s that the reload has just invalidated (and may
/// have reused for unrelated entities); dispatching it would fire a story
/// event about the previous session's actors in the loaded one.
pub(super) fn discard_pending_story_events(world: &World) {
    let Some(mut events) = world.query_mut::<byroredux_scripting::story_manager::StoryEvent>()
    else {
        return;
    };
    let stale: Vec<_> = events.iter().map(|(entity, _)| entity).collect();
    for entity in stale {
        events.remove(entity);
    }
}

/// #6239 — discard the value-keyed requests the outgoing session's scripts
/// queued. They hold FormIDs, amounts and names rather than entities, so
/// nothing stops them resolving in the loaded world, and the drain runs
/// between their producer and consumer more than once: a fragment's player
/// `MoveTo` (`PlayerMoveRequest`) is taken by `step_cell_transition` after
/// this drain in the same `about_to_wait`, and XP / skill grants raised by
/// the Late fragment runners registered after `scripted_experience_system` /
/// `scripted_skill_system` wait a frame. Applied in the loaded game they
/// would move the player off the restored pose or grant unearned progress,
/// and the next save would keep it. The rest are the same shape: sleep hours,
/// music, script messages and the message boxes they opened, then (#6574) the crafting session and
/// bench request and the dropped items still waiting to raise `REMP`.
pub(super) fn discard_outgoing_session_requests(world: &World) {
    // #7229 — projectiles in flight name the outgoing session's shooter and its physics world's bodies; left alone they
    // flew on through the loaded world and landed damage, skill uses and spell effects there. A queued trap hit (a
    // Late request waits a frame) names the outgoing session's entities too.
    reset_resource::<crate::systems::projectiles::ActiveProjectiles>(world);
    reset_resource::<byroredux_scripting::PendingTrapHits>(world);
    // #7230 — process-lifetime session state whose NOT_SAVED reason promises a load restarts it. `LevelNotices` holds
    // the outgoing session's announced level count (left alone, a save with more pending levels announced "rest and
    // meditate" again on the first frame); `CastState` holds a stale impact target id; the bow draw, the cast interval,
    // the stance timers and the mine scan cadence carried over too. The Once Per Day blocks are cleared before the
    // reload instead (`reload_with_fresh_day_blocks`, #7252): the reload's own spawns note theirs.
    reset_resource::<crate::skill_use_emit::LevelNotices>(world);
    reset_resource::<byroredux_scripting::player_cast::CastState>(world);
    // LMC-UI-002 slice 5 — F4SE keeps external-event registrations per session; the loaded save's scripts
    // register again (FO4 MCM's wiki does it in OnPlayerLoadGame).
    reset_resource::<byroredux_scripting::fragment::ExternalEventRegistrations>(world);
    // LMC-SCR-004 — mod events sent in the outgoing session are not delivered into the loaded one.
    reset_resource::<byroredux_scripting::fragment::VmModEventInbox>(world);
    reset_resource::<crate::bow::BowState>(world);
    reset_resource::<crate::skill_use_emit::StanceTimers>(world);
    reset_resource::<crate::systems::mines::MineClock>(world);
    // #7253 — the M43 ambient schedulers and the ObScript quest cadence promise a load re-arms them as a fresh boot
    // does; only boot ever built them, so an in-process load carried the outgoing session's timers, pair cooldowns
    // and found bodies (keyed by its actors) over. Their systems fill them, never the reload's spawns, so resetting
    // after the reload erases nothing the loaded session made.
    reset_resource::<crate::systems::random_conversation::RandomConversationState>(world);
    reset_resource::<crate::systems::dead_body::DeadBodyState>(world);
    reset_resource::<crate::systems::attraction::AttractionState>(world);
    reset_resource::<byroredux_scripting::jail::JailEscapeWatch>(world);
    reset_resource::<byroredux_scripting::obscript_quests::ObScriptQuestTimers>(world);
    if let Some(mut request) = world.try_resource_mut::<byroredux_scripting::PlayerMoveRequest>() {
        request.0 = None;
    }
    if let Some(mut grants) = world.try_resource_mut::<byroredux_scripting::story_manager::PendingPlayerXp>() {
        grants.0.clear();
    }
    if let Some(mut advances) = world.try_resource_mut::<byroredux_scripting::PendingSkillAdvances>() {
        advances.0.clear();
    }
    if let Some(mut sleep) = world.try_resource_mut::<byroredux_scripting::obscript_more::PendingSleep>() {
        sleep.0 = 0.0;
    }
    if let Some(mut sleep) = world.try_resource_mut::<byroredux_scripting::oblivion_skill_use::SleepCompletions>() {
        sleep.0.clear();
    }
    if let Some(mut rest) = world.try_resource_mut::<crate::oblivion_rest::RestSession>() {
        *rest = crate::oblivion_rest::RestSession::Closed;
    }
    if let Some(mut music) = world.try_resource_mut::<byroredux_scripting::obscript_more::PendingMusic>() {
        music.0.clear();
    }
    if let Some(mut music) = world.try_resource_mut::<byroredux_scripting::music_requests::PendingMusicTypes>() {
        music.0.clear();
    }
    if let Some(mut messages) = world.try_resource_mut::<byroredux_scripting::PendingScriptMessages>() {
        messages.0.clear();
    }
    if let Some(mut boxes) = world.try_resource_mut::<crate::notifications::MessageBoxQueue>() {
        boxes.0.clear();
    }
    // M48 #6667 — a loaded Papyrus run waiting on `Message.Show()` resumes with its default.
    if let Some(mut answers) = world.try_resource_mut::<byroredux_scripting::messages::PapyrusMessageAnswers>() {
        answers.forget_boxes();
    }
    // PERK-HOOK-007 — the activation the discarded activate-choice box held names the outgoing world's target.
    if let Some(mut pending) = world.try_resource_mut::<crate::perk_activate::PendingActivateChoice>() {
        *pending = crate::perk_activate::PendingActivateChoice::default();
    }
    // #6574 — M43 transients of the same shape. `ActiveCrafting`: a crafting session names the outgoing world's bench entity
    // (ids are not reclaimed, so the page would stay open on a bench that no longer exists and list nothing),
    // and a bench activated this tick is still queued behind the drain. A pending dropped item holds a
    // created-reference FormID from the abandoned timeline, which the restored allocator can hand out again.
    if let Some(mut hits) = world.try_resource_mut::<crate::systems::mines::PendingMineHits>() {
        hits.clear();
    }
    // #6508 — VATS targeting mode. `VatsState` is entity-keyed (targets and queue name the
    // outgoing session's despawned actors) and, in `TargetSelect`, publishes `world_time_scale() == 0`,
    // so an F9 taken inside VATS would bring the loaded world up frozen with a stale target list (and
    // `vats.confirm` would charge the loaded player's AP and raise `HitEvent`s on dead ids). A cold-start
    // load cannot be in VATS; leaving it here makes the in-process load match (#5435). `exit_all` keeps
    // `roll_state`, so the replayable die sequence is unaffected.
    crate::systems::vats::end_vats_for_world_change(world);
    crate::crafting::end_crafting(world);
    if let Some(mut request) = world.try_resource_mut::<crate::crafting::CraftingRequest>() {
        request.0 = None;
    }
    if let Some(mut dropped) = world.try_resource_mut::<crate::inventory::PendingDroppedItems>() {
        dropped.0.clear();
    }
    // SAVE-6 — M65 detection transients of the same shape. Their producers run after the detection tick, which
    // takes them next frame, so an F9 in between would apply the outgoing session's hearing events and
    // attack noise to the loaded world's first tick.
    if let Some(mut events) = world.try_resource_mut::<byroredux_scripting::PendingDetectionEvents>() {
        events.0.clear();
    }
    if let Some(mut noise) = world.try_resource_mut::<crate::detection::PlayerActionNoise>() {
        *noise = Default::default();
    }
    // #6927 — XCT transients of the same shape. A relocation (a Travel hop, a door pass) or a scripted
    // move raised earlier this frame names an actor by FormID in the outgoing timeline; the relocation
    // step drains them after this load, in the same frame, and would move or evict that actor in the
    // loaded game. The Unroutable reasons describe the outgoing session's routes.
    if let Some(mut relocations) = world.try_resource_mut::<byroredux_scripting::PendingRelocations>() {
        relocations.0.clear();
    }
    if let Some(mut moves) = world.try_resource_mut::<byroredux_scripting::PendingActorMoves>() {
        moves.0.clear();
    }
    if let Some(mut reports) = world.try_resource_mut::<crate::cell_loader::relocated::TravelReports>() {
        reports.0.clear();
    }
    // SAVE-3 — two more queues with a Late producer and a consumer after this drain: a story event a
    // fragment or INFO result raised (its dispatcher already ran in Update; R1 can be the surviving
    // player) and a script's weapon equip (`drain_script_weapon_equips` runs after the load in the
    // same tick, on the surviving player). Fired in the loaded game, they start quests or toggle gear
    // the loaded save never asked for.
    if let Some(mut events) = world.try_resource_mut::<byroredux_scripting::story_manager::PendingScriptStoryEvents>() {
        events.0.clear();
    }
    if let Some(mut equips) = world.try_resource_mut::<byroredux_scripting::PendingNonArmorEquips>() {
        equips.0.clear();
    }
    // SCR-2026-11-15-02 — the lines the outgoing session's scripts made actors say carry INFO result
    // scripts now (e8fdab51a): a line still in flight runs its End script (a `SetStage`, the next
    // `SayTo`) when it finishes, which would land in the loaded game on a surviving speaker. Its voice
    // and conversation requests go with it. The loaded save's own lines (#6944) are overlaid after
    // this by the `SpeakingLine` delta column.
    if let Some(mut lines) = world.try_resource_mut::<byroredux_scripting::obscript_speech::PendingScriptedLines>() {
        lines.pending.clear();
        lines.conversations.clear();
    }
    if let Some(mut speaking) = world.query_mut::<byroredux_scripting::obscript_speech::SpeakingLine>() {
        let speakers: Vec<_> = speaking.iter().map(|(speaker, _)| speaker).collect();
        for speaker in speakers {
            speaking.remove(speaker);
        }
    }
    // INC4-1 — the player survives a live load but the furniture they sat on is respawned under a new
    // entity, and `Seated` (an `EntityId`) is not a delta column: the outgoing seat would name a dead
    // or recycled entity. The loaded player stands; the seat is not restored from the save.
    if let Some(player) = crate::systems::PlayerEntity::get(world)
        && let Some(mut seats) = world.query_mut::<byroredux_core::ecs::components::Seated>() {
            seats.remove(player);
        }
}

/// Run the cell reload with the Once Per Day blocks cleared (#7252). They are keyed by the outgoing session's actors
/// and its clock, so a load restarts them (AIP-FLG-001), but the reload's own spawns note the blocks of the Once Per
/// Day packages they select (`apply_ai_package_behavior`), and a reset after it erased those, which a cold start
/// keeps. An aborted reload ("keeping the current session") gets the live blocks back.
pub(super) fn reload_with_fresh_day_blocks<T>(
    world: &mut World,
    reload: impl FnOnce(&mut World) -> Option<T>,
) -> Option<T> {
    use crate::npc_spawn::package_flags::PackageDayBlocks;
    let live = world.try_resource_mut::<PackageDayBlocks>().map(|mut blocks| std::mem::take(&mut *blocks));
    let outcome = reload(world);
    if outcome.is_none()
        && let Some(live) = live
        && let Some(mut blocks) = world.try_resource_mut::<PackageDayBlocks>()
    {
        *blocks = live;
    }
    outcome
}

/// Put a process-lifetime resource back to its default, if it is installed (the load drain's reset for session state that
/// holds no saved value).
fn reset_resource<R: byroredux_core::ecs::resource::Resource + Default>(world: &World) {
    if let Some(mut resource) = world.try_resource_mut::<R>() {
        *resource = R::default();
    }
}

// #8207 — a logical stub remains a valid identity for scripts and aliases, but its
// replacement body needs the saved package state. Use one body-only map for both
// parking and applying those columns. Transform still belongs on the stub too.
type EntityRemap = std::collections::HashMap<u32, u32>;

pub(super) fn package_body_remap(world: &World, remap: &EntityRemap) -> EntityRemap {
    remap.iter()
        .filter(|&(_, &entity)| !byroredux_scripting::is_logical_stub(world, entity))
        .map(|(&old, &entity)| (old, entity))
        .collect()
}

pub(super) fn apply_live_deltas(
    world: &mut World,
    registry: &SaveRegistry,
    snapshot: &Snapshot,
    remap: &EntityRemap,
    bodies: &EntityRemap,
) -> Result<usize, byroredux_save::SaveError> {
    let mut applied = 0;
    for column in MUTABLE_DELTA_COLUMNS {
        let targets = match *column {
            "TravelState" | "Traveled" | "Escorted" | "ForceGreetDirective" => bodies,
            _ => remap,
        };
        applied += byroredux_save::apply_deltas(world, registry, snapshot, targets, std::slice::from_ref(column))?;
    }
    Ok(applied)
}

/// Drain a queued live-load: reload the saved cell or exterior worldspace
/// via the existing loaders (full GPU/physics/camera setup), restore saved
/// resources, then overlay the form-id-keyed mutable component deltas.
///
/// Runs once per frame after `step_debug_loads`. No-op when nothing is
/// queued. Mirrors [`crate::debug_load::execute_pending_debug_loads`]'s
/// synchronous loader-in-drain shape.
pub fn execute_pending_save_loads(
    world: &mut World,
    ctx: &mut byroredux_renderer::VulkanContext,
    streaming: &mut Option<crate::streaming::WorldStreamingState>,
) {
    let (snapshot, loaded_slot) = {
        let Some(mut slot) = world.try_resource_mut::<PendingSaveLoadSlot>() else {
            return;
        };
        match slot.snapshot.take() {
            Some(snapshot) => (snapshot, slot.slot),
            None => return,
        }
    };

    let registry = build_save_registry();
    // INC4-2 — the identity the player's live body was assembled from, before the load replaces it.
    let identity_before = crate::player_body::player_identity(world);
    // #7349 — the profile the session was running, before the reload rebuilds it from the save's plugin list.
    let profile_before = world.try_resource::<crate::profile_fingerprint::SessionProfile>().map(|profile| profile.0.clone());

    if !preflight_snapshot(world, &registry, &snapshot) {
        return;
    }

    // Build asset providers from the boot CLI args (same BSAs the engine
    // is running with) — matches the cell-transition path. #2039 /
    // PERF-D7-02: this rebuild discards the same warm BGSM/BGEM/CSG
    // caches `step_cell_transition`'s identical rebuild does — see the
    // caching design note on `App::step_cell_transition` in
    // `app_step.rs` for the shape a shared cache should take.
    let args = crate::cli_args::effective_args();

    // #3789 — restore saved resources BEFORE the reload, not only after it.
    //
    // `ReferenceEnableState` is the FormID-keyed ledger a Papyrus `Disable()`
    // writes to, and since #3278 it has a *spawn-time* consumer:
    // `cell_loader::spawn::placement_is_disabled` consults it per placed
    // REFR, before any mesh, collider or light. The reload below therefore
    // takes every spawn decision against whatever ledger the live session
    // happens to hold, and the saved one used to arrive seventeen lines
    // later — too late to matter, because `apply_deltas` is additive-only by
    // contract and can neither spawn nor despawn.
    //
    // On the most common load in the game — start the engine, load a save —
    // the live ledger is `ReferenceEnableState::default()`, i.e. everything
    // enabled, so every reference the save recorded as disabled came back
    // solid and interactive. Nothing logged it: from the loader's point of
    // view it correctly honoured the ledger it was shown. The symmetric
    // same-session case is a reference disabled *after* the save spawning
    // content-less for the whole of that cell's residency.
    //
    // Restoring here is also the right place for the preflight ordering the
    // block above establishes: a resource-restore failure now aborts BEFORE
    // the irreversible cell/streaming teardown rather than after it, so a
    // bad snapshot can no longer leave a torn-down world behind.
    //
    // #4135 — this MUST be `restore_resources_subset(..., PRE_RELOAD_RESOURCES)`,
    // never the wholesale `restore_resources`. The reload below tears down
    // the current cell/exterior via `unload_cell`, which calls
    // `release_victim_item_instances` against whichever `ItemInstancePool`
    // is installed, to free the *live* session's item-instance slots. A
    // wholesale restore here installs the *saved* pool first, so that
    // release call frees slots in the save being loaded instead — and since
    // both pools are simple monotonically-growing arenas starting at slot
    // 1, a live id very often indexes a genuinely populated saved slot,
    // silently deleting that item's saved state (a named/modded/unique
    // item) moments before `apply_deltas` overlays the very `Inventory` row
    // that references it. Only resources some spawn-time code path
    // consults while the reload is building the new cell belong in
    // `PRE_RELOAD_RESOURCES` — see its own doc comment before adding one.
    //
    // The post-reload call below is kept (and stays the wholesale
    // `restore_resources`, including `ItemInstancePool`): by then
    // `unload_cell` has already run and released against the live pool, so
    // installing the saved one is safe, and it re-asserts every saved value
    // — including the ones just installed above — over anything the reload
    // itself rebuilt (`CurrentCellContext`, `PlayerPose`). `restore_resources`
    // is a straight per-resource overwrite from the snapshot, so restoring
    // `ReferenceEnableState` a second time here is idempotent.
    //
    // #6081 — the restore overwrites the live ledgers, and every abort after
    // it ("keeping the current session") would otherwise leave the other
    // timeline's values in the session the player keeps playing.
    let live_ledgers = LiveReloadLedgers::capture(world);
    // LMC-SAV-002/003 — the load reloads the session's own plugins, not the save's: a mod removed since the save is
    // not asked for (the save still loads), and one added since is loaded. Only the cell or worldspace comes from the
    // save. Saved FormIDs read back through the load order the reload installs (`stable_form_id`); the ledgers
    // restored before it already read through that one (#7950).
    let session_plugins = session_plugin_list(world);
    // LMC-SAV-002 — and a save made in a cell or worldspace the session's plugins lack still loads, somewhere else.
    let destination = load_destination(world, &snapshot, session_plugins.as_ref(), &args);
    let translator = translator_before_reload(world, &snapshot, session_plugins.as_ref());
    let mut translation = byroredux_core::stable_form_id::TranslationReport::default();
    let mut tally = |report: byroredux_core::stable_form_id::TranslationReport| translation.merge(report);
    let (pre_restored, report) = translated(translator.clone(), || {
        byroredux_save::restore_resources_subset(world, &registry, &snapshot, PRE_RELOAD_RESOURCES)
    });
    tally(report);
    if let Err(e) = pre_restored
    {
        live_ledgers.reinstate(world);
        let message = format!(
            "save load ABORTED — resource restore failed before cell reload; \
             keeping the current session: {e}"
        );
        log::error!("{message}");
        notify_player(world, message);
        return;
    }

    let outcome = reload_saved_destination(
        world, ctx, streaming, &args, &snapshot, &destination, session_plugins.as_ref(),
    );

    let Some(ReloadOutcome {
        location_label,
        count_label,
    }) = outcome
    else {
        // #6081 — the load was refused (preflight) or failed: hand the live
        // session its own ledgers back.
        live_ledgers.reinstate(world);
        return;
    };

    discard_replaced_session_state(world);

    // #7819 — a session with nothing loaded has no `LoadOrderIdentity` until the reload installs one, so the translator
    // taken before it is `None` and every saved FormID pair would read as absent: the inventory swept empty, the
    // perks, quest stages and reference ledgers dropped. The reload's load order is the one the saved FormIDs read
    // through from here on.
    let translator = translator_after_reload(world, translator);

    // The cell/session replacement invalidates every transient SDK entity
    // handle even when the restored population happens to reuse the same raw
    // EntityId. Rebind extension rows only through stable FormRef identity;
    // unavailable packages/forms stay retained verbatim for a later load/save.
    if let Err(error) = crate::extensions::restore_extension_state(world, &snapshot) {
        let message =
            format!("save load: extension-state restore failed after preflight: {error:#}");
        log::error!("{message}");
        notify_player(world, message);
        return;
    }

    // Re-assert saved resources over anything the reload rebuilt
    // (`CurrentCellContext`, `PlayerPose`), so inventory instance ids
    // resolve, then overlay the form-id-keyed mutable deltas. The
    // spawn-time consumers were served by the pre-reload restore above
    // (#3789); this second pass is the one that has always been here.
    // LMC-SAV-002..004 — saved FormIDs read back through the reloaded load order; what its plugins lack is counted.
    // #7817 — the restore below replaces the whole `ItemInstancePool`; the reload's spawns allocated theirs in the one it drops.
    let spawned_instances = capture_spawned_item_instances(world);
    let (restored, report) =
        translated(translator.clone(), || byroredux_save::restore_resources(world, &registry, &snapshot));
    tally(report);
    reassert_session_plugins(world, session_plugins.as_ref());
    // LMC-SAV-002 — and where the save's location is not in the session, the one the load reloaded stands.
    destination.reassert_location(world);
    if let Err(e) = restored {
        let message = format!("save load: resource restore failed: {e}");
        log::error!("{message}");
        notify_player(world, message);
        return;
    }
    // #7341 — the reload's spawns noted their Once Per Day blocks under the outgoing clock; the saved one is back.
    crate::npc_spawn::package_flags::restart_day_blocks_at_loaded_clock(world);
    seed_globals_the_save_lacks(world);
    // #4695 — the reload above ran inside `without_parked_state`, so every
    // spawn-time `restore` call bailed with the store absent, and the saved
    // store only exists again now. Re-run the per-placement restore across
    // the resident population so rows that apply to already-spawned
    // placements are consumed: the pickup tombstone of an item taken in
    // this very cell first among them, but the window equally covers
    // inventory/equipment/weapon/actor-values/dead rows. Rows whose
    // reference is not resident stay parked for the next eviction.
    let restored_rows = crate::cell_loader::reference_state::restore_resident(world)
        // #7857 — and the saved package progress of actors that were evicted when the save was taken.
        + crate::cell_loader::stream_snapshot::restore_resident_actor_snapshots(world);
    // #6133 — a dead row restored here is on an already-resident placement.
    crate::combat::release_held_dead_actor_reconciliations(world);
    if restored_rows > 0 {
        log::debug!(
            "save load: {restored_rows} parked reference row(s) applied to resident placements"
        );
    }
    // #4139 — purge continuations whose locals hold session-local
    // `EntityRef` handles. This column was registered on the claim that
    // "all nested identities are stable manifest strings"; `locals` can in
    // fact hold `ScriptValue::Entity(EntityRef)`, which the SDK itself
    // documents as scoped to a `world_generation`. The rebind that would
    // make such a handle safe lives behind
    // `ExtensionHost::restore_saved_state`, which is skipped entirely when
    // the saved `ExtensionStateSnapshot` is empty — so the generation
    // counter can stay untouched and a stale handle resolve to a
    // *different live entity* rather than fail. See
    // `drop_entity_bound_continuations` for the full mechanism.
    if let Some(mut queue) =
        world.try_resource_mut::<byroredux_scripting::PapyrusProviderContinuationQueue>()
    {
        let dropped = queue.drop_entity_bound_continuations();
        if dropped > 0 {
            log::warn!(
                "save load: dropped {dropped} papyrus provider continuation(s) bound to \
                 session-local entity handles (#4139)"
            );
        }
    }
    // #4815 — the reload picked every NPC's ambient package against the
    // outgoing session's clock; re-seat against the restored one BEFORE the
    // overlay below, so the saved procedure state lands on the saved winner
    // and the first Update tick does not clear it as a package change.
    // #6087 — `ScriptPackage` must be present when the re-seat runs: the
    // ambient selection honours a running script package over the schedule,
    // and re-seating without it stamped the scheduled winner W for an actor
    // the overlay then restored onto the script package — the next minute's
    // tick saw the "change", cleared the freshly overlaid TravelState /
    // Traveled markers and reported a spurious W→script fragment. The
    // column is replacing and idempotent, so the full overlay below reapplies
    // the same value harmlessly.
    let remap = byroredux_save::build_form_id_remap(world, &registry, &snapshot);
    let (pre_seated, report) = translated(translator.clone(), || {
        byroredux_save::apply_deltas(world, &registry, &snapshot, &remap, &["ScriptPackage"])
    });
    tally(report);
    match pre_seated {
        Ok(applied) if applied > 0 => {
            log::debug!("save load: pre-seated {applied} ScriptPackage(s) before the ambient re-seat")
        }
        Ok(_) => {}
        Err(error) => log::warn!("save load: ScriptPackage pre-seat failed: {error}"),
    }
    // #7694 — the re-seat picks each winner from the actor's candidates, and two inputs of that were
    // still the reload's: no quest-alias overlays existed (the reload spawned fresh actors and the refresh
    // had not run), so an alias-driven actor was seated on its base `PKID` package, the saved procedure
    // state overlaid on it, and the first Update swapped the alias package in and cleared that state as a
    // package change; and the player stood at the reload's default spawn, so a `GetDistance` condition
    // answered for the wrong pose. Seat the overlays and put the player at the saved pose first. The pose
    // is placed again after the body sync below, and the first Update's refresh redoes the alias
    // injections against the overlaid world.
    byroredux_scripting::seat_alias_package_overlays(world);
    restore_loaded_pose(world, &snapshot, &destination);
    crate::npc_spawn::ai_package::reseat_ambient_packages_after_restore(world);
    // #7350 — a block restarted above is kept only for the package its actor ended up running.
    crate::npc_spawn::package_flags::drop_day_blocks_of_packages_not_running(world);
    // #5054 — an exterior save holds resident cells out to the hysteresis
    // ring (`radius_load + 1`) while the reload streams only `radius_load`,
    // so the ring's rows cannot overlay. Park them as eviction would have,
    // so those placements return with their saved state when streamed in.
    let bodies = package_body_remap(world, &remap);
    let unresolved = byroredux_save::unresolved_form_id_pairs(&registry, &snapshot, &bodies);
    // LMC-SAV-002 — a saved reference of a plugin the save had and this load order lacks will never stream in: its
    // rows are dropped and reported, not parked for a respawn that cannot come.
    let removed_plugins = removed_plugins(world, &snapshot);
    let (unresolved, gone): (Vec<_>, Vec<_>) =
        unresolved.into_iter().partition(|(_, pair)| !removed_plugins.contains_key(&pair.plugin));
    let mut gone_references: std::collections::BTreeMap<byroredux_core::form_id::PluginId, usize> = Default::default();
    for (_, pair) in &gone {
        *gone_references.entry(pair.plugin).or_default() += 1;
    }
    // The parked rows decode the same columns the overlay does, so through the same load order.
    let (parked_rows, report) = translated(translator.clone(), || {
        // Only a missing identity also needs its ordinary reference state parked.
        let missing: Vec<_> = unresolved.iter().copied().filter(|(old, _)| !remap.contains_key(old)).collect();
        crate::cell_loader::reference_state::park_unresolved_snapshot_rows(world, &snapshot, &missing)
            // #7857 — the ring's package progress (travel, escort, a scripted greeting) for the respawn.
            + crate::cell_loader::stream_snapshot::park_unresolved_actor_progress(world, &snapshot, &unresolved)
    });
    tally(report);
    if parked_rows > 0 {
        log::info!(
            "save load: parked {parked_rows} saved row(s) of non-resident references \
             for their next respawn"
        );
    }
    let (overlaid, report) = translated(translator.clone(), || {
        apply_live_deltas(world, &registry, &snapshot, &remap, &bodies)
    });
    tally(report);
    log::debug!("save load: {} saved FormID(s) read through the load order", translation.translated);
    match overlaid {
        Ok(applied) => {
            // #7817 — inventories the overlay did not replace get their instances back in the saved pool.
            reinstate_spawned_item_instances(world, spawned_instances, &snapshot, &remap);
            // LMC-SAV-002 — what the save held of the plugins this load order lacks: inventory items removed, before
            // the reconciles below re-derive the weapon and worn gear from what is left.
            let removed_items = sweep_absent_inventory_stacks(world);
            // Logged only: the lines are operator text, and the one line the HUD has for a load is `LOAD_FAILED`,
            // which a load that went through must never show (#7367, the #7347 class).
            for line in removed_mod_report(&removed_plugins, &translation, &gone_references, removed_items) {
                log::warn!("save load: {line}");
            }
            for line in absent_reference_lines(&removed_plugins, &translation) {
                log::warn!("save load: {line}");
            }
            // Logged only, like the lines above (#7367).
            if let Some(line) = destination.report_line() {
                log::warn!("save load: {line}");
            }
            for line in profile_change_report(world, &snapshot, &remap) {
                log::info!("save load: {line}");
            }
            let dead = reconcile_overlaid_actors(world);
            log::info!(
                "save load: {location_label} reloaded ({count_label}); applied {} saved deltas \
                 across {} form-id-matched entities; reconciled {} dead actors",
                applied,
                remap.len(),
                dead
            );
        }
        Err(e) => {
            // Typed decoding already succeeded in the preflight above, so
            // this arm is an unexpected apply failure. Do not continue into
            // validation or pose restore on a potentially partial overlay.
            let dead = crate::combat::reconcile_dead_actor_runtime_state(world);
            let message = format!(
                "save load: delta apply failed after preflight: {e}; reconciled {dead} dead actors before aborting"
            );
            log::error!("{message}");
            notify_player(world, message);
            return;
        }
    }

    // #6083 — `ActorWatch` still describes the outgoing session's bleedout /
    // combat sets and the player's old location. Re-baseline it against the
    // overlaid world so the first pass delivers nothing across timelines.
    byroredux_scripting::rebaseline_actor_watch(world);

    // #1844 / SAVE-01 — mirror the save path's `validate_world` +
    // `validate_form_ids` pairing (see `SaveCommand::execute` above) as a
    // post-load diagnostic. A save written before a given validation
    // rule existed, or a hand-edited-but-CRC-valid file, would otherwise
    // overlay a referentially broken world with no warning. Diagnostic
    // only — a load can't cleanly fall back to the previous cell.
    let mut issues = validate_world(world);
    issues.extend(validate_form_ids(world));
    issues.extend(validate_cinematic_entity_refs(world));
    log_validation_warnings(&format!("save load: {location_label}"), &issues);

    // LMC-SAV-001 (#6670) — the save carries the profile it was made with; say what changed since. The session keeps
    // its own profile.
    report_profile_difference(profile_before.as_ref(), &snapshot);

    // M45.1 refinement — put the player back where they saved, on top of
    // the reloaded cell (which spawns the player at the default door).
    // A save load ends the outgoing sting and Papyrus MusicType requests in addition to the
    // place-bound music ended by the cell teardown (AUD-4, MUS-SAV-002).
    crate::music::end_session_music(world);
    // INC4-2 — the overlay may have restored a different sex or race than the live body wears.
    crate::player_body::sync_body_after_load(world, identity_before);
    restore_loaded_pose(world, &snapshot, &destination);

    log::info!("save load: load complete: slot {loaded_slot}, {location_label}");
    if let Err(error) = crate::extensions::queue_session_event(
        world,
        byroredux_sdk::event::SessionEvent {
            phase: byroredux_sdk::event::SessionPhase::LoadComplete,
            slot: Some(loaded_slot),
        },
    ) {
        log::warn!(
            "load slot {loaded_slot} completed, but its extension lifecycle event was not queued: {error}"
        );
    }
}

fn preflight_snapshot(world: &World, registry: &SaveRegistry, snapshot: &Snapshot) -> bool {
    // #3163 — every typed column is decodable from the snapshot alone.
    // Reject before the irreversible cell/streaming teardown so no serde
    // failure can leave a half-overlaid world.
    if let Err(e) = byroredux_save::validate_snapshot_types(registry, snapshot) {
        let message = format!(
            "save load ABORTED — snapshot columns failed typed preflight; keeping the current session: {e}"
        );
        log::error!("{message}");
        notify_player(world, message);
        return false;
    }
    if let Err(error) = crate::extensions::preflight_extension_state(world, snapshot) {
        let message = format!(
            "save load ABORTED — extension state failed preflight; keeping the current session: \
             {error:#}"
        );
        log::error!("{message}");
        notify_player(world, message);
        return false;
    }
    true
}

fn reload_saved_destination(
    world: &mut World,
    ctx: &mut byroredux_renderer::VulkanContext,
    streaming: &mut Option<crate::streaming::WorldStreamingState>,
    args: &[String],
    snapshot: &Snapshot,
    destination: &LoadDestination,
    session_plugins: Option<&(Vec<String>, String)>,
) -> Option<ReloadOutcome> {
    // Suppress ordinary eviction capture/respawn restoration during a save
    // load: the outgoing session's parked state must not contaminate the save.
    // Resident rows arrive from the snapshot's component overlay; nonresident
    // rows arrive with the post-reload resource restore below.
    crate::cell_loader::reference_state::without_parked_state(world, |world| {
        reload_with_fresh_day_blocks(world, |world| match destination {
            LoadDestination::SafeCell { cell_ctx, .. } => reload_interior_session(world, ctx, streaming, args, cell_ctx),
            LoadDestination::Current { location: SessionLocation::Interior(cell_ctx), .. } => {
                reload_interior_session(world, ctx, streaming, args, cell_ctx)
            }
            LoadDestination::Current { location: SessionLocation::Exterior(ext_ctx), .. } => {
                reload_exterior_session(world, ctx, streaming, args, ext_ctx)
            }
            LoadDestination::Saved => if let Some(mut cell_ctx) = snapshot_cell_context(snapshot) {
                if let Some((masters, esm_path)) = session_plugins {
                    cell_ctx.masters.clone_from(masters);
                    cell_ctx.esm_path.clone_from(esm_path);
                }
                reload_interior_session(world, ctx, streaming, args, &cell_ctx)
            } else if let Some(mut ext_ctx) = snapshot_exterior_context(snapshot) {
                if let Some((masters, esm_path)) = session_plugins {
                    ext_ctx.masters.clone_from(masters);
                    ext_ctx.esm_path.clone_from(esm_path);
                }
                reload_exterior_session(world, ctx, streaming, args, &ext_ctx)
            } else {
                let message = "save load: snapshot lost its cell/exterior context between queue and drain";
                log::error!("{message}");
                notify_player(world, message);
                None
            },
        })
    })
}

fn discard_replaced_session_state(world: &mut World) {
    // #5435 — the session was replaced; the CLOC cursor still describes the
    // outgoing one.
    reset_story_location_cursor(world);
    discard_pending_story_events(world);
    // #5864 — and the package transitions the outgoing session's actors
    // reported: running their Begin/Change fragments in the loaded session
    // would fire for actors that never ran those packages.
    byroredux_scripting::discard_package_reports(world);
    // #6083 — the reload's own cell teardown queued `OnCellDetach` /
    // `OnUnload` for the outgoing session's scripted references; Bethesda
    // raises no unload event for a load, and the first post-load frame would
    // run those handlers against the restored script/quest state.
    byroredux_scripting::discard_pending_unload_deliveries(world);
    // #6238 — and the cell resets it raised: each rebuilt cell noted the
    // player entering it against the outgoing session's visits and clock.
    byroredux_scripting::obscript_state::discard_pending_cell_resets(world);
    discard_outgoing_session_requests(world);
    crate::held_torch::reset_held_torch_lights(world);
    // LMC-UI-002 — discard the outgoing session's menus and their helper state.
    // Config scripts register again through OnGameReload against the restored quests.
    crate::mcm_files::reset_session(world);
    // LMC Q5 — a load discards JsonUtil changes the outgoing session did not save (`JsonUtil.psc`: "the loaded
    // data will be discarded and revert back to whatever the contents of the current saved file are").
    if let Some(mut store) = world.try_resource_mut::<byroredux_scripting::json_util::JsonUtilStore>() {
        store.discard();
    }
}

fn reconcile_overlaid_actors(world: &mut World) -> usize {
    let dead = crate::combat::reconcile_dead_actor_runtime_state(world);
    // #3488 — the overlay is additive-only, so a saved *absence*
    // (unarmed) cannot clear a live `EquippedWeapon` off the
    // process-lifetime player body, which survives the cell reload
    // untouched. Re-derive it from the `EquipmentSlots` + `Inventory`
    // rows just overlaid, using the same reconciler the runtime
    // equip/unequip path uses. Sibling of the `Dead` reconciler
    // above, per the contract in `byroredux_save::apply_deltas`.
    let player = crate::systems::PlayerEntity::get(world);
    if let Some(player) = player {
        crate::inventory::reconcile_player_equipped_weapon(world, player);
        // #5034 / #5255 — drop the player's mid-life gear handoff
        // scratch before the reconcile diffs the body roots
        // against the just-overlaid slots so worn gear agrees with
        // the restored state (the visual sibling of the weapon
        // re-derive above).
        clear_player_gear_handoff_scratch(world, player);
        // SAVE-2 — what `perk_body_system` last saw is the outgoing player's perks; left in
        // place, every rank the save holds beyond them read as freshly taken and re-ran its
        // Quest entries (StartQuest / SetStage). Without it the next pass baselines on the
        // loaded perks, as on a cold start; the saved SpellList already carries the abilities.
        world.remove::<byroredux_scripting::perk_entry_points::PerkBodyState>(player);
        crate::npc_spawn::loot_appearance::reconcile_worn_gear(world, player);
        // #5058 — the ledger reset above cannot name the player's
        // stale alias-injected memberships anymore, so strip them
        // before the first refresh reads them as authored.
        crate::inventory::reset_player_factions_to_record(world, player);
        // M47.2 — then the restored scripted memberships on top.
        byroredux_scripting::reapply_scripted_faction_changes(
            world,
            player,
            byroredux_scripting::PLAYER_REFERENCE,
        );
    }
    dead
}

fn restore_loaded_pose(world: &mut World, snapshot: &Snapshot, destination: &LoadDestination) {
    let pose = match destination {
        LoadDestination::Saved => snapshot_player_pose(snapshot),
        // The saved pose belongs to the missing location: the safe cell's spawn point placed the player.
        LoadDestination::SafeCell { .. } => None,
        LoadDestination::Current { pose, .. } => *pose,
    };
    if let Some(pose) = pose
        && apply_player_pose(world, &pose)
    {
        log::info!(
            "save load: restored player pose at ({:.1}, {:.1}, {:.1}) yaw={:.2} pitch={:.2} ({})",
            pose.position[0],
            pose.position[1],
            pose.position[2],
            pose.yaw,
            pose.pitch,
            if pose.character_mode { "character" } else { "flycam" },
        );
    }
}

#[cfg(test)]
mod exterior_reload_overlay_tests {
    use super::exterior_reload_overlay_is_safe;

    /// The common case: `stream_initial_radius`'s wait loop drained
    /// `pending` normally, so the overlay is safe to run.
    #[test]
    fn zero_pending_is_safe() {
        assert!(exterior_reload_overlay_is_safe(0));
    }

    /// #3499's regression case: the worker-disconnect `break` can exit the
    /// wait loop with cells still pending — the overlay must be refused,
    /// not silently applied against an incomplete world.
    #[test]
    fn nonzero_pending_is_unsafe() {
        assert!(!exterior_reload_overlay_is_safe(1));
        assert!(!exterior_reload_overlay_is_safe(48));
    }
}

/// The translator for the steps after the reload (#7819): the load order the reload installed, else the one taken
/// before it. A session that had nothing loaded has none before the reload; one that had keeps its own only when the
/// reload installed no other.
fn translator_after_reload(
    world: &World,
    before: Option<std::rc::Rc<dyn byroredux_core::stable_form_id::FormIdTranslator>>,
) -> Option<std::rc::Rc<dyn byroredux_core::stable_form_id::FormIdTranslator>> {
    let reloaded = session_translator(world);
    if reloaded.is_none() && before.is_none() {
        log::warn!(
            "save load: no load order is installed after the reload; saved plugin FormIDs read as absent (#7819)"
        );
    }
    reloaded.or(before)
}

/// The translator the ledgers restored before the reload read through (#7950): the session's load order, or, in a
/// session that has none yet, the one the reload will install. That is the shared parse of the plugins the reload
/// loads (the save's own list here, as [`reload_saved_destination`] takes it), so the reload reuses the parse, and
/// the steps before and after it translate through the same load order (PSR-LOAD-007). `None` only when that parse
/// fails, which fails the reload too.
fn translator_before_reload(
    world: &World,
    snapshot: &Snapshot,
    session_plugins: Option<&(Vec<String>, String)>,
) -> Option<std::rc::Rc<dyn byroredux_core::stable_form_id::FormIdTranslator>> {
    if let Some(session) = session_translator(world) {
        return Some(session);
    }
    let (masters, esm_path) = session_plugins.cloned().or_else(|| {
        snapshot_cell_context(snapshot)
            .map(|cell| (cell.masters, cell.esm_path))
            .or_else(|| snapshot_exterior_context(snapshot).map(|exterior| (exterior.masters, exterior.esm_path)))
    })?;
    let paths: Vec<&str> = masters.iter().map(String::as_str).chain(std::iter::once(esm_path.as_str())).collect();
    match crate::cell_loader::load_order::parse_record_indexes_shared(&paths) {
        Ok((_, load_order)) => Some(std::rc::Rc::new(load_order.identity())),
        Err(error) => {
            log::warn!("save load: the plugins the reload loads did not parse ({error:#}); the ledgers restored before it read without a load order");
            None
        }
    }
}

/// The restore put the save's own cell context back, with the plugins the save was made with; the session's are the
/// ones it is running, and the next save must record those.
fn reassert_session_plugins(world: &World, session_plugins: Option<&(Vec<String>, String)>) {
    let Some((masters, esm_path)) = session_plugins else {
        return;
    };
    if let Some(mut cell_ctx) = world.try_resource_mut::<crate::cell_loader::CurrentCellContext>() {
        cell_ctx.masters.clone_from(masters);
        cell_ctx.esm_path.clone_from(esm_path);
    }
    if let Some(mut ext_ctx) = world.try_resource_mut::<crate::cell_loader::CurrentExteriorContext>() {
        ext_ctx.masters.clone_from(masters);
        ext_ctx.esm_path.clone_from(esm_path);
    }
}

/// The plugins the running session loaded (its `--master`s and `--esm`), from whichever context it is in; `None`
/// before any cell or worldspace loaded, when the load falls back to the save's own list.
fn session_plugin_list(world: &World) -> Option<(Vec<String>, String)> {
    if let Some(cell) = world.try_resource::<crate::cell_loader::CurrentCellContext>() {
        return Some((cell.masters.clone(), cell.esm_path.clone()));
    }
    world
        .try_resource::<crate::cell_loader::CurrentExteriorContext>()
        .map(|exterior| (exterior.masters.clone(), exterior.esm_path.clone()))
}

/// The plugins the save was made with that this load order lacks (LMC-SAV-002), by identity, with their names, from
/// the save's own profile record.
fn removed_plugins(
    world: &World,
    snapshot: &byroredux_save::Snapshot,
) -> std::collections::HashMap<byroredux_core::form_id::PluginId, String> {
    let Some(identity) = world.try_resource::<byroredux_scripting::LoadOrderIdentity>().map(|identity| (*identity).clone())
    else {
        return Default::default();
    };
    let Some(saved) = snapshot
        .resources
        .get("SessionProfile")
        .and_then(|value| serde_json::from_value::<crate::profile_fingerprint::ProfileRecord>(value.clone()).ok())
    else {
        return Default::default();
    };
    saved
        .plugins
        .into_iter()
        .map(|plugin| (byroredux_core::form_id::PluginId::from_filename(&plugin.name), plugin.name))
        .filter(|(id, _)| identity.global_form_id(byroredux_sdk::identity::FormRef::new(id.0.to_be_bytes(), 1)).is_none())
        .collect()
}

/// An item instance a cell reload's spawn allocated for a resident inventory stack (#7817): a damaged Fallout weapon or
/// armour piece reads its condition from the live `ItemInstancePool`.
pub(super) struct SpawnedItemInstance {
    entity: byroredux_core::ecs::EntityId,
    stack: usize,
    instance: byroredux_core::ecs::resources::ItemInstance,
}

/// Read every resident inventory stack's instance out of the live pool, before the load replaces that pool with the
/// saved one (#7817).
pub(super) fn capture_spawned_item_instances(world: &World) -> Vec<SpawnedItemInstance> {
    use byroredux_core::ecs::components::Inventory;
    use byroredux_core::ecs::resources::ItemInstancePool;
    // The pool before the inventories: the save path's order. The reverse closes a lock-order cycle (#7817).
    let (Some(pool), Some(inventories)) = (world.try_resource::<ItemInstancePool>(), world.query::<Inventory>()) else {
        return Vec::new();
    };
    inventories
        .iter()
        .flat_map(|(entity, inventory)| {
            let pool = &pool;
            inventory.items.iter().enumerate().filter_map(move |(stack, item)| {
                let instance = pool.get(item.instance?)?.clone();
                Some(SpawnedItemInstance { entity, stack, instance })
            })
        })
        .collect()
}

/// Give the resident inventories the overlay did not replace instances in the pool the load installed (#7817).
///
/// The reload spawns actors first and a damaged weapon takes an entry in the live pool; the load then swaps in the
/// saved pool, so a stack the saved rows do not cover (an actor a new mod added, one the save never saw) keeps an id
/// into the discarded pool. Left alone it is a referential-integrity issue that refuses every later save, or, where
/// the saved pool holds that id, silently shares another item's state. A stack the overlay replaced carries the
/// saved row's own instance and is left as it is.
pub(super) fn reinstate_spawned_item_instances(
    world: &mut World,
    spawned: Vec<SpawnedItemInstance>,
    snapshot: &byroredux_save::Snapshot,
    remap: &std::collections::HashMap<u32, u32>,
) {
    use byroredux_core::ecs::components::Inventory;
    use byroredux_core::ecs::resources::ItemInstancePool;
    if spawned.is_empty() {
        return;
    }
    let overlaid: std::collections::HashSet<u32> = snapshot
        .components
        .get("Inventory")
        .and_then(|rows| serde_json::from_value::<Vec<(u32, serde_json::Value)>>(rows.clone()).ok())
        .into_iter()
        .flatten()
        .filter_map(|(saved, _)| remap.get(&saved).copied())
        .collect();
    let mut reinstated = 0usize;
    for SpawnedItemInstance { entity, stack, instance } in spawned {
        if overlaid.contains(&entity) {
            continue;
        }
        let Some(mut pool) = world.try_resource_mut::<ItemInstancePool>() else {
            return;
        };
        let id = pool.allocate(instance);
        drop(pool);
        match world.get_mut::<Inventory>(entity).and_then(|inventory| {
            inventory.items.get_mut(stack).map(|item| item.instance = Some(id))
        }) {
            Some(()) => reinstated += 1,
            None => {
                if let Some(mut pool) = world.try_resource_mut::<ItemInstancePool>() {
                    pool.release(id);
                }
            }
        }
    }
    if reinstated > 0 {
        log::debug!("save load: re-seated {reinstated} item instance(s) of inventories the save has no row for (#7817)");
    }
}

/// #7856 / LMC-SAV-003 — `Globals` is saved whole, so the restore replaced the reload's table with the save's: a
/// GLOB the load order has and the save never saw (a mod added since) read 0 to conditions, ObScript and Papyrus,
/// and the next save kept it out. Its authored value goes back in; every saved value stands.
fn seed_globals_the_save_lacks(world: &World) {
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) else {
        return;
    };
    if let Some(mut globals) = world.try_resource_mut::<byroredux_scripting::globals::Globals>() {
        let added = globals.insert_missing(&index.globals);
        if added > 0 {
            log::info!("save load: {added} global(s) the save does not hold take their authored values");
        }
    }
}

/// LMC-SAV-002 — an inventory stack whose base form belonged to a plugin this load order lacks reads back as the null
/// form; it is removed: its count zeroed (rows keep their indices, as a consumed stack's does), its instance freed and
/// its equipment slots released. Live inventories and parked ones alike
/// ([`crate::cell_loader::reference_state::PersistentReferenceStates::sweep_absent_stacks`], #7906). Returns the
/// stacks removed.
fn sweep_absent_inventory_stacks(world: &World) -> usize {
    use byroredux_core::ecs::components::{EquipmentSlots, Inventory, InventoryIndex};
    let mut released = Vec::new();
    let mut emptied: Vec<(byroredux_core::ecs::EntityId, usize)> = Vec::new();
    if let Some(mut inventories) = world.query_mut::<Inventory>() {
        for (entity, inventory) in inventories.iter_mut() {
            for (index, stack) in inventory.items.iter_mut().enumerate() {
                if stack.base_form_id == 0 && (stack.count > 0 || stack.instance.is_some()) {
                    stack.count = 0;
                    released.extend(stack.instance.take());
                    emptied.push((entity, index));
                }
            }
        }
    }
    if let Some(mut pool) = world.try_resource_mut::<byroredux_core::ecs::resources::ItemInstancePool>() {
        for id in released {
            pool.release(id);
        }
    }
    if let Some(mut slots) = world.query_mut::<EquipmentSlots>() {
        for &(entity, index) in &emptied {
            if let Some(slots) = slots.get_mut(entity) {
                slots.release(InventoryIndex(index as u32));
            }
        }
    }
    // #7906 — and the parked rows of references not resident: restored with the store, or parked by this load.
    let parked = world
        .try_resource_mut::<crate::cell_loader::reference_state::PersistentReferenceStates>()
        .map_or(0, |mut parked| parked.sweep_absent_stacks());
    emptied.len() + parked
}

/// The load report's lines for what the removed plugins took with them (LMC-SAV-002): per plugin, the saved forms
/// that read as absent and the references whose saved state was dropped, and the inventory stacks removed.
fn removed_mod_report(
    removed: &std::collections::HashMap<byroredux_core::form_id::PluginId, String>,
    translation: &byroredux_core::stable_form_id::TranslationReport,
    gone_references: &std::collections::BTreeMap<byroredux_core::form_id::PluginId, usize>,
    removed_items: usize,
) -> Vec<String> {
    let name = |plugin: &byroredux_core::form_id::PluginId| {
        removed.get(plugin).cloned().unwrap_or_else(|| format!("plugin {:032x}", plugin.0))
    };
    let mut plugins: Vec<&byroredux_core::form_id::PluginId> =
        translation.absent.keys().chain(gone_references.keys()).collect();
    plugins.sort();
    plugins.dedup();
    let mut lines: Vec<String> = plugins
        .into_iter()
        .map(|plugin| {
            format!(
                "{} is not loaded: {} saved form(s) of it read as absent, {} reference(s) of it left out",
                name(plugin),
                translation.absent.get(plugin).copied().unwrap_or(0),
                gone_references.get(plugin).copied().unwrap_or(0)
            )
        })
        .collect();
    if removed_items > 0 {
        lines.push(format!("{removed_items} inventory stack(s) of plugins that are not loaded removed"));
    }
    lines
}

/// One line per saved reference that read as absent (LMC Phase 7, #7952): its plugin and local id, the save column
/// that held it and, for a component, the saved entity. The list is bounded by `ABSENT_REFERENCES_LISTED`; what is
/// past the bound is one summary line. The per-plugin counts of [`removed_mod_report`] are the exact totals.
fn absent_reference_lines(
    removed: &std::collections::HashMap<byroredux_core::form_id::PluginId, String>,
    translation: &byroredux_core::stable_form_id::TranslationReport,
) -> Vec<String> {
    let mut lines: Vec<String> = translation
        .absent_references
        .iter()
        .map(|reference| {
            let plugin = removed
                .get(&reference.plugin)
                .cloned()
                .unwrap_or_else(|| format!("plugin {:032x}", reference.plugin.0));
            let held = match (reference.column, reference.entity) {
                (Some(column), Some(entity)) => format!("column {column}, entity {entity}"),
                (Some(column), None) => format!("column {column}"),
                (None, _) => "no save column".to_string(),
            };
            format!("{plugin} form {:06X} read as absent, held by {held}", reference.local.0)
        })
        .collect();
    if translation.absent_references_unlisted > 0 {
        lines.push(format!(
            "{} more saved reference(s) of plugins that are not loaded read as absent, not listed",
            translation.absent_references_unlisted
        ));
    }
    lines
}

/// The load report's lines for what the session's plugins change about the save's references (LMC-SAV-003, -004).
/// Every resident reference the save holds is overlaid with its saved state, so where a plugin added since the save
/// now wins a reference, the save's state masks that plugin's edit; where the save's own plugins were reordered, a
/// reference can have a different winner than when it was saved. Plus the Start Game Enabled quests the save had not
/// seen, which start on the next tick.
fn profile_change_report(
    world: &World,
    snapshot: &byroredux_save::Snapshot,
    remap: &std::collections::HashMap<byroredux_core::ecs::EntityId, byroredux_core::ecs::EntityId>,
) -> Vec<String> {
    use byroredux_core::form_id::plugin_key;
    let Some(saved) = snapshot
        .resources
        .get("SessionProfile")
        .and_then(|value| serde_json::from_value::<crate::profile_fingerprint::ProfileRecord>(value.clone()).ok())
    else {
        return Vec::new();
    };
    let Some(active) = world.try_resource::<crate::cell_loader::load_order::ActiveLoadOrder>().map(|active| active.0.clone()) else {
        return Vec::new();
    };
    let saved_order: Vec<String> = saved.plugins.iter().map(|plugin| plugin_key(&plugin.name)).collect();
    let current: Vec<String> = active.iter().map(|name| plugin_key(name)).collect();
    let mut masked: std::collections::BTreeMap<&str, Vec<u32>> = Default::default();
    let mut reordered: Vec<(u32, &str, &str)> = Vec::new();
    for &live in remap.values() {
        let Some(global) = byroredux_scripting::condition::entity_global_form_id(world, live) else { continue };
        let carriers = active.provenance().carriers(global);
        let Some(now) = carriers.last().and_then(|carrier| current.get(carrier.plugin as usize)) else { continue };
        if !saved_order.contains(now) {
            masked.entry(now.as_str()).or_default().push(global);
            continue;
        }
        let then = carriers
            .iter()
            .filter_map(|carrier| current.get(carrier.plugin as usize))
            .filter_map(|name| saved_order.iter().position(|saved| saved == name).map(|at| (at, name.as_str())))
            .max_by_key(|&(at, _)| at)
            .map(|(_, name)| name);
        if let Some(then) = then.filter(|then| *then != now.as_str()) {
            reordered.push((global, then, now));
        }
    }
    let mut lines: Vec<String> = masked
        .into_iter()
        .map(|(plugin, forms)| {
            format!(
                "{} reference(s) {plugin} edits keep their saved state, which masks the edit (e.g. {:08X})",
                forms.len(),
                forms[0]
            )
        })
        .collect();
    if let Some(&(form, then, now)) = reordered.first() {
        lines.push(format!(
            "{} reference(s) won by another plugin since the save's load order (e.g. {form:08X}: {then}, now {now})",
            reordered.len()
        ));
    }
    let quests = match (
        world.try_resource::<byroredux_scripting::quest_stages::StartGameQuestRegistry>(),
        world.try_resource::<byroredux_scripting::quest_stages::QuestStageState>(),
    ) {
        (Some(registry), Some(stages)) => registry.not_started(&stages),
        _ => 0,
    };
    if quests > 0 {
        lines.push(format!("{quests} Start Game Enabled quest(s) the save had not seen start now"));
    }
    lines
}

#[cfg(test)]
mod translator_after_reload_tests {
    use super::translator_after_reload;
    use byroredux_core::ecs::World;
    use byroredux_core::form_id::{FormIdPair, LocalFormId, PluginId};
    use byroredux_plugin::esm::reader::GlobalSlot;

    /// #7819 — a session with nothing loaded has no load order before the reload, which installs one: the steps after
    /// it must translate through that one.
    #[test]
    fn a_load_order_the_reload_installed_translates_when_none_was_there_before() {
        let mut world = World::new();
        let before = super::super::session_translator(&world);
        assert!(before.is_none());

        let plugin = PluginId::from_filename("Fixture.esm");
        world.insert_resource(byroredux_scripting::LoadOrderIdentity::new(vec![(GlobalSlot::Regular(0), plugin)]));

        let after = translator_after_reload(&world, before).expect("the reload's load order is used");
        assert_eq!(after.global(FormIdPair { plugin, local: LocalFormId(0x42) }), Some(0x42));
    }

    /// #7950 — the ledgers restored before the reload, in a session with nothing loaded, read through the load order
    /// the reload will install (the save's own plugins): a reference the save disabled is still disabled while the
    /// reload places references.
    #[test]
    fn pre_reload_ledgers_translate_when_the_session_has_no_load_order() {
        use super::{translator_before_reload, PRE_RELOAD_RESOURCES};
        use crate::cell_loader::load_order::{build_record, build_tes4_with_masters, parse_record_indexes_shared, wrap_group};
        use crate::save_io::live_reload_tests::plugin_session;
        use byroredux_scripting::ReferenceEnableState;
        const MARKER: u32 = 0x0000_0800;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Fixture.esm");
        let mut plugin = build_tes4_with_masters(0, &[]);
        plugin.extend(wrap_group(b"MISC", &build_record(b"MISC", MARKER, &[])));
        std::fs::write(&path, plugin).unwrap();
        let path = path.to_str().unwrap();

        let (mut source, _) = plugin_session(&[path], dir.path());
        let mut enable = ReferenceEnableState::default();
        enable.set_enabled(MARKER, false);
        source.insert_resource(enable);
        let registry = super::super::build_save_registry();
        let (snapshot, saved) =
            super::super::translated(super::super::session_translator(&source), || byroredux_save::save_world(&source, &registry));
        let snapshot = snapshot.unwrap();
        assert!(saved.translated >= 1, "the disabled reference was saved as a stable identity");

        let mut live = World::new();
        live.insert_resource(byroredux_core::form_id::FormIdPool::new());
        live.insert_resource(byroredux_core::string::StringPool::new());
        assert!(super::super::session_translator(&live).is_none(), "nothing is loaded");
        let translator = translator_before_reload(&live, &snapshot, None).expect("the save's plugins give a load order");
        let (_, reload_order) = parse_record_indexes_shared(&[path]).unwrap();
        assert_eq!(translator.pair(MARKER), reload_order.identity().pair(MARKER), "the one the reload installs");

        let (restored, report) = super::super::translated(Some(translator), || {
            byroredux_save::restore_resources_subset(&mut live, &registry, &snapshot, PRE_RELOAD_RESOURCES)
        });
        restored.unwrap();
        assert!(report.absent.is_empty(), "{:?}", report.absent);
        assert!(!live.resource::<ReferenceEnableState>().is_enabled(MARKER), "the saved disable survives the restore");
    }
}

#[cfg(test)]
mod spawned_item_instance_tests {
    use super::{capture_spawned_item_instances, reinstate_spawned_item_instances};
    use byroredux_core::ecs::components::{Inventory, ItemStack};
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
    use byroredux_core::ecs::World;
    use std::collections::{BTreeMap, HashMap};

    fn damaged(condition: f32) -> ItemInstance {
        ItemInstance { condition: Some(condition), ..Default::default() }
    }

    /// #7817 — a reload's spawn allocates a damaged weapon's instance in the live pool, then the load swaps in the
    /// saved pool. An actor the save has no inventory row for must come out with an instance that is live in the
    /// saved pool and carries the spawn's condition; one the save does cover keeps its saved row's instance.
    #[test]
    fn an_actor_with_no_saved_inventory_row_keeps_a_live_instance_after_the_pool_swap() {
        let mut world = World::new();
        let mut live = ItemInstancePool::new();
        let (new_actor, covered_actor) = (world.spawn(), world.spawn());
        let mut spawned = Inventory::new();
        spawned.push(ItemStack { base_form_id: 0x0000_0200, count: 1, instance: Some(live.allocate(damaged(0.4))) });
        world.insert(new_actor, spawned);
        let mut covered = Inventory::new();
        covered.push(ItemStack { base_form_id: 0x0000_0201, count: 1, instance: Some(live.allocate(damaged(0.9))) });
        world.insert(covered_actor, covered);
        world.insert_resource(live);

        let captured = capture_spawned_item_instances(&world);
        assert_eq!(captured.len(), 2);

        // The load installs the saved pool, which holds neither spawn-time entry.
        world.insert_resource(ItemInstancePool::new());
        // The overlay replaced `covered_actor`'s inventory with the saved row, which names no instance.
        let mut saved_row = Inventory::new();
        saved_row.push(ItemStack::new(0x0000_0201, 1));
        world.insert(covered_actor, saved_row);

        // The save's Inventory column has a row for the saved entity 70, which maps to `covered_actor`.
        let snapshot = byroredux_save::Snapshot {
            next_entity: 0,
            strings: Vec::new(),
            components: BTreeMap::from([("Inventory".to_owned(), serde_json::json!([[70, {}]]))]),
            resources: BTreeMap::new(),
        };
        let remap = HashMap::from([(70u32, covered_actor)]);

        reinstate_spawned_item_instances(&mut world, captured, &snapshot, &remap);

        let pool = world.resource::<ItemInstancePool>();
        let id = world.get::<Inventory>(new_actor).unwrap().items[0].instance.expect("re-seated");
        assert_eq!(pool.get(id).and_then(|instance| instance.condition), Some(0.4), "live, with the spawn's condition");
        assert_eq!(
            world.get::<Inventory>(covered_actor).unwrap().items[0].instance,
            None,
            "a stack the overlay replaced is left as the saved row has it"
        );
        assert_eq!(pool.live_count(), 1, "nothing is allocated for the covered actor");
    }
}

#[cfg(test)]
mod removed_plugin_tests {
    use super::{absent_reference_lines, removed_mod_report, sweep_absent_inventory_stacks};
    use byroredux_core::ecs::components::{EquipmentSlots, Inventory, InventoryIndex, ItemStack};
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
    use byroredux_core::ecs::World;
    use byroredux_core::form_id::PluginId;

    /// A stack whose base form read back as absent (0) is emptied in place: its instance freed, its slot released;
    /// the stacks around it keep their indices.
    #[test]
    fn absent_inventory_stacks_are_removed_in_place() {
        let mut world = World::new();
        let mut pool = ItemInstancePool::new();
        let instance = pool.allocate(ItemInstance { quality: 2, ..Default::default() });
        world.insert_resource(pool);
        let mut inventory = Inventory::new();
        inventory.push(ItemStack::new(0x0000_0100, 3));
        inventory.push(ItemStack { base_form_id: 0, count: 1, instance: Some(instance) });
        inventory.push(ItemStack::new(0x0000_0101, 1));
        let mut slots = EquipmentSlots::new();
        slots.equip(1 << 2, InventoryIndex(1));
        slots.equip(1 << 3, InventoryIndex(2));
        let actor = world.spawn();
        world.insert(actor, inventory);
        world.insert(actor, slots);

        assert_eq!(sweep_absent_inventory_stacks(&world), 1);
        {
            let inventory = world.get::<Inventory>(actor).unwrap();
            assert_eq!(inventory.items.len(), 3);
            assert_eq!(inventory.items[1], ItemStack::new(0, 0));
            assert_eq!(inventory.items[0].count, 3);
        }
        assert_eq!(world.resource::<ItemInstancePool>().live_count(), 0);
        {
            let slots = world.get::<EquipmentSlots>(actor).unwrap();
            assert!(!slots.is_equipped(InventoryIndex(1)));
            assert!(slots.is_equipped(InventoryIndex(2)));
        }
        assert_eq!(sweep_absent_inventory_stacks(&world), 0, "an emptied stack is not counted again");
    }

    /// One line per removed plugin, named from the save's profile, merging its absent forms and its dropped
    /// references; then the removed stacks.
    #[test]
    fn the_removed_mod_report_names_each_plugin_once() {
        let gone = PluginId::from_filename("ModA.esp");
        let removed = std::collections::HashMap::from([(gone, "ModA.esp".to_string())]);
        let mut translation = byroredux_core::stable_form_id::TranslationReport::default();
        translation.absent.insert(gone, 4);
        let references = std::collections::BTreeMap::from([(gone, 2)]);
        assert_eq!(
            removed_mod_report(&removed, &translation, &references, 1),
            [
                "ModA.esp is not loaded: 4 saved form(s) of it read as absent, 2 reference(s) of it left out",
                "1 inventory stack(s) of plugins that are not loaded removed",
            ]
        );
        assert!(removed_mod_report(&removed, &Default::default(), &Default::default(), 0).is_empty());
    }

    /// #7952 — one line per listed saved reference, naming its plugin, local id, column and entity; what is past the
    /// list's bound is one summary line; nothing read as absent is no lines.
    #[test]
    fn each_absent_reference_gets_a_line_and_the_rest_one_summary() {
        use byroredux_core::form_id::LocalFormId;
        use byroredux_core::stable_form_id::{AbsentReference, TranslationReport};
        let gone = PluginId::from_filename("ModA.esp");
        let removed = std::collections::HashMap::from([(gone, "ModA.esp".to_string())]);
        let reference = |local, column, entity| AbsentReference { plugin: gone, local: LocalFormId(local), column, entity };
        let translation = TranslationReport {
            absent_references: vec![
                reference(0x801, Some("Inventory"), Some(4)),
                reference(0x2A, Some("QuestState"), None),
                reference(0x7, None, None),
            ],
            absent_references_unlisted: 12,
            ..Default::default()
        };
        assert_eq!(
            absent_reference_lines(&removed, &translation),
            [
                "ModA.esp form 000801 read as absent, held by column Inventory, entity 4",
                "ModA.esp form 00002A read as absent, held by column QuestState",
                "ModA.esp form 000007 read as absent, held by no save column",
                "12 more saved reference(s) of plugins that are not loaded read as absent, not listed",
            ]
        );
        assert!(absent_reference_lines(&removed, &Default::default()).is_empty());
    }
}

/// The cell Oblivion puts what a removed mod orphaned in, the player included, when `SSaveGameSafeCellID:General`
/// does not name another: `2AEEA`, the Tiber Septim Hotel lobby (UESP *Oblivion Mod:Oblivion.ini*: "This is where the
/// game dumps things that get orphaned by removed mods"; *Oblivion:The Tiber Septim Hotel*: "Any actors whose cell has
/// disappeared will be placed in the hotel's lobby"). `Oblivion_default.ini` does not set the key. Fallout 3 and New
/// Vegas ship it (`2AEEA` again, no cell in either master), but the GECK wiki lists it among the unused settings.
const OBLIVION_SAFE_CELL: u32 = 0x0002_AEEA;

/// Where a live load reloads (LMC-SAV-002).
enum LoadDestination {
    /// The save's own cell or worldspace, which the session's plugins have.
    Saved,
    /// Oblivion's safe cell, for a save whose location a removed plugin took with it; the player is placed by the
    /// cell's spawn point.
    SafeCell { cell_ctx: crate::cell_loader::CurrentCellContext, missing: String },
    /// The session's own location and the player's pose in it, for a game that documents no safe cell (the owner's
    /// rule, 2026-11-23): the save's state loads around a player who stays where they are.
    Current { location: SessionLocation, pose: Option<PlayerPose>, missing: String },
}

/// The location a running session is in.
enum SessionLocation {
    Interior(crate::cell_loader::CurrentCellContext),
    Exterior(crate::cell_loader::CurrentExteriorContext),
}

impl LoadDestination {
    /// The load report's line for a save whose location is gone.
    fn report_line(&self) -> Option<String> {
        match self {
            LoadDestination::Saved => None,
            LoadDestination::SafeCell { cell_ctx, missing } => Some(format!(
                "the save's {missing} is in no loaded plugin; the player is placed in the safe cell '{}' \
                 (SSaveGameSafeCellID)",
                cell_ctx.cell_editor_id
            )),
            LoadDestination::Current { location, missing, .. } => Some(format!(
                "the save's {missing} is in no loaded plugin; the player stays in {}",
                match location {
                    SessionLocation::Interior(cell) => format!("cell '{}'", cell.cell_editor_id),
                    SessionLocation::Exterior(exterior) => format!(
                        "worldspace '{}' at ({}, {})",
                        exterior.worldspace_key, exterior.grid.0, exterior.grid.1
                    ),
                }
            )),
        }
    }

    /// The post-reload restore put the save's location context back; where the load reloaded another, that one is
    /// the session's location, and the next save must record it.
    fn reassert_location(&self, world: &mut World) {
        let interior = match self {
            LoadDestination::Saved => return,
            LoadDestination::SafeCell { cell_ctx, .. } => Some(cell_ctx.clone()),
            LoadDestination::Current { location: SessionLocation::Interior(cell_ctx), .. } => Some(cell_ctx.clone()),
            LoadDestination::Current { location: SessionLocation::Exterior(ext_ctx), .. } => {
                world.remove_resource::<crate::cell_loader::CurrentCellContext>();
                world.insert_resource(ext_ctx.clone());
                None
            }
        };
        if let Some(cell_ctx) = interior {
            world.remove_resource::<crate::cell_loader::CurrentExteriorContext>();
            world.insert_resource(cell_ctx);
        }
    }
}

/// LMC-SAV-002 — where the load goes: the save's own location when the session's plugins have it; else Oblivion's
/// safe cell, else the session's own location. A parse failure leaves it to the reload, which reports it.
fn load_destination(
    world: &World,
    snapshot: &byroredux_save::Snapshot,
    plugins: Option<&(Vec<String>, String)>,
    args: &[String],
) -> LoadDestination {
    let Some((masters, esm_path)) = plugins else { return LoadDestination::Saved };
    let paths: Vec<&str> = masters.iter().map(String::as_str).chain(std::iter::once(esm_path.as_str())).collect();
    let Ok((index, _)) = crate::cell_loader::load_order::parse_record_indexes_shared(&paths) else {
        return LoadDestination::Saved;
    };
    let missing = if let Some(cell) = snapshot_cell_context(snapshot) {
        (!index.cells.cells.contains_key(&cell.cell_editor_id.to_ascii_lowercase()))
            .then(|| format!("cell '{}'", cell.cell_editor_id))
    } else if let Some(exterior) = snapshot_exterior_context(snapshot) {
        (!index.cells.worldspaces.contains_key(&exterior.worldspace_key))
            .then(|| format!("worldspace '{}'", exterior.worldspace_key))
    } else {
        None
    };
    let Some(missing) = missing else { return LoadDestination::Saved };
    if index.game == byroredux_plugin::esm::reader::GameKind::Oblivion {
        let ini = crate::game_ini::read_default_ini(args, index.game);
        let form = safe_cell_form(ini.as_deref());
        if let Some(cell) = index.cells.cells.values().find(|cell| cell.form_id == form) {
            let cell_ctx = crate::cell_loader::CurrentCellContext {
                cell_editor_id: cell.editor_id.clone(),
                esm_path: esm_path.clone(),
                masters: masters.clone(),
            };
            return LoadDestination::SafeCell { cell_ctx, missing };
        }
        log::warn!("save load: the safe cell {form:08X} (SSaveGameSafeCellID) is in no loaded plugin");
    }
    let location = if let Some(cell) = world.try_resource::<crate::cell_loader::CurrentCellContext>() {
        SessionLocation::Interior((*cell).clone())
    } else if let Some(exterior) = world.try_resource::<crate::cell_loader::CurrentExteriorContext>() {
        SessionLocation::Exterior((*exterior).clone())
    } else {
        return LoadDestination::Saved;
    };
    let pose = world.try_resource::<PlayerPose>().map(|pose| *pose);
    LoadDestination::Current { location, pose, missing }
}

/// The safe cell's FormID: `SSaveGameSafeCellID:General` of the install's default INI (hex), else the compiled-in
/// [`OBLIVION_SAFE_CELL`].
fn safe_cell_form(ini: Option<&str>) -> u32 {
    ini.and_then(|text| crate::game_ini::ini_value(text, "General", "SSaveGameSafeCellID"))
        .and_then(|value| u32::from_str_radix(value.trim(), 16).ok())
        .unwrap_or(OBLIVION_SAFE_CELL)
}

#[cfg(test)]
mod safe_cell_tests {
    use super::*;

    #[test]
    fn the_safe_cell_is_the_ini_value_else_the_tiber_septim_hotel() {
        assert_eq!(safe_cell_form(None), 0x0002_AEEA);
        assert_eq!(safe_cell_form(Some("[General]\nSIntroSequence=x.bik\n")), 0x0002_AEEA);
        assert_eq!(safe_cell_form(Some("[General]\nSSaveGameSafeCellID=0001A2B3\n")), 0x0001_A2B3);
        assert_eq!(safe_cell_form(Some("[Display]\nSSaveGameSafeCellID=0001A2B3\n")), 0x0002_AEEA, "[General] only");
        assert_eq!(safe_cell_form(Some("[General]\nSSaveGameSafeCellID=hotel\n")), 0x0002_AEEA, "not hex");
    }

    #[test]
    fn a_lost_location_is_reported_with_where_the_player_is() {
        let cell = |id: &str| crate::cell_loader::CurrentCellContext { cell_editor_id: id.into(), ..Default::default() };
        let safe = LoadDestination::SafeCell { cell_ctx: cell("ICTalosPlazaTheTiberSeptimHotel"), missing: "cell 'ModRoom'".into() };
        assert_eq!(
            safe.report_line().unwrap(),
            "the save's cell 'ModRoom' is in no loaded plugin; the player is placed in the safe cell \
             'ICTalosPlazaTheTiberSeptimHotel' (SSaveGameSafeCellID)"
        );
        let exterior = crate::cell_loader::CurrentExteriorContext {
            worldspace_key: "wastelandnv".into(),
            grid: (-17, 0),
            ..Default::default()
        };
        let stay = LoadDestination::Current {
            location: SessionLocation::Exterior(exterior),
            pose: None,
            missing: "worldspace 'modworld'".into(),
        };
        assert_eq!(
            stay.report_line().unwrap(),
            "the save's worldspace 'modworld' is in no loaded plugin; the player stays in worldspace 'wastelandnv' at (-17, 0)"
        );
        assert!(LoadDestination::Saved.report_line().is_none());
    }

    /// The restore put the save's (lost) context back: the reloaded one replaces it, and the other kind is removed.
    #[test]
    fn the_reloaded_location_replaces_the_saved_one() {
        let mut world = World::new();
        world.insert_resource(crate::cell_loader::CurrentCellContext { cell_editor_id: "ModRoom".into(), ..Default::default() });
        let exterior = crate::cell_loader::CurrentExteriorContext { worldspace_key: "wastelandnv".into(), ..Default::default() };
        let stay = LoadDestination::Current { location: SessionLocation::Exterior(exterior), pose: None, missing: String::new() };
        stay.reassert_location(&mut world);
        assert!(world.try_resource::<crate::cell_loader::CurrentCellContext>().is_none());
        assert_eq!(world.resource::<crate::cell_loader::CurrentExteriorContext>().worldspace_key, "wastelandnv");
    }
}

#[cfg(test)]
mod globals_the_save_lacks_tests {
    use super::seed_globals_the_save_lacks;
    use byroredux_core::ecs::World;
    use byroredux_plugin::esm::records::global::SettingValue;
    use byroredux_plugin::esm::records::{EsmIndex, GlobalRecord};
    use byroredux_scripting::globals::Globals;

    /// #7856 — the session's load order has one GLOB more than the save (a mod added since): after the restore put
    /// the saved table back, that GLOB takes its authored value, and the saved values stand.
    #[test]
    fn a_glob_the_save_never_saw_takes_its_authored_value() {
        let glob = |form_id, value| GlobalRecord { form_id, editor_id: String::new(), value: SettingValue::Float(value) };
        let mut index = EsmIndex::default();
        index.globals.insert(0x10, glob(0x10, 1.0));
        index.globals.insert(0x0100_0020, glob(0x0100_0020, 5.0));
        let mut world = World::new();
        world.insert_resource(crate::components::LoadedCellIndex(std::sync::Arc::new(index)));
        // The saved table: the master's GLOB, written by a script before the save.
        world.insert_resource(Globals([(0x10, 9.0)].into_iter().collect()));

        seed_globals_the_save_lacks(&world);
        let globals = world.resource::<Globals>();
        assert_eq!(globals.get(0x10), Some(9.0), "the saved value stands");
        assert_eq!(globals.get(0x0100_0020), Some(5.0), "the added mod's GLOB reads its authored value");
    }
}
