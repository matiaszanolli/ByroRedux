//! Runtime metadata needed by Papyrus equipment effects.
//!
//! `Actor.EquipItem` names a base item FormID, while the canonical ECS
//! equipment store needs that armor's biped-slot mask. Plugin parsing already
//! owns this mapping; this small read-only resource carries only the masks the
//! scripting runtime needs instead of retaining the entire `EsmIndex`.

use std::collections::HashMap;

use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::world::World;

use crate::events::{EquipmentChange, EquipmentEventBatch, ItemEventBatch, ItemTransfer};

#[derive(Debug, Clone, Default)]
pub struct EquipItemCatalog {
    /// Item FormID → biped mask, 64-bit for Starfield's `BO64` (#6778).
    biped_slot_masks: HashMap<u32, u64>,
}

impl EquipItemCatalog {
    pub fn slot_mask(&self, form_id: u32) -> Option<u64> {
        self.biped_slot_masks.get(&form_id).copied()
    }

    pub fn len(&self) -> usize {
        self.biped_slot_masks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.biped_slot_masks.is_empty()
    }
}

impl Resource for EquipItemCatalog {}

/// Replace the live item-to-biped-mask lookup with metadata from the current
/// plugin load order. Callers filter the full item index to armor records.
pub fn install_equip_item_catalog(
    world: &mut World,
    items: impl IntoIterator<Item = (u32, u64)>,
) -> usize {
    let catalog = EquipItemCatalog {
        biped_slot_masks: items.into_iter().filter(|(_, mask)| *mask != 0).collect(),
    };
    let count = catalog.len();
    world.insert_resource(catalog);
    count
}

/// Append ordered equipment transitions to the wearer's one-frame batch.
pub fn emit_equipment_changes(
    world: &World,
    wearer: byroredux_core::ecs::EntityId,
    changes: impl IntoIterator<Item = EquipmentChange>,
) {
    let changes = changes.into_iter().collect::<Vec<_>>();
    if changes.is_empty() {
        return;
    }
    let Some(mut events) = world.query_mut::<EquipmentEventBatch>() else {
        return;
    };
    if let Some(batch) = events.get_mut(wearer) {
        batch.0.extend(changes);
    } else {
        events.insert(wearer, EquipmentEventBatch(changes));
    }
}

/// Append ordered item transfers to the wearer's one-frame batch — the
/// intended `OnItemAdded`/`OnItemRemoved` channel, which has no reader yet
/// (see [`ItemEventBatch`], #4713). Same extend-or-insert shape as
/// [`emit_equipment_changes`] so several same-frame producers (a looted
/// stack pass, a consumption, a pickup) merge instead of overwriting.
///
/// Every inventory add announces itself here, so this is also where the
/// player's acquisitions reach the New Vegas *Acquire Item* challenges
/// (#6266).
pub fn emit_item_transfers(
    world: &World,
    wearer: byroredux_core::ecs::EntityId,
    transfers: impl IntoIterator<Item = ItemTransfer>,
) {
    let transfers = transfers.into_iter().collect::<Vec<_>>();
    if transfers.is_empty() {
        return;
    }
    let acquired: Vec<(u32, u32)> = transfers
        .iter()
        .filter(|transfer| transfer.added)
        .map(|transfer| (transfer.item_form_id, transfer.count))
        .collect();
    if let Some(mut events) = world.query_mut::<ItemEventBatch>() {
        if let Some(batch) = events.get_mut(wearer) {
            batch.0.extend(transfers);
        } else {
            events.insert(wearer, ItemEventBatch(transfers));
        }
    }
    // After the batch guard drops: a completed challenge starts its reward
    // script.
    note_acquisitions(world, wearer, acquired);
}

/// Count `acquired` `(item, count)` toward the player's *Acquire Item* challenges, and nothing else. The
/// half of [`emit_item_transfers`] an addition that must not run `OnAdd` still owes (a New Vegas recipe's
/// output, CRFT-TXN-009). Call with no batch guard held: a completed challenge starts its reward script.
pub fn note_acquisitions(world: &World, wearer: byroredux_core::ecs::EntityId, acquired: impl IntoIterator<Item = (u32, u32)>) {
    if crate::papyrus_demo::PapyrusPlayerEntity::get(world) != Some(wearer) {
        return;
    }
    for (item, count) in acquired.into_iter().filter(|&(_, count)| count > 0) {
        crate::challenges::note(
            world,
            crate::challenges::ChallengeEvent::ItemAcquired { item, count },
        );
    }
}

/// `EquipItem` of something the scripting crate cannot equip itself: an item with no armor biped
/// slot (`EquipItemCatalog`), which in practice is a weapon, or the player's shield (Hand Equipment
/// #7398: a shield takes the left hand and a two-handed weapon off it). Weapon state (the wielded weapon,
/// its damage and reach) is derived by the binary's inventory, so the request waits there:
/// `(actor entity, item base FormID, the hand asked for)`, drained by the app the frame it is raised.
/// `NOT_SAVED_BY_DESIGN`: consumed the frame it is raised.
#[derive(Debug, Default)]
pub struct PendingNonArmorEquips(pub Vec<(byroredux_core::ecs::storage::EntityId, u32, crate::hands::Hand)>);

impl Resource for PendingNonArmorEquips {}

pub(crate) fn register(world: &mut World) {
    world.init_resource::<EquipItemCatalog>();
    world.init_resource::<PendingNonArmorEquips>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_replaces_catalog_and_drops_zero_masks() {
        let mut world = World::new();
        register(&mut world);
        let count = install_equip_item_catalog(
            &mut world,
            [(0x1234, 1 << 12), (0x5678, 0), (0x9abc, 1 << 15)],
        );

        assert_eq!(count, 2);
        let catalog = world.resource::<EquipItemCatalog>();
        assert_eq!(catalog.slot_mask(0x1234), Some(1 << 12));
        assert_eq!(catalog.slot_mask(0x5678), None);
    }
}
