//! Pre-physics movement systems — run after animation sampling but before the physics step.
//!
//! This stage exists to satisfy MOT-SIM-007: blocking colliders must be posed
// from the layer-2 animation sample before the character controller and NPC
// movers run, and hit colliders are posed from the final pose after feedback
// layers (in the Physics stage's `push_kinematic`).

use byroredux_physics::pose_blocking_colliders;
use byroredux_core::ecs::{Access, NamedSystem, Scheduler, Stage};

use crate::systems::{
    gait_selection_system, make_escort_system, make_flee_package_system, make_follow_system,
    make_find_package_system, make_guard_system, make_npc_walk_animation_system,
    make_patrol_system, make_transform_propagation_system, make_travel_system, make_wander_system,
    player_controller_system, transition_system,
};

/// Pose the kinematic bodies (actor bone colliders) at their current `GlobalTransform`
/// for the blocking collider pass. This runs AFTER animation sampling (Update
/// stage) and propagation, and MOVES the colliders, so the scene queries the
/// movement systems sweep against see the layer-2 pose (#8044). The Physics
/// stage's `push_kinematic` puts them back before it targets the final pose.
pub(crate) fn push_kinematic_blocking(world: &byroredux_core::ecs::World, _dt: f32) {
    pose_blocking_colliders(world);
}

