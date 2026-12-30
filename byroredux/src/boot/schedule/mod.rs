//! Scheduler construction (#3855, split from `boot.rs`).
//!
//! #3739 split `build_scheduler` into five per-stage `register_*_systems`
//! functions; this module is that split carried to file level, one file per
//! stage. `build_scheduler` stays the 18-line orchestrator it became, and
//! remains the authority for *which stage does X run in*.

pub(crate) mod early;
pub(crate) mod late;
pub(crate) mod physics;
pub(crate) mod post_update;
pub(crate) mod pre_physics;
pub(crate) mod update;

use early::register_early_systems;
use late::register_late_systems;
use physics::register_physics_systems;
use post_update::register_post_update_systems;
use pre_physics::register_pre_physics_systems;
use update::register_update_systems;

use byroredux_core::ecs::Scheduler;

/// `BYRO_NO_AI_LOCOMOTION=1` is the single AI-motion kill switch (M42.10).
/// Read once here so every mover — the PostUpdate locomotion block and
/// the Update-stage force-greet walk step (#5430) — shares one definition.
fn ai_locomotion_enabled() -> bool {
    std::env::var_os("BYRO_NO_AI_LOCOMOTION").is_none()
}

/// Phase 2 of construction (#1670) — ECS system wiring: build the
/// `Scheduler` and register every stage's systems. Extracted verbatim
/// from the former 581-LOC `App::new` (no outer-`world` dependency — the
/// nested `fn …_dispatch(world: &World, …)` items take their own param).
pub(crate) fn build_scheduler() -> Scheduler {
    // Build the system schedule — stages run sequentially, systems
    // within each stage run in parallel via rayon. All parallel
    // systems declare their access via `add_to_with_access`
    // (M27 migration complete); `undeclared_parallel_count()` is
    // asserted to be 0 after construction below. Exclusive systems
    // (add_exclusive) run serially after each stage's parallel
    // batch and do not participate in the conflict analyzer.
    let mut scheduler = Scheduler::new();
    register_early_systems(&mut scheduler);
    register_update_systems(&mut scheduler);
    register_post_update_systems(&mut scheduler);
    register_pre_physics_systems(&mut scheduler);
    register_physics_systems(&mut scheduler);
    register_late_systems(&mut scheduler);
    // #6702 — apply any named `run_before` / `run_after` constraints the
    // registrations added. With none, this reorders nothing.
    scheduler
        .resolve_order()
        .unwrap_or_else(|error| panic!("the system schedule's ordering is invalid: {error}"));
    scheduler
}

/// Run order of the built schedule, for the ordering guards in this file (#6684).
///
/// `build_scheduler()` registers function pointers and access declarations only,
/// so it needs no window, device or world, and `access_report()` lists what was
/// really registered. Reading that instead of the registration text means moving
/// a registration between files cannot break a guard or leave it checking nothing.
#[cfg(test)]
mod schedule_order {
    use byroredux_core::ecs::{AccessReport, Stage, StageReport};

    /// Where one system sits in the built schedule.
    #[derive(Clone, Copy, Debug)]
    pub(super) struct SchedulePosition {
        stage: Stage,
        /// Position in the stage's report rows: the parallel batch, then the
        /// exclusives in the order they run.
        index: usize,
        exclusive: bool,
    }

    impl SchedulePosition {
        /// Whether this is an exclusive system of `stage` (#6812).
        pub(super) fn is_exclusive_in(self, stage: Stage) -> bool {
            self.exclusive && self.stage == stage
        }

        /// Whether this system finishes before `later` starts. Stages run in
        /// order, and within a stage the parallel batch runs before the
        /// exclusives. Two parallel systems in one stage overlap, so neither runs
        /// before the other whatever order they were registered in.
        pub(super) fn runs_before(self, later: Self) -> bool {
            match self.stage.cmp(&later.stage) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Greater => false,
                std::cmp::Ordering::Equal => later.exclusive && self.index < later.index,
            }
        }
    }

    /// A system's own name, without its module path or a `make_*` constructor's
    /// `{{closure}}` suffix. Guards match this exactly, because a substring match
    /// on `audio_system` would also find `water_audio_system`.
    pub(super) fn bare_name(full: &str) -> &str {
        let path = full.strip_suffix("::{{closure}}").unwrap_or(full);
        path.rsplit("::").next().unwrap_or(path)
    }

    pub(super) struct BuiltSchedule(AccessReport);

    impl BuiltSchedule {
        pub(super) fn new() -> Self {
            Self(super::build_scheduler().access_report())
        }

        /// A schedule the test has extended past `build_scheduler` (the debug drain, #7320).
        #[cfg(feature = "debug-server")]
        pub(super) fn of(scheduler: &byroredux_core::ecs::Scheduler) -> Self {
            Self(scheduler.access_report())
        }

        /// The position of the one system named `system`. A name that is missing
        /// or ambiguous panics rather than skipping the check, so a rename cannot
        /// leave a guard green while checking nothing.
        pub(super) fn position(&self, system: &str) -> SchedulePosition {
            let mut found = self.0.stages.iter().flat_map(|stage| {
                stage
                    .systems
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| bare_name(&row.name) == system)
                    .map(|(index, row)| SchedulePosition {
                        stage: stage.stage,
                        index,
                        exclusive: row.is_exclusive,
                    })
            });
            let position = found.next().unwrap_or_else(|| {
                panic!(
                    "`{system}` is not in the built schedule: it was renamed, removed, or gated \
                     off by the environment (BYRO_NO_AI_LOCOMOTION drops the AI movers)"
                )
            });
            assert!(
                found.next().is_none(),
                "more than one system in the built schedule is named `{system}`"
            );
            position
        }

        pub(super) fn stage(&self, stage: Stage) -> &StageReport {
            self.0
                .stages
                .iter()
                .find(|report| report.stage == stage)
                .unwrap_or_else(|| panic!("the built schedule has no {stage:?} stage"))
        }
    }

    /// The rule no reorder of today's schedule can exercise, because every
    /// system these guards name is exclusive: parallel systems have no order.
    #[test]
    fn runs_before_follows_stages_and_exclusives_not_parallel_registration_order() {
        let at = |stage, index, exclusive| SchedulePosition {
            stage,
            index,
            exclusive,
        };
        let parallel_a = at(Stage::Late, 0, false);
        let parallel_b = at(Stage::Late, 1, false);
        let exclusive_a = at(Stage::Late, 2, true);
        let exclusive_b = at(Stage::Late, 3, true);

        assert!(!parallel_a.runs_before(parallel_b) && !parallel_b.runs_before(parallel_a));
        assert!(parallel_b.runs_before(exclusive_a) && !exclusive_a.runs_before(parallel_b));
        assert!(exclusive_a.runs_before(exclusive_b) && !exclusive_b.runs_before(exclusive_a));

        let earlier_stage = at(Stage::Update, 9, true);
        assert!(earlier_stage.runs_before(parallel_a) && !parallel_a.runs_before(earlier_stage));
    }

    #[test]
    fn bare_name_drops_the_module_path_and_closure_suffix() {
        assert_eq!(
            bare_name("byroredux::systems::wander::make_wander_system::{{closure}}"),
            "make_wander_system"
        );
        assert_eq!(
            bare_name("byroredux_scripting::cleanup::event_cleanup_system"),
            "event_cleanup_system"
        );
    }

    #[test]
    #[should_panic(expected = "is not in the built schedule")]
    fn position_panics_on_a_name_the_schedule_does_not_hold() {
        BuiltSchedule::new().position("audio");
    }

    /// #7558 — the scheduler warns on a repeated name to catch an accidental double registration, so a
    /// deliberate second pass takes a name of its own and the boot log stays quiet.
    #[test]
    fn no_system_name_is_registered_twice() {
        let report = super::build_scheduler().access_report();
        let mut seen = std::collections::HashSet::new();
        let repeated: Vec<&str> = report
            .stages
            .iter()
            .flat_map(|stage| stage.systems.iter())
            .map(|row| row.name.as_str())
            .filter(|name| !seen.insert(*name))
            .collect();
        assert!(repeated.is_empty(), "registered twice under one name: {repeated:?}");
    }
}

#[cfg(test)]
mod fragment_activation_order_tests {
    //! SCR-D6-NEW11-01 / #2654 — `quest_fragment_dispatch` is the last
    //! producer of `ActivateEvent` in `Stage::Update`, but most of the
    //! consumers are scheduled before it (and it cannot simply move
    //! earlier: it consumes the `QuestStageAdvanced` markers
    //! `quest_advance_dispatch` emits). Fragment activations are therefore
    //! queued and flushed at the head of the next frame — which only works
    //! while `fragment_activation_flush_system` stays registered ahead of
    //! every consumer.
    //!
    //! This module's guards read the built schedule through [`schedule_order`],
    //! not the registration text.

    use super::schedule_order::{bare_name, BuiltSchedule};
    use byroredux_core::ecs::Stage;

    /// #7321 — `door_motion_system` reads the `TwoStateTransitionBatch` that `two_state_activator_system`
    /// drains at the head of every run, and writes the `DefaultActivation` verdicts the activator reads the
    /// same frame, so it must run before the activator: a transition published in frame N plays in frame N + 1
    /// (`systems/door.rs`). Swapped, the batch is drained before the door sees it and no door ever animates.
    #[test]
    fn door_motion_runs_before_the_activator_that_drains_its_batch() {
        let schedule = BuiltSchedule::new();
        assert!(
            schedule
                .position("door_motion_system")
                .runs_before(schedule.position("two_state_activator_system")),
            "`door_motion_system` must run before `two_state_activator_system`, which drains the transition \
             batch the doors play"
        );
    }

