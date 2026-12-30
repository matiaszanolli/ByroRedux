//! Fallout item condition: wear-on-use, field repair and their perk hooks (#8147).
//!
//! `ItemInstance.condition` stores the condition fraction in `[0, 1]` (absent = full). A weapon's condition
//! degrades per shot by the load order's `fDamageToWeaponValue` item health (0.2 in `FalloutNV.esm`), divided
//! by the record's authored health; worn armor degrades per damaging hit by the same 0.2 health default. The
//! owner's *Modify Item Damage* entry point (FO3 / FNV hook 68) composes over that equipment-health damage
//! (`BuiltToDestroy` ×1.15, `FullMaintenance` ×0.25, `RegularMaintenance` ×0.5).
//!
//! Field repair (GECK *Item Repair Formula*) consumes a similar donor copy and raises the target's condition,
//! gated by *Has Jury Rigging* (FO3 / FNV hook 48). A donor is similar when it is the same base form, or an
//! editor-kin record in the same weapon animation class / sharing an armor biped slot.

use byroredux_core::ecs::components::{
    ActorValues, Dead, EquipmentSlots, EquippedWeapon, Inventory, ItemStack,
};
use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
use byroredux_core::ecs::{EntityId, World};
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::{EsmIndex, ItemKind};

use crate::systems::PlayerEntity;

/// Item health assumed when a test record authors none (`health == 0`).
const DEFAULT_ITEM_HEALTH: f32 = 100.0;
/// `fDamageToWeaponValue`'s documented Fallout: New Vegas default, item health lost per shot.
const DEFAULT_WEAR_HEALTH: f32 = 0.2;
/// GECK *Item Repair Formula* defaults (`fRepairMin`, `fRepairMax`, `fRepairScavengeMult`).
const DEFAULT_REPAIR_MIN: f32 = 0.5;
const DEFAULT_REPAIR_MAX: f32 = 2.0;
const DEFAULT_REPAIR_SCAVENGE: f32 = 0.05;

/// The authored condition health of a weapon or armor record; `None` for any other item kind. A zero/missing
/// health falls back to [`DEFAULT_ITEM_HEALTH`] so a fixture record still clamps and wears.
fn item_max_health(kind: &ItemKind) -> Option<f32> {
    match kind {
        ItemKind::Weapon { health, .. } | ItemKind::Armor { health, .. } => {
            Some(if *health > 0 && (*health as f32).is_finite() { *health as f32 } else { DEFAULT_ITEM_HEALTH })
        }
        _ => None,
    }
}

/// One copy's condition fraction from the pool (`1.0` when it carries no instance or no stored condition).
pub(crate) fn stack_condition_fraction(world: &World, stack: &ItemStack) -> f32 {
    let Some(id) = stack.instance else { return 1.0 };
    world
        .try_resource::<ItemInstancePool>()
        .and_then(|pool| pool.get(id).map(ItemInstance::condition_fraction))
        .unwrap_or(1.0)
}

/// Keep the changed copy at its equipped index. Return the row holding any spare
/// copies so a same-stack repair consumes a spare, even after splitting the stack.
fn set_row_condition(world: &World, player: EntityId, row: u32, fraction: f32) -> Option<u32> {
    let mut inventories = world.query_mut::<Inventory>()?;
    let inventory = inventories.get_mut(player)?;
    let stack = inventory.items.get_mut(row as usize)?;
    if stack.count == 0 {
        return None;
    }
    let mut pool = world.try_resource_mut::<ItemInstancePool>()?;
    let mut spare = *stack;
    if let Some(id) = stack.instance {
        if stack.count > 1 {
            let original = pool.get(id)?.clone();
            spare.instance = Some(pool.allocate(original));
        }
        pool.get_mut(id)?.set_condition_fraction(fraction);
    } else {
        let mut instance = ItemInstance::default();
        instance.set_condition_fraction(fraction);
        if instance.condition.is_none() {
            return Some(row);
        }
        stack.instance = Some(pool.allocate(instance));
    }
    if stack.count == 1 {
        return Some(row);
    }
    stack.count = 1;
    spare.count -= 1;
    Some(inventory.push(spare).0)
}

