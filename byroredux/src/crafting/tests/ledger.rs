//! The Fallout 4 cost and surplus ledger (crafting-support PRD CRFT-TXN-005, interim rule §6.1, #7664): loose
//! components first, then whole junk items in inventory order, and what a broken item gives beyond the need
//! comes back loose.

use super::*;
use crate::crafting::transaction::{confirm_with, preview, Confirmation, Hooks};
use byroredux_plugin::esm::records::common::CommonItemFields;
use byroredux_plugin::esm::records::{ItemKind, ItemRecord};

const STOVE: u32 = 0x1AD;
const STEEL: u32 = 0x6B00;
const RUBBER: u32 = 0x6B01;
/// The loose scrap items the components are held as.
const STEEL_SCRAP: u32 = 0x7A00;
const RUBBER_SCRAP: u32 = 0x7A01;
/// Junk: a wrench (3 steel, 1 rubber), a clock (1 steel) and a toy that authors a component with no scrap item.
const WRENCH: u32 = 0x7001;
const CLOCK: u32 = 0x7002;
const TOY: u32 = 0x7003;
const NO_SCRAP: u32 = 0x6B09;
const FOOD: u32 = 0x7100;

fn junk(index: &mut EsmIndex, form: u32, components: &[(u32, u32)]) {
    index.items.insert(
        form,
        ItemRecord {
            form_id: form,
            common: CommonItemFields { components: components.to_vec(), ..Default::default() },
            kind: ItemKind::Junk,
        },
    );
}

/// A stove whose one recipe costs `steel` steel and `rubber` rubber (components, paid in their scrap items).
fn kitchen(steel: u32, rubber: u32) -> (World, EntityId, Station) {
    bench_of(steel, rubber, "WorkbenchCooking")
}

/// [`kitchen`] with the bench keyword named `keyword`.
fn bench_of(steel: u32, rubber: u32, keyword: &str) -> (World, EntityId, Station) {
    let mut index = EsmIndex { game: GameKind::Fallout4, ..Default::default() };
    index.keywords.insert(COOK_KW, byroredux_plugin::esm::records::KywdRecord { form_id: COOK_KW, editor_id: keyword.into(), attraction_rule: 0 });
    index.recipes.insert(
        RECIPE,
        CobjRecord {
            form_id: RECIPE,
            created_form: FOOD,
            workbench_form: COOK_KW,
            components: [(STEEL, steel), (RUBBER, rubber)].into_iter().filter(|&(_, count)| count > 0).collect(),
            created_count: 1,
            ..Default::default()
        },
    );
    index.component_scrap_items.extend([(STEEL, STEEL_SCRAP), (RUBBER, RUBBER_SCRAP)]);
    index.record_types.insert(FOOD, *b"ALCH");
    junk(&mut index, WRENCH, &[(STEEL, 3), (RUBBER, 1)]);
    junk(&mut index, CLOCK, &[(STEEL, 1)]);
    junk(&mut index, TOY, &[(STEEL, 1), (NO_SCRAP, 1)]);
    furniture(&mut index, STOVE, COOK_KW, WorkbenchData::ALCHEMY, SKILL_NONE);
    let (mut world, player) = crafting_world(&index);
    let station = Station::at(place(&mut world, STOVE));
    world.insert_resource(crate::inventory::InventoryCatalog::with_pickup_bases(&[STEEL_SCRAP, RUBBER_SCRAP, WRENCH, CLOCK, TOY, FOOD]));
    (world, player, station)
}

fn count(world: &World, player: EntityId, item: u32) -> u32 {
    world.get::<Inventory>(player).unwrap().count_of(item)
}

/// `(steel, rubber, wrench, clock, food)` held.
fn held_now(world: &World, player: EntityId) -> [u32; 5] {
    [STEEL_SCRAP, RUBBER_SCRAP, WRENCH, CLOCK, FOOD].map(|item| count(world, player, item))
}

fn make(world: &World, station: Station) -> Result<String, String> {
    crate::crafting::transaction::craft(world, RECIPE, station)
}

/// Loose components cover the recipe: no junk is touched and nothing comes back.
#[test]
fn loose_components_are_spent_before_any_junk() {
    let (mut world, player, station) = kitchen(4, 2);
    give(&mut world, player, WRENCH, 1);
    give(&mut world, player, STEEL_SCRAP, 5);
    give(&mut world, player, RUBBER_SCRAP, 2);
    let (plan, _) = preview(&world, RECIPE, station).unwrap();
    assert_eq!((plan.breakdown.clone(), plan.returns.clone()), (vec![], vec![]));
    make(&world, station).unwrap();
    assert_eq!(held_now(&world, player), [1, 0, 1, 0, 1]);
}

/// A shortfall breaks one whole junk item; the components beyond the need come back loose (the CK's
/// `RemoveComponents` returns the change).
#[test]
fn a_shortfall_breaks_a_junk_item_and_the_surplus_returns() {
    let (mut world, player, station) = kitchen(4, 2);
    give(&mut world, player, WRENCH, 1);
    give(&mut world, player, STEEL_SCRAP, 1);
    give(&mut world, player, RUBBER_SCRAP, 2);
    let (plan, _) = preview(&world, RECIPE, station).unwrap();
    assert_eq!(plan.spend, vec![(STEEL_SCRAP, 1), (RUBBER_SCRAP, 2)]);
    assert_eq!(plan.breakdown, vec![(WRENCH, 1)]);
    assert_eq!(plan.returns, vec![(RUBBER_SCRAP, 1)], "the wrench's steel is all needed; its rubber is surplus");
    make(&world, station).unwrap();
    assert_eq!(held_now(&world, player), [0, 1, 0, 0, 1]);
}