    #[test]
    fn activation_flush_is_scheduled_before_every_activate_event_consumer() {
        let schedule = BuiltSchedule::new();
        let flush = schedule.position("fragment_activation_flush_system");
        // #4712 / #4116 — `container_loot_system` and
        // `mg07_on_activate_dispatch` are real Update-stage consumers too;
        // the former was registered ahead of the flush, so a scripted
        // container/pickup `Activate()` never looted.
        for consumer in [
            "container_loot_system",
            "rumble_on_activate_dispatch",
            "quest_advance_dispatch",
            "two_state_activator_system",
            "mg07_on_activate_dispatch",
            "reference_script_event_system",
            // #7321 — M66 door motion (its activation verdicts), the player's seat, the Oblivion bed and
            // the jail bed read `ActivateEvent` too.
            "door_motion_system",
            "player_seat_system",
            "bed_use_system",
            "jail_bed_system",
        ] {
            assert!(
                flush.runs_before(schedule.position(consumer)),
                "fragment_activation_flush_system must be scheduled before `{consumer}`, or \
                 fragment `<Ref>.Activate()` silently no-ops again (#2654)"
            );
        }

        // And the producer still has to run after the advance that feeds it.
        assert!(
            schedule
                .position("quest_advance_dispatch")
                .runs_before(schedule.position("quest_fragment_dispatch")),
            "quest_fragment_dispatch consumes QuestStageAdvanced and must stay after \
             quest_advance_dispatch"
        );
    }

    /// `HitEvent` is a one-frame marker (`event_cleanup_system` drains it in
    /// Late), so a consumer registered ahead of a producer never sees that
    /// producer's hits: the `Weapon.Fire` projectiles and the `ProcessTrapHit`
    /// flush used to land after `combat_damage_system`, and a dart trap's
    /// darts hurt nobody.
    #[test]
    fn hit_event_consumers_run_after_every_producer() {
        let schedule = BuiltSchedule::new();
        for consumer in [
            "combat_damage_system",
            "hit_event_system",
            // #5991 — a consumer of the marker too: its OnHit delivery
            "reference_script_hit_system",
            // #6293 — the ObScript `OnHit` / `OnHitWith` consumer, split out of
            // `obscript_object_system` so it lands after the producers
            "obscript_hit_system",
        ] {
            for producer in [
                // the VM effect flush (`ProcessTrapHit`) queues inside the script systems,
                // and this system lands the queue as `HitEvent`s (#5872)
                "pending_trap_hit_flush_system",
                "reference_script_event_system",
                "alias_script_event_system",
                "projectile_flight_system",
                "combat_input_system",
                "make_npc_combat_ai_system",
                // #6580 — a mine blast hits every actor in its radius (M43 placed mines)
                "mine_system",
                // #7735 — each attack of a confirmed VATS queue lands here. Neither `vats_mode_system` nor
                // `vats_confirm` raises a hit.
                "vats_playback_system",
            ] {
                assert!(
                    schedule
                        .position(producer)
                        .runs_before(schedule.position(consumer)),
                    "`{consumer}` must run after the `HitEvent` producer `{producer}`"
                );
            }
        }
    }

    /// #7678 — the victim of a landed hit turns on its attacker (`provocation_system`). It reads the
    /// frame's `HitEvent`s, so it follows every producer and drains before `event_cleanup_system`; and it
    /// must follow `combat_damage_system`, which judges a strike's crime *before* the victim is fighting
    /// back (`player_strike_is_crime` treats a victim already fighting the player as self-defence), so a
    /// provocation ahead of it would let the first blow on a bystander go uncharged.
    #[test]
    fn provocation_follows_the_damage_pass_and_precedes_the_hit_cleanup() {
        let schedule = BuiltSchedule::new();
        let provocation = schedule.position("provocation_system");
        assert!(
            schedule.position("combat_damage_system").runs_before(provocation),
            "`provocation_system` must run after `combat_damage_system`, or the first blow is self-defence"
        );
        for producer in [
            "pending_trap_hit_flush_system",
            "projectile_flight_system",
            "combat_input_system",
            "make_npc_combat_ai_system",
            "mine_system",
            "vats_playback_system",
        ] {
            assert!(
                schedule.position(producer).runs_before(provocation),
                "`provocation_system` must run after the `HitEvent` producer `{producer}`"
            );
        }
        assert!(
            provocation.runs_before(schedule.position("event_cleanup_system")),
            "`provocation_system` must read the hits before `event_cleanup_system` drains them"
        );
    }

    /// #7320, #7735 — a console command raises its one-frame markers in the debug server's drain, which
    /// `byroredux_debug_server::start` appends to Late after the whole schedule. It therefore runs after
    /// `event_cleanup_system`: the `ActivateEvent` `script.activate` inserts survives that frame's cleanup and
    /// reaches the next frame's consumers. A drain ordered before the cleanup would have it removed unseen.
    /// Built with the real registration on an ephemeral loopback port, not a text scan.
    #[cfg(feature = "debug-server")]
    #[test]
    fn console_raised_activations_are_queued_after_the_frame_cleanup() {
        let mut scheduler = super::build_scheduler();
        let _server = byroredux_debug_server::start(&mut scheduler, 0)
            .expect("the debug server binds an ephemeral loopback port");
        let schedule = BuiltSchedule::of(&scheduler);
        let drain = schedule.position(byroredux_debug_server::DRAIN_SYSTEM_NAME);
        let cleanup = schedule.position("event_cleanup_system");
        assert!(drain.is_exclusive_in(Stage::Late), "the drain must stay a Late exclusive");
        assert!(
            cleanup.runs_before(drain),
            "the debug drain (where `script.activate` inserts its `ActivateEvent`) must run after \
             `event_cleanup_system`, or the marker is removed before any consumer sees it"
        );
        for consumer in [
            "container_loot_system",
            "rumble_on_activate_dispatch",
            "quest_advance_dispatch",
            "two_state_activator_system",
            "mg07_on_activate_dispatch",
            "reference_script_event_system",
            "door_motion_system",
            "player_seat_system",
            "bed_use_system",
            "jail_bed_system",
        ] {
            assert!(
                schedule.position(consumer).runs_before(drain),
                "`{consumer}` reads the console-raised activation on the next frame, so it must not follow \
                 the drain into Late"
            );
        }
    }

    /// #8041 — the input snapshot refreshes in the first Early exclusive, so
    /// every action consumer sees this frame's edges: VATS and sneak in Early,
    /// the Update gameplay systems, and `player_controller_system` in PrePhysics.
    #[test]
    fn input_snapshot_refreshes_in_early_before_every_action_consumer() {
        let schedule = BuiltSchedule::new();
        let refresh = schedule.position("refresh_action_state_system");
        assert!(
            refresh.is_exclusive_in(Stage::Early),
            "`refresh_action_state_system` must stay an Early exclusive"
        );
        for consumer in [
            "vats_mode_system",
            "sneak_stance_system",
            "combat_input_system",
            "interaction_system",
            "player_seat_system",
            "player_bow_system",
            "player_cast_system",
            "player_controller_system",
        ] {
            assert!(
                refresh.runs_before(schedule.position(consumer)),
                "`{consumer}` reads `ActionState` and must see this frame's refreshed edges"
            );
        }
    }

    /// #8042 — the player controller and the NPC movers write `Transform` in `PrePhysics`, which follows
    /// `PostUpdate`'s propagation (MOT-SIM-007 needs the animation pose propagated before them). Without a pass
    /// after them, `camera_follow_system` and everything else that reads `GlobalTransform` saw those bodies a
    /// frame late. The second pass must be the last row of the stage, so a mover registered later is covered
    /// too, and must precede every reader of the moved poses.
    #[test]
    fn the_second_propagation_runs_after_every_prephysics_mover() {
        const SECOND: &str = "pre_physics_transform_propagation_system";
        let schedule = BuiltSchedule::new();
        let rows = &schedule.stage(Stage::PrePhysics).systems;
        let last = rows.last().expect("PrePhysics holds systems");
        assert_eq!(
            bare_name(&last.name),
            SECOND,
            "the PrePhysics propagation must register after every mover; the last row is `{}`",
            last.name
        );
        assert!(last.is_exclusive, "the PrePhysics propagation must stay an exclusive");

        let second = schedule.position(SECOND);
        assert!(
            schedule
                .position("make_transform_propagation_system")
                .runs_before(schedule.position("player_controller_system")),
            "the PostUpdate pass poses the blocking colliders the controller collides against"
        );
        assert!(
            schedule.position("player_controller_system").runs_before(second),
            "the controller's `Transform` write must be propagated this frame"
        );
        for reader in ["physics_sync_system", "camera_follow_system"] {
            assert!(
                second.runs_before(schedule.position(reader)),
                "`{reader}` reads `GlobalTransform` and must see this frame's mover poses"
            );
        }
    }

    /// #6812 — `VatsState` has one writer, `vats_mode_system`, an Early
    /// exclusive that must run after this frame's `ActionState` edges. The
    /// app loop's `dt` scaling reads it before the tick, so the world freeze
    /// trails the enter/exit edge by one frame. That lag is intentional and
    /// pinned here, like `WindField`'s. Every `player_can_act` consumer runs
    /// in Update or later (or in PrePhysics for `player_controller_system`)
    /// and sees this frame's mode.
    #[test]
    fn vats_mode_is_written_after_the_early_movement_gate_and_before_its_action_consumers() {
        let schedule = BuiltSchedule::new();
        let writer = schedule.position("vats_mode_system");
        assert!(
            writer.is_exclusive_in(Stage::Early),
            "`vats_mode_system` must stay an Early exclusive (it runs after this frame's \
             `ActionState` edges)"
        );
        // player_controller_system moved to PrePhysics (MOT-SIM-007), so it now runs
        // AFTER vats_mode_system. The movement gate reads THIS frame's VatsState,
        // eliminating the previous one-frame lag.
        assert!(
            writer.runs_before(schedule.position("player_controller_system")),
            "`vats_mode_system` (Early) must run before `player_controller_system` (PrePhysics)"
        );
        for consumer in ["combat_input_system", "interaction_system"] {
            assert!(
                writer.runs_before(schedule.position(consumer)),
                "`{consumer}` gates on `player_can_act` and must see this frame's VatsState"
            );
        }
    }

