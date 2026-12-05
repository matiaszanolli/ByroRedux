//! `Stage::Early` registrations (#3855, split from `boot.rs`).

use byroredux_core::ecs::{
    Access, ActiveCamera, GlobalTransform, Scheduler, Stage, TotalTime, Transform,
};

use crate::components::InputState;
use crate::interaction::{ActionBindings, ActionState, InjectedKeyHold, InjectedKeyPulse};
use crate::systems::weather_system;

/// `Stage::Early` registrations (#3739 split of `build_scheduler`).
pub(super) fn register_early_systems(scheduler: &mut Scheduler) {
    // M27 Phase 3 — `fly_camera_system` and `character_controller_system`
    // are runtime-mutually-exclusive (each early-returns on the
    // wrong `PlayerMode`), so the scheduler's access analyzer
    // paired them up and surfaced a Transform + PhysicsWorld
    // WriteWrite conflict that's structurally impossible at
    // runtime. `player_controller_system` dispatches to one of
    // the two inner systems per frame; declared accesses are the
    // union of both inner systems' accesses.
    scheduler.add_to_with_access(
        Stage::Early,
        crate::systems::player_controller_system,
        Access::new()
            .reads_resource::<crate::systems::PlayerMode>()
            .reads_resource::<crate::systems::PlayerEntity>()
            // #6350 — the VATS suppression gates inside
            // `player_can_act` / `player_accepts_movement_input`.
            .reads_resource::<crate::components::VatsState>()
            // M47.2 — over-encumbrance's movement effect.
            .reads_resource::<crate::encumbrance::PlayerEncumbrance>()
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
            .reads_resource::<ActiveCamera>()
            .reads_resource::<InputState>()
            .reads_resource::<ActionBindings>()
            .reads_resource::<ActionState>()
            .writes_resource::<ActionState>()
            .writes_resource::<crate::combat::PendingDeathReconciliations>()
            .writes_resource::<InjectedKeyPulse>()
            .writes_resource::<InjectedKeyHold>()
            .writes_resource::<crate::commands::motion_trace::PlayerMotionTrace>()
            .reads_resource::<byroredux_scripting::PlayerControlState>()
            .reads_resource::<byroredux_physics::PhysicsWorld>()
            .writes_resource::<byroredux_physics::PhysicsWorld>()
            // #1787 / CONC-D4-01 — the character controller snapshots
            // `ContactConfig::kcc_offset_bu` once per tick
            // (systems/character.rs); read-only, declared for the same
            // reason as the `physics_sync_system` sibling gap.
            .reads_resource::<byroredux_physics::ContactConfig>()
            .reads_resource::<TotalTime>()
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
            .reads::<Transform>()
            .writes::<Transform>()
            // `fly_camera_system` publishes its pose to `GlobalTransform`
            // immediately (see systems/camera.rs) instead of waiting for
            // next frame's propagation pass, since same-frame consumers
            // (interaction, picking, audio, debug camera commands) read
            // the global pose before propagation runs again.
            .writes::<GlobalTransform>(),
    );
    // #6350 — VATS enter/exit on the key edge. EXCLUSIVE: the mode
    // state is the freeze switch the whole frame reads, and
    // `player_controller_system`'s VATS suppression gates read it too —
    // a parallel write would conflict with every reader. Exclusive Early
    // also runs after the parallel batch, i.e. after this frame's
    // `ActionState` edges exist.
    //
    // #6812 — the accepted lag: `player_controller_system` (parallel, above)
    // and the app loop's `dt` scaling read `VatsState` BEFORE this runs, so the
    // movement gate and the world freeze trail the mode edge by one frame. Do
    // not move this writer to remove it; pinned by
    // `vats_mode_is_written_after_the_early_movement_gate_and_before_its_action_consumers`.
    //
    // #6429 — entering VATS runs `vats_scan` (the targeting scan), so the
    // declaration covers the scan's reads too, not just the mode switch's.
    // Exclusive, so this is for the `sys.accesses` report, not for safety.
    scheduler.add_exclusive_with_access(
        Stage::Early,
        crate::systems::vats::vats_mode_system,
        Access::new()
            .reads_resource::<crate::interaction::ActionState>()
            .writes_resource::<crate::components::VatsState>()
            .reads_resource::<byroredux_core::character::VatsModel>()
            .reads_resource::<crate::systems::PlayerMode>()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads::<byroredux_core::ecs::components::Dead>()
            .reads_resource::<byroredux_scripting::input_layers::InputLayers>()
            // §10 Q6 — the scan prices each part through the owner's Calculate To Hit Chance entries: the
            // perk table, the owner's perks, the `Add Range` draw and the scratch weapon subject.
            .with(byroredux_scripting::perk_entry_points::perk_entry_composition_access)
            // `vats_scan`: the loaded index, weapon + skill, actor roster.
            .reads_resource::<crate::cell_loader::LoadedCellIndex>()
            .reads::<byroredux_core::ecs::components::ActorValues>()
            .reads::<byroredux_core::ecs::components::ActorVitals>()
            .reads::<byroredux_core::ecs::components::FormIdComponent>()
            .reads::<byroredux_core::ecs::components::CreatureActor>()
            .reads::<byroredux_core::ecs::components::EquippedWeapon>()
            .reads_resource::<byroredux_core::form_id::FormIdPool>()
            // Limb positions: bone name -> node -> world pose.
            .reads_resource::<byroredux_core::string::StringPool>()
            .reads_resource::<crate::components::SubtreeCache>()
            .reads::<GlobalTransform>()
            // `camera_ray`: the active camera's pose + the boom length.
            .reads_resource::<ActiveCamera>()
            .reads::<Transform>()
            .reads_resource::<crate::player_body::PlayerCameraView>()
            // `visible_fraction` / `target_bodies_by_owner`: the cover fan.
            .reads_resource::<byroredux_physics::PhysicsWorld>()
            .reads::<byroredux_physics::RapierHandles>()
            .reads::<byroredux_physics::ActorColliderOwner>(),
    );
    // VATS-PLAY-001/-002/-006 — a confirmed queue plays back one attack per landing, on `VatsClock`. After
    // `vats_mode_system` (the only other `VatsState` writer) and in Early, so the `HitEvent` a landing raises
    // reaches this frame's damage funnel before `event_cleanup_system` drains it. Exclusive, so the
    // declaration is for the `sys.accesses` report.
    scheduler.add_exclusive_with_access(
        Stage::Early,
        crate::systems::vats::vats_playback_system,
        Access::new()
            .reads_resource::<crate::components::VatsClock>()
            .writes_resource::<crate::components::VatsState>()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads_resource::<crate::cell_loader::LoadedCellIndex>()
            // VATS-PLAY-008 / -010 — the burst settings and the attack clip that size an attack's slot.
            .reads_resource::<byroredux_core::character::VatsModel>()
            .reads_resource::<crate::components::VatsAttackClips>()
            .reads_resource::<byroredux_core::animation::AnimationClipRegistry>()
            .reads::<byroredux_core::ecs::components::Dead>()
            .reads::<byroredux_core::ecs::components::EquippedWeapon>()
            // VATS-PLAY-004 / VATS-PERK-002 — the per-attack `GetVATSValue` context and the camera path's
            // conditions read against it.
            .writes_resource::<byroredux_scripting::vats_context::VatsActionContext>()
            .reads::<GlobalTransform>()
            // #7727 — a downed target's queued attacks are dropped and their AP given back.
            .reads::<byroredux_core::ecs::components::ActorVitals>()
            .writes::<byroredux_core::ecs::components::ActorValues>()
            // #7725 — the area checks: the target's centre bone, and the rays around it.
            .reads::<crate::components::AnimationTarget>()
            .reads_resource::<byroredux_core::string::StringPool>()
            .writes_resource::<crate::components::SubtreeCache>()
            .reads::<byroredux_core::ecs::components::Name>()
            .reads::<byroredux_core::ecs::components::Children>()
            .reads_resource::<byroredux_physics::PhysicsWorld>()
            .reads::<byroredux_physics::RapierHandles>()
            .writes::<byroredux_scripting::HitEvent>()
            .writes::<byroredux_scripting::HitShots>()
            .writes::<byroredux_scripting::HitParts>(),
    );
    // VATS-PLAY-010 — after playback lands an attack, the player's body takes its clip (and is given back when
    // playback ends); Update's animation system and movers then run the player and the target on `ActorTimeOverrides`. Exclusive, so
    // the declaration is for the `sys.accesses` report.
    scheduler.add_exclusive_with_access(
        Stage::Early,
        crate::systems::vats_anim::vats_attack_anim_system,
        Access::new()
            .reads_resource::<crate::components::VatsState>()
            .reads_resource::<crate::components::VatsClock>()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads_resource::<crate::cell_loader::LoadedCellIndex>()
            .reads_resource::<crate::components::VatsAttackClips>()
            .reads_resource::<byroredux_core::animation::AnimationClipRegistry>()
            .writes_resource::<crate::components::VatsAttackTake>()
            .writes_resource::<crate::components::ActorTimeOverrides>()
            .reads::<byroredux_core::ecs::components::EquippedWeapon>()
            .reads::<crate::components::AnimationTarget>()
            .writes::<byroredux_core::animation::AnimationPlayer>(),
    );
    // M65 (SNK-STN-001) — the sneak stance toggles on the Sneak key's press edge, after this frame's
    // `ActionState` edges like VATS above. The controller reads the stance next frame. Exclusive, so
    // the declaration is for the `sys.accesses` report.
    scheduler.add_exclusive_with_access(
        Stage::Early,
        crate::systems::stance::sneak_stance_system,
        Access::new()
            .reads_resource::<crate::interaction::ActionState>()
            .reads_resource::<crate::systems::PlayerMode>()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads_resource::<crate::components::VatsState>()
            .reads::<byroredux_core::ecs::components::Dead>()
            .reads_resource::<byroredux_scripting::PlayerControlState>()
            .reads_resource::<byroredux_scripting::input_layers::InputLayers>()
            .reads::<byroredux_core::ecs::components::Sneaking>()
            .writes::<byroredux_core::ecs::components::Sneaking>()
            // #7319 — `sync_stance_locomotion` swaps the player's locomotion clips with the stance.
            .writes::<crate::systems::stance::StanceLocomotion>()
            .writes::<crate::components::WalkAnimation>()
            .writes::<byroredux_core::animation::AnimationPlayer>(),
    );
    // #3111 — weather writes WindField while the player controller samples it
    // for water waves. Keep weather in the same stage but serialize it after
    // the parallel batch so the access analyzer and runtime agree: there is no
    // same-stage read/write race, and the controller sees one stable snapshot.
    // #4186 — "stable" means *last frame's*: the exclusive phase runs after
    // Early's parallel batch, so `player_controller_system` (parallel) reads
    // the WindField `weather_system` wrote on the previous frame. Accepted
    // cross-stage lag — wave-scroll/wind-wave scale change over
    // seconds-to-minutes timescales — and structurally invisible to
    // `analyze_pair`, which never compares a parallel entry against an
    // exclusive one (#3653 is the documented-and-pinned precedent). Any new
    // Early-parallel WindField consumer silently inherits the same lag.
    scheduler.add_exclusive_with_access(
        Stage::Early,
        weather_system,
        Access::new()
            .reads_resource::<crate::components::WeatherDataRes>()
            .writes_resource::<crate::components::WeatherDataRes>()
            .reads_resource::<crate::components::WeatherTransitionRes>()
            .writes_resource::<crate::components::WeatherTransitionRes>()
            .writes_resource::<crate::components::GameTimeRes>()
            .reads_resource::<crate::components::CellLightingRes>()
            .writes_resource::<crate::components::CellLightingRes>()
            .reads_resource::<byroredux_core::ecs::components::groundcover::WindField>()
            .writes_resource::<byroredux_core::ecs::components::groundcover::WindField>()
            .writes_resource::<crate::components::SkyParamsRes>()
            .writes_resource::<crate::components::CloudSimState>()
            // #7148 — a reference rung without a weather table keeps its lighting.
            .reads_resource::<crate::cornell::ReferenceEnvironment>()
            // #4416 — publishes the exterior's base image space.
            .writes_resource::<byroredux_scripting::ImageSpaceBase>(),
    );
    scheduler.add_to_with_access(
        Stage::Early,
        byroredux_scripting::timer_tick_system,
        Access::new()
            .writes::<byroredux_scripting::ScriptTimer>()
            .writes::<byroredux_scripting::TimerExpired>(),
    );
}
