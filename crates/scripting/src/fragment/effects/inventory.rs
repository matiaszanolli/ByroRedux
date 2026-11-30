//! The inventory effect applier plus `add_items` / `remove_items`. (#5468, split from `effects.rs`)

use byroredux_plugin::esm::records::SlotHands;
use super::*;

/// `RemoveItem`'s runtime (M47.2): take up to `count` of `item_form_id` from
/// `source`'s stacks, first-authored first, and move them to `destination` or
/// drop them.
///
/// Rows are zeroed in place, never removed, so the inventory indices that
/// `EquipmentSlots` holds stay valid (the `consume_item` / `transfer_loot`
/// discipline); an emptied row's equipment is released. A fully drained
/// stack that carries a per-instance identity travels whole to the
/// destination, or returns its instance to the [`ItemInstancePool`] when the
/// items vanish. Script `OnItemRemoved` / `OnItemAdded` see the move. Every
/// guard is scoped: the inventory write, then equipment, then the pool, then
/// the event batches — none is held across another.
pub fn remove_items(
    world: &World,
    source: EntityId,
    item_form_id: u32,
    count: u32,
    destination: Option<EntityId>,
) {
    use byroredux_core::ecs::components::InventoryIndex;
    if count == 0 || destination == Some(source) {
        return;
    }
    let mut removed = 0u32;
    let mut emptied: Vec<InventoryIndex> = Vec::new();
    // Rows a removal left with items, and how many: a row in both hands that drops below two keeps one (#7405).
    let mut reduced: Vec<(InventoryIndex, u32)> = Vec::new();
    let mut freed_instances = Vec::new();
    {
        let Some(mut inventories) = world.query_mut::<Inventory>() else {
            return;
        };
        if let Some(destination) = destination {
            // Validate the destination before taking anything: a missing
            // destination loses no items.
            if inventories.get_mut(destination).is_none() {
                inventories.insert(destination, Inventory::new());
            }
        }
        let Some(inventory) = inventories.get_mut(source) else {
            log::debug!("fragment RemoveItem skipped: container has no Inventory");
            return;
        };
        let mut moved: Vec<ItemStack> = Vec::new();
        // #6544 — a removal by form is not a choice of copy, so plain rows go before instanced ones (an improved
        // piece carries its quality; `Inventory::add` appends a later plain copy after it, which index order
        // alone would have kept). Within each class the rows keep their index order.
        let mut order: Vec<usize> = inventory
            .items
            .iter()
            .enumerate()
            .filter(|(_, stack)| stack.base_form_id == item_form_id && stack.count != 0)
            .map(|(index, _)| index)
            .collect();
        order.sort_by_key(|&index| (inventory.items[index].instance.is_some(), index));
        for index in order {
            if removed == count {
                break;
            }
            let stack = &mut inventory.items[index];
            let take = stack.count.min(count - removed);
            removed += take;
            if take == stack.count {
                // The whole row goes: its instance identity moves with it
                // (or is freed), and its equipment is released below.
                let whole = std::mem::replace(stack, ItemStack::new(item_form_id, 0));
                if let Ok(index) = u32::try_from(index) {
                    emptied.push(InventoryIndex(index));
                }
                if destination.is_some() {
                    moved.push(whole);
                } else if let Some(instance) = whole.instance {
                    freed_instances.push(instance);
                }
            } else {
                stack.count -= take;
                if let Ok(row) = u32::try_from(index) {
                    reduced.push((InventoryIndex(row), stack.count));
                }
                if destination.is_some() {
                    moved.push(ItemStack::new(item_form_id, take));
                }
            }
        }
        if let Some(destination) = destination {
            let destination = inventories
                .get_mut(destination)
                .expect("validated under the same guard");
            // #5871 — plain stacks fold into the destination's row for the
            // form instead of fragmenting one row per transfer.
            for stack in moved {
                destination.add(stack);
            }
        }
    }
    if removed == 0 {
        return;
    }
    // #5863 — an emptied row that was equipped is an unequip: the slot is
    // released (below), the combat weapon is dropped with its row, and the
    // unequip is announced (`OnObjectUnequipped`, the visible armor), as
    // `transfer_loot` does. Selling an equipped weapon used to leave its
    // damage in `attack_damage` until a reload, and a removed armor stayed
    // on the NPC for the session.
    let mut unequipped: Vec<crate::EquipmentChange> = Vec::new();
    if !reduced.is_empty()
        && let Some(mut equipment) = world.query_mut::<EquipmentSlots>()
        && let Some(slots) = equipment.get_mut(source)
    {
        for &(index, count) in &reduced {
            slots.settle_hands_for_count(index, count);
        }
    }
    if !emptied.is_empty() {
        if let Some(mut equipment) = world.query_mut::<EquipmentSlots>()
            && let Some(slots) = equipment.get_mut(source) {
                for index in &emptied {
                    if slots.release(*index) {
                        unequipped.push(crate::EquipmentChange {
                            item_form_id,
                            equipped: false,
                        });
                    }
                }
            }
        if let Some(mut weapons) = world.query_mut::<byroredux_core::ecs::components::EquippedWeapon>()
            && weapons
                .get(source)
                .is_some_and(|weapon| emptied.contains(&weapon.inventory_index))
            {
                weapons.remove(source);
            }
    }
    if !freed_instances.is_empty()
        && let Some(mut pool) =
            world.try_resource_mut::<byroredux_core::ecs::resources::ItemInstancePool>()
        {
            for instance in freed_instances {
                pool.release(instance);
            }
        }
    let transfer = |added| crate::ItemTransfer {
        item_form_id,
        count: removed,
        added,
        stolen: false,
    };
    crate::emit_item_transfers(world, source, [transfer(false)]);
    if !unequipped.is_empty() {
        crate::emit_equipment_changes(world, source, unequipped);
    }
    if let Some(destination) = destination {
        crate::emit_item_transfers(world, destination, [transfer(true)]);
    }
}