    /// #5872 — the queue is flushed after the script systems that fill it.
    #[test]
    fn trap_hit_flush_runs_after_the_script_systems_that_queue_into_it() {
        let schedule = BuiltSchedule::new();
        let flush = schedule.position("pending_trap_hit_flush_system");
        for producer in [
            "reference_script_event_system",
            "alias_script_event_system",
            "quest_fragment_dispatch",
        ] {
            assert!(
                schedule.position(producer).runs_before(flush),
                "`{producer}` must run before the trap-hit flush"
            );
        }
    }

    #[test]
    fn extension_event_adapters_run_before_transient_cleanup() {
        const CLEANUP: &str = "event_cleanup_system";
        const SETTING_APPLY: &str = "extension_setting_write_apply_system";
        const CUSTOM: &str = "extension_custom_event_dispatch_system";
        const CATALOG: &str = "extension_content_catalog_sync_system";
        const INPUT_BINDINGS: &str = "extension_input_bindings_sync_system";
        const LEGACY: &str = "legacy_obscript_load_order_system";
        const PAPYRUS: &str = "papyrus_provider_system";
        const ACTIVATION: &str = "extension_activation_dispatch_system";

        let schedule = BuiltSchedule::new();
        for (earlier, later) in [
            ("extension_engine_settings_sync_system", CUSTOM),
            (CATALOG, CUSTOM),
            (CATALOG, INPUT_BINDINGS),
            (INPUT_BINDINGS, LEGACY),
            (CATALOG, LEGACY),
            (LEGACY, PAPYRUS),
            (LEGACY, CLEANUP),
            (PAPYRUS, CLEANUP),
            (CUSTOM, ACTIVATION),
            (CUSTOM, CLEANUP),
            (ACTIVATION, CLEANUP),
            ("extension_cell_load_dispatch_system", CLEANUP),
            ("extension_equipment_dispatch_system", CLEANUP),
            // #7653 — an item script's equipment change is appended while it runs.
            ("obscript_item_system", "extension_equipment_dispatch_system"),
            ("extension_input_dispatch_system", CLEANUP),
            ("extension_session_dispatch_system", CLEANUP),
            ("extension_hit_dispatch_system", CLEANUP),
            ("extension_update_dispatch_system", SETTING_APPLY),
            (SETTING_APPLY, CLEANUP),
        ] {
            assert!(
                schedule
                    .position(earlier)
                    .runs_before(schedule.position(later)),
                "`{earlier}` must run before `{later}`: extension callbacks must run before \
                 transient marker cleanup"
            );
        }
    }

    /// #7481 — spoken fragments can equip items during Late, before the same-frame
    /// consumers read the batch and event cleanup removes it.
    #[test]
    fn dialogue_equipment_events_reach_consumers_before_cleanup() {
        let schedule = BuiltSchedule::new();
        let dialogue = schedule.position("make_npc_dialogue_selection_system");
        let cleanup = schedule.position("event_cleanup_system");
        for name in [
            "papyrus_provider_system",
            "equipment_appearance_system",
            "extension_equipment_dispatch_system",
            "obscript_item_system",
        ] {
            let consumer = schedule.position(name);
            assert!(dialogue.runs_before(consumer), "dialogue must produce equipment events before `{name}` reads them");
            assert!(consumer.runs_before(cleanup), "`{name}` must read equipment events before cleanup");
        }
    }

    /// #7732 — an item script appends to the item and equipment batches while it runs, so every
    /// reader of them runs after the item system, which itself follows the other Late emitter.
    #[test]
    fn item_script_equipment_events_reach_every_reader() {
        let schedule = BuiltSchedule::new();
        let items = schedule.position("obscript_item_system");
        assert!(schedule.position("make_npc_dialogue_selection_system").runs_before(items));
        for reader in [
            "papyrus_provider_system",
            "equipment_appearance_system",
            "extension_equipment_dispatch_system",
            "event_cleanup_system",
        ] {
            assert!(items.runs_before(schedule.position(reader)), "`{reader}` must read after the item scripts");
        }
    }

    /// #3952 — the scene→quest→continuation chain is load-bearing and was
    /// unpinned: `activation_flush_is_scheduled_before_every_activate_event_consumer`
    /// above covers only the flush/`quest_advance` half.
    ///
    /// Each link is a real data dependency, not a stylistic order:
    /// `scene_playback` emits the scene beats that
    /// `scene_fragment_dispatch` turns into fragments;
    /// `quest_fragment_dispatch` consumes the `QuestStageAdvanced` those
    /// produce; and `fragment_continuation` resumes tails that the two
    /// dispatchers suspend at a provider barrier. Reorder any pair and
    /// the downstream system reads an empty queue for a frame — silent,
    /// and invisible to every other test. #3739's 750-line move and
    /// #3855's file split are exactly the edit class that does this
    /// without anyone noticing.
    #[test]
    fn scene_and_fragment_dispatch_chain_stays_in_dependency_order() {
        let schedule = BuiltSchedule::new();
        let scene_playback = schedule.position("scene_playback_system");
        let scene_fragment = schedule.position("scene_fragment_dispatch_system");
        let quest_fragment = schedule.position("quest_fragment_dispatch");
        let continuation = schedule.position("fragment_continuation_system");

        assert!(
            scene_playback.runs_before(scene_fragment),
            "scene_fragment_dispatch consumes what scene_playback emits"
        );
        assert!(
            scene_fragment.runs_before(quest_fragment),
            "quest_fragment_dispatch consumes the QuestStageAdvanced markers \
             scene_fragment_dispatch can produce"
        );
        assert!(
            quest_fragment.runs_before(continuation),
            "fragment_continuation resumes tails suspended by the dispatchers, \
             so it must run after both of them in the same frame"
        );
    }

    /// #3952 — `event_cleanup_system` drains the transient marker
    /// components every other system keys on, so it must be the last
    /// `Stage::Late` exclusive registered. The extension test above pins
    /// it against a hand-listed set of consumers; this pins it against
    /// *every* Late exclusive, including ones added later that nobody
    /// thinks to add to that list.
    #[test]
    fn transient_cleanup_is_the_last_late_exclusive() {
        let schedule = BuiltSchedule::new();
        let exclusives: Vec<&str> = schedule
            .stage(Stage::Late)
            .systems
            .iter()
            .filter(|row| row.is_exclusive)
            .map(|row| bare_name(&row.name))
            .collect();
        assert!(
            exclusives.len() > 5,
            "expected to inspect the Late exclusives, found {exclusives:?}"
        );
        assert_eq!(
            exclusives.last().copied(),
            Some("event_cleanup_system"),
            "event_cleanup_system must be the last Late exclusive, or the markers it drains are \
             gone before the systems after it read them: {exclusives:?}"
        );
    }
}

#[cfg(test)]
mod ambient_locomotion_default_on_tests {
    //! M42.10 — ambient AI locomotion (sandbox seat + the six procedures +
    //! walk-cycle playback) is registered unconditionally with a single
    //! `BYRO_NO_AI_LOCOMOTION` kill-switch. The seven per-procedure opt-in
    //! variables (`BYRO_SANDBOX_SIT` / `BYRO_WANDER` / `BYRO_TRAVEL` /
    //! `BYRO_FOLLOW` / `BYRO_ESCORT` / `BYRO_GUARD` / `BYRO_PATROL`) are
    //! gone: a stale reference would silently reintroduce a partial gate,
    //! and dropping the kill-switch itself would leave no escape hatch when
    //! a content regression needs isolating from AI motion. Walk playback
    //! must also register *after* the six movers — it classifies motion
    //! from this frame's final position.

    const BOOT_SRC: &str = crate::boot::SOURCES;

    #[test]
    fn locomotion_registers_behind_the_single_kill_switch() {
        let setup = BOOT_SRC
            .split("mod ambient_locomotion_default_on_tests")
            .next()
            .expect("split always yields a first segment");

        assert!(
            setup.contains("std::env::var_os(\"BYRO_NO_AI_LOCOMOTION\")"),
            "the BYRO_NO_AI_LOCOMOTION kill-switch is missing from \
             boot/schedule/mod.rs (`ai_locomotion_enabled`) — ambient \
             locomotion would have no off switch"
        );
        for stale_gate in [
            "BYRO_SANDBOX_SIT",
            "BYRO_WANDER",
            "BYRO_TRAVEL",
            "BYRO_FOLLOW",
            "BYRO_ESCORT",
            "BYRO_GUARD",
            "BYRO_PATROL",
        ] {
            assert!(
                !setup.contains(stale_gate),
                "{stale_gate} is still read in boot/schedule/ — M42.10 replaced \
                 the per-procedure opt-in gates with the single BYRO_NO_AI_LOCOMOTION \
                 kill-switch; a leftover gate re-splits the rollout"
            );
        }
    }

