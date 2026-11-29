//! Custom-event, activation and cell-load delivery to the extension host.
//!
//! Split out of `late.rs` (#6703); the rows, their order and their comments are unchanged.

use byroredux_core::ecs::{Access, Scheduler, Stage};

/// Custom-event, activation and cell-load delivery to the extension host.
pub(super) fn register_extension_event_systems(scheduler: &mut Scheduler) {
    scheduler.add_exclusive_with_access(
        Stage::Late,
        crate::extensions::extension_custom_event_dispatch_system,
        Access::new()
            // Spatial references resolve portable forms and prefer world transforms.
            .reads::<byroredux_core::ecs::components::FormIdComponent>()
            .reads::<byroredux_core::ecs::GlobalTransform>()
            .reads::<byroredux_core::ecs::Transform>()
            .reads_resource::<byroredux_core::form_id::FormIdPool>()
            .writes_resource::<crate::extensions::ExtensionHostSlot>()
            // Shared ModEvents are queued for both Papyrus dispatchers after the host lock drops.
            .writes_resource::<byroredux_scripting::VmModEventInbox>()
            .writes_resource::<byroredux_scripting::PapyrusModEventRuntime>()
            // Deferred actor-value, package, idle and reputation commands.
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()
            .reads_resource::<byroredux_core::character::CharacterRuleset>()
            .writes::<byroredux_core::ecs::components::ActorValues>()
            .writes::<byroredux_scripting::EvaluatePackageRequest>()
            .writes::<byroredux_scripting::ActorCinematicState>()
            .writes::<byroredux_core::character::FactionReputation>()
            // An actor-value command can trigger bleedout or a live death.
            .reads::<byroredux_core::ecs::components::ActorVitals>()
            .reads::<byroredux_core::ecs::components::CreatureActor>()
            .reads::<byroredux_scripting::ActorProtection>()
            .reads::<byroredux_scripting::SceneAliasCandidate>()
            .reads_resource::<byroredux_scripting::papyrus_demo::PapyrusPlayerEntity>()
            .reads_resource::<byroredux_scripting::ActorBaseProtectionOverrides>()
            .reads_resource::<byroredux_scripting::BleedoutRules>()
            .writes::<byroredux_scripting::Bleedout>()
            .writes::<byroredux_core::ecs::components::Dead>()
            .writes_resource::<crate::combat::PendingDeathReconciliations>()
            .reads_resource::<crate::cell_loader::CurrentCellContext>()
            .reads_resource::<crate::cell_loader::CurrentExteriorContext>()
            .reads_resource::<crate::components::LoadedCellIndex>()
            .writes::<byroredux_scripting::OnDeathEvent>()
            .writes_resource::<byroredux_scripting::obscript_state::KillRecords>()
            .writes::<byroredux_scripting::story_manager::StoryEvent>()
            .writes_resource::<byroredux_scripting::story_manager::PendingScriptStoryEvents>(),
    );
    // SDK Phase 3 — deliver activation only after every built-in consumer has
    // run and immediately before the transient marker is drained. The adapter
    // snapshots `ActivateEvent` and the cloneable host slot, drops both ECS
    // guards, then enters untrusted code and atomically commits own-state
    // commands. `writes_resource` describes the logical mutation behind the
    // slot's Arc<Mutex<_>>, even though no ECS resource guard spans the call.
    scheduler.add_exclusive_with_access(
        Stage::Late,
        crate::extensions::extension_activation_dispatch_system,
        Access::new()
            .reads::<byroredux_scripting::ActivateEvent>()
            .reads::<byroredux_core::ecs::components::FormIdComponent>()
            .reads::<byroredux_core::ecs::components::Name>()
            .reads::<byroredux_core::ecs::components::GlobalTransform>()
            .reads::<byroredux_core::ecs::components::Transform>()
            .reads_resource::<byroredux_scripting::papyrus_demo::PapyrusPlayerEntity>()
            .reads_resource::<byroredux_core::form_id::FormIdPool>()
            .reads_resource::<byroredux_core::string::StringPool>()
            .writes_resource::<crate::extensions::ExtensionHostSlot>(),
    );
    scheduler.add_exclusive_with_access(
        Stage::Late,
        crate::extensions::extension_cell_load_dispatch_system,
        Access::new()
            .reads::<byroredux_scripting::OnCellLoadEvent>()
            .reads::<byroredux_core::ecs::components::FormIdComponent>()
            .reads::<byroredux_core::ecs::components::Name>()
            .reads::<byroredux_core::ecs::components::GlobalTransform>()
            .reads::<byroredux_core::ecs::components::Transform>()
            .reads_resource::<byroredux_core::form_id::FormIdPool>()
            .reads_resource::<byroredux_core::string::StringPool>()
            .writes_resource::<crate::extensions::ExtensionHostSlot>(),
    );
}
