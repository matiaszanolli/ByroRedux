//! Loot, ownership and pickup: loot-source classification, cell ownership stamps, theft owners, container transfer, placed-item pickup.

use super::*;

pub(crate) fn is_loot_source(world: &World, entity: byroredux_core::ecs::EntityId) -> bool {
    if PlayerEntity::get(world)
        == Some(entity)
    {
        return false;
    }
    if world
        .get::<byroredux_core::ecs::components::Dead>(entity)
        .is_some()
    {
        return true;
    }
    let Some(base) = world
        .get::<byroredux_scripting::SceneAliasCandidate>(entity)
        .map(|identity| identity.base_form_id)
    else {
        return false;
    };
    world
        .try_resource::<InventoryCatalog>()
        .is_some_and(|catalog| catalog.containers.contains(&base))
}

/// #4699 — CELL-level ownership (`XOWN`/`XRNK`/`XGLB` on the CELL) as the
/// fallback for placements that author none of their own. A REFR's own
/// `XOWN` overrides its cell's (#692, stamped in `synth_child`), so only
/// roots still without [`Owned`] take the cell's. Scoped to what the theft
/// rule reads — containers and loose items (catalogued bases) — so actors
/// and statics in an owned interior carry nothing. Called once per loaded
/// entity range, beside the `CellRoot` stamp for the same range.
///
/// [`Owned`]: byroredux_core::ecs::components::Owned
pub(crate) fn stamp_cell_ownership(
    world: &mut World,
    ownership: Option<&byroredux_plugin::esm::cell::CellOwnership>,
    first: byroredux_core::ecs::EntityId,
    last: byroredux_core::ecs::EntityId,
) {
    use byroredux_core::ecs::components::Owned;
    let Some(ownership) = ownership else {
        return;
    };
    let targets: Vec<_> = {
        let Some(catalog) = world.try_resource::<InventoryCatalog>() else {
            return;
        };
        let Some(identities) = world.query::<byroredux_scripting::SceneAliasCandidate>() else {
            return;
        };
        let owned = world.query::<Owned>();
        (first..last)
            .filter(|&entity| {
                identities.get(entity).is_some_and(|identity| {
                    catalog.containers.contains(&identity.base_form_id)
                        || catalog.is_pickup_base(identity.base_form_id)
                }) && owned
                    .as_ref()
                    .is_none_or(|owned| owned.get(entity).is_none())
            })
            .collect()
    };
    let owned = Owned {
        owner_form_id: ownership.owner_form_id,
        faction_rank: ownership.faction_rank,
        global_var_form_id: ownership.global_var_form_id,
    };
    world.insert_batch(targets.into_iter().map(|entity| (entity, owned)));
}

/// The ownership `source` carries: a script's `SetActorOwner` / `SetFactionOwner` (a cleared owner is
/// `Some(0)`, so unowned), else the `XOWN` the cell loader stamped (#5866). One read for every rule that asks
/// who owns a reference: the theft rule, the player's bed, an actor's seat.
fn authored_ownership(
    world: &World,
    source: byroredux_core::ecs::EntityId,
) -> Option<byroredux_core::ecs::components::Owned> {
    match byroredux_scripting::owner_override(world, source) {
        Some(0) => None,
        Some(owner) => Some(byroredux_core::ecs::components::Owned {
            owner_form_id: owner,
            faction_rank: None,
            global_var_form_id: None,
        }),
        None => world
            .get::<byroredux_core::ecs::components::Owned>(source)
            .map(|owned| *owned),
    }
}

/// Whether an actor of NPC_ base `base`, holding `ranks`, is the owner `owned` names: that base itself, or a
/// faction it is ranked in, at the `XRNK` bar when one is authored (any rank otherwise).
fn holds_ownership(
    owned: &byroredux_core::ecs::components::Owned,
    base: Option<u32>,
    ranks: Option<&byroredux_core::ecs::components::FactionRanks>,
) -> bool {
    base == Some(owned.owner_form_id)
        || ranks
            .and_then(|ranks| ranks.rank(owned.owner_form_id))
            .is_some_and(|rank| {
                owned
                    .faction_rank
                    .is_none_or(|required| i32::from(rank) >= required)
            })
}