/// `AddItem` / `EquipItem` — the `Inventory` + `EquipmentSlots` arms.
///
/// #4340 — split out of [`apply_effect`], whose arms are now one-line
/// delegates. The bodies moved verbatim; every lock they take stays
/// named in `apply_effect`'s nested-lock residual list, which the #3949
/// scan now reads across these helpers too.
pub(super) fn apply_inventory_effect(
    effect: &Effect,
    context: QuestFormId,
    vmad: Option<&ScriptInstanceData>,
    world: &World,
    stages: &QuestStageState,
    deferred: &mut DeferredFragmentEffects,
) -> Option<QuestStageAdvanced> {
    match effect {
        Effect::AddItem {
            container,
            item,
            count,
            silent,
        } => {
            let container_entity = resolve_actor(
                vmad,
                world,
                context,
                container,
                &deferred.scene_actor_bindings,
                deferred.speaker,
            )?;
            let item_form_id = resolve_property_form_id(vmad, item.property_name())?;
            let count = &resolve_item_count(count, context, vmad, world, stages, deferred)?;
            add_items(world, container_entity, item_form_id, *count);
            // #5913 — `abSilent = false` on an add to the player is a pickup:
            // the notice is raised once the quest guards drop.
            if !*silent && crate::papyrus_demo::PapyrusPlayerEntity::get(world) == Some(container_entity) {
                deferred.messages.push(super::evaluate::PendingMessage::ItemAdded(item_form_id, *count));
            }
            None
        }
        Effect::RemoveItem {
            container,
            item,
            count,
            destination,
        } => {
            let bindings = &deferred.scene_actor_bindings;
            let source = resolve_actor(vmad, world, context, container, bindings, deferred.speaker)?;
            let item_form_id = resolve_property_form_id(vmad, item.property_name())?;
            let count = &resolve_item_count(count, context, vmad, world, stages, deferred)?;
            let destination = match destination {
                Some(via) => Some(resolve_actor(vmad, world, context, via, bindings, deferred.speaker)?),
                None => None,
            };
            remove_items(world, source, item_form_id, *count, destination);
            None
        }
        Effect::EquipItem {
            actor,
            item,
            silent: _,
            left,
        } => {
            let actor = resolve_actor(vmad, world, context, actor, &deferred.scene_actor_bindings, deferred.speaker)?;
            let item_form_id = resolve_property_form_id(vmad, item.property_name())?;
            let hand = if *left { crate::hands::Hand::Left } else { crate::hands::Hand::Right };
            // Hand Equipment — a shield takes the left hand (HND-SLOT-003/-004).
            let shield = world
                .try_resource::<crate::hands::HandCatalog>()
                .is_some_and(|catalog| catalog.is_shield(item_form_id));
            let slot_mask = world
                .try_resource::<crate::EquipItemCatalog>()
                .and_then(|catalog| catalog.slot_mask(item_form_id));
            // No armor slot (a weapon or a torch), or the player's shield: the binary's inventory owns the
            // wielded-weapon state and the hand rules' cache, so the request waits for it with its hand.
            let player = crate::papyrus_demo::PapyrusPlayerEntity::get(world) == Some(actor);
            let Some(slot_mask) = slot_mask.filter(|_| !(shield && player)) else {
                log::debug!("fragment EquipItem: item {item_form_id:08X} queued for the inventory");
                if let Some(mut pending) = world.try_resource_mut::<crate::equipment::PendingNonArmorEquips>() {
                    pending.0.push((actor, item_form_id, hand));
                }
                return None;
            };
            // Another actor's shield goes through the hand rules here, read before the guards below.
            let shield_facts = shield.then(|| crate::hands::hand_facts(world, actor, None));
            let Some((mut inventories, mut equipment)) =
                world.query_2_mut_mut::<Inventory, EquipmentSlots>()
            else {
                log::debug!(
                    "fragment EquipItem skipped: inventory/equipment storage is unavailable"
                );
                return None;
            };
            let Some(inventory) = inventories.get_mut(actor) else {
                log::debug!("fragment EquipItem skipped: actor has no Inventory");
                return None;
            };
            let Some(index) = inventory
                .first_row_of(item_form_id)
                .and_then(|index| u32::try_from(index).ok())
                .map(InventoryIndex)
            else {
                log::debug!(
                    "fragment EquipItem skipped: actor does not carry item {item_form_id:08X}"
                );
                return None;
            };
            if equipment.get_mut(actor).is_none() {
                equipment.insert(actor, EquipmentSlots::new());
            }
            let slots = equipment
                .get_mut(actor)
                .expect("just present or inserted above");
            if slots.is_equipped(index) {
                return None;
            }
            let displaced = match &shield_facts {
                Some(facts) => crate::hands::equip_to_hand(
                    slots,
                    crate::hands::HandEquip::Shield { index, mask: slot_mask },
                    crate::hands::Hand::Left,
                    facts,
                )
                .map(|change| change.items)
                .unwrap_or_default(),
                None => slots.equip(slot_mask, index),
            };
            let mut changes = displaced
                .into_iter()
                .filter(|displaced| !slots.is_equipped(*displaced))
                .filter_map(|displaced| {
                    inventory
                        .get(displaced)
                        .map(|stack| crate::EquipmentChange {
                            item_form_id: stack.base_form_id,
                            equipped: false,
                        })
                })
                .collect::<Vec<_>>();
            changes.push(crate::EquipmentChange {
                item_form_id,
                equipped: true,
            });
            drop(inventories);
            drop(equipment);
            crate::emit_equipment_changes(world, actor, changes);
            None
        }
        Effect::EquipSpell { actor, spell, left, equip } => {
            let actor = resolve_actor(vmad, world, context, actor, &deferred.scene_actor_bindings, deferred.speaker)?;
            let spell = resolve_property_form_id(vmad, spell.property_name())?;
            let hand = if *left { crate::hands::Hand::Left } else { crate::hands::Hand::Right };
            let hands = world.try_resource::<crate::hands::HandCatalog>().and_then(|catalog| catalog.spell_hands(spell));
            // Read before the slots are borrowed.
            let facts = crate::hands::hand_facts(world, actor, None);
            let mut equipment = world.query_mut::<EquipmentSlots>()?;
            let slots = equipment.get_mut(actor)?;
            if !*equip {
                crate::hands::unequip_spell(slots, spell, hand, hands);
                return None;
            }
            // A spell with no slot is held in the hand asked for.
            let item = crate::hands::HandEquip::Spell { form: spell, hands: hands.unwrap_or(SlotHands::Either) };
            let Some(change) = crate::hands::equip_to_hand(slots, item, hand, &facts) else {
                log::debug!("fragment EquipSpell: spell {spell:08X}'s slot is no hand");
                return None;
            };
            drop(equipment);
            let changes: Vec<crate::EquipmentChange> = world
                .get::<Inventory>(actor)
                .map(|inventory| {
                    change
                        .items
                        .iter()
                        .filter_map(|&taken| inventory.get(taken).map(|stack| crate::EquipmentChange { item_form_id: stack.base_form_id, equipped: false }))
                        .collect()
                })
                .unwrap_or_default();
            if !changes.is_empty() {
                crate::emit_equipment_changes(world, actor, changes);
            }
            None
        }
        _ => unreachable!("apply_inventory_effect received a non-inventory effect"),
    }
}