    /// #4709 — the kill switch is documented as the AI-motion debugging aid,
    /// so the block it gates must hold exactly the nine motion systems.
    ///
    /// Scope boundary (decided on #5430): the switch covers *ambient*
    /// AI-package motion. Combat chase (`npc_combat_ai_system`) and scripted
    /// scene/cinematic motion (`cinematic_horse_route_system`, scene
    /// walks) also call `step_toward` but are deliberately OUTSIDE it —
    /// combat is not ambient AI (#4709), and gating scene motion could hang
    /// scenes waiting on actors that never arrive. The exact-list assertion
    /// below keeps them from drifting into the block unnoticed.
    /// The pin above only checked that the env var is read, which is how
    /// combat feedback ended up inside the block unnoticed: isolating
    /// motion silently muted P2 combat takes and sounds.
    #[test]
    fn locomotion_kill_switch_gates_exactly_the_motion_systems() {
        // Scan PrePhysics, PostUpdate/ambient_ai, and Update/forcegreet for the BYRO_NO_AI_LOCOMOTION block
        let pre_physics_src = include_str!("pre_physics.rs");
        let post_update_src = include_str!("post_update/ambient_ai.rs");
        let forcegreet_src = include_str!("update/quest_scene/forcegreet.rs");
        
        fn scan_block(src: &str) -> Vec<&str> {
            let open = "if locomotion_enabled {\n";
            let start = src
                .find(open)
                .expect("the BYRO_NO_AI_LOCOMOTION block is missing");
            let body = &src[start + open.len()..];
            let end = body
                .find("\n    }\n")
                .expect("the locomotion block closes at function-body indentation");
            let block = &body[..end];
            
            let marker = "make_";
            block
                .match_indices(marker)
                .map(|(at, _)| {
                    let name = &block[at + marker.len()..];
                    &name[..name.find('(').expect("a system constructor call")]
                })
                .collect()
        }
        
        let mut gated: Vec<&str> = Vec::new();
        gated.extend(scan_block(pre_physics_src));
        gated.extend(scan_block(post_update_src));
        
        gated.sort_unstable();
        assert_eq!(
            gated,
            [
                "eat_sleep_system",
                "escort_system",
                "find_package_system",
                "flee_package_system",
                "follow_system",
                "guard_system",
                "npc_walk_animation_system",
                "patrol_system",
                "sandbox_seat_system",
                "travel_system",
                "wander_system",
            ],
            "BYRO_NO_AI_LOCOMOTION must gate exactly the AI-motion systems"
        );
        // #5430 — the force-greet walk step is Update-stage, so it is gated
        // by threading the same switch into its constructor rather than by
        // sitting in the block; pin that it does not go back to ungated.
        assert!(
            forcegreet_src.contains("make_forcegreet_system(super::ai_locomotion_enabled())"),
            "the force-greet walk step must take the BYRO_NO_AI_LOCOMOTION \
             kill switch (boot/schedule/update/)"
        );
        // Combat feedback registers in pre_physics.rs and, by the exact list
        // above, outside the block.
        assert!(
            pre_physics_src.contains("make_combat_feedback_system"),
            "combat feedback must be registered in pre_physics.rs"
        );
    }

    /// Unlike the two text pins above, this reads the built schedule: walk
    /// playback's order against the movers holds whichever file registers them.
    /// The movers register only while `BYRO_NO_AI_LOCOMOTION` is unset, so run
    /// this test without it. Every system in the kill-switch block that writes
    /// `Transform` is listed (#7703: the sandbox seat snap was the one missing).
    #[test]
    fn walk_animation_registers_after_every_mover() {
        let schedule = super::schedule_order::BuiltSchedule::new();
        let walk_anim = schedule.position("npc_walk_animation_system");
        for mover in [
            // #7703 — the seat snap writes `Transform` too (`sandbox.rs`), and registers first.
            "sandbox_seat_system",
            "wander_system",
            "travel_system",
            "follow_system",
            "escort_system",
            "guard_system",
            "flee_package_system",
            "find_package_system",
            "patrol_system",
            // #5430 — the Eat/Sleep walk-then-seat mover.
            "eat_sleep_system",
        ] {
            assert!(
                schedule.position(mover).runs_before(walk_anim),
                "{mover} must run before npc_walk_animation_system — the \
                 walk classifier reads this frame's post-locomotion position"
            );
        }
    }

    /// #8043 — walk playback's take and release-restore write the actor's
    /// `AnimationPlayer` without looking for a combat take, so combat feedback
    /// writes last. The `PrePhysics` move left it in `PostUpdate`, a stage
    /// ahead. Behaviour: `combat_anim`'s `with_walk_playback` tests. Like the
    /// guard above, run this without `BYRO_NO_AI_LOCOMOTION`.
    #[test]
    fn combat_feedback_registers_after_walk_animation() {
        let schedule = super::schedule_order::BuiltSchedule::new();
        assert!(
            schedule
                .position("npc_walk_animation_system")
                .runs_before(schedule.position("make_combat_feedback_system")),
            "combat feedback must run after npc_walk_animation_system, or a walk take or \
             restore overwrites a stagger installed the same frame"
        );
    }
}

#[cfg(test)]
mod scheduler_timings_gate_tests {
    //! PERF-D1-01 / #2166 — the per-system wall-time tracker is armed by
    //! the *presence* of `SchedulerSystemTimings` in the world. Inserting
    //! it unconditionally at world setup (as this file did before #2166)
    //! silently defeats the #1647 gate: every registered system then pays
    //! an `Instant::now()` plus a shared-`Mutex` push on every frame of
    //! the shipping binary, for a consumer that samples at ≤ 2 Hz.
    //!
    //! Static source checks rather than a live `setup_world` call — the
    //! full boot path wants a Vulkan device and on-disk game data, which
    //! is out of `cargo test` scope. Mirrors the renderer crate's
    //! `include_str!` convention for pinning a source-level invariant.

    const BOOT_SRC: &str = crate::boot::SOURCES;

    /// The only `SchedulerSystemTimings` insert in `boot/schedule/` must sit
    /// behind the `BYRO_PROFILE` env gate.
    #[test]
    fn scheduler_timings_insert_is_env_gated() {
        // Ignore this test module's own mentions of the type name.
        let setup = BOOT_SRC
            .split("mod scheduler_timings_gate_tests")
            .next()
            .expect("split always yields a first segment");

        let inserts: Vec<&str> = setup
            .lines()
            .filter(|l| l.contains("insert_resource") && l.contains("SchedulerSystemTimings"))
            .collect();
        assert_eq!(
            inserts.len(),
            1,
            "expected exactly one SchedulerSystemTimings insert in boot/schedule/, found {}: {:?}",
            inserts.len(),
            inserts,
        );

        let gate = setup
            .find("if std::env::var_os(\"BYRO_PROFILE\").is_some() {")
            .expect(
                "boot/schedule/ must gate the SchedulerSystemTimings insert on BYRO_PROFILE — an \
                 unconditional insert re-arms the scheduler tracker every frame (#2166)",
            );
        let insert = setup
            .find("insert_resource(byroredux_core::ecs::SchedulerSystemTimings::default())")
            .expect("SchedulerSystemTimings insert not found in boot/schedule/");
        assert!(
            insert > gate,
            "the SchedulerSystemTimings insert must appear inside the BYRO_PROFILE gate, \
             not before it (#2166)"
        );
    }

    /// The lazy arm-on-overlay-open path lives in the winit event handler —
    /// `main.rs` until #2731 split it out, `app_events.rs` since. Without it
    /// a normal (non-`BYRO_PROFILE`) run could never populate the Metrics
    /// panel at all. Pin that the fallback exists.
    #[test]
    fn overlay_open_arms_the_tracker_lazily() {
        const EVENT_SRC: &str = include_str!("../../app_events.rs");
        assert!(
            EVENT_SRC.contains("SchedulerSystemTimings::default()"),
            "app_events.rs must insert SchedulerSystemTimings when the F3 debug overlay \
             first opens — boot/schedule/ no longer does it unconditionally (#2166)"
        );
    }
}

#[cfg(test)]
mod scheduler_access_report_tests {
    //! #3111 / ECS-2026-08-20-01 — `install_runtime_registries`'s
    //! `known_conflict_count() == 0` / `undeclared_parallel_count() == 0`
    //! / `unknown_pair_count() == 0` guards only run inside a live
    //! `App::new()` boot (Vulkan device + on-disk game data), so they were
    //! never exercised by `cargo test` — a regression could sit green in CI
    //! indefinitely. `build_scheduler()` itself needs neither: it's a pure
    //! `() -> Scheduler` builder (extracted verbatim from `App::new` in
    //! #1670), so the same guard checks can run directly here.
    //!
    //! This is the honest-declaration half of #3111's fix, not the
    //! scheduling half — `weather_system` moved to
    //! `add_exclusive_with_access` and `player_controller_system` gained
    //! the `WindField` read declaration in the same change (`boot/schedule/`
    //! `build_scheduler`, see the `#3111` comment there). Without a real
    //! `cargo test` assertion, a future regression that re-declared
    //! `weather_system` as parallel (or dropped the `WindField` read) would
    //! only be caught by a debug build actually booting the engine.
    use super::build_scheduler;

    #[test]
    fn build_scheduler_reports_zero_access_conflicts() {
        let scheduler = build_scheduler();
        let report = scheduler.access_report();
        assert_eq!(
            report.undeclared_parallel_count(),
            0,
            "an undeclared parallel system slipped into the schedule — use \
             add_to_with_access instead of add_to"
        );
        assert_eq!(
            report.known_conflict_count(),
            0,
            "declared access conflict between two parallel same-stage systems \
             — make one side exclusive or split the access (see sys.accesses); \
             this is the guard #3111's WindField race would have tripped had \
             the read been declared without also serializing weather_system"
        );
        assert_eq!(
            report.unknown_pair_count(),
            0,
            "unknown (undeclared) parallel pairing detected — declare both sides' access"
        );
    }
}

/// #3951 / #4064 — a declared system's `Access` must not under-report what
/// its body actually acquires.
///
/// Two populations, for two different reasons.
///
/// **Parallel systems (`add_to_with_access`) — the load-bearing set.**
/// `install_runtime_registries`'s three release assertions are the
/// construction-time deadlock proof for every same-stage parallel batch, and
/// that proof is only as sound as the declarations the analyzer reads. An
/// under-declared parallel system yields `known_conflict_count() == 0` while
/// a real write/write overlap sits in the batch. #4064: the check below used
/// to cover *only* the two exclusives, i.e. exactly the population where a
/// declaration changes nothing.
///
/// **Exclusive systems (`add_exclusive_with_access`).** These do not affect
/// scheduling today (the analyzer only walks parallel-stage pairs), so an
/// under-declaration is not a deadlock vector. But their stated purpose
/// (#3473) is to be the thing compared against if either is ever promoted to
/// a parallel lane — and a declaration naming four of the thirteen types its
/// body acquires defeats exactly that, silently, at the moment it would
/// matter most.
///
/// Static source check, matching this file's existing `include_str!`
/// convention: the bodies live in other crates, and running them wants a live
/// `World` with a provider runtime installed.
#[cfg(test)]
mod system_access_declaration_tests {
    use crate::acquisition_scan::{self as acquisitions, Acquired, Mode};

