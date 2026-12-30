//! Combat damage, with its declared access.
//!
//! Split out of `player_animation.rs` (#6704); the rows, their order and their comments are unchanged.

use byroredux_core::ecs::{Access, Scheduler, Stage};

/// Combat damage, with its declared access.
pub(crate) fn register_combat_damage_systems(scheduler: &mut Scheduler) {
    register_combat_damage_system(scheduler);
}

/// The damage pass and its declared access. A helper of its own (#6546) so `register_player_and_animation`
/// stays within its size pin; it is called at the exact point in the registration order the system always held.
fn register_combat_damage_system(scheduler: &mut Scheduler) {
    register_damage_pass(scheduler);
    // VATS-PLAY-004 — the landed attack's camera path is picked once the funnel has said whether it killed.
    scheduler.add_exclusive(Stage::Update, crate::systems::vats::vats_camera_select_system);
    // PERK-HOOK-004 — a VATS sequence is settled once the funnel has resolved its hits (Player Kill AP Reward).
    scheduler.add_exclusive(Stage::Update, crate::systems::vats::vats_sequence_end_system);
    // #7678 — the struck actor answers the hit: it turns on its attacker, or a Cowardly one runs. After
    // the damage pass, which judges the strike's crime before the victim is fighting back (arming the
    // victim first would make the first blow self-defence); before `event_cleanup_system` drains the hit.
    scheduler.add_exclusive(Stage::Update, crate::systems::faction_hostility::provocation_system);
}