/// Shift one held copy's condition by a signed fraction (negative wears, positive repairs).
fn change_row_condition(world: &World, player: EntityId, row: u32, delta: f32) -> Option<f32> {
    if !delta.is_finite() || delta == 0.0 {
        return None;
    }
    let stack = {
        let inventory = world.get::<Inventory>(player)?;
        *inventory.items.get(row as usize)?
    };
    let next = (stack_condition_fraction(world, &stack) + delta).clamp(0.0, 1.0);
    set_row_condition(world, player, row, next)?;
    Some(next)
}

/// The per-shot equipment-health damage from the load order (`fDamageToWeaponValue`, default 0.2).
fn base_wear_health(index: &EsmIndex) -> f32 {
    index
        .game_setting_float("fDamageToWeaponValue")
        .filter(|value| value.is_finite() && *value >= 0.0)
        .unwrap_or(DEFAULT_WEAR_HEALTH)
}

/// Apply one shot's wear to the player's equipped weapon (#8147): base `fDamageToWeaponValue` item health,
/// composed through *Modify Item Damage* (hook 68), divided by the weapon's authored health. Only Fallout 3 /
/// New Vegas wear their items; another game or a missing record/resource is a no-op.
pub(crate) fn wear_equipped_weapon(world: &World, player: EntityId) {
    if PlayerEntity::get(world) != Some(player) {
        return;
    }
    let Some(index) = world
        .try_resource::<crate::components::LoadedCellIndex>()
        .map(|index| index.0.clone())
    else {
        return;
    };
    if index.game != GameKind::Fallout3NV {
        return;
    }
    let Some((row, base_form_id)) = world
        .get::<EquippedWeapon>(player)
        .map(|weapon| (weapon.inventory_index, weapon.base_form_id))
    else {
        return;
    };
    let Some(max_health) = index.items.get(&base_form_id).and_then(|item| item_max_health(&item.kind)) else {
        return;
    };
    let base = base_wear_health(&index);
    let damage = byroredux_scripting::perk_entry_points::compose_item_damage(world, player, base);
    let _ = change_row_condition(world, player, row.0, -(damage / max_health));
}

/// Apply one damaging hit's wear to each armor piece the player wears (#8147): base 0.2
/// item health, composed through *Modify Item Damage* (hook 68), divided by the piece's authored health. Only
/// the player's worn armor wears; non-Fallout-3/New-Vegas titles are a no-op.
pub(crate) fn wear_worn_armor(world: &World, target: EntityId) {
    if PlayerEntity::get(world) != Some(target) || world.get::<Dead>(target).is_some() {
        return;
    }
    let Some(index) = world
        .try_resource::<crate::components::LoadedCellIndex>()
        .map(|index| index.0.clone())
    else {
        return;
    };
    if index.game != GameKind::Fallout3NV {
        return;
    }
    let Some(equipment) = world.get::<EquipmentSlots>(target).map(|slots| (*slots).clone()) else {
        return;
    };
    let Some(inventory) = world.get::<Inventory>(target).map(|inventory| (*inventory).items.clone()) else {
        return;
    };
    // Only biped occupants are worn armor; the weapon and left-hand fields are handled elsewhere.
    let mut rows: Vec<(u32, f32)> = Vec::new();
    for occupant in equipment.occupants.iter().flatten().copied() {
        let row = occupant.0;
        if rows.iter().any(|(seen, _)| *seen == row) {
            continue;
        }
        let Some(stack) = inventory.get(row as usize) else { continue };
        if stack.count == 0 {
            continue;
        }
        let Some(max_health) = index.items.get(&stack.base_form_id).and_then(|item| item_max_health(&item.kind)) else {
            continue;
        };
        rows.push((row, max_health));
    }
    if rows.is_empty() {
        return;
    }
    let damage = byroredux_scripting::perk_entry_points::compose_item_damage(world, target, DEFAULT_WEAR_HEALTH);
    for (row, max_health) in rows {
        let _ = change_row_condition(world, target, row, -(damage / max_health));
    }
}

/// Whether two held item bases can repair each other (#8147): exact base form, same weapon animation class,
/// or shared armor biped slot.
fn same_repair_family(index: &EsmIndex, target_form: u32, donor_form: u32) -> bool {
    if target_form == donor_form {
        return true;
    }
    let (Some(target), Some(donor)) = (index.items.get(&target_form), index.items.get(&donor_form)) else {
        return false;
    };
    match (&target.kind, &donor.kind) {
        (
            ItemKind::Weapon { anim_type: target_anim, .. },
            ItemKind::Weapon { anim_type: donor_anim, .. },
        ) => target_anim == donor_anim,
        (
            ItemKind::Armor { biped_flags: target_slots, .. },
            ItemKind::Armor { biped_flags: donor_slots, .. },
        ) => target_slots & donor_slots != 0,
        _ => false,
    }
}