/// A reference has a foreign owner when it belongs to someone other than
/// the player or a faction the player holds the required rank in. What theft costs the
/// player is [`crate::crime::report_theft`]'s.
///
/// #4699 — "the player" is the Player `NPC_` base (0x7), what vanilla
/// authors in `XOWN` on player-owned containers; the 0x14 PlayerRef
/// sentinel this used to compare against appears in no master's `XOWN`,
/// so every player-owned container read as stolen. The faction exemption
/// honours the `XRNK` rank bar when one is authored (any rank otherwise),
/// against the player's own seeded [`FactionRanks`]. Cell-level ownership
/// reaches `Owned` through [`stamp_cell_ownership`].
///
/// [`FactionRanks`]: byroredux_core::ecs::components::FactionRanks
pub(crate) fn foreign_owner(
    world: &World,
    player: byroredux_core::ecs::EntityId,
    source: byroredux_core::ecs::EntityId,
) -> Option<u32> {
    let owned = authored_ownership(world, source)?;
    let player_base = world
        .try_resource::<InventoryCatalog>()
        .map(|catalog| catalog.player_base_form_id);
    let ranks = world.get::<byroredux_core::ecs::components::FactionRanks>(player);
    (!holds_ownership(&owned, player_base, ranks.as_deref())).then_some(owned.owner_form_id)
}

/// What an actor other than the player holds: the ownership rule of [`foreign_owner`], read against the
/// NPC_ base the actor was placed from and its seeded `FactionRanks`. CK *Sandbox*: a sandboxing actor uses
/// furniture "if they are not owned, or if they are owned by the NPC or its faction".
pub(crate) struct ActorHolds {
    base: Option<u32>,
    ranks: Option<byroredux_core::ecs::components::FactionRanks>,
}

impl ActorHolds {
    /// Read `actor`'s base and factions once, so a scan over many references holds no component lock.
    pub(crate) fn of(world: &World, actor: byroredux_core::ecs::EntityId) -> Self {
        Self {
            base: byroredux_scripting::relationships::actor_base(world, actor),
            ranks: world
                .get::<byroredux_core::ecs::components::FactionRanks>(actor)
                .map(|ranks| ranks.clone()),
        }
    }

    /// The owner of `source` when this actor does not hold it; `None` for an unowned reference or one the
    /// actor holds.
    pub(crate) fn foreign_owner(
        &self,
        world: &World,
        source: byroredux_core::ecs::EntityId,
    ) -> Option<u32> {
        let owned = authored_ownership(world, source)?;
        (!holds_ownership(&owned, self.base, self.ranks.as_ref())).then_some(owned.owner_form_id)
    }
}

/// Which stacks a loot transfer moves out of a source inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LootSelection {
    /// Every stack, then reset the source's equipment (take-all).
    All,
    /// An exact amount from the row the player saw when opening the quantity menu.
    Amount { index: InventoryIndex, expected: ItemStack, count: u32 },
}

/// Move items from a single row under the same guard that validates both inventories.
pub(crate) fn move_stack(
    from: &mut Inventory,
    index: InventoryIndex,
    expected: ItemStack,
    count: u32,
) -> Option<(ItemStack, u32)> {
    let row = from.items.get_mut(index.0 as usize)?;
    if *row != expected || count == 0 || count > row.count || (row.instance.is_some() && count != row.count) {
        return None;
    }
    if count == row.count {
        let whole = std::mem::replace(row, ItemStack::new(row.base_form_id, 0));
        return Some((whole, 0));
    }
    row.count -= count;
    Some((ItemStack::new(row.base_form_id, count), row.count))
}

pub(crate) fn update_transferred_equipment(world: &World, source: byroredux_core::ecs::EntityId, index: InventoryIndex, form: u32, remaining: u32) {
    let mut unequipped = false;
    if let Some(mut equipment) = world.query_mut::<EquipmentSlots>()
        && let Some(slots) = equipment.get_mut(source)
    {
        if remaining > 0 {
            slots.settle_hands_for_count(index, remaining);
            return;
        }
        unequipped = slots.release(index);
    }
    if remaining == 0 && let Some(mut weapons) = world.query_mut::<EquippedWeapon>()
        && weapons.get(source).is_some_and(|weapon| weapon.inventory_index == index)
    {
        weapons.remove(source);
        unequipped = true;
    }
    if unequipped {
        byroredux_scripting::emit_equipment_changes(world, source, [byroredux_scripting::EquipmentChange {
            item_form_id: form,
            equipped: false,
        }]);
    }
}

