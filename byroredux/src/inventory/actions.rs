//! UI-driven inventory mutation: snapshot, consume / equip actions, and the equipped-weapon reconcilers.

use super::*;
use byroredux_plugin::esm::records::SlotHands;
use byroredux_scripting::hands::{hands_taken, Hand, HandCatalog, HandEquip};

/// Build the presentation snapshot only while the native inventory is visible.
pub(crate) fn snapshot(world: &World) -> Option<byroredux_native_ui::InventorySnapshot> {
    snapshot_for(world, PlayerEntity::get(world)?)
}

/// Build the same inventory view for another actor or a placed container.
pub(crate) fn snapshot_for(world: &World, player: byroredux_core::ecs::EntityId) -> Option<byroredux_native_ui::InventorySnapshot> {
    // Clone each component before acquiring the next storage lock. The menu
    // is off the hot path, and this preserves the ECS invariant that callers
    // never hold independently-acquired component locks in an arbitrary order.
    let inventory = (*world.get::<Inventory>(player)?).clone();
    let equipment = world
        .get::<EquipmentSlots>(player)
        .map(|equipment| (*equipment).clone());
    let equipped_ammo = crate::bow::equipped_ammo(world, player);
    let light_halved = byroredux_scripting::perk_entry_points::compose_light_items_flag(world, player);
    let book_index = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone());
    // The book before the catalog: the recipe query's order.
    let book = world.try_resource::<CraftingBook>();
    let catalog = world.try_resource::<InventoryCatalog>();
    let pool = world.try_resource::<ItemInstancePool>();
    let hands = world.try_resource::<HandCatalog>();

    let mut items = Vec::with_capacity(inventory.items.len());
    for (raw_index, stack) in inventory.items.iter().enumerate() {
        // #7837 — a non-playable item (the NPC Pip-Boy, a creature's weapon) is not the player's to see or take.
        if stack.count == 0 || book_index.as_deref().is_some_and(|index| super::non_playable_item(index, stack.base_form_id)) {
            continue;
        }
        let definition = catalog
            .as_ref()
            .and_then(|catalog| catalog.entries.get(&stack.base_form_id));
        let weight = catalog.as_ref().map_or(0.0, |catalog| catalog.row_weight(stack, pool.as_deref(), book.as_deref()));
        let skill_book = crate::book_menu::skill_book(book_index.as_deref(), stack.base_form_id);
        let index = raw_index as u32;
        // M43 — an improved item (Skyrim tempering) shows its quality, its rating bonus and its raised value.
        let quality = stack
            .instance
            .and_then(|instance| pool.as_ref()?.get(instance).map(|inst| inst.quality))
            .unwrap_or(0);
        let improvement = (quality > 0).then(|| crate::smithing::describe(quality, definition));
        let weapon_hands = hands
            .as_ref()
            .filter(|hands| hands.is_active() && definition.is_some_and(|item| item.equip_target == Some(EquipTarget::Weapon)))
            .map(|hands| hands.weapon_hands(stack.base_form_id));
        let equipped = equipment.as_ref().is_some_and(|slots| slots.is_equipped(InventoryIndex(index)))
            || equipped_ammo == Some(stack.base_form_id);
        items.push(byroredux_native_ui::InventoryItemView {
            index,
            form_id: stack.base_form_id,
            name: definition.map_or_else(
                || format!("Item {:08X}", stack.base_form_id),
                |definition| definition.name.clone(),
            ),
            category: definition.map_or("Unknown", |definition| definition.category),
            details: match (&improvement, definition) {
                (Some(improved), Some(definition)) if definition.details.is_empty() => improved.clone(),
                (Some(improved), Some(definition)) => format!("{} | {improved}", definition.details),
                (_, definition) => definition.map_or_else(String::new, |definition| definition.details.clone()),
            },
            count: stack.count,
            value: definition.map_or(0, |definition| ((definition.value as f32) * crate::smithing::value_mult(quality)).round() as u32),
            weight,
            // #3112 — `is_equipped`, not a bare `occupants` scan: the
            // wielded weapon lives outside the biped array and would
            // otherwise render as unequipped in the menu.
            equipped,
            equippable: definition.is_some_and(|definition| definition.equip_target.is_some())
                && (equipped || weapon_hands != Some(SlotHands::None)),
            consumable: skill_book.is_some() || catalog.as_ref().is_some_and(|catalog| {
                catalog.restorations.contains_key(&stack.base_form_id) || catalog.script_effects.contains_key(&stack.base_form_id)
            }),
            readable: crate::book_menu::readable(book_index.as_deref(), stack.base_form_id),
            // Hand Equipment (Q2) — a one-handed weapon where the hands are modelled.
            either_hand: matches!(weapon_hands, Some(SlotHands::Right | SlotHands::Either)),
            in_left: equipment.as_ref().is_some_and(|slots| slots.left_hand == Some(InventoryIndex(index))),
            in_right: equipment.as_ref().is_some_and(|slots| slots.weapon == Some(InventoryIndex(index))),
        });
    }
    items.sort_by(|left, right| {
        left.category
            .cmp(right.category)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.index.cmp(&right.index))
    });

    Some(byroredux_native_ui::InventorySnapshot {
        items,
        total_weight: catalog
            .as_ref()
            .map_or(0.0, |catalog| catalog.inventory_weight(&inventory, pool.as_deref(), book.as_deref(), light_halved)),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MutationResult {
    Consumed,
    Reading,
    /// One item left the inventory for the world (a created reference at the player).
    Dropped,
    Equipped,
    Unequipped,
    Unavailable,
}

/// A consume attempt that cannot proceed, with the precondition that failed (#6610): the queue drain's own warning
/// ("unavailable for the current player/item") names none, so an item a player could not use gave no clue why.
fn refuse(form_id: u32, reason: &str) -> MutationResult {
    log::warn!("consume_item {form_id:08X} refused: {reason}");
    MutationResult::Unavailable
}

/// Consume an item with a validated restoration plan. Preflight mutation and
/// leave a zero-count slot so equipment and UI indices never shift.
pub(super) fn consume_item(world: &mut World, index: u32, form_id: u32) -> MutationResult {
    use byroredux_core::ecs::components::{
        ActorValues, ActorVitals, Dead, TimedRestoration, TimedRestorations,
    };
    use byroredux_core::ecs::resources::ItemInstancePool;
    let Some(player) = PlayerEntity::get(world) else {
        return refuse(form_id, "there is no player entity");
    };
    if world.get::<Dead>(player).is_some() {
        return refuse(form_id, "the player is dead");
    }
    let Some(stack) = world
        .get::<Inventory>(player)
        .and_then(|r| r.items.get(index as usize).copied())
        .filter(|s| s.base_form_id == form_id && s.count > 0)
    else {
        return refuse(form_id, "inventory row is missing, spent, or not this item");
    };
    if crate::book_menu::request(world, form_id) {
        return MutationResult::Reading;
    }
    if world
        .get::<EquipmentSlots>(player)
        .is_some_and(|r| r.is_equipped(InventoryIndex(index)))
    {
        return refuse(form_id, "the row is equipped");
    }
    // #8146 — a FO3 / FNV skill book: reading it permanently raises the taught skill by its base one
    // point through *Adjust Book Skill Points* (hook 11; Comprehension adds one) and consumes the book.
    if let Some((skill, base)) = world
        .try_resource::<crate::components::LoadedCellIndex>()
        .and_then(|index| crate::book_menu::skill_book(Some(&index.0), form_id))
    {
        return read_skill_book(world, player, index, form_id, skill, base);
    }
    let Some((effects, scripted, name)) = world.try_resource::<InventoryCatalog>().and_then(|r| {
        let effects = r.restorations.get(&form_id).cloned();
        let scripted = r.script_effects.get(&form_id).cloned().unwrap_or_default();
        if effects.is_none() && scripted.is_empty() {
            return None;
        }
        Some((effects.unwrap_or_default(), scripted, r.entries.get(&form_id)?.name.clone()))
    }) else {
        return refuse(form_id, "the InventoryCatalog has no ingestible entry (no restoration or script effect) for it");
    };
    let (chem, radiation_value) = world
        .try_resource::<InventoryCatalog>()
        .map_or((false, None), |r| (r.chems.contains(&form_id), r.radiation_value));
    // Drop the catalog guard before the evaluator acquires component locks.
    // Re-evaluate at use time: acquiring a perk must not require a cell reload.
    let mut effects = effects;
    let mut context = byroredux_scripting::condition::ConditionContext::for_subject(player);
    context.target = Some(player); // ingestible target and caster are the user
    effects.retain(|branch| {
        byroredux_scripting::condition::evaluate_modeled(&branch.conditions, world, &context)
    });
    // #6610 — the scripted / value effects the caster runtime plays carry their authored CTDAs: those that
    // hold start, those that fail are left out, and a term the evaluator cannot read refuses the item whole
    // (never a half-drunk dose — the all-or-nothing rule of #6229, applied at use time).
    let mut started = Vec::with_capacity(scripted.len());
    for gated in &scripted {
        if let Some(unreadable) = gated.conditions.iter().find(|condition| !byroredux_scripting::condition::is_modeled(world, condition)) {
            return refuse(
                form_id,
                &format!("an effect-local condition (function {}) cannot be evaluated here", unreadable.function_index),
            );
        }
        if byroredux_scripting::condition::evaluate(&gated.conditions, world, &context) {
            let mut effect = gated.effect.clone();
            // *Modify Positive Chem Duration*: a chem's beneficial effects that last — not the
            // hard-coded UMON usage monitor, whose duration is the addiction bookkeeping window.
            if chem && !gated.hostile && effect.duration > 0.0 && effect.mgef != byroredux_scripting::magic_effects::UMON_EFFECT {
                effect.duration = chem_seconds(world, player, effect.duration);
            }
            // *Modify Radiation Consumed*: what damages the radiation value is radiation taken in.
            if let Some(value) = effect.value.as_mut()
                && Some(value.actor_value) == radiation_value
                && value.amount < 0.0
            {
                let rads = -value.amount;
                let taken = byroredux_scripting::perk_entry_points::compose_radiation_consumed(world, player, rads);
                if taken.is_finite() && taken >= 0.0 {
                    value.amount = -taken;
                    effect.magnitude = taken;
                }
            }
            started.push(effect);
        }
    }
    let scripted = started;
    let Some(health) = world.get::<ActorVitals>(player).map(|r| r.health) else {
        return refuse(form_id, "the player has no ActorVitals");
    };
    let Some(values) = world.get::<ActorValues>(player) else {
        return refuse(form_id, "the player has no ActorValues");
    };
    // Scale against the live composed Medicine value at use time. Store the
    // resolved rate in timed state so later skill changes do not rewrite an
    // already-consumed dose. All calculations precede inventory/AV mutation.
    for effect in &mut effects {
        if let Some(scale) = effect.medicine {
            let Some(skill) = values.get(scale.actor_value).map(|v| v.current()) else {
                return refuse(form_id, "the player lacks the Medicine actor value its dose scales with");
            };
            if !skill.is_finite() {
                return refuse(form_id, "the player's Medicine value is not finite");
            }
            effect.magnitude *= scale.base + scale.multiplier * skill.clamp(0.0, 100.0) / 100.0;
        }
    }
    if !values.current(health).is_finite() || values.current(health) <= 0.0 {
        return refuse(form_id, "the player's health is not a positive finite number");
    }
    if effects.is_empty() && scripted.is_empty() {
        return refuse(form_id, "every restoration branch's conditions failed and it has no script effect");
    }
    if let Some(effect) = effects.iter().find(|effect| !effect.magnitude.is_finite() || effect.magnitude <= 0.0) {
        return refuse(form_id, &format!("restoration of actor value {:08X} has magnitude {}", effect.actor_value, effect.magnitude));
    }
    if let Some(effect) = effects
        .iter()
        .find(|effect| values.get(effect.actor_value).is_none_or(|v| !v.current().is_finite() || !v.damage.is_finite()))
    {
        return refuse(form_id, &format!("the player's ActorValues lacks (or has a non-finite) actor value {:08X} the item restores", effect.actor_value));
    }
    drop(values);
    if stack.instance.is_some_and(|instance| {
        world
            .try_resource::<ItemInstancePool>()
            .is_none_or(|pool| pool.get(instance).is_none())
    }) {
        return refuse(form_id, "the row's ItemInstancePool slot is gone");
    }
    // Restorations are beneficial by construction. Composed before the writes below.
    if chem {
        for effect in &mut effects {
            if effect.duration > 0 {
                effect.duration = chem_seconds(world, player, effect.duration as f32).round() as u32;
            }
        }
    }
    // Exclusive World access prevents the preflighted components changing.
    {
        let values = world.get_mut::<ActorValues>(player).unwrap();
        for effect in &effects {
            if effect.duration == 0 {
                values.restore(effect.actor_value, effect.magnitude);
            }
        }
    }
    let timed: Vec<_> = effects
        .iter()
        .filter(|e| e.duration > 0)
        .map(|e| TimedRestoration {
            source_form_id: form_id,
            actor_value: e.actor_value,
            per_second: e.magnitude,
            remaining: f64::from(e.duration),
        })
        .collect();
    if !timed.is_empty() {
        if let Some(active) = world.get_mut::<TimedRestorations>(player) {
            active.effects.extend(timed);
        } else {
            world.insert(player, TimedRestorations { effects: timed });
        }
    }
    // The scripted (and, where no plan covers it, value) effects the caster runtime keeps running —
    // including the hard-coded UMON usage monitor, whose active effects the addiction roll counts.
    if !scripted.is_empty() {
        byroredux_scripting::magic_effects::start_effects(world, player, Some(player), form_id, &scripted, false);
    }
    let addicted = roll_addiction(world, player, form_id);
    spend_one_from_row(world, player, index);
    crate::notifications::push(world, format!("Used {name}"));
    if addicted {
        crate::notifications::push(world, format!("You have become addicted to {name}"));
    }
    // New Vegas challenges that count items used (`Use an Item`, `Use an Item from a List`).
    byroredux_scripting::challenges::note(world, byroredux_scripting::challenges::ChallengeEvent::ItemUsed { item: form_id });
    MutationResult::Consumed
}

/// #8146 — use a FO3 / FNV skill book: permanently raise its skill AVIF (clamped to the 100 skill cap) by
/// the composed *Adjust Book Skill Points* value (`base` through hook 11) and consume one copy. Refuses
/// before mutating anything when the player lacks a finite value for the skill.
fn read_skill_book(
    world: &mut World,
    player: byroredux_core::ecs::EntityId,
    index: u32,
    form_id: u32,
    skill: u32,
    base: f32,
) -> MutationResult {
    use byroredux_core::ecs::components::ActorValues;
    let Some(current) = world
        .get::<ActorValues>(player)
        .and_then(|values| values.get(skill).map(|value| value.current()))
    else {
        return refuse(form_id, "the player lacks the skill actor value the book teaches");
    };
    if !current.is_finite() {
        return refuse(form_id, "the player's skill actor value is not finite");
    }
    let points = byroredux_scripting::perk_entry_points::compose_book_skill_points(world, player, base);
    if !points.is_finite() {
        return refuse(form_id, "the composed book skill points are not finite");
    }
    let gain = points.max(0.0).min((100.0 - current).max(0.0));
    if gain > 0.0 {
        let values = world.get_mut::<ActorValues>(player).unwrap();
        values.mod_permanent(skill, gain);
    }
    let name = world
        .try_resource::<InventoryCatalog>()
        .and_then(|catalog| catalog.entries.get(&form_id).map(|entry| entry.name.clone()))
        .unwrap_or_else(|| format!("Item {form_id:08X}"));
    spend_one_from_row(world, player, index);
    crate::notifications::push(world, format!("Used {name}"));
    byroredux_scripting::challenges::note(world, byroredux_scripting::challenges::ChallengeEvent::ItemUsed { item: form_id });
    MutationResult::Consumed
}

/// #8145 — roll the authored addiction for `form_id` after the player took it, per the GECK
/// *Addiction Formula*:
///
/// - no roll until the item carries both a non-zero *Addiction Chance* and a *Withdrawal Effect*
///   (`AddictionRule`), nor once the player already has that withdrawal spell;
/// - an item with a `UMON` usage monitor adds this use's active effect first, and only from
///   `fAddictionUsageMonitorThreshold` on is its chance `(usage - threshold) / 100` — its authored
///   chance is ignored there; an item without one starts from its authored fraction;
/// - *Modify Addiction Chance* (FO3 / FNV 23) composes over that fraction ([`compose_addiction_chance`]);
/// - a hit puts the withdrawal `SPEL` on the player's `SpellList` (`magic::add_spell` applies its
///   constant modifiers as the withdrawal, lasting until the spell is removed) and counts the
///   `Times Addicted` misc stat (CGTutorial reads it).
fn roll_addiction(world: &World, player: byroredux_core::ecs::EntityId, form_id: u32) -> bool {
    let Some((rule, threshold)) = world.try_resource::<InventoryCatalog>().and_then(|catalog| {
        catalog
            .addictions
            .get(&form_id)
            .copied()
            .map(|rule| (rule, catalog.addiction_usage_threshold))
    }) else {
        return false;
    };
    if world
        .get::<byroredux_scripting::SpellList>(player)
        .is_some_and(|list| list.0.contains(&rule.withdrawal))
    {
        return false;
    }
    let base = if rule.usage_monitor {
        let uses = byroredux_scripting::magic_effects::spell_usage_count(world, player, form_id) as f32;
        let usage = uses * rule.usage_magnitude;
        if !usage.is_finite() || usage < threshold {
            return false;
        }
        (usage - threshold) / 100.0
    } else {
        rule.chance
    };
    let modified = byroredux_scripting::perk_entry_points::compose_addiction_chance(world, player, base);
    let chance = if modified.is_finite() && modified >= 0.0 { modified } else { base };
    let roll = {
        let Some(mut rng) = world.try_resource_mut::<byroredux_scripting::story_manager::StoryManagerRng>() else {
            return false;
        };
        rng.unit_inclusive()
    };
    if chance <= 0.0 || (chance < 1.0 && roll >= chance) {
        return false;
    }
    if !byroredux_scripting::magic::add_spell(world, player, rule.withdrawal) {
        return false;
    }
    log::info!(
        "addiction: {form_id:08X} addicted the player (withdrawal {:08X}, chance {:.1}%)",
        rule.withdrawal,
        chance * 100.0
    );
    byroredux_scripting::obscript_more::mod_misc_stat(world, "Times Addicted", 1);
    true
}

/// How long one beneficial effect of a chem lasts on `player`: the authored `seconds` through its perks.
fn chem_seconds(world: &World, player: byroredux_core::ecs::EntityId, seconds: f32) -> f32 {
    let composed = byroredux_scripting::perk_entry_points::compose_chem_duration(world, player, seconds);
    if composed.is_finite() && composed >= 0.0 {
        composed
    } else {
        seconds
    }
}

/// Take one item off an inventory row. The row keeps its position; an emptied row gives its
/// `ItemInstance` slot back to the pool.
fn spend_one_from_row(world: &mut World, player: byroredux_core::ecs::EntityId, index: u32) {
    let released = {
        let inventory = world.get_mut::<Inventory>(player).unwrap();
        let stack = &mut inventory.items[index as usize];
        stack.count -= 1;
        if stack.count == 0 {
            stack.instance.take()
        } else {
            None
        }
    };
    if let Some(instance) = released {
        world
            .resource_mut::<byroredux_core::ecs::resources::ItemInstancePool>()
            .release(instance);
    }
}

/// Drop one item of an inventory row into the world: it leaves the inventory (the row keeps its
/// position, like a use) and a created reference of the same base stands where the player does, which
/// the ordinary placement spawns and the pickup path can take back. The reference carries a copy of
/// the row's `ItemInstance` (quality, condition), so the item comes back from the floor unchanged
/// (#7343, #7546). Refused for an equipped row, a dead player, a Quest Item (#7842), or a base the
/// pickup path would not take (a container, an uncatalogued form) — a dropped item must be one the
/// player can pick up again.
///
/// The Story Manager's `REMP` (Player Remove Item) needs the dropped reference as `R2`; the entity
/// exists only once the placement spawns it, so the drop is queued on [`PendingDroppedItems`] and
/// `dropped_item_story_event_system` raises the event then.
pub(super) fn drop_item(world: &mut World, index: u32, form_id: u32) -> MutationResult {
    if !crate::systems::player_can_act(world) {
        return MutationResult::Unavailable;
    }
    let Some(player) = PlayerEntity::get(world) else {
        return MutationResult::Unavailable;
    };
    let Some(stack) = world
        .get::<Inventory>(player)
        .and_then(|inventory| inventory.items.get(index as usize).copied())
        .filter(|stack| stack.base_form_id == form_id && stack.count > 0)
    else {
        return MutationResult::Unavailable;
    };
    if world
        .get::<EquipmentSlots>(player)
        .is_some_and(|slots| slots.is_equipped(InventoryIndex(index)))
        || super::quest_item(world, form_id)
        || !world
            .try_resource::<InventoryCatalog>()
            .is_some_and(|catalog| catalog.is_pickup_base(form_id))
    {
        return MutationResult::Unavailable;
    }
    // Read before anything moves: an instanced row whose state cannot be read is not dropped.
    let carried = match stack.instance {
        None => None,
        Some(id) => {
            let state = world
                .try_resource::<byroredux_core::ecs::resources::ItemInstancePool>()
                .and_then(|pool| pool.get(id).cloned());
            let Some(state) = state else {
                log::warn!("drop_item {form_id:08X} refused: the row's ItemInstancePool slot is gone");
                return MutationResult::Unavailable;
            };
            Some(state)
        }
    };
    // Where it lands: the player's own spot, in the cell the player occupies.
    let Some(placement) = player_drop_placement(world, player) else {
        return MutationResult::Unavailable;
    };
    let Some(created) = world.try_resource::<byroredux_scripting::CreatedReferences>().map(|created| created.scripted_ids()) else {
        return MutationResult::Unavailable;
    };
    let Some(reference) = created.next() else {
        return MutationResult::Unavailable;
    };
    spend_one_from_row(world, player, index);
    {
        let mut created = world.resource_mut::<byroredux_scripting::CreatedReferences>();
        created.create_scripted(reference, form_id, byroredux_scripting::PLAYER_REFERENCE, false);
        created.place(reference, placement);
        if let Some(state) = carried {
            created.carry_instance(reference, state);
        }
    }
    byroredux_scripting::emit_item_transfers(
        world,
        player,
        [byroredux_scripting::ItemTransfer { item_form_id: form_id, count: 1, added: false, stolen: false }],
    );
    if let Some(mut pending) = world.try_resource_mut::<PendingDroppedItems>() {
        pending.0.push((reference, 0.0));
    }
    let name = world
        .try_resource::<InventoryCatalog>()
        .and_then(|catalog| catalog.entries.get(&form_id).map(|entry| entry.name.clone()))
        .unwrap_or_else(|| format!("Item {form_id:08X}"));
    crate::notifications::push(world, format!("Dropped {name}"));
    MutationResult::Dropped
}

/// The player's own position as a created reference's placement (Z-up world units).
fn player_drop_placement(world: &World, player: byroredux_core::ecs::EntityId) -> Option<byroredux_scripting::CreatedPlacement> {
    let position = byroredux_core::math::coord::yup_to_zup_pos(
        world.get::<byroredux_core::ecs::components::GlobalTransform>(player)?.translation.to_array(),
    );
    crate::cell_loader::created::placement_at_position(world, position)
}

/// Dropped items whose reference has not spawned yet, with the seconds they have waited: the
/// Story Manager's `REMP` is raised when the entity exists. `NOT_SAVED_BY_DESIGN`: the created
/// reference itself is saved; a load discards the queue (`discard_outgoing_session_requests`, #6574).
#[derive(Default)]
pub(crate) struct PendingDroppedItems(pub(crate) Vec<(u32, f32)>);

impl byroredux_core::ecs::Resource for PendingDroppedItems {}

/// How long a drop waits for its placement to spawn before its `REMP` is abandoned (the cell may
/// have unloaded around it).
const DROP_EVENT_WAIT_SECS: f32 = 10.0;

/// System: raise `REMP` for each dropped item whose reference has spawned.
pub(crate) fn dropped_item_story_event_system(world: &World, dt: f32) {
    let Some(mut pending) = world.try_resource_mut::<PendingDroppedItems>() else {
        return;
    };
    if pending.0.is_empty() {
        return;
    }
    let spawned = world
        .try_resource::<crate::cell_loader::created::CreatedReferenceEntities>();
    let mut ready = Vec::new();
    pending.0.retain_mut(|(reference, waited)| {
        if let Some(entity) = spawned.as_ref().and_then(|spawned| spawned.0.get(reference).copied()) {
            ready.push(entity);
            return false;
        }
        *waited += dt;
        *waited < DROP_EVENT_WAIT_SECS
    });
    drop(spawned);
    drop(pending);
    if let Some(player) = PlayerEntity::get(world) {
        for item in ready {
            crate::systems::story_events::raise_remove_from_player_story_event(world, player, item);
        }
    }
}

/// Apply a native-menu action to the canonical player components.
///
/// #4707 — a refusal is told to the player, not only logged: every
/// `Unavailable` pushes one "Can't … now" notification, the counterpart
/// of the "Used {name}" line a successful use pushes.
pub(crate) fn apply_action(
    world: &mut World,
    action: byroredux_native_ui::InventoryAction,
) -> MutationResult {
    use byroredux_native_ui::InventoryAction;
    let result = match action {
        InventoryAction::Consume { index, form_id } => consume_item(world, index, form_id),
        InventoryAction::ToggleEquip { index } => equip_in(world, index, Hand::Right, EquipMode::Toggle),
        InventoryAction::EquipLeft { index } => equip_in(world, index, Hand::Left, EquipMode::Toggle),
        InventoryAction::Drop { index, form_id } => drop_item(world, index, form_id),
    };
    if result == MutationResult::Unavailable {
        notify_refused_action(world, action);
    }
    result
}

/// The player-visible half of a refused menu action (#4707). The item is
/// named from the catalog; the row's base form stands in when the catalog
/// has no entry, the same fallback [`pickup_loot`] uses.
pub(super) fn notify_refused_action(world: &World, action: byroredux_native_ui::InventoryAction) {
    use byroredux_native_ui::InventoryAction;
    // A quest item's refusal is permanent, so it is named rather than "Can't drop … now" (#7842).
    if let InventoryAction::Drop { form_id, .. } = action
        && super::quest_item(world, form_id)
    {
        crate::notifications::push(world, "Quest items cannot be dropped.");
        return;
    }
    let (verb, form_id) = match action {
        InventoryAction::Consume { form_id, .. } => ("use", Some(form_id)),
        InventoryAction::Drop { form_id, .. } => ("drop", Some(form_id)),
        InventoryAction::ToggleEquip { index } | InventoryAction::EquipLeft { index } => (
            "equip",
            PlayerEntity::get(world)
                .and_then(|player| {
                    world
                        .get::<Inventory>(player)?
                        .get(InventoryIndex(index))
                        .map(|stack| stack.base_form_id)
                }),
        ),
    };
    let name = form_id.map(|form_id| {
        world
            .try_resource::<InventoryCatalog>()
            .and_then(|catalog| {
                catalog
                    .entries
                    .get(&form_id)
                    .map(|entry| entry.name.clone())
            })
            .unwrap_or_else(|| format!("Item {form_id:08X}"))
    });
    crate::notifications::push(
        world,
        format!(
            "Can't {verb} {} now",
            name.as_deref().unwrap_or("that item")
        ),
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EquipMode {
    Toggle,
    Equip,
}

/// Apply a menu toggle or a script equip through the same resolved destination.
pub(super) fn equip_in(world: &mut World, index: u32, hand: Hand, mode: EquipMode) -> MutationResult {
    // #4701 — `consume_item` carries its own `Dead` refusal; equip is the
    // other half of the menu and refuses the same way.
    if !crate::systems::player_can_act(world) {
        return MutationResult::Unavailable;
    }
    let Some(player) = PlayerEntity::get(world)
    else {
        return MutationResult::Unavailable;
    };
    let inventory_index = InventoryIndex(index);
    let Some(inventory_form_ids) = world.get::<Inventory>(player).map(|inventory| {
        inventory
            .items
            .iter()
            .map(|stack| stack.base_form_id)
            .collect::<Vec<_>>()
    }) else {
        return MutationResult::Unavailable;
    };
    let Some(form_id) = world
        .get::<Inventory>(player)
        .and_then(|inventory| inventory.get(inventory_index).copied())
        .filter(|stack| stack.count > 0)
        .map(|stack| stack.base_form_id)
    else {
        return MutationResult::Unavailable;
    };
    let Some(equip_target) = world
        .try_resource::<InventoryCatalog>()
        .and_then(|catalog| {
            catalog
                .entries
                .get(&form_id)
                .and_then(|item| item.equip_target)
        })
    else {
        return MutationResult::Unavailable;
    };
    // BOW-AMM-001 — an arrow type goes to the arrow slot, not the biped or weapon slots.
    if equip_target == EquipTarget::Ammo {
        return toggle_equipped_ammo(world, player, form_id);
    }
    // Hand Equipment — the item's hand form and what the hands hold, read before the equipment is borrowed.
    let hand_model;
    let hand_equip = {
        let catalog = world.try_resource::<HandCatalog>();
        let catalog = catalog.as_deref().filter(|catalog| catalog.is_active());
        hand_model = catalog.is_some();
        match (equip_target, catalog) {
            (EquipTarget::Weapon, catalog) => Some(HandEquip::Weapon {
                index: inventory_index,
                hands: catalog.map_or(SlotHands::Either, |catalog| catalog.weapon_hands(form_id)),
            }),
            (EquipTarget::Torch, _) => Some(HandEquip::Torch { index: inventory_index }),
            (EquipTarget::BipedSlots(mask), Some(catalog)) if catalog.is_shield(form_id) => {
                Some(HandEquip::Shield { index: inventory_index, mask })
            }
            _ => None,
        }
    };
    let facts = byroredux_scripting::hands::hand_facts(world, player, Some(inventory_index));
    let Some(mut equipment_query) = world.query_mut::<EquipmentSlots>() else {
        return MutationResult::Unavailable;
    };
    let Some(equipment) = equipment_query.get_mut(player) else {
        return MutationResult::Unavailable;
    };

    let destination = hand_equip.and_then(|item| hands_taken(item, hand));
    let single_weapon_hand = match (hand_equip, destination, mode) {
        // Fixed-slot menu rows have one toggle. It can also clear an occupant saved in the old slot.
        (Some(HandEquip::Weapon { hands: SlotHands::Left, .. }), _, EquipMode::Toggle) => None,
        (Some(HandEquip::Weapon { .. }), Some((true, false)), _) => Some(Hand::Left),
        (Some(HandEquip::Weapon { .. }), Some((false, true)), _) if hand_model => Some(Hand::Right),
        _ => None,
    };
    let held = match single_weapon_hand {
        Some(Hand::Left) => equipment.left_hand == Some(inventory_index),
        Some(Hand::Right) => equipment.weapon == Some(inventory_index),
        None => equipment.is_equipped(inventory_index),
    };
    if mode == EquipMode::Equip {
        if hand_equip.is_some() && destination.is_none() {
            return MutationResult::Unavailable;
        }
        if held {
            return MutationResult::Equipped;
        }
    }

    let previous_weapon = equipment.weapon;
    let mut changes = Vec::new();
    let mutation = if held {
        match single_weapon_hand {
            Some(Hand::Left) => {
                equipment.unequip_left_hand();
            }
            Some(Hand::Right) => {
                equipment.unequip_weapon();
            }
            None => {
                equipment.release(inventory_index);
            }
        }
        changes.push(byroredux_scripting::EquipmentChange {
            item_form_id: form_id,
            equipped: false,
        });
        log::info!("inventory: player unequipped {form_id:08X}");
        MutationResult::Unequipped
    } else {
        let displaced = match hand_equip {
            Some(item) => {
                let Some(change) = byroredux_scripting::hands::equip_to_hand(equipment, item, hand, &facts) else {
                    return MutationResult::Unavailable;
                };
                // A readied spell a hand item takes off is no inventory row: nothing to report for it.
                change.items
            }
            None => match equip_target {
                EquipTarget::BipedSlots(mask) => equipment.equip(mask, inventory_index),
                _ => Vec::new(),
            },
        };
        for displaced in displaced {
            if !equipment.is_equipped(displaced)
                && let Some(item_form_id) = inventory_form_ids.get(displaced.0 as usize).copied() {
                    changes.push(byroredux_scripting::EquipmentChange {
                        item_form_id,
                        equipped: false,
                    });
                }
        }
        changes.push(byroredux_scripting::EquipmentChange {
            item_form_id: form_id,
            equipped: true,
        });
        log::info!("inventory: player equipped {form_id:08X}");
        MutationResult::Equipped
    };
    // Only a change to the right hand re-derives `EquippedWeapon` — an armor toggle leaves it alone
    // unless a shield displaced a two-handed weapon. Pre-#3112 this re-derived from `occupants[31]`
    // after *every* toggle, so equipping an armor whose BOD2 set bit 31 silently unequipped the
    // player's weapon.
    let equipped_weapon = equipment.weapon;
    drop(equipment_query);
    if equipped_weapon != previous_weapon {
        reconcile_equipped_weapon(world, player, equipped_weapon);
    }
    byroredux_scripting::emit_equipment_changes(world, player, changes);
    mutation
}

/// Equip or unequip an arrow type: choosing the one already equipped puts it away, any other replaces it
/// (player-archery BOW-AMM-001). The slot holds the form, never the count (the inventory's), and equipping tells the
/// scripts as any equip does, the replaced type's unequip first.
pub(super) fn toggle_equipped_ammo(world: &mut World, player: byroredux_core::ecs::EntityId, form_id: u32) -> MutationResult {
    use byroredux_core::ecs::components::EquippedAmmo;
    if world.try_resource::<byroredux_core::character::BowModel>().is_none() {
        return MutationResult::Unavailable;
    }
    let current = world.get::<EquippedAmmo>(player).and_then(|slot| slot.0);
    let mut changes = Vec::new();
    let (next, mutation) = if current == Some(form_id) {
        changes.push(byroredux_scripting::EquipmentChange { item_form_id: form_id, equipped: false });
        (None, MutationResult::Unequipped)
    } else {
        if let Some(old) = current {
            changes.push(byroredux_scripting::EquipmentChange { item_form_id: old, equipped: false });
        }
        changes.push(byroredux_scripting::EquipmentChange { item_form_id: form_id, equipped: true });
        (Some(form_id), MutationResult::Equipped)
    };
    crate::bow::set_equipped_ammo(world, player, next);
    log::info!("inventory: player {} arrows {form_id:08X}", if next.is_some() { "equipped" } else { "unequipped" });
    byroredux_scripting::emit_equipment_changes(world, player, changes);
    mutation
}

/// Rebuild the runtime [`EquippedWeapon`] consequence of the persisted
/// `EquipmentSlots.weapon` + `Inventory` facts, after a live load has
/// overlaid them.
///
/// The save overlay is **additive-only** (`byroredux_save::apply_deltas`):
/// it can update or insert a component row, never remove one. Runtime
/// removals that are consequences of a persisted fact must be rebuilt by
/// the binary afterwards — `reconcile_dead_actor_runtime_state` is the model
/// this follows (#3022).
///
/// `EquippedWeapon` is removed at runtime by [`reconcile_equipped_weapon`]'s
/// `else` arm whenever the player unequips their weapon through the pause
/// menu. Without this call the removal could not survive a load: the player
/// body is spawned in `scene::setup_scene` with no `CellRoot`, so
/// `unload_cell_inner` never collects it and it keeps every component the
/// *current* session gave it. Saving while unarmed, equipping a weapon and
/// quickloading left the player still holding it — with the restored
/// `EquipmentSlots.weapon == None` and a freshly-overlaid `Inventory`
/// contradicting the surviving `EquippedWeapon`, whose `inventory_index`
/// pointed into an inventory that had just been wholesale replaced. Melee
/// then dealt the live session's weapon damage rather than the saved
/// unarmed damage, with no log line anywhere (#3488 / SAVE-D1-2026-08-27-01).
///
/// Re-deriving is the whole point: the same function that owns the runtime
/// transition owns the reload, so the two can't drift.
pub(crate) fn reconcile_player_equipped_weapon(
    world: &mut World,
    player: byroredux_core::ecs::EntityId,
) {
    let weapon_slot = world
        .get::<EquipmentSlots>(player)
        .and_then(|equipment| equipment.weapon);
    reconcile_equipped_weapon(world, player, weapon_slot);
}

/// #5058 — post-load faction reset for the process-lifetime player. The
/// wholesale `restore_resources` reinstalls the alias-injection ledger with
/// `factions` empty (its EntityId keys cannot survive a save), and the
/// player — unlike an NPC — is not respawned, so the pre-load session's
/// alias-injected memberships are still in its `FactionRanks`. The next
/// alias refresh then reads each stale rank as an authored membership
/// (`original_rank = Some`), and the release branch only strips
/// `original_rank: None` — the injected faction would outlive every later
/// alias release in the process and feed `faction_hostility_system`,
/// `GetInFaction` and dialogue conditions the loaded save does not have.
///
/// Resetting to the authored record answer (the same Use-Factions terminal
/// read the boot seed uses) gives the player the posture a respawned NPC
/// already gets: record ranks, with the loaded save's running quests
/// re-injecting their aliases on the next refresh. Scripted rank edits are
/// lost exactly as they are for NPCs — `FactionRanks` is re-derived, not
/// saved (SAVE-D2 classification).
pub(crate) fn reset_player_factions_to_record(
    world: &mut World,
    player: byroredux_core::ecs::EntityId,
) {
    let Some(index_resource) = world.try_resource::<crate::cell_loader::LoadedCellIndex>() else {
        return;
    };
    let index = index_resource.0.clone();
    drop(index_resource);
    let player_form_id = player_npc_form_id(index.game);
    let Some(npc) = index.npcs.get(&player_form_id) else {
        return;
    };
    let resolved = byroredux_plugin::equip::ResolvedNpc::resolve(npc, &index);
    match crate::npc_spawn::faction_ranks_of(&resolved) {
        Some(ranks) => {
            world.insert(player, ranks);
        }
        None => {
            // The record seeds no membership: any live FactionRanks on the
            // player is session residue (stale alias injects included).
            let _ = world.remove::<byroredux_core::ecs::components::FactionRanks>(player);
        }
    }
}

pub(crate) fn reconcile_equipped_weapon(
    world: &mut World,
    player: byroredux_core::ecs::EntityId,
    inventory_index: Option<InventoryIndex>,
) {
    let candidate = inventory_index.and_then(|inventory_index| {
        let stack = world
            .get::<Inventory>(player)
            .and_then(|inventory| inventory.get(inventory_index).copied())
            .filter(|stack| stack.count > 0)?;
        let form_id = stack.base_form_id;
        // M43 — an improved weapon (Skyrim tempering) hits harder by its quality's rating bonus.
        let quality_bonus = crate::smithing::weapon_bonus(crate::smithing::stack_quality(world, &stack));
        // A Fallout 4 copy's installed modifications change its damage (corpus §6, #7788); no `ItemInstance` lock is held here.
        let (damage, reach, speed) =
            world
                .try_resource::<InventoryCatalog>()
                .and_then(|catalog| {
                    let item = catalog.entries.get(&form_id)?;
                    Some((item.weapon_damage?, item.weapon_reach, item.weapon_speed))
                })?;
        Some(EquippedWeapon {
            inventory_index,
            base_form_id: form_id,
            damage: crate::crafting::modify::weapon_damage(world, &stack, damage) + quality_bonus,
            reach,
            speed,
        })
    });
    if let Some(weapon) = candidate {
        world.insert(player, weapon);
    } else {
        let _ = world.remove::<EquippedWeapon>(player);
        // #6942 — a weapon that is no longer equipped is not out.
        crate::combat::holster_weapon(world, player);
    }
}
