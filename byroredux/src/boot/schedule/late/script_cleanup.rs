//! The end-of-Late drain of the one-frame event markers.
//!
//! Split out of `late.rs` (#6703).

use byroredux_core::ecs::{Scheduler, Stage};

/// The end-of-Late drain of the one-frame event markers.
pub(super) fn register_script_cleanup_systems(scheduler: &mut Scheduler) {
    scheduler.add_exclusive(Stage::Late, byroredux_scripting::event_cleanup_system);
    // #7653 — an item script's `RemoveMe` or `player.UnequipItem` appends to `EquipmentEventBatch` while the item
    // system runs (registered in `script_hosts`), so the extension adapter reads the batch after it. The cleanup
    // follows the adapter.
    scheduler.run_after(
        byroredux_core::ecs::system_name(&crate::extensions::extension_equipment_dispatch_system),
        byroredux_core::ecs::system_name(&byroredux_scripting::obscript_objects::obscript_item_system),
    );
    scheduler.run_after(
        byroredux_core::ecs::system_name(&byroredux_scripting::event_cleanup_system),
        byroredux_core::ecs::system_name(&crate::extensions::extension_equipment_dispatch_system),
    );
    // The markers are drained only after every consumer has run.
    scheduler.run_after(
        byroredux_core::ecs::system_name(&byroredux_scripting::event_cleanup_system),
        byroredux_core::ecs::system_name(&crate::extensions::extension_activation_dispatch_system),
    );
    scheduler.run_after(
        byroredux_core::ecs::system_name(&byroredux_scripting::event_cleanup_system),
        byroredux_core::ecs::system_name(&crate::extensions::extension_cell_load_dispatch_system),
    );
    scheduler.run_after(
        byroredux_core::ecs::system_name(&byroredux_scripting::event_cleanup_system),
        byroredux_core::ecs::system_name(
            &crate::npc_spawn::loot_appearance::equipment_appearance_system,
        ),
    );
}
