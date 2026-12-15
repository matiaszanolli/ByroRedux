//! Fallout 4 modification fixtures (crafting-support PRD §7.2 "FO4 components and gear", CRFT-GATE-002,
//! CRFT-GATE-005, CRFT-TXN-006, CRFT-TXN-007): a weapons bench and an armor bench, two copies of one base with
//! different modifications, a swap, a split stack, perk and `ModdedItemHasKeyword` gates, and a rolled-back commit.

use super::*;
use crate::crafting::transaction::{confirm, confirm_with, plan_for_copy, preview, Confirmation, Hooks};
use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
use byroredux_plugin::esm::records::common::CommonItemFields;
use byroredux_plugin::esm::records::{SummedEdit, ItemRecord, ObjectModRecord};

const WEAPONS_BENCH: u32 = 0x1AB;
const ARMOR_BENCH: u32 = 0x1AC;
const BENCH_KW: u32 = 0xBE00;
const PISTOL: u32 = 0x4822;
const LEATHER_CHEST: u32 = 0x7B9C6;
const STEEL_SCRAP: u32 = 0x731A4;
const C_STEEL_FORM: u32 = 0x6A10;

const AP_RECEIVER: u32 = 0x100;
const AP_MATERIAL: u32 = 0x101;
const AP_LINING: u32 = 0x102;
const AP_SIZE: u32 = 0x103;
const AP_PAINT: u32 = 0x104;
const MA_PISTOL: u32 = 0x110;
const MA_RIFLE: u32 = 0x111;
const KW_SIZE_A: u32 = 0x112;
const PERK: u32 = 0x5218E;

const MOD_DAMAGE: u32 = 0x200;
const MOD_RAPID: u32 = 0x201;
const MOD_RIFLE: u32 = 0x202;
const MOD_LINING: u32 = 0x203;
const MOD_STOCK: u32 = 0x204;
const MOD_PERKED: u32 = 0x205;
const MOD_SIZE: u32 = 0x206;
const MOD_PAINT: u32 = 0x207;
const LOOSE_DAMAGE: u32 = 0x210;
const LOOSE_RAPID: u32 = 0x211;
/// The pistol's authored damage in the fixture's catalog.
const PISTOL_DAMAGE: f32 = 20.0;

/// The recipe record that makes `omod`.
const fn recipe_of(omod: u32) -> u32 {
    omod + 0x100
}

fn omod(form_type: &[u8; 4], attach_point: u32, target_keywords: &[u32], loose_item: u32) -> ObjectModRecord {
    ObjectModRecord {
        editor_id: "mod".into(),
        form_type: *form_type,
        attach_point,
        target_keywords: target_keywords.to_vec(),
        loose_item,
        ..Default::default()
    }
}

fn has_perk() -> ConditionList {
    vec![Condition { function_index: 448, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(1.0), param_1: PERK, ..Default::default() }]
}

fn size_a_item() -> ConditionList {
    vec![Condition { function_index: 749, comparator: ComparisonOp::Eq, comparand: ConditionValue::Literal(1.0), param_1: KW_SIZE_A, ..Default::default() }]
}