/// The Repair skill actor value's current value on `player`, clamped to `[0, 100]`; 0 when the load order or
/// the actor lacks it.
fn repair_skill(world: &World, index: &EsmIndex, player: EntityId) -> f32 {
    let Some(avif) = index
        .actor_values
        .values()
        .find(|record| record.editor_id.eq_ignore_ascii_case("AVRepair"))
        .map(|record| record.form_id)
    else {
        return 0.0;
    };
    world
        .get::<ActorValues>(player)
        .and_then(|values| values.get(avif).map(|value| value.current()))
        .filter(|skill| skill.is_finite())
        .unwrap_or(0.0)
        .clamp(0.0, 100.0)
}

/// Remove one copy from `row`; an emptied row releases its `ItemInstance` slot. The repaired target row is
/// never emptied here (its donor is a different row, or the same row holding at least two copies).
fn consume_row_copy(world: &World, player: EntityId, row: u32) -> bool {
    let released = {
        let Some(mut inventories) = world.query_mut::<Inventory>() else {
            return false;
        };
        let Some(stack) = inventories
            .get_mut(player)
            .and_then(|inventory| inventory.items.get_mut(row as usize))
        else {
            return false;
        };
        if stack.count == 0 {
            return false;
        }
        stack.count -= 1;
        if stack.count == 0 { stack.instance.take() } else { None }
    };
    if let Some(id) = released
        && let Some(mut pool) = world.try_resource_mut::<ItemInstancePool>()
    {
        pool.release(id);
    }
    true
}

/// Field-repair `player`'s `target_row` with one copy of `donor_row` (GECK *Item Repair Formula*, #8147).
///
/// Refuses without mutating when the player lacks *Has Jury Rigging* (hook 48), the target is at full
/// condition, the donor is missing or not a similar item, or the target cannot be repaired. On success the
/// target's condition rises by the formula's result capped at 100% and one donor copy is consumed. Returns the
/// target's new condition fraction.
pub(crate) fn field_repair(
    world: &World,
    player: EntityId,
    target_row: u32,
    donor_row: u32,
) -> Result<f32, &'static str> {
    if world.get::<Dead>(player).is_some() {
        return Err("the player is dead");
    }
    let Some(index) = world
        .try_resource::<crate::components::LoadedCellIndex>()
        .map(|index| index.0.clone())
    else {
        return Err("no load order is loaded");
    };
    if index.game != GameKind::Fallout3NV {
        return Err("item wear and repair exist on Fallout 3 / New Vegas only");
    }
    let Some(inventory) = world.get::<Inventory>(player).map(|inventory| (*inventory).items.clone()) else {
        return Err("the player has no inventory");
    };
    let Some(target) = inventory.get(target_row as usize).copied().filter(|stack| stack.count > 0) else {
        return Err("the target row is missing or empty");
    };
    let Some(donor) = inventory.get(donor_row as usize).copied().filter(|stack| stack.count > 0) else {
        return Err("the donor row is missing or empty");
    };
    if target_row == donor_row && target.count < 2 {
        return Err("the donor row holds no second copy");
    }
    if item_max_health(&index.items.get(&target.base_form_id).ok_or("the target is not a known item")?.kind).is_none() {
        return Err("the target is not a weapon or armor");
    }
    if item_max_health(&index.items.get(&donor.base_form_id).ok_or("the donor is not a known item")?.kind).is_none() {
        return Err("the donor is not a weapon or armor");
    }
    if !same_repair_family(&index, target.base_form_id, donor.base_form_id) {
        return Err("the donor is not a similar item");
    }
    if !byroredux_scripting::perk_entry_points::compose_jury_rigging(world, player) {
        return Err("the player lacks the Has Jury Rigging perk");
    }
    let target_fraction = stack_condition_fraction(world, &target);
    if target_fraction >= 1.0 {
        return Err("the target is already at full condition");
    }
    let donor_fraction = stack_condition_fraction(world, &donor);
    let repair_min = index.game_setting_float("fRepairMin").filter(|v| v.is_finite()).unwrap_or(DEFAULT_REPAIR_MIN);
    let repair_max = index.game_setting_float("fRepairMax").filter(|v| v.is_finite()).unwrap_or(DEFAULT_REPAIR_MAX);
    let scavenge = index
        .game_setting_float("fRepairScavengeMult")
        .filter(|v| v.is_finite())
        .unwrap_or(DEFAULT_REPAIR_SCAVENGE);
    let skill = repair_skill(world, &index, player);
    // GECK *Item Repair Formula*: TIC/SIC are the two conditions on a 0..10 scale; the result is percent.
    let tic = target_fraction * 10.0;
    let sic = donor_fraction * 10.0;
    let gain_percent = ((tic.max(sic) + repair_min + (repair_max - repair_min) * skill / 100.0 + tic.min(sic) * scavenge)
        - tic)
        * 10.0;
    let repaired = (target_fraction + (gain_percent / 100.0).max(0.0)).clamp(0.0, 1.0);
    if repaired <= target_fraction {
        return Err("the donor would not improve condition");
    }
    let spare = set_row_condition(world, player, target_row, repaired)
        .ok_or("the target's condition could not be stored")?;
    let donor_row = if donor_row == target_row { spare } else { donor_row };
    if !consume_row_copy(world, player, donor_row) {
        return Err("the donor could not be consumed");
    }
    Ok(repaired)
}