/// The load order's leveled item lists (`LVLI`), by FormID, for `AddItem` of a list.
/// `NOT_SAVED_BY_DESIGN`: rebuilt from the records at every content load.
#[derive(Debug, Default, Clone)]
pub struct LeveledItemLists(pub std::sync::Arc<std::collections::HashMap<u32, byroredux_plugin::esm::records::LeveledList>>);

impl byroredux_core::ecs::Resource for LeveledItemLists {}

impl LeveledItemLists {
    pub fn from_index(index: &byroredux_plugin::esm::records::EsmIndex) -> Self {
        Self(std::sync::Arc::new(index.leveled_items.clone()))
    }
}

/// Add `count` of `item_form_id` to `container`'s inventory (creating one: in
/// Bethesda's runtime every object can receive items), emitting `OnItemAdded`.
/// A leveled item list is resolved at the receiver's level into the items it
/// gives, as a container's leveled contents are: New Vegas's starting gear is
/// `player.additem CondNV9mmPistolLoot 1` (Doc Mitchell's outro), a list, not a
/// weapon.
pub fn add_items(world: &World, container: EntityId, item_form_id: u32, count: u32) {
    // #7344 — adding nothing adds no row and announces no transfer (a zero-count `OnItemAdded` is a phantom
    // event; the take-all twin was #7231).
    if count == 0 {
        return;
    }
    let lists = world.try_resource::<LeveledItemLists>().map(|lists| std::sync::Arc::clone(&lists.0));
    if let Some(lists) = lists.filter(|lists| lists.contains_key(&item_form_id)) {
        let level = world.get::<byroredux_core::character::CharacterLevel>(container).map_or(1, |level| level.level.max(1));
        let mut items = Vec::new();
        byroredux_plugin::equip::expand_leveled_items(item_form_id, count, level, &lists, &mut items);
        for (item, count) in items {
            add_items(world, container, item, count);
        }
        return;
    }
    let Some(mut inventories) = world.query_mut::<Inventory>() else {
        log::debug!("fragment AddItem skipped: Inventory component never registered");
        return;
    };
    if inventories.get_mut(container).is_none() {
        // An interior-mutable insert onto an already-registered storage, not
        // a structural `&mut World` mutation.
        inventories.insert(container, Inventory::new());
    }
    inventories
        .get_mut(container)
        .expect("just present or inserted above")
        .add(ItemStack::new(item_form_id, count));
    drop(inventories);
    // `OnItemAdded` sees a scripted add like any other (M47.2).
    crate::emit_item_transfers(
        world,
        container,
        [crate::ItemTransfer {
            item_form_id,
            count,
            added: true,
            stolen: false,
        }],
    );
}