/// A weapons bench, an armor bench, a pistol and a leather chest piece, and the modifications and recipes that
/// link to them: each recipe costs two steel (a `CMPO` paid in its scrap item).
fn gear() -> (World, EntityId, Station, Station) {
    let mut index = EsmIndex { game: GameKind::Fallout4, ..Default::default() };
    furniture(&mut index, WEAPONS_BENCH, BENCH_KW, WorkbenchData::SMITHING_WEAPON, SKILL_NONE);
    furniture(&mut index, ARMOR_BENCH, BENCH_KW, WorkbenchData::SMITHING_ARMOR, SKILL_NONE);
    index.component_records.insert(C_STEEL_FORM, ComponentRecord { scrap_item: STEEL_SCRAP, value: 0 });
    for (form, class, keywords, slots) in [
        (PISTOL, b"WEAP", vec![MA_PISTOL], vec![AP_RECEIVER, AP_MATERIAL]),
        (LEATHER_CHEST, b"ARMO", vec![], vec![AP_LINING, AP_SIZE, AP_PAINT]),
    ] {
        index.record_types.insert(form, *class);
        index.items.insert(
            form,
            ItemRecord {
                form_id: form,
                common: CommonItemFields { keywords, attach_parent_slots: slots, ..Default::default() },
                kind: byroredux_plugin::esm::records::ItemKind::weapon_stub(10, 0),
            },
        );
    }
    let mods: [(u32, ObjectModRecord, ConditionList); 8] = [
        (MOD_DAMAGE, ObjectModRecord { attack_damage: SummedEdit::Multiply(0.5), ..omod(b"WEAP", AP_RECEIVER, &[MA_PISTOL], LOOSE_DAMAGE) }, vec![]),
        (MOD_RAPID, ObjectModRecord { attack_damage: SummedEdit::Unmodeled, ..omod(b"WEAP", AP_RECEIVER, &[MA_PISTOL], LOOSE_RAPID) }, vec![]),
        (MOD_RIFLE, omod(b"WEAP", AP_RECEIVER, &[MA_RIFLE], 0), vec![]),
        (MOD_LINING, ObjectModRecord { armor_weight: SummedEdit::Multiply(-0.4), ..omod(b"ARMO", AP_LINING, &[], 0) }, vec![]),
        (MOD_STOCK, ObjectModRecord { attack_damage: SummedEdit::Multiply(0.25), ..omod(b"WEAP", AP_MATERIAL, &[], 0) }, vec![]),
        (MOD_PERKED, omod(b"WEAP", AP_MATERIAL, &[], 0), has_perk()),
        (MOD_SIZE, ObjectModRecord { added_keywords: vec![KW_SIZE_A], ..omod(b"ARMO", AP_SIZE, &[], 0) }, vec![]),
        (MOD_PAINT, ObjectModRecord { armor_weight: SummedEdit::Unmodeled, ..omod(b"ARMO", AP_PAINT, &[], 0) }, size_a_item()),
    ];
    for (form, record, conditions) in mods {
        index.record_types.insert(form, *b"OMOD");
        index.object_mods.insert(form, record);
        index.recipes.insert(
            recipe_of(form),
            CobjRecord {
                form_id: recipe_of(form),
                created_form: form,
                workbench_form: 0,
                components: vec![(C_STEEL_FORM, 2)],
                created_count: 1,
                conditions,
                ..Default::default()
            },
        );
    }
    let (mut world, player) = crafting_world(&index);
    world.insert_resource(ItemInstancePool::new());
    world.register::<byroredux_core::character::Perks>();
    world.insert_resource(
        crate::inventory::InventoryCatalog::with_pickup_bases(&[PISTOL, LEATHER_CHEST, LOOSE_DAMAGE, LOOSE_RAPID, STEEL_SCRAP]).with_weapon_damage(PISTOL, PISTOL_DAMAGE),
    );
    let weapons = Station::at(place(&mut world, WEAPONS_BENCH));
    let armor = Station::at(place(&mut world, ARMOR_BENCH));
    give(&mut world, player, STEEL_SCRAP, 20);
    (world, player, weapons, armor)
}

fn listed(world: &World, station: Station) -> Vec<u32> {
    recipes_in(world, station).iter().map(|view| view.form_id).collect()
}

/// The installed modifications of the copy in `row`.
fn mods_in(world: &World, player: EntityId, row: usize) -> Vec<u32> {
    let stack = world.get::<Inventory>(player).unwrap().items[row];
    stack.instance.map_or_else(Vec::new, |id| world.resource::<ItemInstancePool>().get(id).unwrap().mods.clone())
}

fn install(world: &World, mods: &[u32]) -> ItemInstanceId {
    world.resource_mut::<ItemInstancePool>().allocate(ItemInstance { mods: mods.to_vec(), ..Default::default() })
}

fn copy_row(world: &World, player: EntityId, id: Option<ItemInstanceId>) -> usize {
    copy_row_of(world, player, PISTOL, id)
}

fn copy_row_of(world: &World, player: EntityId, base_form_id: u32, id: Option<ItemInstanceId>) -> usize {
    let mut inventories = world.query_mut::<Inventory>().unwrap();
    let inventory = inventories.get_mut(player).unwrap();
    inventory.push(ItemStack { base_form_id, count: 1, instance: id });
    inventory.items.len() - 1
}

