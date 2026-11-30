//! ObScript quest ticks and stage results.
//!
//! Split out of `quest_scene.rs` (#6704); the rows, their order and their comments are unchanged.

use byroredux_core::ecs::{Scheduler, Stage, World};

/// The stage-result pass that runs ahead of the quest ticks. It is the same system as the later
/// pass, under its own name: the scheduler warns when a name is registered twice (#7558).
fn obscript_stage_results_before_quest_ticks(world: &World, dt: f32) {
    byroredux_scripting::obscript_results::obscript_stage_result_system(world, dt);
}

/// ObScript quest ticks and stage results.
pub(super) fn register_obscript_quests_systems(scheduler: &mut Scheduler) {
    // A dialogue or object script can set a stage after last frame's result
    // pass. Apply its result before GameMode reads the new stage with the
    // previous stage's timer. VCG01's Sit Up must get its timed interval
    // before the script assigns the package again for Bed Sit (#7457).
    scheduler.add_exclusive(Stage::Update, obscript_stage_results_before_quest_ticks);
    // M47.3 — legacy ObScript quest scripts (Oblivion/FO3/FNV): run each
    // running quest's GameMode block on the vanilla 5 s cadence. Exclusive
    // beside `ambient_ai_package_system`: it drives `QuestStageState`
    // through the same stage events the Papyrus fragment path emits, and
    // the timer maps must stay race-free.
    scheduler.add_exclusive(
        Stage::Update,
        byroredux_scripting::obscript_quests::obscript_quest_tick_system,
    );
    // GUI-EVT-006 — the quest scripts' `Begin MenuMode [code]` blocks, on the
    // frames a menu is open. The paused frames a native page holds run it by
    // hand (the paused branch in `app_events.rs`), since the scheduler is skipped.
    scheduler.add_exclusive(
        Stage::Update,
        byroredux_scripting::obscript_quests::obscript_quest_menu_mode_system,
    );
    // M47.3 — the result scripts of the stage items set since the last run
    // (including by the quest scripts above), then of the stages they set.
    // Both passes share the subscriber so each result runs once.
    scheduler.add_exclusive(
        Stage::Update,
        byroredux_scripting::obscript_results::obscript_stage_result_system,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_results_run_before_and_after_the_quest_ticks() {
        let mut scheduler = Scheduler::new();
        register_obscript_quests_systems(&mut scheduler);
        let systems = scheduler.system_names();
        assert_eq!(
            systems.iter().map(|name| name.rsplit("::").next().unwrap()).collect::<Vec<_>>(),
            [
                "obscript_stage_results_before_quest_ticks",
                "obscript_quest_tick_system",
                "obscript_quest_menu_mode_system",
                "obscript_stage_result_system",
            ],
        );
    }
}