#[cfg(test)]
mod leveled_add_tests {
    use super::*;
    use byroredux_plugin::esm::records::{LeveledEntry, LeveledList};

    /// `AddItem` of a leveled list gives what the list resolves to at the receiver's level, never
    /// the list's own form: New Vegas's `player.additem CondNV9mmPistolLoot 1` is the starting
    /// pistol. Here a list offers a level-1 and a level-10 entry; a level-1 receiver gets the first.
    #[test]
    fn adding_a_leveled_list_adds_what_it_resolves_to() {
        const LIST: u32 = 0x000E_3982;
        const PISTOL: u32 = 0x0000_E3A1;
        const RIFLE: u32 = 0x0000_E3A2;
        let mut world = World::new();
        world.register::<Inventory>();
        world.register::<byroredux_core::character::CharacterLevel>();
        let list = LeveledList {
            form_id: LIST,
            entries: vec![
                LeveledEntry { level: 1, form_id: PISTOL, count: 1, condition: None },
                LeveledEntry { level: 10, form_id: RIFLE, count: 1, condition: None },
            ],
            editor_id: "CondNV9mmPistolLoot".into(),
            chance_none: 0,
            flags: 0,
        };
        world.insert_resource(LeveledItemLists(std::sync::Arc::new([(LIST, list)].into_iter().collect())));
        let player = world.spawn();
        add_items(&world, player, LIST, 1);
        let inventory = world.get::<Inventory>(player).unwrap();
        let held: Vec<(u32, u32)> = inventory.items.iter().map(|stack| (stack.base_form_id, stack.count)).collect();
        assert_eq!(held, vec![(PISTOL, 1)]);
    }

