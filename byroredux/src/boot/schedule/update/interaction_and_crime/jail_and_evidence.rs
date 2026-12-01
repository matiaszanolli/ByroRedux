//! The rest bed, the jail bed and the player's seat.
//!
//! Split out of `interaction_and_crime.rs` (#6704); the rows, their order and their comments are unchanged.

use byroredux_core::ecs::{Access, Scheduler, Stage};

/// The rest bed, the jail bed and the player's seat.
pub(super) fn register_jail_and_evidence_systems(scheduler: &mut Scheduler) {
    scheduler.add_exclusive(Stage::Update, crate::oblivion_rest::bed_use_system);
    // Resting in a jail cell's bed ends the sentence; after the activation flush like every consumer.
    scheduler.add_exclusive_with_access(
        Stage::Update,
        crate::crime::jail_bed_system,
        Access::new()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads::<byroredux_scripting::ActivateEvent>()
            .reads::<byroredux_core::ecs::components::Furniture>()
            .writes_resource::<byroredux_scripting::obscript_ledger::ObScriptLedger>()
            .writes_resource::<byroredux_scripting::obscript_more::PendingSleep>()
            .writes_resource::<byroredux_scripting::PlayerMoveRequest>()
            .writes_resource::<crate::notifications::PlayerNotifications>(),
    );
    // A seat the player activated seats them; moving stands them up (`player_seat.rs`).
    scheduler.add_exclusive_with_access(
        Stage::Update,
        crate::player_seat::player_seat_system,
        Access::new()
            .reads_resource::<crate::systems::PlayerEntity>()
            .reads::<byroredux_scripting::ActivateEvent>()
            .reads::<byroredux_core::ecs::components::Furniture>()
            .reads_resource::<crate::interaction::ActionState>()
            .reads_resource::<byroredux_scripting::PlayerControlState>()
            .writes::<byroredux_core::ecs::components::Seated>(),
    );
}