    const BOOT_SRC: &str = crate::boot::SOURCES;
    const EXECUTE_SRC: &str =
        include_str!("../../../../crates/scripting/src/papyrus_provider/execute.rs");
    const OBSCRIPT_SRC: &str = include_str!("../../../../crates/scripting/src/obscript_runtime.rs");
    const EVENTS_SRC: &str = include_str!("../../../../crates/scripting/src/events.rs");

    const CHARACTER_SRC: &str = include_str!("../../systems/character.rs");
    const CAMERA_SRC: &str = include_str!("../../systems/camera.rs");
    const INTERACTION_SRC: &str = include_str!("../../interaction.rs");
    const INPUT_ACTIONS_SRC: &str = include_str!("../../input_actions.rs");
    const TIMER_SRC: &str = include_str!("../../../../crates/scripting/src/timer.rs");
    const ANIMATION_SRC: &str = include_str!("../../systems/animation.rs");
    const CORE_SYSTEMS_SRC: &str = include_str!("../../../../crates/core/src/ecs/systems.rs");
    const PHYSICS_SYNC_SRC: &str = include_str!("../../../../crates/physics/src/sync.rs");
    const AUDIO_SRC: &str = include_str!("../../systems/audio.rs");
    const DEBUG_SRC: &str = include_str!("../../systems/debug.rs");
    const METRICS_SRC: &str = include_str!("../../systems/metrics.rs");
    // #4994 — cross-file hops the within-file follower cannot reach.
    const WATER_SRC: &str = include_str!("../../../../crates/physics/src/water.rs");
    /// Every production file of `combat/`, so the scan can follow a call from one into another.
    const COMBAT_SRC: &str = concat!(
        include_str!("../../combat/mod.rs"), "\n",
        include_str!("../../combat/common.rs"), "\n",
        include_str!("../../combat/damage.rs"), "\n",
        include_str!("../../combat/death.rs"), "\n",
        include_str!("../../combat/defense.rs"), "\n",
        include_str!("../../combat/experience.rs"), "\n",
        include_str!("../../combat/input.rs"), "\n",
        include_str!("../../combat/throwing.rs"), "\n",
        include_str!("../../combat/critical.rs"), "\n",
    );
    const LIMBS_SRC: &str = include_str!("../../limbs.rs");
    const VATS_COMPONENTS_SRC: &str = include_str!("../../components/vats.rs");
    const COMBAT_AI_SRC: &str = include_str!("../../systems/combat_ai.rs");
    const LOOT_SRC: &str = include_str!("../../inventory/loot.rs");
    const CRIME_SRC: &str = include_str!("../../crime.rs");
    // #6701 — the subsystem files whose `fn(Access) -> Access` a registration
    // hands to `Access::with`. The guard follows a `.with(path)` into these;
    // a `.with` into a file not listed here leaves its types undeclared, which
    // the guard reports.
    const DELEGATED_ACCESS_SRC: &str = concat!(
        include_str!("../../../../crates/scripting/src/crime_faction.rs"),
        include_str!("../../../../crates/scripting/src/crime_gold.rs"),
        include_str!("../../../../crates/scripting/src/ownership.rs"),
        include_str!("../../../../crates/scripting/src/perk_entry_points.rs"),
    );
    const ARMOR_SRC: &str = include_str!("../../armor.rs");
    const CRAFTING_SRC: &str = include_str!("../../crafting.rs");
    const LOCKPICK_SRC: &str = include_str!("../../lockpick.rs");
    const SMITHING_SRC: &str = include_str!("../../smithing.rs");
    const AI_PACKAGE_SRC: &str = include_str!("../../npc_spawn/ai_package.rs");
    const ANIM_CONVERT_SRC: &str = include_str!("../../anim_convert.rs");
    // #5307 — the spoken-INFO fragment path: the bin system calls into the
    // scripting crate (apply_spoken_info_fragment → apply_fragment_guard_free),
    // whose deferred-effects flush writes the fragment queues and, on a dirty
    // frame, SceneActorBindings via the scene.rs helper.
    const NPC_DIALOGUE_SRC: &str = include_str!("../../systems/npc_dialogue.rs");
    const FRAGMENT_SYSTEMS_SRC: &str =
        include_str!("../../../../crates/scripting/src/fragment/systems.rs");
    // #5468 — effects.rs is split into effects/*; the scan walks the
    // callees of `apply_fragment_guard_free` (in `deferred.rs`) across the
    // family files, so it reads the whole directory, not one fragment.
    const FRAGMENT_EFFECTS_SRC: &str = concat!(
        include_str!("../../../../crates/scripting/src/fragment/effects.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/actor_lists.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/actor_values.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/ai_combat.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/deferred.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/evaluate.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/guards.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/inventory.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/location_alias.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/lock.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/messages.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/placement.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/player_control.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/player_stats.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/quest_scoped.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/quest_vars.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/reference_state.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/resolve.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/scene.rs"),
        include_str!("../../../../crates/scripting/src/fragment/effects/vehicle_cinematic.rs"),
    );
    const EQUIPMENT_SRC: &str = include_str!("../../../../crates/scripting/src/equipment.rs");
    /// Leveled lists read their chance-none global through `live_value`, from inside a closure the callee
    /// walk does not enter (#8119).
    const GLOBALS_SRC: &str = include_str!("../../../../crates/scripting/src/globals.rs");
    const CORE_HIERARCHY_SRC: &str = include_str!("../../../../crates/core/src/ecs/hierarchy.rs");
    const PLAYER_CONTROL_SRC: &str = include_str!("../../../../crates/scripting/src/player_control.rs");
    const EXTENSION_SYSTEMS_SRC: &str = include_str!("../../extensions/systems.rs");
    const EXTENSION_CAPTURE_SRC: &str = include_str!("../../extensions/capture.rs");
    const EXTENSION_COMMANDS_SRC: &str = include_str!("../../extensions/commands.rs");
    const VM_MOD_EVENTS_SRC: &str = include_str!("../../../../crates/scripting/src/fragment/mod_events.rs");
    const PAPYRUS_PROVIDER_IR_SRC: &str = include_str!("../../../../crates/scripting/src/papyrus_provider/ir.rs");
    const BLEEDOUT_SRC: &str = include_str!("../../../../crates/scripting/src/bleedout.rs");
    const SCRIPTING_SCENE_SRC: &str = include_str!("../../../../crates/scripting/src/scene.rs");
    // #5414 — `apply_selection`'s hops out of npc_dialogue.rs: the voice
    // resolver lives in dialogue_voice.rs and the AHEL raise in
    // story_events.rs. Both are invisible to the same-file callee walk,
    // so they are listed explicitly like every other cross-file hop.
    const DIALOGUE_VOICE_SRC: &str = include_str!("../../systems/dialogue_voice.rs");
    const STORY_EVENTS_SRC: &str = include_str!("../../systems/story_events.rs");
    const STORY_MANAGER_SRC: &str = include_str!("../../../../crates/scripting/src/story_manager.rs");
    const OBSCRIPT_STATE_SRC: &str = include_str!("../../../../crates/scripting/src/obscript_state.rs");
    // #7318 — `note_death`'s player-kill arm: the misc-stat bump and the Kill challenge.
    const OBSCRIPT_MORE_SRC: &str = include_str!("../../../../crates/scripting/src/obscript_more.rs");
    const CHALLENGES_SRC: &str = include_str!("../../../../crates/scripting/src/challenges.rs");
    // #7318 — the interaction prompt's rest / jail-bed check.
    const JAIL_SRC: &str = include_str!("../../../../crates/scripting/src/jail.rs");
    const OBLIVION_REST_SRC: &str = include_str!("../../oblivion_rest.rs");
    // #7319 — the newer declared exclusives and their cross-file hops.
    const DETECTION_TICK_SRC: &str = include_str!("../../detection/tick.rs");
    const STANCE_SRC: &str = include_str!("../../systems/stance.rs");
    const PLAYER_CAST_SRC: &str = include_str!("../../player_cast.rs");
    const PROJECTILES_SRC: &str = include_str!("../../systems/projectiles.rs");
    const BOW_SRC: &str = include_str!("../../bow.rs");
    const PLAYER_SEAT_SRC: &str = include_str!("../../player_seat.rs");
    const FACTION_HOSTILITY_SRC: &str = include_str!("../../systems/faction_hostility.rs");
    const NOTIFICATIONS_SRC: &str = include_str!("../../notifications.rs");
    const MUSIC_SRC: &str = include_str!("../../music/mod.rs");
    const SKILL_USE_EMIT_SRC: &str = include_str!("../../skill_use_emit.rs");
    const OBLIVION_SKILL_USE_SRC: &str = include_str!("../../../../crates/scripting/src/oblivion_skill_use.rs");
    // #5069 — equipment_appearance_system's mid-life gear-import hop lives
    // in npc_spawn/loot_appearance.rs; exclusive rows are invisible to the
    // PARALLEL_SYSTEMS proof, so it gets its own scan below.
    const LOOT_APPEARANCE_SRC: &str = include_str!("../../npc_spawn/loot_appearance.rs");
    // #5649 — the INFO speaker/condition gate routes through the scripting
    // crate's condition evaluator (cross-crate, invisible to the callee
    // walk), and its dispatcher reads a dozen storages/resources the row
    // never declared — including the `StoryManagerRng` write
    // `GetRandomPercent` takes.
    // #5804 — condition.rs is now a hub; the evaluator family it held lives
    // in condition/{eval,context,catalog,requirement}.rs. The concat keeps
    // the callee walk whole across the split (same rule as
    // SCRIPTING_FRAGMENT_SRC above): pointing it at any single file would
    // silently narrow the scan to whichever fragment landed there. catalog.rs
    // goes LAST because its trailing `#[cfg(test)]` rows-walk module is where
    // `production()` splits the text — everything the walk needs precedes it.
    /// The perk compositions combat calls, which lend the weapon subject (PERK-SUB-002).
    const PERK_ENTRY_POINTS_SRC: &str =
        include_str!("../../../../crates/scripting/src/perk_entry_points.rs");
    const CONDITION_SRC: &str = concat!(
        include_str!("../../../../crates/scripting/src/condition/eval.rs"),
        include_str!("../../../../crates/scripting/src/condition/eval/actor.rs"),
        include_str!("../../../../crates/scripting/src/condition/eval/global.rs"),
        include_str!("../../../../crates/scripting/src/condition/eval/reference.rs"),
        include_str!("../../../../crates/scripting/src/condition/context.rs"),
        include_str!("../../../../crates/scripting/src/condition/requirement.rs"),
        include_str!("../../../../crates/scripting/src/condition/catalog.rs"),
    );