    /// #7344 — an `AddItem` of 0 adds no row and raises no `OnItemAdded`: the take-all twin (#7231) published
    /// zero-count transfers the same way.
    #[test]
    fn adding_zero_adds_no_row_and_no_transfer() {
        const ITEM: u32 = 0x0000_0F00;
        let mut world = World::new();
        world.register::<Inventory>();
        world.register::<crate::ItemEventBatch>();
        let player = world.spawn();
        world.insert(player, Inventory::new());
        add_items(&world, player, ITEM, 0);
        assert!(world.get::<Inventory>(player).unwrap().items.is_empty(), "no zero row");
        assert!(world.get::<crate::ItemEventBatch>(player).is_none(), "no phantom transfer");
        add_items(&world, player, ITEM, 2);
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(ITEM), 2);
        assert_eq!(world.get::<crate::ItemEventBatch>(player).map(|batch| batch.0.len()), Some(1));
    }
}

#[cfg(test)]
mod dual_wield_removal_tests {
    use super::*;
    use byroredux_core::ecs::components::InventoryIndex;

    /// #7405 — the hand rules let one row sit in both hands only while it holds two or more. A removal that takes
    /// the row down to one (a sale, a script's `RemoveItem`) must not leave that one item in both hands: the left
    /// hand is released and the right keeps it. While two remain, both hands keep the row.
    #[test]
    fn removing_from_a_dual_wielded_stack_keeps_one_item_in_one_hand() {
        const DAGGER: u32 = 0x0001_397E;
        let mut world = World::new();
        world.register::<Inventory>();
        world.register::<EquipmentSlots>();
        let actor = world.spawn();
        let mut inventory = Inventory::new();
        inventory.push(ItemStack::new(DAGGER, 3));
        world.insert(actor, inventory);
        let mut slots = EquipmentSlots::default();
        slots.equip_weapon(InventoryIndex(0));
        slots.left_hand = Some(InventoryIndex(0));
        world.insert(actor, slots);
        let hands = |world: &World| {
            let slots = world.get::<EquipmentSlots>(actor).unwrap();
            (slots.weapon, slots.left_hand)
        };

        remove_items(&world, actor, DAGGER, 1, None);
        assert_eq!(hands(&world), (Some(InventoryIndex(0)), Some(InventoryIndex(0))), "two left: both hands keep the row");

        remove_items(&world, actor, DAGGER, 1, None);
        assert_eq!(world.get::<Inventory>(actor).unwrap().count_of(DAGGER), 1);
        assert_eq!(hands(&world), (Some(InventoryIndex(0)), None), "one left: the right hand keeps it, the left is empty");
    }
}