/// Register the pre-physics stage: blocking collider push + movement systems.
pub(super) fn register_pre_physics_systems(scheduler: &mut Scheduler) {
    // Phase 1: push kinematic bone colliders to layer-2 pose (blocking colliders)
    scheduler.add_exclusive_with_access(
        Stage::PrePhysics,
        push_kinematic_blocking,
        Access::new()
            .reads::<byroredux_core::ecs::GlobalTransform>()
            .reads::<byroredux_physics::RapierHandles>()
            .reads::<byroredux_core::ecs::components::RigidBodyData>()
            .writes_resource::<byroredux_physics::PhysicsWorld>(),
    );

    // Phase 2: player character controller (needs blocking colliders at layer-2 pose)
    // NOTE: Not gated by BYRO_NO_AI_LOCOMOTION — player movement is separate from AI locomotion
    scheduler.add_exclusive_with_access(
        Stage::PrePhysics,
        player_controller_system,
        Access::new()
            .reads_resource::<crate::systems::PlayerMode>()
            .reads_resource::<crate::systems::PlayerEntity>()
            // #6350 — the VATS suppression gates inside
            // `player_can_act` / `player_accepts_movement_input`.
            .reads_resource::<crate::components::VatsState>()
            // M47.2 — over-encumbrance's movement effect.
            .reads_resource::<crate::encumbrance::PlayerEncumbrance>()
            // PERK-HOOK-014 — the running player's *Modify Run Speed* (FNV) and #8142's aiming movement
            // (*Modify Aiming Move Speed*): the perk table, its perks, the scratch weapon subject and the
            // fragment report an applied entry can carry.
            .reads_resource::<byroredux_scripting::perk_entry_points::PerkEntryTable>()
            .reads::<byroredux_core::character::Perks>()
            .with(byroredux_scripting::perk_entry_points::perk_fragment_report_access)
            .with(byroredux_scripting::perk_entry_points::perk_entry_composition_access)
            .reads_resource::<crate::systems::iron_sights::IronSightsState>()
            .reads::<byroredux_core::ecs::components::EquippedWeapon>()
            // CONC-6 — crippled legs slow the player (`limbs::locomotion_mult`).
            .reads_resource::<crate::limbs::LimbEffects>()
            .reads_resource::<crate::components::ActorTimeOverrides>()
            // M65 (SNK-STN-005) — the sneak stance's speed.
            .reads_resource::<byroredux_core::character::SneakMovement>()
            .reads::<byroredux_core::ecs::components::Sneaking>()
            // #7051 — a jump queues Acrobatics' skill use (Oblivion).
            .writes_resource::<byroredux_scripting::oblivion_skill_use::PendingSkillUse>()
            // #7056 — a damaging landing (Oblivion): the fall clock, the fall rules and the Acrobatics skill read by name.
            .writes_resource::<byroredux_core::character::FallTracker>()
            .reads_resource::<byroredux_core::character::FallModel>()
            .reads_resource::<byroredux_scripting::ActorValueNames>()
            .reads_resource::<byroredux_core::character::CharacterRuleset>()
            .reads_resource::<byroredux_core::ecs::ActiveCamera>()
            .reads_resource::<crate::components::InputState>()
            .reads_resource::<crate::interaction::ActionState>()
            .writes_resource::<crate::combat::PendingDeathReconciliations>()
            .writes_resource::<crate::commands::motion_trace::PlayerMotionTrace>()
            .reads_resource::<byroredux_scripting::PlayerControlState>()
            .reads_resource::<byroredux_physics::PhysicsWorld>()
            .writes_resource::<byroredux_physics::PhysicsWorld>()
            // #1787 / CONC-D4-01 — the character controller snapshots
            // `ContactConfig::kcc_offset_bu` once per tick
            // (systems/character.rs); read-only, declared for the same
            // reason as the `physics_sync_system` sibling gap.
            .reads_resource::<byroredux_physics::ContactConfig>()
            .reads_resource::<byroredux_core::ecs::TotalTime>()
            .reads_resource::<byroredux_core::ecs::components::groundcover::WindField>()
            .reads::<byroredux_physics::CharacterController>()
            .writes::<byroredux_physics::CharacterController>()
            .reads::<byroredux_physics::RapierHandles>()
            .reads::<byroredux_scripting::ActorControlState>()
            .reads::<byroredux_core::ecs::components::ActorVitals>()
            .reads::<byroredux_core::ecs::components::water::WaterPlane>()
            .reads::<byroredux_core::ecs::components::water::WaterVolume>()
            .reads::<byroredux_core::ecs::components::water::WaterSurfaceMesh>()
            // The player's waterline samples the same swell the camera does,
            // over the plane's bed field.
            .reads::<byroredux_core::ecs::components::water::WaterBedField>()
            .reads::<byroredux_core::ecs::components::water::WaterFlow>()
            // #3974 / #5357 — `placed_current_flow_at` resolves a placed
            // `WaterCurrentVolume` marker independent of any plane, and
            // `player_current_drift` adds it to the plane's current (the
            // dynamic path's XWCU+XPRM rapids arm).
            .reads::<byroredux_core::ecs::components::water::WaterCurrentVolume>()
            // WATAL W1 — the character system owns the player's own
            // `WaterContact` row (`sync_player_water_contact`): the dynamic
            // buoyancy pass selects `MotionType::Dynamic` plus ragdoll bones
            // and structurally cannot see a kinematic capsule. It reads last
            // frame's row back to recover the swim-exit transition, so both
            // halves are declared.
            .reads::<byroredux_core::ecs::components::water::WaterContact>()
            .writes::<byroredux_core::ecs::components::water::WaterContact>()
            .writes::<byroredux_core::ecs::components::ActorValues>()
            .writes::<byroredux_core::ecs::components::Dead>()
            // #5641 — the drowning death raises the KILL story event
            // (#5434, `raise_kill_story_event`): the `StoryEvent` marker
            // write plus the `resolve_current_lctn` reads of the cell
            // index / current cell context. Declared so the access analyzer
            // sees them against `npc_dialogue`'s and the dispatcher's rows.
            .writes::<byroredux_scripting::story_manager::StoryEvent>()
            // #6447 / #5647 — `raise_story_event` (scripting crate, no turbofish
            // at the call site) appends to this queue instead of overwriting when
            // the player already carries a `StoryEvent` marker that frame.
            .writes_resource::<byroredux_scripting::story_manager::PendingScriptStoryEvents>()
            .writes::<byroredux_scripting::OnDeathEvent>()
            .reads_resource::<crate::cell_loader::LoadedCellIndex>()
            .reads_resource::<crate::cell_loader::CurrentCellContext>()
            .reads_resource::<crate::cell_loader::CurrentExteriorContext>()
            // #6217 — `raise_death_event` → the scripting crate's `note_death`
            // (d1b298921): the victim's kill record and the reads that name it
            // (`entity_global_form_id`'s player check, FormID and pool). Its
            // player-killer branch (misc stats, challenges) cannot run here:
            // drowning has no killer.
            .writes_resource::<byroredux_scripting::obscript_state::KillRecords>()
            .reads::<byroredux_scripting::SceneAliasCandidate>()
            .reads::<byroredux_core::ecs::components::CreatureActor>()
            .reads::<byroredux_core::ecs::components::FormIdComponent>()
            .reads_resource::<byroredux_core::form_id::FormIdPool>()
            .reads_resource::<byroredux_scripting::papyrus_demo::PapyrusPlayerEntity>()
            .reads::<byroredux_core::ecs::Transform>()
            .writes::<byroredux_core::ecs::Transform>()
            // `fly_camera_system` publishes its pose to `GlobalTransform`
            // immediately (see systems/camera.rs) instead of waiting for
            // next frame's propagation pass, since same-frame consumers
            // (interaction, picking, audio, debug camera commands) read
            // the global pose before propagation runs again.
            .writes::<byroredux_core::ecs::GlobalTransform>(),
    );

    let locomotion_enabled = super::ai_locomotion_enabled();
    if locomotion_enabled {
        // Phase 3: NPC locomotion procedures (need blocking colliders at layer-2 pose)
        scheduler.add_exclusive(Stage::PrePhysics, NamedSystem::new("wander_system", make_wander_system()));
        scheduler.add_exclusive(Stage::PrePhysics, NamedSystem::new("travel_system", make_travel_system()));
        scheduler.add_exclusive(Stage::PrePhysics, NamedSystem::new("follow_system", make_follow_system()));
        scheduler.add_exclusive(Stage::PrePhysics, NamedSystem::new("escort_system", make_escort_system()));
        scheduler.add_exclusive(Stage::PrePhysics, NamedSystem::new("guard_system", make_guard_system()));
        scheduler.add_exclusive(Stage::PrePhysics, NamedSystem::new("patrol_system", make_patrol_system()));
        scheduler.add_exclusive(Stage::PrePhysics, NamedSystem::new("flee_package_system", make_flee_package_system()));
        scheduler.add_exclusive(Stage::PrePhysics, NamedSystem::new("find_package_system", make_find_package_system()));

        // Phase 4: eat/sleep locomotion
        scheduler.add_exclusive(Stage::PrePhysics, NamedSystem::new("eat_sleep_system", crate::systems::make_eat_sleep_system()));

        // Phase 4.5: gait selection (reads post-movement speed, selects gait clip)
        scheduler.add_exclusive(Stage::PrePhysics, gait_selection_system);

        // Phase 5: NPC walk animation system (reads post-movement positions)
        scheduler.add_exclusive(Stage::PrePhysics, NamedSystem::new("npc_walk_animation_system", make_npc_walk_animation_system()));

        // Phase 5.5: Transition system (handles clip switches with phase matching)
        scheduler.add_exclusive(Stage::PrePhysics, transition_system);

        // Phase 6: graph locomotion (FO4 behavior graphs)
        scheduler.add_exclusive(Stage::PrePhysics, crate::systems::console_walk_system);
        scheduler.add_exclusive(Stage::PrePhysics, crate::systems::graph_locomotion_system);
    }

    // P2 combat tail — combat feedback (attack/hit/death clip takes + combat
    // sounds). AFTER walk_anim (#8043): walk_anim's take and release-restore
    // write the `AnimationPlayer` without looking for a combat take, so a
    // stagger installed ahead of them in the same frame is overwritten before
    // anything samples it. Pinned by
    // `combat_feedback_registers_after_walk_animation`.
    //
    // #4709 — deliberately OUTSIDE the `locomotion_enabled` block: combat
    // feedback is not AI motion, and isolating motion with
    // `BYRO_NO_AI_LOCOMOTION=1` must not silently mute combat takes and
    // sounds. `locomotion_kill_switch_gates_exactly_the_motion_systems`
    // pins the block's contents.
    scheduler.add_exclusive(
        Stage::PrePhysics,
        crate::systems::make_combat_feedback_system(),
    );

    // #8042 — propagate what the movers just wrote. `PostUpdate`'s propagation ran before this stage (the
    // blocking colliders above need the layer-2 pose propagated first, MOT-SIM-007), so the player controller's
    // and the NPC movers' `Transform` writes had no pass left this frame: `camera_follow_system` (Late) read the
    // player body's `GlobalTransform` from a frame ago, and so did the audio listener, the body mesh, the hit
    // colliders `physics_sync_system` pushes, and the renderer. A second instance of the same system (own
    // change-detection state) walks only what was written since the first pass drained the dirty set, so an idle
    // frame skips it. Registered LAST, after every mover, so a mover added above is covered too (pinned by
    // `the_second_propagation_runs_after_every_prephysics_mover`). `WorldBound`s still fold in `PostUpdate`
    // and trail the moved bodies by a frame, as they did for NPC movers before the stage existed.
    scheduler.add_exclusive_with_access(
        Stage::PrePhysics,
        NamedSystem::new("pre_physics_transform_propagation_system", make_transform_propagation_system()),
        Access::new()
            .reads::<byroredux_core::ecs::Parent>()
            .reads::<byroredux_core::ecs::Children>()
            .writes::<byroredux_core::ecs::Transform>()
            .writes::<byroredux_core::ecs::GlobalTransform>(),
    );
}