/// Deposits move the selected player row into an open container and emit the
/// same inventory events as a take, with the sender and recipient reversed.
pub(crate) fn deposit_stack(
    world: &World,
    player: byroredux_core::ecs::EntityId,
    target: byroredux_core::ecs::EntityId,
    index: InventoryIndex,
    expected: ItemStack,
    count: u32,
) -> Option<()> {
    if player == target || !is_loot_source(world, target) || item_transfer_restriction(world, expected.base_form_id).is_some()
        || world.get::<byroredux_core::ecs::components::Locked>(target).is_some()
    {
        return None;
    }
    let (stack, remaining) = {
        let mut inventories = world.query_mut::<Inventory>()?;
        can_receive_stack(inventories.get_mut(target)?, expected, count)?;
        let (stack, remaining) = move_stack(inventories.get_mut(player)?, index, expected, count)?;
        inventories.get_mut(target).expect("validated under the same guard").add(stack);
        (stack, remaining)
    };
    let event = |added| byroredux_scripting::ItemTransfer {
        item_form_id: stack.base_form_id,
        count: stack.count,
        added,
        stolen: false,
    };
    byroredux_scripting::emit_item_transfers(world, player, [event(false)]);
    byroredux_scripting::emit_item_transfers(world, target, [event(true)]);
    update_transferred_equipment(world, player, index, stack.base_form_id, remaining);
    Some(())
}

/// Why the player may not put `form` into a container or sell it, if they may not: a Quest Item (Oblivion and
/// Fallout 3/NV, read from the base record's header) or a Fallout Non-Playable item.
pub(crate) fn item_transfer_restriction(world: &World, form: u32) -> Option<&'static str> {
    let index = world.try_resource::<crate::components::LoadedCellIndex>()?;
    let item = &index.items.get(&form)?.common;
    if item.quest_item {
        Some("Quest items cannot be stored.")
    } else if non_playable_item(&index.0, form) {
        Some("This item cannot be transferred.")
    } else {
        None
    }
}

/// Whether `form` is a Quest Item, which the player can neither drop, store nor sell (UESP *Oblivion:Quest Items*;
/// the Fallout 3/NV Quest Item checkbox). Only Oblivion and Fallout 3/NV records set it (#7842).
pub(crate) fn quest_item(world: &World, form: u32) -> bool {
    world
        .try_resource::<crate::components::LoadedCellIndex>()
        .is_some_and(|index| index.items.get(&form).is_some_and(|item| item.common.quest_item))
}

/// Whether `form` is an item the player never holds: a Fallout `BMDT` Non-Playable armor or weapon (the NPC
/// Pip-Boy and its glove, a creature's weapon). The inventory and container panes do not list it, a take leaves
/// it on its source (#7837), and a deposit refuses it.
pub(crate) fn non_playable_item(index: &EsmIndex, form: u32) -> bool {
    index.items.get(&form).is_some_and(|item| item.common.non_playable)
}

/// Take the playable rows out of `items`, zeroing each in place so every row
/// keeps its position (the source's `EquipmentSlots` index into them), and
/// return them with the positions emptied, for releasing source equipment. A
/// row `non_playable` names, or one already empty, stays as it was. Split out
/// of `transfer_loot`'s `LootSelection::All` arm (#7971).
fn take_playable_rows(
    items: &mut [ItemStack],
    non_playable: &dyn Fn(u32) -> bool,
) -> (Vec<ItemStack>, Vec<(InventoryIndex, u32)>) {
    let mut emptied = Vec::new();
    let mut taken = Vec::with_capacity(items.len());
    for (position, row) in items.iter_mut().enumerate() {
        if non_playable(row.base_form_id) || (row.count == 0 && row.instance.is_none()) {
            continue;
        }
        emptied.push((InventoryIndex(position as u32), row.base_form_id));
        taken.push(std::mem::replace(row, ItemStack::new(row.base_form_id, 0)));
    }
    (taken, emptied)
}