/// Repair the first damaged copy using the first available spare (console/debug surface).
pub(crate) fn field_repair_by_forms(world: &World, target_form: u32, donor_form: u32) -> Result<f32, &'static str> {
    let player = PlayerEntity::get(world).ok_or("there is no player entity")?;
    let inventory = world
        .get::<Inventory>(player)
        .ok_or("the player has no inventory")?
        .clone();
    let target_row = inventory.items.iter().position(|stack| {
        stack.base_form_id == target_form && stack.count > 0 && stack_condition_fraction(world, stack) < 1.0
    }).ok_or("the player holds no damaged target item")? as u32;
    let donor_row = inventory.items.iter().enumerate().find(|(row, stack)| {
        stack.base_form_id == donor_form && stack.count > u32::from(*row == target_row as usize)
    }).ok_or("the player holds no spare donor item")?.0 as u32;
    field_repair(world, player, target_row, donor_row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::character::{Perks, CharacterRulesProfile};
    use byroredux_core::ecs::components::InventoryIndex;
    use byroredux_core::ecs::resources::ItemInstancePool;
    use byroredux_plugin::esm::records::common::CommonItemFields;
    use byroredux_plugin::esm::records::{
        AvifRecord, EsmIndex, ItemRecord, PerkEntry, PerkEntryBody, PerkFunctionData,
        PerkRecord,
    };
    use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};

    const PISTOL: u32 = 0x10;
    const PISTOL_KIN: u32 = 0x11;
    const RIFLE: u32 = 0x12;
    const ARMOR: u32 = 0x13;
    const ARMOR_2: u32 = 0x14;
    const AMMO: u32 = 0x15;
    const PROJECTILE: u32 = 0x16;
    const JURY: u32 = 0x20;
    const REGULAR: u32 = 0x21;
    const FULL: u32 = 0x22;
    const BUILT: u32 = 0x23;
    const REPAIR_AV: u32 = 0x30;

    fn weapon(form_id: u32, health: u32, anim_type: u8) -> ItemRecord {
        let mut kind = ItemKind::weapon_stub(10, 0);
        if let ItemKind::Weapon { ammo_form, health: authored, anim_type: authored_anim, .. } = &mut kind {
            *ammo_form = if form_id == PISTOL || form_id == PISTOL_KIN { AMMO } else { 0 };
            *authored = health;
            *authored_anim = anim_type;
        }
        ItemRecord {
            form_id,
            common: CommonItemFields::default(),
            kind,
        }
    }

    fn armor(form_id: u32, health: u32, biped_flags: u64) -> ItemRecord {
        ItemRecord {
            form_id,
            common: CommonItemFields::default(),
            kind: ItemKind::Armor {
                biped_flags,
                dt: 0.0,
                dr: 0,
                health,
                armor_rating_x100: 0,
                equip_type: 0,
                armor_type: None,
                female_model_path: String::new(),
                armatures: Vec::new(),
            },
        }
    }

    fn perk(form_id: u32, hook: u8, function: u8, value: f32) -> PerkRecord {
        PerkRecord {
            form_id,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: hook,
                    function,
                    tab_count: 1,
                    param_type: 1,
                    function_data: PerkFunctionData::Float(value),
                    formatter: Vec::new(),
                    extra_flags: Vec::new(),
                    details: Default::default(),
                },
                condition_tabs: Vec::new(),
            }],
            ..Default::default()
        }
    }

    fn fixture() -> (World, EntityId) {
        fixture_with_weapon_wear(0.2)
    }

    fn fixture_with_weapon_wear(wear: f32) -> (World, EntityId) {
        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.items.insert(PISTOL, weapon(PISTOL, 80, 3));
        index.items.insert(PISTOL_KIN, weapon(PISTOL_KIN, 100, 3));
        index.items.insert(RIFLE, weapon(RIFLE, 80, 4));
        index.items.insert(AMMO, ItemRecord {
            form_id: AMMO,
            common: CommonItemFields::default(),
            kind: ItemKind::Ammo {
                damage: 1.0,
                dt_mult: 1.0,
                spread: 0.0,
                projectile_form: PROJECTILE,
                casing_form: 0,
                casing_chance: 0.0,
                health: 0,
                clip_rounds: 1,
                speed: 1.0,
                flags: 0,
            },
        });
        index.projectiles.insert(PROJECTILE, byroredux_plugin::esm::records::ProjRecord {
            form_id: PROJECTILE,
            muzzle_speed: 100.0,
            ..Default::default()
        });
        index.items.insert(ARMOR, armor(ARMOR, 100, 1 << 2));
        index.items.insert(ARMOR_2, armor(ARMOR_2, 100, 1 << 3));
        index.actor_values.insert(
            REPAIR_AV,
            AvifRecord { form_id: REPAIR_AV, editor_id: "AVRepair".into(), ..Default::default() },
        );
        index.perks.insert(JURY, perk(JURY, fnv::HAS_JURY_RIGGING, 1, 1.0));
        index.perks.insert(REGULAR, perk(REGULAR, fnv::MODIFY_ITEM_DAMAGE, 3, 0.5));
        index.perks.insert(FULL, perk(FULL, fnv::MODIFY_ITEM_DAMAGE, 3, 0.25));
        index.perks.insert(BUILT, perk(BUILT, fnv::MODIFY_ITEM_DAMAGE, 3, 1.15));
        index.insert_game_setting(byroredux_plugin::esm::records::GameSetting {
            form_id: 0xF001,
            editor_id: "fDamageToWeaponValue".into(),
            value: byroredux_plugin::esm::records::SettingValue::Float(wear),
        });
        let index = std::sync::Arc::new(index);
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Inventory>();
        world.register::<EquipmentSlots>();
        world.register::<EquippedWeapon>();
        world.register::<ActorValues>();
        world.register::<Perks>();
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(index.clone()));
        world.insert_resource(ItemInstancePool::default());
        install_perk_entry_points(&mut world, &index);
        let player = world.spawn();
        world.insert(player, Inventory::new());
        world.insert(player, EquipmentSlots::default());
        world.insert(player, ActorValues::from_pairs([(REPAIR_AV, 50.0)]));
        world.insert(player, Perks::default());
        world.insert_resource(PlayerEntity(Some(player)));
        (world, player)
    }

    fn push_weapon(world: &World, player: EntityId, form_id: u32, count: u32) -> u32 {
        let row = {
            let mut inventories = world.query_mut::<Inventory>().unwrap();
            let inventory = inventories.get_mut(player).unwrap();
            inventory.push(ItemStack::new(form_id, count)).0
        };
        let mut equipped = world.query_mut::<EquippedWeapon>().unwrap();
        equipped.insert(
            player,
            EquippedWeapon { inventory_index: InventoryIndex(row), base_form_id: form_id, damage: 10.0, reach: 0.0, speed: 0.0 },
        );
        row
    }

    fn set_condition(world: &World, player: EntityId, row: u32, fraction: f32) {
        set_row_condition(world, player, row, fraction).unwrap();
    }

    fn condition(world: &World, player: EntityId, row: u32) -> f32 {
        let stack = world.get::<Inventory>(player).unwrap().items[row as usize];
        stack_condition_fraction(world, &stack)
    }

    fn add_perk(world: &World, player: EntityId, perk: u32) {
        let mut perks = (*world.get::<Perks>(player).unwrap()).clone();
        perks.set_rank(perk, 1);
        let mut q = world.query_mut::<Perks>().unwrap();
        q.insert(player, perks);
    }

    #[test]
    fn iwr_condition_clamps_one_copy_and_repairs_from_another_row() {
        let (world, player) = fixture();
        let row = push_weapon(&world, player, PISTOL, 3);
        assert_eq!(condition(&world, player, row), 1.0);
        set_condition(&world, player, row, -0.5);
        assert_eq!(condition(&world, player, row), 0.0);
        assert_eq!(condition(&world, player, row + 1), 1.0);
        set_condition(&world, player, row, 1.5);
        assert_eq!(condition(&world, player, row), 1.0);
        wear_equipped_weapon(&world, player);
        add_perk(&world, player, JURY);
        assert_eq!(field_repair_by_forms(&world, PISTOL, PISTOL), Ok(1.0));
        assert_eq!(condition(&world, player, row), 1.0);
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(PISTOL), 2);
    }

    #[test]
    fn iwr_same_stack_repair_keeps_the_remaining_spares_condition() {
        let (world, player) = fixture();
        let row = push_weapon(&world, player, PISTOL, 1);
        set_condition(&world, player, row, 0.4);
        // Simulate a loaded row of three equally worn pistols.
        world.query_mut::<Inventory>().unwrap().get_mut(player).unwrap().items[row as usize].count = 3;
        add_perk(&world, player, JURY);
        let repaired = field_repair_by_forms(&world, PISTOL, PISTOL).unwrap();
        assert!((repaired - 0.545).abs() < 1e-6);
        assert_eq!(condition(&world, player, row), repaired);
        assert_eq!(condition(&world, player, row + 1), 0.4);
        let inventory = world.get::<Inventory>(player).unwrap();
        assert_eq!(inventory.items[row as usize].count, 1);
        assert_eq!(inventory.count_of(PISTOL), 2);
    }

    #[test]
    fn iwr_weapon_wear_respects_zero_setting_and_player_identity() {
        let (world, player) = fixture_with_weapon_wear(0.0);
        let row = push_weapon(&world, player, PISTOL, 1);
        wear_equipped_weapon(&world, player);
        assert_eq!(condition(&world, player, row), 1.0);

        let (mut world, _) = fixture();
        let npc = world.spawn();
        world.insert(npc, Inventory::new());
        let row = push_weapon(&world, npc, PISTOL, 1);
        wear_equipped_weapon(&world, npc);
        assert_eq!(condition(&world, npc, row), 1.0);
    }

    #[test]
    fn iwr_hit_wears_each_piece_once_independently_of_weapon_setting() {
        use byroredux_core::ecs::components::ActorVitals;
        let (mut world, player) = fixture_with_weapon_wear(0.8);
        let gun = push_weapon(&world, player, PISTOL, 1);
        wear_equipped_weapon(&world, player);
        assert!((condition(&world, player, gun) - 0.99).abs() < 1e-6);
        let (body, helmet) = {
            let mut inventories = world.query_mut::<Inventory>().unwrap();
            let inventory = inventories.get_mut(player).unwrap();
            (inventory.push(ItemStack::new(ARMOR, 1)), inventory.push(ItemStack::new(ARMOR_2, 1)))
        };
        let mut slots = EquipmentSlots::default();
        slots.equip((1 << 2) | (1 << 4), body);
        slots.equip(1 << 3, helmet);
        world.insert(player, slots);
        world.register::<ActorVitals>();
        world.insert(player, ActorVitals { health: 0x2D4 });
        world.insert(player, ActorValues::from_pairs([(0x2D4, 100.0)]));
        add_perk(&world, player, REGULAR);
        let aggressor = world.spawn();
        for blocked in [true, false] {
            world.insert(player, byroredux_scripting::HitEvent {
                aggressor,
                source: aggressor,
                projectile: 0,
                damage: 10.0,
                power_attack: false,
                sneak_attack: false,
                bash_attack: false,
                blocked,
                arrow: false,
                physical: None,
                ignores_resistance: false,
            });
            crate::combat::combat_damage_system(&world, 0.0);
            // Regular Maintenance halves 0.2 health on each 100-health piece.
            let expected = if blocked { 1.0 } else { 0.999 };
            for row in [body, helmet] {
                assert!((condition(&world, player, row.0) - expected).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn iwr_catalog_consumes_both_hooks_at_condition_sites() {
        use byroredux_core::character::PerkEntryPointDialect::Fallout3NV;
        use byroredux_scripting::perk_entry_points::{hook, HookState};
        for (index, name) in [(48, "field_repair"), (68, "wear_equipped_weapon")] {
            let HookState::Consumed { site } = hook(Fallout3NV, index).unwrap().state else {
                panic!("hook {index} must be consumed");
            };
            assert_eq!(site, format!("byroredux/src/item_condition.rs::{name}"));
        }
    }

    #[test]
    fn iwr_weapon_wear_uses_health_and_composes_item_damage() {
        let (world, player) = fixture();
        let row = push_weapon(&world, player, PISTOL, 1);
        wear_equipped_weapon(&world, player);
        // 0.2 item health / 80 authored health = 0.0025 condition fraction.
        assert!((condition(&world, player, row) - 0.9975).abs() < 1e-6);
        add_perk(&world, player, REGULAR);
        wear_equipped_weapon(&world, player);
        assert!((condition(&world, player, row) - (0.9975 - 0.00125)).abs() < 1e-6, "Regular Maintenance halves");
        add_perk(&world, player, BUILT);
        wear_equipped_weapon(&world, player);
        assert!(condition(&world, player, row) < 0.9975 - 0.00125, "Built to Destroy raises wear");
    }

    #[test]
    fn iwr_firing_a_weapon_wears_its_condition() {
        let (world, player) = fixture();
        let weapon_row = push_weapon(&world, player, PISTOL, 1);
        let mut inventories = world.query_mut::<Inventory>().unwrap();
        inventories.get_mut(player).unwrap().push(ItemStack::new(AMMO, 2));
        drop(inventories);
        assert!(crate::combat::fire_player_gun(
            &world,
            player,
            byroredux_core::math::Vec3::ZERO,
            byroredux_core::math::Vec3::NEG_Z,
        ));
        assert!((condition(&world, player, weapon_row) - 0.9975).abs() < 1e-6, "firing wears the gun");
        let ammo = world.get::<Inventory>(player).unwrap().items[1].count;
        assert_eq!(ammo, 1, "one round spent");
    }

    #[test]
    fn iwr_worn_armor_wear_is_clamped_and_only_the_player_wears() {
        let (mut world, player) = fixture();
        let row = {
            let mut inventories = world.query_mut::<Inventory>().unwrap();
            let inventory = inventories.get_mut(player).unwrap();
            inventory.push(ItemStack::new(ARMOR, 1)).0
        };
        let mut slots = EquipmentSlots::default();
        slots.equip(1 << 2, InventoryIndex(row));
        world.insert(player, slots);
        set_condition(&world, player, row, 0.001);
        wear_worn_armor(&world, player);
        assert!(condition(&world, player, row).abs() < 1e-9, "clamped at zero");
        let other = world.spawn();
        wear_worn_armor(&world, other);
        assert_eq!(condition(&world, player, row), 0.0);
    }

    #[test]
    fn iwr_field_repair_requires_jury_rigging_a_similar_donor_and_consumes_it() {
        let (world, player) = fixture();
        let target = {
            let mut inventories = world.query_mut::<Inventory>().unwrap();
            let inventory = inventories.get_mut(player).unwrap();
            inventory.push(ItemStack::new(PISTOL, 1)).0
        };
        let donor = {
            let mut inventories = world.query_mut::<Inventory>().unwrap();
            let inventory = inventories.get_mut(player).unwrap();
            inventory.push(ItemStack::new(PISTOL_KIN, 1)).0
        };
        set_condition(&world, player, target, 0.2);
        set_condition(&world, player, donor, 0.8);
        assert!(field_repair(&world, player, target, donor).is_err(), "without Jury Rigging the gate refuses");
        add_perk(&world, player, JURY);
        let rifle = {
            let mut inventories = world.query_mut::<Inventory>().unwrap();
            let inventory = inventories.get_mut(player).unwrap();
            inventory.push(ItemStack::new(RIFLE, 1)).0
        };
        assert!(field_repair(&world, player, target, rifle).is_err(), "a rifle is not a similar donor");
        // GECK formula: TIC=2, SIC=8, Repair 50 -> ((8 + .5 + .75 + .1) - 2) * 10 = 73.5% -> 0.935.
        let repaired = field_repair(&world, player, target, donor).expect("similar donor repairs");
        assert!((repaired - 0.935).abs() < 1e-4, "repaired {repaired}");
        let inventory = world.get::<Inventory>(player).unwrap().clone();
        assert_eq!(inventory.items[donor as usize].count, 0, "donor consumed");
        assert_eq!(inventory.items[target as usize].count, 1, "target kept");
    }
}