    /// #5804 — every production file under `condition/` is in
    /// [`CONDITION_SRC`] (the #3854 rule): a file left out is code the
    /// callee walk stops reading while it still reports green. Walked, not
    /// listed, so the file nobody wrote down is the one it catches.
    #[test]
    fn condition_src_covers_every_condition_file() {
        assert_source_covers_directory("CONDITION_SRC", "condition", 7);
    }

    #[test]
    fn fragment_effects_src_covers_every_effect_file() {
        assert_source_covers_directory("FRAGMENT_EFFECTS_SRC", "fragment/effects", 19);
    }

    fn assert_source_covers_directory(concat_name: &str, directory: &str, minimum_files: usize) {
        let this_file = include_str!("mod.rs");
        let signature = format!("const {concat_name}: &str = concat!(");
        let (_, concat) = this_file
            .split_once(&signature)
            .unwrap_or_else(|| panic!("the {concat_name} concat! must exist"));
        let concat = concat.split_once(");").expect("the concat! is closed").0;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/scripting/src")
            .join(directory);
        let mut dirs = vec![root.clone()];
        let mut checked = 0usize;
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).expect("the scripting source directory is readable") {
                let path = entry.expect("readable dir entry").path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let relative = path.strip_prefix(&root).expect("under the scripting source directory");
                let relative = relative.to_str().expect("UTF-8 path").replace('\\', "/");
                if !relative.ends_with(".rs") || relative == "tests.rs" {
                    continue;
                }
                assert!(
                    concat.contains(&format!("src/{directory}/{relative}\")")),
                    "{directory}/{relative} is missing from {concat_name}"
                );
                checked += 1;
            }
        }
        assert!(checked >= minimum_files, "expected the {directory}/ files, walked {checked}");
    }

    /// `player_controller_system`'s acquisition surface. It runs exclusive in
    /// `Stage::PrePhysics` (MOT-SIM-007), and its declaration stays checked.
    /// It branches on `PlayerMode` into `fly_camera_system` /
    /// `character_controller_system`; the input snapshot is refreshed earlier
    /// in `Stage::Early` by `refresh_action_state_system` (#8041).
    const PLAYER_CONTROLLER_SURFACE: &[(&str, &str)] = &[
        (CHARACTER_SRC, "player_controller_system"),
        (CAMERA_SRC, "fly_camera_system"),
        // #4994 — cross-file hops out of character.rs.
        (COMBAT_SRC, "queue_dead_actor_reconciliation"),
        (PHYSICS_SYNC_SRC, "set_kinematic_translation"),
        (PHYSICS_SYNC_SRC, "set_linear_velocity"),
        (WATER_SRC, "weather_wave_adjustment"),
        // #5641 — the drowning death (`character.rs`) raises the KILL
        // story event (#5434): the `StoryEvent` write plus the
        // `resolve_current_lctn` cell-context reads live in
        // story_events.rs, a different file from the callee walk.
        (STORY_EVENTS_SRC, "raise_kill_story_event"),
        // #6447 — and `raise_kill_story_event` funnels into the scripting
        // crate's `raise_story_event`, whose collision arm appends to
        // `PendingScriptStoryEvents` (no turbofish at the call site).
        (STORY_MANAGER_SRC, "raise_story_event"),
        // #6217 — `raise_death_event` funnels into the scripting crate's
        // `note_death` (d1b298921): the kill record write and the victim's
        // identity reads.
        (OBSCRIPT_STATE_SRC, "note_death"),
        // CONC-6 — the crippled-leg speed multiplier (VATS-LIMB-006):
        // `LimbEffects` and the player's `ActorValues`.
        (LIMBS_SRC, "locomotion_mult"),
        (LIMBS_SRC, "crippled_leg_mult"),
        (VATS_COMPONENTS_SRC, "actor_time_scale"),
        (LIMBS_SRC, "crippled_legs"),
        // PERK-HOOK-014 — FNV *Modify Run Speed*.
        (PERK_ENTRY_POINTS_SRC, "compose_run_speed_mult"),
        // #7363 — the fall and jump paths (#7051 / #7056): `on_jump` / `on_fall` feed Acrobatics
        // through scripting's `queue_skill_use` (`CharacterRuleset` read, `PendingSkillUse` write),
        // and `fall_landing` resolves the skill through `detection::actor_value`
        // (`ActorValueNames`, then `ActorValues`).
        (SKILL_USE_EMIT_SRC, "on_jump"),
        (SKILL_USE_EMIT_SRC, "on_fall"),
        (OBLIVION_SKILL_USE_SRC, "queue_skill_use"),
        (DETECTION_TICK_SRC, "actor_value"),
    ];

    /// The eight `add_to_with_access` registrations, each mapped to the
    /// function bodies that make up its acquisition surface.
    ///
    /// Two of them are factories or dispatchers whose own body acquires almost
    /// nothing: `make_animation_system` is a factory whose closure calls
    /// `animation_system_inner`, and `physics_sync_system` fans out to
    /// same-file phase helpers. Calls are followed automatically *within a
    /// listed file*; a hop into a different file is listed here explicitly
    /// rather than followed, because an unbounded cross-file follower matches
    /// on bare function names and walks into unrelated code — that
    /// over-approximation was measured during the audit and produced pure
    /// noise.
    const PARALLEL_SYSTEMS: &[(&str, &[(&str, &str)])] = &[
        ("timer_tick_system", &[(TIMER_SRC, "timer_tick_system")]),
        (
            "make_animation_system",
            &[
                (ANIMATION_SRC, "animation_system_inner"),
                // #4994 — the subtree name map walks `Children`.
                (ANIM_CONVERT_SRC, "build_subtree_name_map"),
            ],
        ),
        (
            "make_transform_propagation_system",
            &[(CORE_SYSTEMS_SRC, "make_transform_propagation_system")],
        ),
        (
            "physics_sync_system",
            &[
                (PHYSICS_SYNC_SRC, "physics_sync_system"),
                // #4994 — Phase 2.5 buoyancy lives in water.rs; the eleven
                // water / wind / ragdoll types it takes were invisible here.
                (WATER_SRC, "apply_buoyancy"),
            ],
        ),
        (
            "camera_follow_system",
            &[(CHARACTER_SRC, "camera_follow_system")],
        ),
        ("reverb_zone_system", &[(AUDIO_SRC, "reverb_zone_system")]),
        ("log_stats_system", &[(DEBUG_SRC, "log_stats_system")]),
        (
            "metrics_sample_system",
            &[(METRICS_SRC, "metrics_sample_system")],
        ),
    ];

    /// Every storage/resource the listed `(source, entry)` pairs acquire: each
    /// entry's body plus the same-file functions it calls (see
    /// [`acquisitions::acquired`]), read from the parsed syntax tree.
    fn surface(sources: &[(&'static str, &'static str)]) -> Acquired {
        let mut types = Acquired::new();
        for (src, entry) in sources {
            // #7489 — the scan reads nothing from a file without `entry`, so a function
            // that moved would leave its declaration unchecked and the test green.
            assert!(
                ["(", "<"].iter().any(|open| src.contains(&format!("fn {entry}{open}"))),
                "a scan lists `{entry}` against a source that does not define it"
            );
            for (ty, mode) in acquisitions::acquired(&acquisitions::parse(src), entry) {
                let slot = types.entry(ty).or_insert(mode);
                *slot = (*slot).max(mode);
            }
        }
        types
    }

    fn mode_label(mode: Mode) -> &'static str {
        match mode {
            Mode::Read => "read",
            Mode::Write => "write",
        }
    }

    fn assert_declares_everything_it_acquires(
        sources: &[(&'static str, &'static str)],
        system: &str,
    ) {
        let types = surface(sources);
        assert!(
            types.len() > 1,
            "{system}: the acquisition scan found only {types:?} — the \
             extraction broke, not the declaration"
        );
        let declared = acquisitions::declaration_with_delegates(
            &acquisitions::parse(BOOT_SRC),
            &[&acquisitions::parse(DELEGATED_ACCESS_SRC)],
            system,
        );
        // #4573 — a type is matched by its last path segment, whole (a
        // `Transform` acquisition is not satisfied by `.reads::<GlobalTransform>()`),
        // and a WRITE acquisition must be declared with `.writes::<T>()`
        // specifically.
        let missing: Vec<String> = types
            .iter()
            .filter(|(ty, mode)| !declared.covers(ty, **mode))
            .map(|(ty, mode)| format!("{ty}={}", mode_label(*mode)))
            .collect();
        assert!(
            missing.is_empty(),
            "{system} acquires {missing:?} without declaring them (name=mode; \
             a `=write` entry also requires a .writes::<T> declaration). For a \
             parallel system this makes `install_runtime_registries`'s \
             `known_conflict_count() == 0` unsound — the analyzer cannot see \
             a conflict on a type nobody declared. For an exclusive it is the \
             comparison basis for promoting the system to a parallel lane, \
             and an under-declaration makes that promotion look safe when it \
             is not (#3951/#3473/#4064/#4573)"
        );
    }

    /// #4994 — the cross-file hops and the `get`/`has` forms are only worth
    /// something if the scan actually reaches through them. Pin one type per
    /// hop that no listed same-file body acquires, so dropping a hop (or the
    /// `get` recognition) fails here instead of silently narrowing the guard.
    #[test]
    fn cross_file_hops_and_get_forms_reach_their_acquisitions() {
        let surface_of = |system: &str| -> Acquired {
            let (_, sources) = PARALLEL_SYSTEMS
                .iter()
                .find(|(name, _)| *name == system)
                .unwrap_or_else(|| panic!("{system} left PARALLEL_SYSTEMS"));
            surface(sources)
        };
        let physics = surface_of("physics_sync_system");
        assert!(
            physics.get("WaterContact") == Some(&Mode::Write),
            "physics_sync_system's buoyancy hop (water.rs apply_buoyancy) is no longer \
             scanned: {physics:?}"
        );
        let player = surface(PLAYER_CONTROLLER_SURFACE);
        for (needle, mode) in [
            ("PhysicsWorld", Mode::Write),
            ("PendingDeathReconciliations", Mode::Write),
            ("WindField", Mode::Read),
            // #7363 — the fall / jump skill-use hops.
            ("PendingSkillUse", Mode::Write),
            ("ActorValueNames", Mode::Read),
        ] {
            assert!(
                player.get(needle) == Some(&mode),
                "player_controller_system's scan lost `{needle}={mode:?}` — a cross-file hop \
                 (physics set_* helpers / combat.rs / water.rs) was dropped: {player:?}"
            );
        }
        assert!(
            player.contains_key("ActorVitals"),
            "the scan no longer sees `world.get::<T>` acquisitions: {player:?}"
        );
        let animation = surface_of("make_animation_system");
        assert!(
            animation.contains_key("Children"),
            "make_animation_system's anim_convert.rs hop is no longer scanned: {animation:?}"
        );
    }

    #[test]
    fn every_parallel_system_declares_everything_it_acquires() {
        for (system, sources) in PARALLEL_SYSTEMS {
            assert_declares_everything_it_acquires(sources, system);
        }
    }

    #[test]
    fn player_controller_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(PLAYER_CONTROLLER_SURFACE, "player_controller_system");
    }

    /// The table above is only a proof for what it lists. A tenth parallel
    /// registration must not be able to land outside it.
    #[test]
    fn the_parallel_system_table_covers_every_parallel_registration() {
        let registered = acquisitions::parallel_registration_count(&acquisitions::parse(BOOT_SRC));
        assert_eq!(
            registered,
            PARALLEL_SYSTEMS.len(),
            "boot/schedule/ has {registered} `add_to_with_access` registrations but \
             PARALLEL_SYSTEMS lists {}. Every parallel system's declaration is \
             load-bearing for the boot deadlock proof, so a new one must be \
             added to the table with the function bodies that make up its \
             acquisition surface (#4064)",
            PARALLEL_SYSTEMS.len()
        );
    }

    /// #4821 — `npc_combat_ai_system` suspends each attacker's ambient
    /// package through `clear_ambient_behavior`, which removes every ambient
    /// Behavior/State pair through the generic `remove_component::<T>`. Its
    /// declaration claimed to cover them and declared none.
    #[test]
    fn npc_combat_ai_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[
                (COMBAT_AI_SRC, "npc_combat_ai_system_inner"),
                (COMBAT_SRC, "attack_reach_bu"),
                (COMBAT_SRC, "attack_damage_against"),
                (COMBAT_SRC, "wielded_weapon_base_damage"),
                (COMBAT_SRC, "weapon_ignores_resistance"),
                (COMBAT_SRC, "attack_cooldown_seconds"),
                (LIMBS_SRC, "melee_arm_penalty"),
                (LIMBS_SRC, "locomotion_mult"),
                (LIMBS_SRC, "crippled_leg_mult"),
                (VATS_COMPONENTS_SRC, "actor_time_scale"),
                (PLAYER_CONTROL_SRC, "collect_unconscious"),
                (OBSCRIPT_MORE_SRC, "ai_disabled_actors"),
                (CONDITION_SRC, "resolve_entity_by_global_form_id"),
                (PERK_ENTRY_POINTS_SRC, "compose_outgoing_damage"),
                (PERK_ENTRY_POINTS_SRC, "compose_attack_speed_mult"),
                (AI_PACKAGE_SRC, "suspend_ambient_behavior_for_combat"),
            ],
            "make_npc_combat_ai_system",
        );
    }

    /// #6546 — M43 made the busiest gameplay exclusives acquire more than their rows said:
    /// `interaction_system` reads the crafting book, the pick item, the terminal bases, the Story Manager tree
    /// and the ledger and writes `CraftingRequest` and (through `unlock_with_carried_key`) `StoryEvent`;
    /// `container_loot_system` writes `StoryEvent` (`AIPL`); `combat_damage_system` reads the armor model's
    /// tables (`armor::mitigate`) and writes `StoryEvent` (`ASSU`, `KILL`). Exclusives are not paired by the
    /// analyzer, so only this scan keeps the `sys.accesses` report honest for them (#3473).
    #[test]
    fn interaction_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[
                (INTERACTION_SRC, "interaction_system"),
                // #7337 — the activate gate.
                (CHARACTER_SRC, "player_may_activate"),
                (CRAFTING_SRC, "request_crafting"),
                // `unlock_with_carried_key` -> the pick / hack bypass and its `LOCK` / `HACK` events.
                (LOCKPICK_SRC, "bypass_of"),
                (LOCKPICK_SRC, "raise_lockpick_event"),
                (LOCKPICK_SRC, "raise_hack_event"),
                (STORY_MANAGER_SRC, "raise_story_event"),
                // #7318 — `populate_candidates`' sleep prompt: the Oblivion rest support and the jail check.
                (OBLIVION_REST_SRC, "supports_rest"),
                (JAIL_SRC, "player_in_jail"),
            ],
            "interaction_system",
        );
    }

    #[test]
    fn container_loot_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[
                (LOOT_SRC, "container_loot_system"),
                (CRIME_SRC, "report_theft"),
                // `AIPL` (loot.rs) is raised through the Story Manager.
                (STORY_MANAGER_SRC, "raise_story_event"),
            ],
            "container_loot_system",
        );
    }

    #[test]
    fn combat_damage_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[
                (COMBAT_SRC, "combat_damage_system"),
                (PERK_ENTRY_POINTS_SRC, "compose_damage_threshold"),
                // `armor::mitigate` -> `totals` -> the smithing quality of each worn piece.
                (ARMOR_SRC, "mitigate"),
                (SMITHING_SRC, "stack_quality"),
                // `ASSU` / `KILL`.
                (STORY_MANAGER_SRC, "raise_story_event"),
                // #7318 — the kill branch: the KILL story event's cell-context reads and the death funnel
                // (`raise_death_event` → `note_death`), whose player-kill arm bumps the misc stats and
                // notes the Kill challenge — the player is a possible killer here, unlike the drowning
                // death `player_controller_system` raises.
                (STORY_EVENTS_SRC, "raise_kill_story_event"),
                (OBSCRIPT_STATE_SRC, "note_death"),
                // `note_death` → `reference_form` resolves victim and killer to global FormIDs.
                (CONDITION_SRC, "entity_global_form_id"),
                (OBSCRIPT_MORE_SRC, "mod_misc_stat"),
                (CHALLENGES_SRC, "note"),
                // `add_to_corpse`: a death item or death list expands through the leveled lists.
                (GLOBALS_SRC, "live_value"),
            ],
            "combat_damage_system",
        );
    }

    // #7362 — `grant_experience`'s cross-file tails, shared by the two script XP systems.
    const XP_SOURCES_EXPERIENCE: [(&str, &str); 6] = [
        (COMBAT_SRC, "scripted_experience_system"),
        // The perks' experience entries (FO3 / FNV Adjust Experience Points, FO4 Mod Exp).
        (COMBAT_SRC, "modified_experience"),
        (NOTIFICATIONS_SRC, "push"),
        (MUSIC_SRC, "raise_sting"),
        (STORY_EVENTS_SRC, "raise_level_story_event"),
        (OBSCRIPT_MORE_SRC, "in_chargen"),
    ];
    const XP_SOURCES_SKILL: [(&str, &str); 5] = [
        (COMBAT_SRC, "scripted_skill_system"),
        (NOTIFICATIONS_SRC, "push"),
        (MUSIC_SRC, "raise_sting"),
        (STORY_EVENTS_SRC, "raise_level_story_event"),
        (OBSCRIPT_MORE_SRC, "in_chargen"),
    ];

    // #7319 — the declared exclusives added since the guard's named list was drawn up. An exclusive is
    // never paired, but its row is the basis for promoting it to a parallel lane and for the
    // `sys.accesses` report, so a row that declares less than the body takes reads as safe when it is not.
    #[test]
    fn detection_tick_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[
                (DETECTION_TICK_SRC, "detection_tick_system"),
                // #7691 — the roster minus the incapacitated.
                (FACTION_HOSTILITY_SRC, "acting_actors"),
                (PLAYER_CONTROL_SRC, "collect_unconscious"),
                (OBSCRIPT_MORE_SRC, "ai_disabled_actors"),
            ],
            "detection_tick_system",
        );
    }

    /// #8041 — the input snapshot moved out of `player_controller_system` into its own Early exclusive, so
    /// its `InputState` read, the `ActionBindings` read and the `ActionState` / injected-key writes are this
    /// row's to declare, not the controller's.
    #[test]
    fn refresh_action_state_system_declares_everything_it_acquires() {
        // The registered wrapper only forwards, so the scan reads the function that does the acquiring.
        assert_declares_everything_it_acquires(
            &[(INPUT_ACTIONS_SRC, "refresh_action_state")],
            "refresh_action_state_system",
        );
    }

    #[test]
    fn sneak_stance_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(&[(STANCE_SRC, "sneak_stance_system")], "sneak_stance_system");
    }

    #[test]
    fn player_cast_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[
                (PLAYER_CAST_SRC, "player_cast_system"),
                // #7337 — the combat-controls gate.
                (CHARACTER_SRC, "player_may_fight"),
                // The aim ray, the touch reach and the shooter's own bodies.
                (INTERACTION_SRC, "camera_ray"),
                (COMBAT_SRC, "actor_in_reach"),
                (PROJECTILES_SRC, "bodies_of"),
            ],
            "player_cast_system",
        );
    }

    #[test]
    fn player_bow_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[
                (BOW_SRC, "player_bow_system"),
                (CHARACTER_SRC, "player_may_fight"), // #7337
                (INTERACTION_SRC, "camera_ray"),
                (PROJECTILES_SRC, "bodies_of"),
                // `remove_items` spends the arrow.
                (FRAGMENT_EFFECTS_SRC, "remove_items"),
            ],
            "player_bow_system",
        );
    }

    /// #7345 — the Oblivion skill-use exclusives: the stance emitter (with #7281's movement gate), the drain
    /// (its host shim and the scripting entry point it hands the player to) and the level system.
    #[test]
    fn stance_use_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[(SKILL_USE_EMIT_SRC, "stance_use_system"), (CHARACTER_SRC, "player_movement_input_drives_body")],
            "stance_use_system",
        );
    }

    #[test]
    fn skill_use_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[(COMBAT_SRC, "skill_use_system"), (OBLIVION_SKILL_USE_SRC, "skill_use_system")],
            "skill_use_system",
        );
    }

    #[test]
    fn oblivion_level_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(&[(SKILL_USE_EMIT_SRC, "oblivion_level_system")], "oblivion_level_system");
    }

    /// #7362 — the rows that gained acquisitions the declarations never followed: the two script XP systems
    /// (`grant_experience` reads `UiLabels` and reaches the notice queue, the level-up sting and the `LEVL`
    /// story event), the dead-actor reconciler and the faction-hostility tick.
    #[test]
    fn scripted_experience_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(&XP_SOURCES_EXPERIENCE, "scripted_experience_system");
    }

    #[test]
    fn scripted_skill_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(&XP_SOURCES_SKILL, "scripted_skill_system");
    }

    #[test]
    fn reconcile_pending_dead_actors_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            // `add_to_corpse`: the death item expands through the leveled lists.
            &[(COMBAT_SRC, "reconcile_pending_dead_actors_system"), (GLOBALS_SRC, "live_value")],
            "reconcile_pending_dead_actors_system",
        );
    }

    #[test]
    fn faction_hostility_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[(FACTION_HOSTILITY_SRC, "make_faction_hostility_system")],
            "make_faction_hostility_system",
        );
    }

    #[test]
    fn player_seat_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(&[(PLAYER_SEAT_SRC, "player_seat_system")], "player_seat_system");
    }

    #[test]
    fn combat_input_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[
                (COMBAT_SRC, "combat_input_system"),
                (CHARACTER_SRC, "player_may_fight"), // #7337
                (COMBAT_SRC, "attack_damage_against"),
                (LIMBS_SRC, "melee_arm_penalty"),
                // A gun's shot (`fire_player_gun`, which spends ammo through `remove_items`) and a sneak
                // strike (`sneak_strike` → `unaware_of_player`).
                (COMBAT_SRC, "fire_player_gun"),
                (COMBAT_SRC, "sneak_strike"),
                (DETECTION_TICK_SRC, "unaware_of_player"),
                (FRAGMENT_EFFECTS_SRC, "remove_items"),
                // PERK-HOOK-014 — the swing cooldown's *Modify Attack Speed* and the sneak critical's damage.
                (COMBAT_SRC, "attack_cooldown_seconds"),
                (PERK_ENTRY_POINTS_SRC, "compose_attack_speed_mult"),
                (PERK_ENTRY_POINTS_SRC, "compose_critical_damage"),
            ],
            "combat_input_system",
        );
    }

    #[test]
    fn papyrus_provider_system_declares_everything_it_acquires() {
        // #7311 — `papyrus_activations` (events.rs) is a hop of its own: the scan follows same-file
        // callees only, so it is listed, or its `NativeActivation` read goes unseen.
        assert_declares_everything_it_acquires(
            &[(EXECUTE_SRC, "papyrus_provider_system"), (EVENTS_SRC, "papyrus_activations")],
            "papyrus_provider_system",
        );
    }

    #[test]
    fn legacy_obscript_load_order_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[(OBSCRIPT_SRC, "legacy_obscript_load_order_system")],
            "legacy_obscript_load_order_system",
        );
    }

    /// #5307 — the selection system's spoken-INFO path writes the fragment
    /// queues (`apply_fragment_guard_free` → `apply_effects` /
    /// `apply_at_depth` take `FragmentExecutionQueue` and
    /// `PendingFragmentActivations` with `try_resource_mut`) and marks
    /// `SceneActorBindings` dirty (`mark_scene_actor_bindings_dirty`), but
    /// the row declared all three as reads. The scan follows the bin system
    /// into the scripting crate so the row's write declarations can no
    /// longer silently rot back to reads.
    ///
    /// #5414 — `apply_selection`'s two cross-file hops are listed too:
    /// `play_line_voice` (dialogue_voice.rs; #5382 VoiceSoundCache +
    /// AudioWorld writes, SoundArchiveProvider/LoadedPluginSet/
    /// GlobalFormIdResolver/GlobalTransform reads, plus the AudioWorld
    /// read of the device gate) and
    /// `raise_hello_story_event` (story_events.rs; the `StoryEvent` write
    /// plus the cell-context reads). Without the explicit entries the
    /// same-file callee walk never sees either and the row can rot again.
    ///
    /// #5649 — the condition evaluator is the third cross-crate hop:
    /// `evaluate_function` (condition.rs) is the dispatcher behind the
    /// INFO speaker/condition gate and acquires the subject-identity
    /// storages, the quest/scene/global ruleset resources, and the
    /// `GetRandomPercent` `StoryManagerRng` write — none of which the row
    /// declared before.
    /// #5069 — `equipment_appearance_system` calls `queue_midlife_imports`
    /// (mid-life gear imports, 0182fc5e8) whose acquisitions the row never
    /// declared: PendingGearImport read+write, ActorBodyClass read, and the
    /// LoadedCellIndex resource. Exclusive, so nothing mis-schedules today —
    /// the row is the promotion baseline and the `sys.accesses` operator
    /// view. Pinned with the same source-scan the other exclusive rows use.
    #[test]
    fn equipment_appearance_system_declares_everything_it_acquires() {
        assert_declares_everything_it_acquires(
            &[(LOOT_APPEARANCE_SRC, "equipment_appearance_system")],
            "equipment_appearance_system",
        );
    }

    #[test]
    fn npc_dialogue_selection_declares_everything_the_spoken_fragment_path_acquires() {
        assert_declares_everything_it_acquires(
            &[
                (NPC_DIALOGUE_SRC, "npc_dialogue_selection_system_inner"),
                (FRAGMENT_SYSTEMS_SRC, "apply_spoken_info_fragment"),
                (FRAGMENT_EFFECTS_SRC, "apply_fragment_guard_free"),
                // The deferred-effects flush is four hops from the entry
                // (`apply_fragment_guard_free` → `apply_fragment_guard_free_as` →
                // `DeferredFragmentEffects::apply` → `apply_at_depth` → `flush_*`),
                // past the callee walk's depth, and every `flush_*` takes its own
                // resource write. Listed so the walk starts at the flush.
                (FRAGMENT_EFFECTS_SRC, "apply_at_depth"),
                // #7478 — the family dispatcher and guard each start a deeper
                // walk. The event batches and subtree collector cross files.
                (FRAGMENT_EFFECTS_SRC, "apply_effect"),
                (FRAGMENT_EFFECTS_SRC, "evaluate_guard"),
                // `add_items` resolves a leveled list.
                (GLOBALS_SRC, "live_value"),
                (EQUIPMENT_SRC, "emit_equipment_changes"),
                (EQUIPMENT_SRC, "emit_item_transfers"),
                (CHALLENGES_SRC, "note"),
                (CORE_HIERARCHY_SRC, "collect_subtree_breadth_first"),
                (SCRIPTING_SCENE_SRC, "mark_scene_actor_bindings_dirty"),
                (DIALOGUE_VOICE_SRC, "play_line_voice"),
                (STORY_EVENTS_SRC, "raise_hello_story_event"),
                (CONDITION_SRC, "evaluate_function"),
            ],
            "make_npc_dialogue_selection_system",
        );
    }

    #[test]
    fn extension_custom_event_dispatch_declares_its_snapshot_queues_and_commands() {
        assert_declares_everything_it_acquires(
            &[
                (EXTENSION_SYSTEMS_SRC, "extension_custom_event_dispatch_system"),
                (EXTENSION_CAPTURE_SRC, "capture_spatial_snapshot"),
                (VM_MOD_EVENTS_SRC, "queue_vm_mod_event"),
                (PAPYRUS_PROVIDER_IR_SRC, "queue_papyrus_mod_event"),
                (EXTENSION_COMMANDS_SRC, "apply_pending_world_commands"),
                // Actor-value commands can cause bleedout or a live death.
                (BLEEDOUT_SRC, "spare_from_death"),
                (COMBAT_SRC, "queue_dead_actor_reconciliation"),
                (STORY_EVENTS_SRC, "raise_kill_story_event"),
                (STORY_MANAGER_SRC, "raise_story_event"),
                (OBSCRIPT_STATE_SRC, "note_death"),
            ],
            "extension_custom_event_dispatch_system",
        );
    }
}