/// Check that `Inventory::add` can merge this plain stack without saturating.
pub(crate) fn can_receive_stack(inventory: &Inventory, stack: ItemStack, count: u32) -> Option<()> {
    if stack.instance.is_none()
        && let Some(row) = inventory.items.iter().find(|row| row.instance.is_none() && row.base_form_id == stack.base_form_id)
    {
        row.count.checked_add(count)?;
    }
    Some(())
}

/// What one validated transfer moved — drives the notification wording and
/// the `ItemEventBatch` rows both sides publish. Whether it was theft is not
/// part of it (#6587): `transfer_loot` acts on that itself (the notification,
/// the `stolen` item-transfer flag, `AIPL`, `crime::report_theft`).
pub(crate) struct LootOutcome {
    pub item_count: u64,
    /// One `(base_form_id, count)` row per moved stack.
    pub rows: Vec<(u32, u32)>,
}

/// Move loot from `source` into the player's inventory. Shared by the
/// activation take-all path (`container_loot_system`) and the console smoke
/// path. All of the old take-all invariants are preserved: validation
/// before any mutation, whole-stack appends that keep the player's
/// equipment indices stable, instance handles never reallocated, and one
/// unequip event per source equipment index the transfer cleared.
///
/// Returns `None` (having moved nothing) when any validation fails: source
/// is the player, is not a loot source, is locked, or either side lacks an
/// `Inventory`.
pub(crate) fn transfer_loot(
    world: &World,
    player: byroredux_core::ecs::EntityId,
    source: byroredux_core::ecs::EntityId,
    selection: LootSelection,
) -> Option<LootOutcome> {
    if player == source
        || !is_loot_source(world, source)
        || world
            .get::<byroredux_core::ecs::components::Locked>(source)
            .is_some()
    {
        return None;
    }
    let stolen_from = foreign_owner(world, player, source);
    let stolen = stolen_from.is_some();
    // Non-playable rows stay where they are (#7837). Read before the inventory guard.
    let index = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone());
    let non_playable = |form: u32| index.as_deref().is_some_and(|index| non_playable_item(index, form));
    let mut outcome = LootOutcome {
        item_count: 0,
        rows: Vec::new(),
    };
    // Indices (not copies) of source rows this transfer emptied, each with
    // its base form id, so source equipment pointing at them can be released
    // after the storage guard drops. `All` clears every equipped index;
    // `Amount` changes one row.
    let mut changed_stack = None;
    let mut source_form_ids: Option<Vec<u32>> = None;
    // `All` with non-playable rows kept: the source rows it emptied, each released on its own afterwards, so the
    // kept rows keep their equipment.
    let mut emptied_rows: Option<Vec<(InventoryIndex, u32)>> = None;
    {
        let mut inventories = world.query_mut::<Inventory>()?;
        // One storage write guard covers both inventories; validate the
        // destination before taking anything so a missing player loses no loot.
        let destination = inventories.get_mut(player)?;
        if let LootSelection::Amount { expected, count, .. } = selection {
            can_receive_stack(destination, expected, count)?;
        }
        let source_inventory = inventories.get_mut(source)?;
        match selection {
            LootSelection::All => {
                let mut stacks = std::mem::take(&mut source_inventory.items);
                if stacks.iter().any(|stack| stack.count > 0 && non_playable(stack.base_form_id)) {
                    // Rows keep their positions, since the source's `EquipmentSlots` index into them: a taken
                    // row is zeroed in place (#7231), a non-playable one stays as it was.
                    let (new_stacks, new_emptied) = take_playable_rows(&mut stacks, &non_playable);
                    source_inventory.items = stacks;
                    stacks = new_stacks;
                    emptied_rows = Some(new_emptied);
                }
                outcome.item_count = stacks.iter().map(|stack| u64::from(stack.count)).sum();
                // #7231 — a row zeroed in place (a spent, sold or removed stack keeps its position) moved nothing: it
                // reports no transfer (no OnAdd / OnDrop, no stolen row), as the one-stack arm refuses it.
                outcome.rows = stacks
                    .iter()
                    .filter(|stack| stack.count > 0)
                    .map(|stack| (stack.base_form_id, stack.count))
                    .collect();
                source_form_ids = Some(
                    stacks.iter().map(|stack| stack.base_form_id).collect(),
                );
                let destination = inventories
                    .get_mut(player)
                    .expect("validated under the same guard");
                // Existing equipment indices stay stable and distinct
                // instance-pool identities are never merged or discarded;
                // plain stacks fold into the matching row (#5871).
                // An empty plain row is not handed to the player either (it would add a zero-count row for a form the
                // player has none of); an empty row still holding an instance moves, so its pool entry stays owned.
                for stack in stacks.into_iter().filter(|stack| stack.count > 0 || stack.instance.is_some()) {
                    destination.add(stack);
                }
            }
            LootSelection::Amount { index, expected, count } => {
                if non_playable(expected.base_form_id) {
                    return None;
                }
                let (stack, remaining) = move_stack(source_inventory, index, expected, count)?;
                outcome.item_count = u64::from(stack.count);
                outcome.rows.push((stack.base_form_id, stack.count));
                changed_stack = Some((index, stack.base_form_id, remaining));
                let destination = inventories
                    .get_mut(player)
                    .expect("validated under the same guard");
                destination.add(stack);
            }
        }
    }
    if outcome.item_count == 0 {
        return Some(outcome);
    }
    // Both sides observe the transfer: the player gains (`added`), the
    // source loses. Scripts on either entity read the same rows.
    byroredux_scripting::emit_item_transfers(
        world,
        player,
        outcome
            .rows
            .iter()
            .map(|&(item_form_id, count)| byroredux_scripting::ItemTransfer {
                item_form_id,
                count,
                added: true,
                stolen,
            }),
    );
    byroredux_scripting::emit_item_transfers(
        world,
        source,
        outcome
            .rows
            .iter()
            .map(|&(item_form_id, count)| byroredux_scripting::ItemTransfer {
                item_form_id,
                count,
                added: false,
                stolen,
            }),
    );
    // M43 — the Story Manager's `AIPL` (Player Add Item), once per transfer.
    crate::systems::story_events::raise_add_to_player_story_event(world, player, Some(source), stolen);
    let noun = if outcome.item_count == 1 { "item" } else { "items" };
    crate::notifications::push(
        world,
        if stolen {
            format!("Stolen {} {noun}", outcome.item_count)
        } else {
            format!("Took {} {noun}", outcome.item_count)
        },
    );
    if let Some(owner) = stolen_from {
        crate::crime::report_theft(world, player, owner, &outcome.rows);
    }
    // Equipment points into the source inventory, not the destination.
    // Snapshot unique indices and release every storage guard before
    // acquiring the next one or publishing the script event batch.
    if let Some(emptied) = emptied_rows {
        for (index, form) in emptied {
            update_transferred_equipment(world, source, index, form, 0);
        }
    } else if matches!(selection, LootSelection::All) {
        let mut equipped = Vec::new();
        if let Some(mut equipment) = world.query_mut::<EquipmentSlots>()
            && let Some(slots) = equipment.get_mut(source) {
                equipped.extend(slots.equipped_indices());
                *slots = EquipmentSlots::new();
            }
        if let Some(mut weapons) = world.query_mut::<EquippedWeapon>() {
            weapons.remove(source);
        }
        equipped.sort_unstable_by_key(|index| index.0);
        equipped.dedup();
        let form_ids = source_form_ids.unwrap_or_default();
        byroredux_scripting::emit_equipment_changes(
            world,
            source,
            equipped.into_iter().filter_map(|index| {
                form_ids.get(index.0 as usize).map(|&item_form_id| {
                    byroredux_scripting::EquipmentChange {
                        item_form_id,
                        equipped: false,
                    }
                })
            }),
        );
    } else if let Some((index, form, remaining)) = changed_stack {
        update_transferred_equipment(world, source, index, form, remaining);
    }
    Some(outcome)
}

