//! `Stage ::Early` registrations (#3855, split from `boot.rs`).

use byroredux_core::ecs::{Access, ActiveCamera, GlobalTransform, Scheduler, Stage, Transform, World};
use crate::systems::weather_system;

/// #8041 — publish this frame's `ActionState` edges before any consumer.
///
/// Kept separate from `player_controller_system`, which moved to
/// `Stage::PrePhysics` (MOT-SIM-007), so VATS and sneak in Early, the Update
/// gameplay systems, and the controller all observe the same refreshed snapshot.
fn refresh_action_state_system(world: &World, _dt: f32) {
    crate::interaction::refresh_action_state(world);
}

/// `Stage::Early` registrations (#3739 split of `build_scheduler`).
pub(super) fn register_early_systems(scheduler: &mut Scheduler) {
    // NOTE: player_controller_system is now registered in Stage::PrePhysics
    // where movement systems run, after animation sampling (MOT-SIM-007).
    // The fly_camera_system and character_controller_system are runtime-
    // mutually-exclusive and dispatched by player_controller_system based
    // on PlayerMode. Their declared accesses are the union of both inner
    // systems' accesses and are now declared in PrePhysics.
    // #8041 — publish this frame's `ActionState` edges before any consumer.
    // Registered first so VATS and sneak (Early exclusives below), Update
    // gameplay (interaction, combat, bow, cast, seat), and the PrePhysics
    // `player_controller_system` all see the same snapshot without a frame
    // of latency. Exclusive because it drains the injected-key resources and
    // writes `ActionState`.
    scheduler.add_exclusive_with_access(
        Stage::Early,
        refresh_action_state_system,
        Access::new()
            .reads_resource::<crate::components::InputState>()
            .reads_resource::<crate::interaction::ActionBindings>()
            .writes_resource::<crate::interaction::ActionState>()
            .writes_resource::<crate::interaction::InjectedKeyPulse>()
            .writes_resource::<crate::interaction::InjectedKeyHold>(),
    );
    // #6350 — VATS enter/exit on the key edge. EXCLUSIVE: the mode
    // state is the freeze switch the whole frame reads, and
    // `player_controller_system`'s VATS suppression gates read it too —
    // a parallel write would conflict with every reader. Exclusive Early
    // also runs after the parallel batch, i.e. after this frame's
    // `ActionState` edges exist.
    //
    // #6812 — the app loop's `dt` scaling reads `VatsState` BEFORE this runs,
    // so the world freeze trails the mode edge by one frame. Do not move this
    // writer to remove it; pinned by
    // `vats_mode_is_written_after_the_early_movement_gate_and_before_its_action_consumers`.
    // `player_controller_system` moved to PrePhysics (MOT-SIM-007), so its
    // movement gate reads this frame's `VatsState`.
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
            // #8140 — Paralyzing Palm: the flag hook composes through the shared perk access, and a triggered
            // strike casts the default PerkParalyzingPalm spell through `magic_effects::cast_spell`.
            .with(byroredux_scripting::perk_entry_points::perk_entry_composition_access)
            .with(byroredux_scripting::perk_entry_points::perk_fragment_report_access)
            .reads_resource::<byroredux_scripting::magic::SpellCatalog>()
            .writes::<byroredux_scripting::magic_effects::ActiveMagicEffects>()
            .writes_resource::<byroredux_scripting::magic_effects::PendingMagicHits>()
            .writes::<byroredux_scripting::story_manager::StoryEvent>()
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
    // #3111 — weather writes WindField, which the player controller samples
    // for water waves. Weather is exclusive, serialized after the parallel
    // batch, so the access analyzer and runtime agree: there is no same-stage
    // read/write race inside Early.
    // #4186 — the exclusive phase runs after Early's parallel batch, so an
    // Early-parallel WindField reader sees the WindField `weather_system`
    // wrote on the previous frame. Accepted cross-stage lag — wave-scroll and
    // wind-wave scale change over seconds-to-minutes timescales — and
    // structurally invisible to `analyze_pair`, which never compares a
    // parallel entry against an exclusive one (#3653 is the documented-and-
    // pinned precedent). `player_controller_system` was that reader until
    // MOT-SIM-007 moved it to PrePhysics; it now runs after this system and
    // samples this frame's write. Any new Early-parallel WindField consumer
    // silently inherits the lag.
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
