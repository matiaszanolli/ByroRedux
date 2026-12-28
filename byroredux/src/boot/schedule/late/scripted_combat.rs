//! Script-driven experience, skill and kill requests, and the shared death reconciler.
//!
//! Split out of `late.rs` (#6703); the rows, their order and their comments are unchanged.

use byroredux_core::ecs::{Access, Scheduler, Stage};

/// Script-driven experience, skill and kill requests, and the shared death reconciler.
pub(super) fn register_scripted_combat_systems(scheduler: &mut Scheduler) {
    // M47.2 — script RewardPlayerXP grants, through the level roll.
    scheduler.add_exclusive_with_access(
        Stage::Late,
        crate::combat::scripted_experience_system,
        Access::new()
            .writes_resource::<byroredux_scripting::story_manager::PendingPlayerXp>()
            .reads_resource::<crate::combat::XpModifierRules>()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads_resource::<byroredux_core::character::CharacterRuleset>()
            .writes::<byroredux_core::character::CharacterLevel>()
            .writes::<byroredux_core::character::LevelUpPoints>()
            .reads::<byroredux_core::ecs::components::ActorValues>()
            // #7362 — `grant_experience`: the `sStatsXP` word, the notice, the level-up sting and the
            // chargen check.
            .reads_resource::<byroredux_core::ui_labels::UiLabels>()
            .writes_resource::<crate::notifications::PlayerNotifications>()
            .writes_resource::<crate::music::MusicCatalog>()
            .reads_resource::<byroredux_scripting::obscript_ledger::ObScriptLedger>()
            .reads_resource::<byroredux_scripting::ActorValueNames>()
            // The perks' experience entries (`modified_experience`: FO3 / FNV Adjust Experience Points, FO4 Mod Exp):
            // the perk table, the player's perks, the condition evaluator behind their tabs, and the fragment
            // report an applied entry can carry.
            .reads_resource::<byroredux_scripting::perk_entry_points::PerkEntryTable>()
            .reads::<byroredux_core::character::Perks>()
            .with(byroredux_scripting::perk_entry_points::perk_fragment_report_access),
    );
    // M47.2 — script Game.AdvanceSkill: skill usage XP, skill level-ups, and the
    // character XP a rank-up feeds through the same level roll.
    scheduler.add_exclusive_with_access(
        Stage::Late,
        crate::combat::scripted_skill_system,
        Access::new()
            .writes_resource::<byroredux_scripting::PendingSkillAdvances>()
            .reads_resource::<byroredux_scripting::ActorValueNames>()
            .reads_resource::<byroredux_scripting::SkillScaling>()
            .writes_resource::<byroredux_scripting::SkillProgress>()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads_resource::<byroredux_core::character::CharacterRuleset>()
            .writes::<byroredux_core::character::CharacterLevel>()
            .writes::<byroredux_core::character::LevelUpPoints>()
            .writes::<byroredux_core::ecs::components::ActorValues>()
            // #7362 — `grant_experience`: the `sStatsXP` word, the notice, the level-up sting and the
            // chargen check.
            .reads_resource::<byroredux_core::ui_labels::UiLabels>()
            .writes_resource::<crate::notifications::PlayerNotifications>()
            .writes_resource::<crate::music::MusicCatalog>()
            .reads_resource::<byroredux_scripting::obscript_ledger::ObScriptLedger>(),
    );
    // Oblivion skill-use leveling: seconds of running, swimming and undetected sneaking queue their skill uses
    // (OSL-USE-005), ahead of the drain below so they apply the same frame.
    scheduler.add_exclusive_with_access(
        Stage::Late,
        crate::skill_use_emit::stance_use_system,
        Access::new()
            .writes_resource::<crate::skill_use_emit::StanceTimers>()
            .writes_resource::<byroredux_scripting::oblivion_skill_use::PendingSkillUse>()
            .reads_resource::<byroredux_core::character::CharacterRuleset>()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads_resource::<crate::interaction::ActionState>()
            .reads_resource::<crate::detection::PlayerDetection>()
            .reads::<byroredux_core::ecs::components::Sneaking>()
            .reads::<byroredux_physics::CharacterController>()
            .reads::<byroredux_core::ecs::components::water::WaterContact>()
            // #7345 — #7281's gate, `player_movement_input_drives_body`: the mode, death, the script and actor
            // control locks, and VATS.
            .reads_resource::<crate::systems::PlayerMode>()
            .reads_resource::<byroredux_scripting::PlayerControlState>()
            .reads_resource::<crate::components::VatsState>()
            .reads::<byroredux_core::ecs::components::Dead>()
            .reads::<byroredux_scripting::ActorControlState>(),
    );
    // Oblivion skill-use leveling: the one drain of the skill uses emitters queue (OSL-XP-007). Banks
    // experience, raises the base skill, and feeds the level tallies.
    scheduler.add_exclusive_with_access(
        Stage::Late,
        crate::combat::skill_use_system,
        Access::new()
            .writes_resource::<byroredux_scripting::oblivion_skill_use::PendingSkillUse>()
            .reads_resource::<byroredux_scripting::oblivion_skill_use::SkillUseClasses>()
            .reads_resource::<byroredux_scripting::ActorValueNames>()
            .reads_resource::<byroredux_scripting::ScriptGame>()
            .reads_resource::<byroredux_core::character::CharacterRuleset>()
            .writes_resource::<byroredux_scripting::SkillProgress>()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads::<byroredux_core::character::Background>()
            .writes::<byroredux_core::character::SkillUseLevel>()
            .writes::<byroredux_core::ecs::components::ActorValues>(),
    );
    // Oblivion skill-use leveling: announce a level that became pending, and take one at a completed sleep
    // (#7052). After the drain, so a rank-up and the sleep that follows it can share a frame.
    scheduler.add_exclusive_with_access(
        Stage::Late,
        crate::skill_use_emit::oblivion_level_system,
        Access::new()
            .writes_resource::<byroredux_scripting::oblivion_skill_use::SleepCompletions>()
            .writes_resource::<crate::skill_use_emit::LevelNotices>()
            .writes_resource::<crate::oblivion_rest::RestSession>()
            .reads_resource::<byroredux_core::character::CharacterRuleset>()
            .reads_resource::<byroredux_scripting::ActorValueNames>()
            .reads_resource::<byroredux_scripting::ScriptGame>()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads_resource::<crate::components::LoadedCellIndex>()
            .writes_resource::<crate::notifications::PlayerNotifications>()
            .writes::<byroredux_core::character::SkillUseLevel>()
            .writes::<byroredux_core::character::CharacterLevel>()
            .writes::<byroredux_core::ecs::components::ActorValues>(),
    );
    // M47.2 — script Kill requests, ahead of the shared death reconciler.
    scheduler.add_exclusive_with_access(
        Stage::Late,
        crate::combat::scripted_kill_system,
        Access::new()
            .writes_resource::<byroredux_scripting::story_manager::PendingScriptKills>()
            .writes_resource::<crate::combat::PendingDeathReconciliations>()
            .writes::<byroredux_core::ecs::components::Dead>()
            .writes::<byroredux_scripting::story_manager::StoryEvent>()
            .writes::<byroredux_scripting::OnDeathEvent>()
            .reads::<byroredux_scripting::ActorProtection>()
            .reads::<byroredux_scripting::SceneAliasCandidate>()
            .reads_resource::<byroredux_scripting::ActorBaseProtectionOverrides>()
            .writes::<byroredux_scripting::Bleedout>()
            .reads_resource::<byroredux_scripting::BleedoutRules>()
            .reads_resource::<byroredux_scripting::SceneQuestAliasRegistry>()
            .reads_resource::<byroredux_scripting::SceneActorBindings>()
            .reads_resource::<byroredux_scripting::quest_stages::QuestStageState>(),
    );
    // Water hazards and drowning can mark actors dead from different stages.
    // Reconcile their structural consequences only after both producers have
    // run, in this exclusive lane where AI removal and ragdoll activation are
    // legal. This is the same reconciler combat and save-load use (#3119).
    scheduler.add_exclusive_with_access(
        Stage::Late,
        crate::combat::reconcile_pending_dead_actors_system,
        Access::new()
            // #7809 — a new death adds the actor's death item, expanded at its level.
            .writes::<byroredux_core::ecs::components::Inventory>()
            .writes::<crate::combat::PendingDeathItem>()
            .reads::<byroredux_core::character::CharacterLevel>()
            .reads_resource::<crate::components::LoadedCellIndex>()
            // The death item's leveled-list expansion reads each LVLG chance-none GLOB through `globals::live_value`.
            .reads_resource::<byroredux_scripting::globals::Globals>()
            // #8119 — the leveled death item's chance-none global.
            .reads_resource::<byroredux_scripting::Globals>()
            .writes::<byroredux_core::ecs::components::EquipmentSlots>()
            .writes::<byroredux_core::ecs::components::EquippedWeapon>()
            .writes_resource::<crate::combat::PendingDeathReconciliations>()
            .reads::<byroredux_core::ecs::components::Dead>()
            // #4574 — reconcile_dead_actor reads the target before the
            // ragdoll activation clears it.
            .reads::<crate::components::AnimationTarget>()
            // M47.2 — reconcile_dead_actor's note_actor_death (cleared locations).
            .reads_resource::<byroredux_scripting::LocationTable>()
            .writes_resource::<byroredux_scripting::LocationClearState>()
            .writes::<byroredux_core::animation::AnimationPlayer>()
            .writes::<byroredux_core::animation::AnimationStack>()
            // #5861 / #5870 — reconcile_dead_actor drops the corpse's behavior
            // graph runtime and reports its package ending.
            .writes::<byroredux_scripting::ObjectAnimationGraph>()
            .writes::<crate::systems::GraphLocomotion>()
            .writes::<crate::systems::ConsoleWalk>()
            // #6288 / #6289 — death ends the actor's magic effects and its forced head-look.
            .writes::<byroredux_scripting::magic_effects::ActiveMagicEffects>()
            .writes::<byroredux_scripting::obscript_anim::HeadLook>()
            .writes_resource::<byroredux_scripting::ActivePackages>()
            .writes_resource::<byroredux_scripting::PendingPackageTransitions>()
            // #7362 — `reconcile_dead_actor` ends the corpse's combat and ambient package state and reads
            // the ragdoll marker.
            .writes::<byroredux_scripting::AiCombatState>()
            .writes::<crate::components::AmbientPackageRuntime>()
            .writes::<byroredux_scripting::package::EvaluatePackageRequest>()
            .reads::<crate::ragdoll::RagdollActive>(),
    );
    // The reconciler runs only after both death producers (#3119).
    scheduler.run_after(
        byroredux_core::ecs::system_name(&crate::combat::reconcile_pending_dead_actors_system),
        byroredux_core::ecs::system_name(&crate::systems::water_damage_system),
    );
    scheduler.run_after(
        byroredux_core::ecs::system_name(&crate::combat::reconcile_pending_dead_actors_system),
        byroredux_core::ecs::system_name(&crate::combat::scripted_kill_system),
    );
}