/// Games whose installed container UI can browse the source without transferring it.
pub(crate) fn uses_container_browser(world: &World) -> bool {
    use byroredux_core::ecs::resources::menu_registry::{MenuGame, MenuRegistry};
    world.try_resource::<MenuRegistry>().is_some_and(|registry| matches!(registry.game(), MenuGame::Oblivion | MenuGame::Fallout3NV | MenuGame::Skyrim))
        || crate::scaleform_fo4_container::supported(world)
}

fn request_container_browser(world: &World, source: byroredux_core::ecs::EntityId) -> bool {
    use crate::menu_stack::{MenuRequest, MenuRequests};
    if !uses_container_browser(world) {
        return false;
    }
    let Some(mut requests) = world.try_resource_mut::<MenuRequests>() else { return false };
    if !requests.queue.iter().any(|request| matches!(request, MenuRequest::OpenContainer(_))) {
        requests.queue.push(MenuRequest::OpenContainer(source));
    }
    true
}

/// Consume canonical activation events without draining them: scripts observe
/// the same activation later in Update. Supported menus browse the source.
/// Other titles take all through [`transfer_loot`]. Loose world items still
/// go directly through [`pickup_loot`], including their authored `XCNT` count.
pub(crate) fn container_loot_system(world: &World, _dt: f32) {
    let Some(player) = PlayerEntity::get(world)
    else {
        return;
    };
    // #4701 — a corpse at the controls loots nothing. Scripted activations
    // by the player (`script.activate`, fragments) hit the same gate as E.
    if !crate::systems::player_can_act(world) {
        return;
    }
    let events: Vec<_> = world
        .query::<byroredux_scripting::ActivateEvent>()
        .map(|events| {
            events
                .iter()
                .map(|(entity, event)| (entity, event.activator))
                .collect()
        })
        .unwrap_or_default();
    for (target, activator) in events {
        // M47.2 — a script-blocked reference keeps its OnActivate but not
        // its default pickup / container processing.
        if activator != player
            || target == player
            || byroredux_scripting::default_activation_blocked(world, target)
        {
            continue;
        }
        if is_loot_source(world, target) {
            if world.get::<byroredux_core::ecs::components::Locked>(target).is_none()
                && !request_container_browser(world, target)
            {
                transfer_loot(world, player, target, LootSelection::All);
            }
        } else if pickup_loot(world, player, target) {
            // Handled: the item moved and the placement hid itself.
        }
    }
}