/// Junk is taken in the order the inventory stores it, whole items at a time.
#[test]
fn junk_is_broken_in_inventory_order() {
    let (mut world, player, station) = kitchen(2, 0);
    give(&mut world, player, CLOCK, 1);
    give(&mut world, player, WRENCH, 2);
    let (plan, _) = preview(&world, RECIPE, station).unwrap();
    assert_eq!(plan.breakdown, vec![(WRENCH, 1), (CLOCK, 1)], "the clock first (1 steel), the wrench for the other");
    assert_eq!(plan.returns, vec![(STEEL_SCRAP, 2), (RUBBER_SCRAP, 1)]);
    make(&world, station).unwrap();
    assert_eq!(held_now(&world, player), [2, 1, 1, 0, 1]);
}

/// A broken item's other components cover another component's shortfall in the same craft.
#[test]
fn one_broken_item_can_cover_two_shortfalls() {
    let (mut world, player, station) = kitchen(3, 1);
    give(&mut world, player, WRENCH, 1);
    let (plan, _) = preview(&world, RECIPE, station).unwrap();
    assert_eq!((plan.spend.clone(), plan.breakdown.clone(), plan.returns.clone()), (vec![], vec![(WRENCH, 1)], vec![]));
    make(&world, station).unwrap();
    assert_eq!(held_now(&world, player), [0, 0, 0, 0, 1]);
}

/// Not enough loose and not enough junk: the craft is refused naming the material, and nothing moves.
#[test]
fn a_shortfall_junk_cannot_cover_refuses_and_spends_nothing() {
    let (mut world, player, station) = kitchen(5, 0);
    give(&mut world, player, CLOCK, 1);
    give(&mut world, player, STEEL_SCRAP, 1);
    let before = rows(&world, player);
    let reason = make(&world, station).unwrap_err();
    assert!(reason.contains("not enough") && reason.contains("(1 of 5)"), "{reason}");
    assert_eq!(rows(&world, player), before);
}

/// A junk item with a component that has no scrap item cannot be broken down whole.
#[test]
fn junk_with_an_unscrappable_component_is_left_whole() {
    let (mut world, player, station) = kitchen(1, 0);
    give(&mut world, player, TOY, 1);
    assert!(make(&world, station).is_err());
    assert_eq!(count(&world, player, TOY), 1);
}

/// A craft that fails after the output is staged puts the junk and the returned components back; the retry
/// pays once.
#[test]
fn a_failed_commit_leaves_the_junk_and_the_retry_breaks_it_once() {
    let (mut world, player, station) = kitchen(4, 2);
    give(&mut world, player, WRENCH, 2);
    give(&mut world, player, STEEL_SCRAP, 1);
    give(&mut world, player, RUBBER_SCRAP, 2);
    let before = rows(&world, player);
    let (_, ticket) = preview(&world, RECIPE, station).unwrap();
    assert!(confirm_with(&world, ticket, &Hooks { fail_output: true, ..Default::default() }).is_err());
    assert_eq!(rows(&world, player), before, "a failed commit moves nothing");
    let (_, ticket) = preview(&world, RECIPE, station).unwrap();
    assert!(matches!(confirm_with(&world, ticket, &Hooks::default()).unwrap(), Confirmation::Done(_)));
    assert_eq!(held_now(&world, player), [0, 1, 1, 0, 1]);
}

/// The catalog lists a junk item whose every component has a scrap item, with what each yields, and leaves out
/// the rest and every non-Fallout 4 title.
#[test]
fn the_catalog_lists_junk_by_what_it_yields() {
    let (world, _, _) = kitchen(1, 0);
    let book = world.resource::<CraftingBook>();
    assert_eq!(book.junk.get(&WRENCH), Some(&vec![(STEEL_SCRAP, 3), (RUBBER_SCRAP, 1)]));
    assert_eq!(book.junk.get(&CLOCK), Some(&vec![(STEEL_SCRAP, 1)]));
    assert!(!book.junk.contains_key(&TOY));
}

/// The tracked stat follows the bench keyword's name (corpus §6, #7761): the cooking stove raises `Food Cooked`, the
/// chemistry lab `Chems Crafted`, and any other bench none.
#[test]
fn an_item_exchange_raises_the_stat_its_bench_keyword_names() {
    for (keyword, cooked, chems) in [("WorkbenchCooking", 1, 0), ("WorkbenchChemlab", 0, 1), ("GeneralWorkBench", 0, 0)] {
        let (mut world, player, station) = bench_of(1, 0, keyword);
        give(&mut world, player, STEEL_SCRAP, 1);
        make(&world, station).unwrap();
        let stat = |name| byroredux_scripting::obscript_more::misc_stat(&world, name);
        assert_eq!((stat("Food Cooked"), stat("Chems Crafted")), (cooked, chems), "{keyword}");
        assert_eq!(stat("Items Crafted"), 0, "{keyword}: the New Vegas stat is not raised");
    }
}