/// A bench lists the modifications the held items of its class take, by the item's attach points and association
/// keywords, and never an item recipe or another class's modification (design §8; the bench-to-class interim rule).
#[test]
fn a_bench_lists_what_the_held_items_of_its_class_take() {
    let (mut world, player, weapons, armor) = gear();
    assert!(listed(&world, weapons).is_empty(), "nothing is held");
    give(&mut world, player, PISTOL, 1);
    let at_weapons = listed(&world, weapons);
    // The receiver mods fit a pistol, a rifle's do not (association), the perk-gated one is hidden, and the armor
    // mods are another class.
    assert_eq!(at_weapons, vec![recipe_of(MOD_DAMAGE), recipe_of(MOD_RAPID), recipe_of(MOD_STOCK)]);
    assert!(listed(&world, armor).is_empty(), "a pistol is not armor");
    give(&mut world, player, LEATHER_CHEST, 1);
    assert_eq!(listed(&world, armor), vec![recipe_of(MOD_LINING), recipe_of(MOD_SIZE)]);
    assert_eq!(listed(&world, weapons), at_weapons);
}

/// The modification is installed on the held copy and costs the authored components, paid in their scrap items;
/// the stat for the operation rises once and no experience is awarded.
#[test]
fn a_weapon_modification_installs_on_the_copy_and_spends_its_components() {
    let (mut world, player, weapons, _) = gear();
    world.insert_resource(byroredux_scripting::PendingSkillAdvances::default());
    world.insert_resource(byroredux_scripting::story_manager::PendingPlayerXp::default());
    give(&mut world, player, PISTOL, 1);
    let line = crate::crafting::craft_for_copy(&world, recipe_of(MOD_DAMAGE), weapons, None).unwrap();
    assert!(line.starts_with("Installed"), "{line}");
    let inventory = world.get::<Inventory>(player).unwrap().clone();
    assert_eq!(inventory.count_of(STEEL_SCRAP), 18);
    assert_eq!(inventory.count_of(PISTOL), 1, "the copy stays one copy");
    assert_eq!(mods_in(&world, player, inventory.items.iter().position(|row| row.base_form_id == PISTOL).unwrap()), vec![MOD_DAMAGE]);
    assert_eq!(byroredux_scripting::obscript_more::misc_stat(&world, "Weapons Improved"), 1);
    assert_eq!(byroredux_scripting::obscript_more::misc_stat(&world, "Armor Improved"), 0);
    assert!(world.try_resource::<byroredux_scripting::PendingSkillAdvances>().unwrap().0.is_empty(), "no experience (corpus §6)");
    assert!(world.resource::<byroredux_scripting::story_manager::PendingPlayerXp>().0.is_empty(), "a modification awards none (corpus §6, #7761)");
}

/// Qualification is judged on the selected copy (CRFT-GATE-005): of two copies of one base, the one that already
/// has the mod does not qualify and the other is the default; a selected copy that does not qualify says why.
#[test]
fn qualification_is_judged_on_the_selected_copy() {
    let (mut world, player, weapons, _) = gear();
    let modded = install(&world, &[MOD_DAMAGE]);
    let (first, second) = (copy_row(&world, player, Some(modded)), copy_row(&world, player, None));
    let plan = plan_for_copy(&world, recipe_of(MOD_DAMAGE), weapons, None).unwrap();
    assert_eq!(plan.modify.unwrap().stack, second, "the first qualifying copy");
    assert_eq!(plan_for_copy(&world, recipe_of(MOD_DAMAGE), weapons, Some(first)).unwrap_err(), "it is already installed");
    // The same recipe is a swap on the copy that has a mod in the slot.
    let swap = plan_for_copy(&world, recipe_of(MOD_RAPID), weapons, Some(first)).unwrap();
    assert_eq!((swap.modify.unwrap().replaces, swap.outputs), (Some(MOD_DAMAGE), vec![(LOOSE_DAMAGE, 1)]));
    assert!(plan_for_copy(&world, recipe_of(MOD_RAPID), weapons, Some(second)).unwrap().outputs.is_empty());
    // A confirmation refuses a different copy that moved into the previewed row.
    let (_, ticket) = preview(&world, recipe_of(MOD_RAPID), weapons).unwrap();
    {
        let mut inventories = world.query_mut::<Inventory>().unwrap();
        inventories.get_mut(player).unwrap().items.swap(first, second);
    }
    let _ = &mut world;
    assert!(matches!(confirm(&world, ticket).unwrap(), Confirmation::Changed(..)), "another copy is now at the row");
}