/// A world-placed item that can be picked up on activation: a base the item
/// catalog knows (anything with a name/weight — MISC, WEAP, ARMO, ALCH, …)
/// that is neither a container (those browse, see [`is_loot_source`]) nor
/// carrying its own `Inventory` (NPCs, already-looted containers).
pub(crate) fn is_pickup_target(world: &World, entity: byroredux_core::ecs::EntityId) -> bool {
    if world.get::<Inventory>(entity).is_some()
        || world
            .get::<byroredux_core::ecs::components::Dead>(entity)
            .is_some()
        || world.get::<PickedUp>(entity).is_some()
    {
        return false;
    }
    let Some(base) = world
        .get::<byroredux_scripting::SceneAliasCandidate>(entity)
        .map(|identity| identity.base_form_id)
    else {
        return false;
    };
    world
        .try_resource::<InventoryCatalog>()
        .is_some_and(|catalog| catalog.is_pickup_base(base))
}

// #6714 — the marker lives in `components::visibility` so the render collector reads it from the lowest layer.
pub(crate) use crate::components::PickedUp;

/// Authored stack size of an item placement — the REFR's `XCNT` (#4706).
/// Stamped on the placement root at spawn only when the REFR authors one;
/// an unstamped placement is a single item. Re-derived from the plugin on
/// every load, so it is never serialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlacedItemCount(pub(crate) u32);
impl Component for PlacedItemCount {
    type Storage = SparseSetStorage<Self>;
}

/// Execute a pickup: append one stack of the placement's base item (its
/// authored [`PlacedItemCount`], else one) to the player's inventory, hide
/// the placement's meshes, park the tombstone, and publish the
/// item/activation events. `false` when `target` is not a
/// pickup target or the player cannot receive items.
pub(crate) fn pickup_loot(
    world: &World,
    player: byroredux_core::ecs::EntityId,
    target: byroredux_core::ecs::EntityId,
) -> bool {
    take_placed_item(world, player, target, true)
}