fn register_damage_pass(scheduler: &mut Scheduler) {
    scheduler.add_exclusive_with_access(
        Stage::Update,
        crate::combat::combat_damage_system,
        Access::new()
            .reads::<byroredux_core::ecs::components::Inventory>()
            // GUI-PAGE-005 — the XP notice in the game's word (`sStatsXP`).
            .reads_resource::<byroredux_core::ui_labels::UiLabels>()
            .writes::<byroredux_core::ecs::components::EquipmentSlots>()
            .writes::<byroredux_core::ecs::components::EquippedWeapon>()
            .writes_resource::<crate::combat::CombatState>()
            // #7051 — the skill uses a landed hit queues for `skill_use_system`, and what it reads to name them.
            .writes_resource::<byroredux_scripting::oblivion_skill_use::PendingSkillUse>()
            .reads_resource::<byroredux_core::character::CharacterRuleset>()
            .reads_resource::<crate::components::LoadedCellIndex>()
            .reads::<byroredux_scripting::HitEvent>()
            // #7318 — the kill branch: the KILL story event's location (`resolve_current_lctn`), the
            // `OnDeath` event and kill record (`raise_death_event` → `note_death`), and, when the player
            // is the killer, the misc stats and the Kill challenge.
            .reads_resource::<crate::cell_loader::CurrentCellContext>()
            .reads_resource::<crate::cell_loader::CurrentExteriorContext>()
            .writes::<byroredux_scripting::OnDeathEvent>()
            .writes_resource::<byroredux_scripting::obscript_state::KillRecords>()
            .writes_resource::<byroredux_scripting::misc_stats::MiscStats>()
            .reads_resource::<byroredux_scripting::challenges::ChallengeDefs>()
            .writes_resource::<byroredux_scripting::challenges::ChallengeState>()
            // #7054 — the target's guard: the block rules, its Block stance, its Block skill and what it holds.
            .reads_resource::<byroredux_core::character::BlockModel>()
            .reads_resource::<crate::components::InputState>()
            // Hand Equipment #7399 — the block guard reads the hands.
            .reads_resource::<byroredux_scripting::hands::HandCatalog>()
            // Oblivion's armor rating and Resist Normal Weapons: the model, the worn pieces and the skills by name.
            .reads_resource::<byroredux_core::character::ArmorRatingModel>()
            .reads::<byroredux_core::ecs::components::EquipmentSlots>()
            .reads::<crate::combat::MeleeState>()
            // #8140 — a blocked melee/unarmed hit opens the Scribe Counter window on the defender's MeleeState.
            .writes::<crate::combat::MeleeState>()
            .reads_resource::<byroredux_scripting::ActorValueNames>()
            .reads::<byroredux_core::ecs::components::EquippedWeapon>()
            .reads::<byroredux_core::ecs::components::ActorVitals>()
            .reads::<crate::components::AnimationTarget>()
            .writes::<byroredux_core::ecs::components::ActorValues>()
            .writes::<byroredux_core::ecs::components::Dead>()
            // M47.2 — spare_from_death: essential / protected actors bleed out.
            .reads::<byroredux_scripting::ActorProtection>()
            .reads::<byroredux_scripting::SceneAliasCandidate>()
            .reads_resource::<byroredux_scripting::ActorBaseProtectionOverrides>()
            // PERK-SUB-002 — the Damage Threshold composition: its table, the owners' perks, the
            // `Add Range` draw, and the scratch weapon subject it lends a base form to.
            .with(byroredux_scripting::perk_entry_points::perk_entry_composition_access)
            // PERK-HOOK-006 — a kill's Add Leveled List On Death entries land in the victim's inventory.
            .writes::<byroredux_core::ecs::components::Inventory>()
            .with(byroredux_scripting::perk_entry_points::perk_fragment_report_access)
            .writes::<byroredux_scripting::Bleedout>()
            .reads_resource::<byroredux_scripting::BleedoutRules>()
            .reads_resource::<byroredux_scripting::SceneQuestAliasRegistry>()
            .reads_resource::<byroredux_scripting::SceneActorBindings>()
            .reads_resource::<byroredux_scripting::quest_stages::QuestStageState>()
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
            // `crime::report_strike` — the assault / murder bounty, its witnesses, and the
            // hostility judgement of the victim.
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads_resource::<crate::components::VatsState>()
            .reads_resource::<byroredux_core::character::VatsModel>()
            .reads_resource::<byroredux_core::character::CrimeModel>()
            .writes_resource::<byroredux_scripting::obscript_ledger::ObScriptLedger>()
            .writes_resource::<crate::notifications::PlayerNotifications>()
            .writes::<crate::crime::AssaultedByPlayer>()
            // `crime::raise_alarm` / `record_crime` — who saw a crime, and the guards a witness calls.
            .writes_resource::<byroredux_scripting::crime_knowledge::CrimeKnowledge>()
            .reads_resource::<byroredux_scripting::guards::GuardClasses>()
            .reads::<byroredux_core::character::Background>()
            // #7691 — `acting_actors` leaves the incapacitated out of the witness / guard roster.
            .reads::<byroredux_scripting::ActorControlState>()
            .reads::<byroredux_scripting::AiSuspended>()
            .writes::<crate::systems::forcegreet::ForceGreetDirective>()
            // `crime::charge_crime_factions` — Skyrim's per-hold bounty: the witnesses' crime factions.
            .reads_resource::<byroredux_scripting::crime_faction::CrimeFactionData>()
            .reads_resource::<byroredux_scripting::CrimeFactions>()
            .reads_resource::<byroredux_scripting::CrimeFactionOverrides>()
            .writes_resource::<byroredux_scripting::FactionCrimeGold>()
            .reads_resource::<crate::cell_loader::LoadedCellIndex>()
            .reads::<byroredux_scripting::AiCombatState>()
            .reads::<byroredux_core::ecs::components::FormIdComponent>()
            .reads_resource::<byroredux_core::form_id::FormIdPool>()
            .reads::<byroredux_core::ecs::components::CreatureActor>()
            .reads::<byroredux_core::ecs::components::FactionRanks>()
            .reads::<byroredux_core::ecs::components::GlobalTransform>()
            .reads::<byroredux_scripting::AiCombatState>()
            .reads::<crate::systems::faction_hostility::CombatDisposition>()
            .reads_resource::<crate::detection::DetectionConfig>()
            .reads_resource::<crate::components::CellLightingRes>()
            .reads_resource::<byroredux_scripting::FactionRelations>()
            .reads_resource::<byroredux_scripting::LoadOrderIdentity>()
            .reads_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()
            .reads_resource::<byroredux_physics::PhysicsWorld>()
            .reads::<byroredux_physics::RapierHandles>()
            // #6546 — what M43 and the XP / threshold work made the damage pass acquire.
            // `armor::mitigate`: the armor model's tables and each worn piece's smithing quality.
            .reads_resource::<crate::armor::ArmorBook>()
            .reads_resource::<byroredux_core::character::ArmorModel>()
            .reads_resource::<byroredux_core::ecs::resources::ItemInstancePool>()
            .reads_resource::<byroredux_scripting::ActorValueNames>()
            .reads_resource::<crate::combat::DamageThresholdRules>()
            .reads::<byroredux_scripting::HitShots>()
            .reads::<byroredux_scripting::HitParts>()
            // #8141 — Meltdown queues blast hits through the trap-hit queue; its blast actor positions and the
            // helper's queued hit ride the same path.
            .writes_resource::<byroredux_scripting::PendingTrapHits>()
            .reads::<crate::ragdoll::RagdollActive>()
            // Kill XP: the rules, the damage the player dealt, and the level / points they raise.
            .reads_resource::<crate::combat::ExperienceRules>()
            .writes_resource::<crate::combat::PlayerDamageDealt>()
            .reads_resource::<byroredux_core::character::CharacterRuleset>()
            .writes::<byroredux_core::character::CharacterLevel>()
            // VATS-LIMB-008: the killing blow's body location, recorded when a hit that names its part kills.
            .writes::<byroredux_core::character::DismemberRecord>()
            // #7809 — the kill takes the victim's death item.
            .writes::<crate::combat::PendingDeathItem>()
            // #8119 — the chance-none global of a leveled death item or death list.
            .reads_resource::<byroredux_scripting::Globals>()
            .writes::<byroredux_core::character::LevelUpPoints>()
            // A struck actor's combat state and the ambient package it drops (`clear_ambient_behavior`).
            .writes::<byroredux_scripting::AiCombatState>()
            .writes::<crate::components::AmbientPackageRuntime>()
            .writes::<byroredux_scripting::package::EvaluatePackageRequest>()
            // `ASSU` / `KILL` (`raise_story_event`: a marker, or the pending queue on a collision).
            .writes::<byroredux_scripting::StoryEvent>()
            .writes_resource::<byroredux_scripting::story_manager::PendingScriptStoryEvents>(),
    );
}