/// A swap replaces the mod in the slot, returns its authored loose item with the install, and changes only the
/// selected copy (CRFT-TXN-006). A replaced mod with no authored loose item returns nothing.
#[test]
fn a_swap_returns_the_replaced_loose_mod_and_changes_only_the_selected_copy() {
    let (world, player, weapons, _) = gear();
    let first = install(&world, &[MOD_DAMAGE]);
    let other = install(&world, &[MOD_DAMAGE]);
    let (a, b) = (copy_row(&world, player, Some(first)), copy_row(&world, player, Some(other)));
    crate::crafting::craft_for_copy(&world, recipe_of(MOD_RAPID), weapons, Some(a)).unwrap();
    assert_eq!(mods_in(&world, player, a), vec![MOD_RAPID], "the swap leaves one mod in the slot");
    assert_eq!(mods_in(&world, player, b), vec![MOD_DAMAGE], "the other copy is untouched");
    let inventory = world.get::<Inventory>(player).unwrap();
    assert_eq!(inventory.count_of(LOOSE_DAMAGE), 1, "the replaced mod's loose item is returned");
    assert_eq!(inventory.count_of(LOOSE_RAPID), 0, "the installed mod is not handed out");
    assert_eq!(inventory.count_of(STEEL_SCRAP), 18);
}

/// One copy out of a stack becomes its own row: the others keep their state, and the new row keeps the source's
/// condition (CRFT-TXN-006).
#[test]
fn a_copy_out_of_a_stack_is_split_and_keeps_the_sources_other_state() {
    let (world, player, weapons, _) = gear();
    let worn = world.resource_mut::<ItemInstancePool>().allocate(ItemInstance { condition: Some(0.4), quality: 2, ..Default::default() });
    {
        let mut inventories = world.query_mut::<Inventory>().unwrap();
        inventories.get_mut(player).unwrap().push(ItemStack { base_form_id: PISTOL, count: 3, instance: Some(worn) });
    }
    let row = world.get::<Inventory>(player).unwrap().items.len() - 1;
    crate::crafting::craft_for_copy(&world, recipe_of(MOD_DAMAGE), weapons, Some(row)).unwrap();
    let rows: Vec<ItemStack> = world.get::<Inventory>(player).unwrap().items.iter().copied().filter(|row| row.base_form_id == PISTOL).collect();
    assert_eq!(rows.iter().map(|row| row.count).collect::<Vec<_>>(), vec![2, 1], "the stack gave up one copy");
    let pool = world.resource::<ItemInstancePool>();
    assert_eq!(pool.get(worn).unwrap().mods, Vec::<u32>::new(), "the other copies keep their state");
    let modded = pool.get(rows[1].instance.unwrap()).unwrap();
    assert_eq!((modded.mods.clone(), modded.condition, modded.quality), (vec![MOD_DAMAGE], Some(0.4), 2));
}

/// A recipe's perk condition hides it until the perk is held, and an item-keyword condition reads the copy with
/// its installed modifications (CRFT-GATE-002, CRFT-GATE-005).
#[test]
fn perks_and_the_modded_items_keywords_gate_what_is_listed() {
    let (mut world, player, weapons, armor) = gear();
    give(&mut world, player, PISTOL, 1);
    give(&mut world, player, LEATHER_CHEST, 1);
    assert!(!listed(&world, weapons).contains(&recipe_of(MOD_PERKED)), "hidden without the perk");
    assert!(crate::crafting::craft_for_copy(&world, recipe_of(MOD_PERKED), weapons, None).is_err());
    let mut perks = byroredux_core::character::Perks::default();
    perks.set_rank(PERK, 1);
    world.insert(player, perks);
    assert!(listed(&world, weapons).contains(&recipe_of(MOD_PERKED)), "listed once the perk is held");
    world.insert(player, byroredux_core::character::Perks::default());
    assert!(!listed(&world, weapons).contains(&recipe_of(MOD_PERKED)), "hidden again when the perk is lost");

    // The paint mod needs the size keyword, which the size mod adds to the copy that carries it.
    assert!(!listed(&world, armor).contains(&recipe_of(MOD_PAINT)), "the plain chest piece has no size keyword");
    crate::crafting::craft_for_copy(&world, recipe_of(MOD_SIZE), armor, None).unwrap();
    assert!(listed(&world, armor).contains(&recipe_of(MOD_PAINT)), "the size mod's keyword reads on that copy");
    assert_eq!(byroredux_scripting::obscript_more::misc_stat(&world, "Armor Improved"), 1);
}