/// [`pickup_loot`] for any actor. An NPC taker (a Find package picking up
/// what it was sent for) moves the item the same way - inventory, hidden
/// placement, tombstone, item-transfer events - but says nothing to the player
/// and cannot commit the *player's* theft: ownership is a rule about the
/// player's hands.
pub(crate) fn take_placed_item(
    world: &World,
    player: byroredux_core::ecs::EntityId,
    target: byroredux_core::ecs::EntityId,
    player_is_taker: bool,
) -> bool {
    if !is_pickup_target(world, target) {
        return false;
    }
    let Some((reference, base)) = world
        .get::<byroredux_scripting::SceneAliasCandidate>(target)
        .map(|identity| (identity.reference_form_id, identity.base_form_id))
    else {
        return false;
    };
    let stolen_from = if player_is_taker { foreign_owner(world, player, target) } else { None };
    let stolen = stolen_from.is_some();
    let count = world
        .get::<PlacedItemCount>(target)
        .map_or(1, |count| count.0.max(1));
    // Checked first, so a taker with nowhere to put the item leaves the reference's state on it.
    if world.get::<Inventory>(player).is_none() {
        return false;
    }
    // #7546 — a dropped item's reference carries its row's `ItemInstance`; whoever takes it gets
    // that state back. The two resource guards are taken one after the other, never nested.
    let carried = world
        .try_resource_mut::<byroredux_scripting::CreatedReferences>()
        .and_then(|mut created| created.take_instance(reference));
    let instance = carried.and_then(|state| {
        world
            .try_resource_mut::<byroredux_core::ecs::resources::ItemInstancePool>()
            .map(|mut pool| pool.allocate(state))
    });
    // The row keeps only the base form, so a quest's own copy is noted here.
    if player_is_taker {
        byroredux_scripting::note_quest_object_taken(world, target, base);
    }
    {
        let Some(mut inventories) = world.query_mut::<Inventory>() else {
            return false;
        };
        let Some(destination) = inventories.get_mut(player) else {
            return false;
        };
        destination.add(ItemStack {
            instance,
            ..ItemStack::new(base, count)
        });
    }
    // A `&World` system inserts through the query write guard (the
    // `apply_player_drowning_damage` pattern), which needs the storage to
    // exist — `boot/world.rs` pre-registers `PickedUp` for exactly this.
    // #4571 — the marker hides the placement's MESHES, but the meshes are
    // descendants: the root never carries a MeshHandle
    // (spawn_placement_root), and both render skips read the marker on the
    // mesh/skinned entity itself. Stamp the subtree like the
    // NpcAppearanceHidden sibling does, so the consumers see it without a
    // per-frame ancestor walk. #4983 — walk BEFORE taking the marker write:
    // holding it across the `Children`/`MeshHandle` walk recorded
    // `PickedUp → Children`, closing a cycle against the render skips'
    // `GlobalTransform → … → PickedUp` read. `PickedUp` stays a sink.
    let meshes = crate::npc_spawn::loot_appearance::mesh_entities_under(world, target);
    if let Some(mut markers) = world.query_mut::<PickedUp>() {
        markers.insert(target, PickedUp);
        for entity in meshes {
            markers.insert(entity, PickedUp);
        }
    }
    crate::cell_loader::reference_state::mark_picked_up(world, target);
    // #4818 — the collision entities are standalone (world-composed
    // transforms, no `Parent`), so the PickedUp subtree marker above cannot
    // reach them: without this sweep the taken item leaves an invisible
    // solid in the aim line that blocks selection of whatever sits behind
    // it and can be shoved around as a ghost body.
    crate::npc_spawn::loot_appearance::remove_collision_bodies(world, target);
    let mut name = world
        .try_resource::<InventoryCatalog>()
        .and_then(|catalog| catalog.entries.get(&base).map(|entry| entry.name.clone()))
        .unwrap_or_else(|| format!("Item {base:08X}"));
    if count > 1 {
        name = format!("{name} ({count})");
    }
    if player_is_taker {
        crate::notifications::push(
            world,
            if stolen {
                format!("Stolen {name}")
            } else {
                format!("Added {name}")
            },
        );
    }
    if let Some(owner) = stolen_from {
        crate::crime::report_theft(world, player, owner, &[(base, count)]);
    }
    // M43 — the Story Manager's `AIPL`; only the player's own pickups (an NPC taker is not "to player").
    if player_is_taker {
        crate::systems::story_events::raise_add_to_player_story_event(world, player, None, stolen);
    }
    byroredux_scripting::emit_item_transfers(
        world,
        player,
        [byroredux_scripting::ItemTransfer {
            item_form_id: base,
            count,
            added: true,
            stolen,
        }],
    );
    true
}