/// A commit that fails after the install, or that finds the stock gone, leaves the copy, the inventory and the
/// stat exactly as they were, and a retry pays once (CRFT-TXN-007).
#[test]
fn a_failed_commit_changes_nothing_and_the_retry_pays_once() {
    let (world, player, weapons, _) = gear();
    let held = world.resource_mut::<ItemInstancePool>().allocate(ItemInstance { mods: vec![MOD_DAMAGE], ..Default::default() });
    let row = copy_row(&world, player, Some(held));
    let before = world.get::<Inventory>(player).unwrap().clone();
    let stat = || byroredux_scripting::obscript_more::misc_stat(&world, "Weapons Improved");

    let (_, ticket) = preview(&world, recipe_of(MOD_RAPID), weapons).unwrap();
    assert!(confirm_with(&world, ticket, &Hooks { fail_output: true, ..Default::default() }).is_err());
    assert_eq!((mods_in(&world, player, row), stat()), (vec![MOD_DAMAGE], 0), "a refused commit");

    let (_, ticket) = preview(&world, recipe_of(MOD_RAPID), weapons).unwrap();
    let spend_the_steel = |world: &World| {
        world.query_mut::<Inventory>().unwrap().get_mut(player).unwrap().items.retain(|row| row.base_form_id != STEEL_SCRAP);
    };
    assert!(confirm_with(&world, ticket, &Hooks { after_output: Some(&spend_the_steel), ..Default::default() }).is_err());
    assert_eq!((mods_in(&world, player, row), stat()), (vec![MOD_DAMAGE], 0), "a rolled-back commit restores the copy");
    assert_eq!(world.get::<Inventory>(player).unwrap().count_of(LOOSE_DAMAGE), 0, "no loose mod was handed out");
    *world.query_mut::<Inventory>().unwrap().get_mut(player).unwrap() = before;

    let (_, ticket) = preview(&world, recipe_of(MOD_RAPID), weapons).unwrap();
    assert!(matches!(confirm(&world, ticket).unwrap(), Confirmation::Done(_)), "the retry");
    assert_eq!((mods_in(&world, player, row), stat()), (vec![MOD_RAPID], 1));
    assert!(confirm(&world, ticket).is_err(), "a replayed ticket pays nothing");
    assert_eq!(stat(), 1);
}

/// A bench that is not a weapons or armor bench installs nothing, and a modification of one class is refused at a
/// bench of the other.
#[test]
fn a_bench_installs_only_its_class() {
    let (mut world, player, weapons, armor) = gear();
    give(&mut world, player, PISTOL, 1);
    give(&mut world, player, LEATHER_CHEST, 1);
    assert!(crate::crafting::craft_for_copy(&world, recipe_of(MOD_LINING), weapons, None).is_err(), "armor mod at a weapons bench");
    assert!(crate::crafting::craft_for_copy(&world, recipe_of(MOD_DAMAGE), armor, None).is_err(), "weapon mod at an armor bench");
    assert_eq!(world.get::<Inventory>(player).unwrap().count_of(STEEL_SCRAP), 20, "nothing was spent");
    let _ = &mut world;
}

/// A weapon modification's `Attack Damage` rows change the damage of the copy that carries it, and only that copy:
/// `base * (1 + the sum of the installed modifications' Value 1)` (corpus §6, #7788). Equipping reads it, and so does
/// installing on the copy already held in hand; a modification whose row has no sourced rule leaves the item as authored.
#[test]
fn a_weapon_modifications_damage_row_changes_the_equipped_copys_damage_and_only_that_copy() {
    use byroredux_core::ecs::components::{EquippedWeapon, InventoryIndex};
    let (mut world, player, weapons, _) = gear();
    world.insert_resource(byroredux_scripting::PendingSkillAdvances::default());
    // The fixture's receiver mod is +50% damage, the stock +25%, the rapid receiver has a row with no sourced rule.
    let plain = copy_row(&world, player, None);
    let both = copy_row(&world, player, Some(install(&world, &[MOD_DAMAGE, MOD_STOCK])));
    let declined = copy_row(&world, player, Some(install(&world, &[MOD_DAMAGE, MOD_RAPID])));
    let equipped = |world: &mut World, row: usize| {
        crate::inventory::reconcile_equipped_weapon(world, player, Some(InventoryIndex(row as u32)));
        world.get::<EquippedWeapon>(player).unwrap().damage
    };
    assert_eq!(equipped(&mut world, plain), 20.0, "no modifications: the authored damage");
    assert_eq!(equipped(&mut world, both), 20.0 * (1.0 + 0.5 + 0.25), "the multipliers sum, they do not compound");
    assert_eq!(equipped(&mut world, declined), 20.0, "a row with no sourced rule leaves the item as authored");
    // Installing on the copy held in hand follows it; another copy of the base is untouched.
    let held = copy_row(&world, player, None);
    crate::inventory::reconcile_equipped_weapon(&mut world, player, Some(InventoryIndex(held as u32)));
    crate::crafting::craft_for_copy(&world, recipe_of(MOD_DAMAGE), weapons, Some(held)).unwrap();
    assert_eq!(world.get::<EquippedWeapon>(player).unwrap().damage, 30.0, "the equipped copy took +50%");
    assert_eq!(mods_in(&world, player, plain), Vec::<u32>::new());
    assert_eq!(equipped(&mut world, plain), 20.0, "the copy that was not selected is unchanged");
}

/// An armor modification's `Weight` rows change the weight of the copy that carries it, in the inventory view, the
/// carried total and the equipped total, by the same sum (corpus §6, #7788). Installing on one copy leaves the other
/// copies at the authored weight, and so does a row with no sourced rule.
#[test]
fn an_armor_modifications_weight_row_changes_what_that_copy_weighs_and_only_that_copy() {
    use byroredux_core::ecs::components::{EquipmentSlots, InventoryIndex};
    // The fixture's catalog weighs every item 0.1; the lining is -40%, the paint has a row with no sourced rule.
    const BASE: f32 = 0.1;
    let (mut world, player, _, armor) = gear();
    world.insert_resource(byroredux_scripting::PendingSkillAdvances::default());
    let plain = copy_row_of(&world, player, LEATHER_CHEST, None);
    let declined = copy_row_of(&world, player, LEATHER_CHEST, Some(install(&world, &[MOD_LINING, MOD_PAINT])));
    let selected = copy_row_of(&world, player, LEATHER_CHEST, None);
    let mut slots = EquipmentSlots::new();
    slots.equip(1 << 3, InventoryIndex(selected as u32));
    world.insert(player, slots);
    let weighs = |world: &World, row: usize| {
        let view = crate::inventory::snapshot_for(world, player).unwrap();
        view.items.iter().find(|item| item.index as usize == row).unwrap().weight
    };
    let total = |world: &World| crate::inventory::snapshot_for(world, player).unwrap().total_weight;
    let close = |left: f32, right: f32| (left - right).abs() < 1e-5;
    assert!(close(weighs(&world, selected), BASE));
    assert!(close(crate::inventory::equipped_weight(&world, player), BASE));

    crate::crafting::craft_for_copy(&world, recipe_of(MOD_LINING), armor, Some(selected)).unwrap();
    assert!(close(weighs(&world, selected), BASE * 0.6), "the selected copy is lighter");
    assert!(close(crate::inventory::equipped_weight(&world, player), BASE * 0.6), "and weighs that while worn");
    assert!(close(weighs(&world, plain), BASE), "another copy is unchanged");
    assert!(close(weighs(&world, declined), BASE), "a row with no sourced rule leaves the item as authored");
    let rows: f32 = crate::inventory::snapshot_for(&world, player).unwrap().items.iter().map(|item| item.weight * item.count as f32).sum();
    assert!(close(total(&world), rows), "the carried total is the sum of what the rows show");
}
