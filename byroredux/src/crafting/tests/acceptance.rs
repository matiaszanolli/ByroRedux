//! Phase 1 transaction acceptance across titles (crafting-support PRD §5.1, §5.3): one set of operation
//! handlers, one event and reward per commit, and commits beside inventory readers.

use super::*;
use crate::crafting::transaction::{confirm, confirm_with, preview, Confirmation, Hooks};
use byroredux_plugin::esm::records::RcpeRecord;
use byroredux_scripting::story_manager::{PendingScriptStoryEvents, StoryEvent};
use byroredux_scripting::PendingSkillAdvances;
use std::cell::RefCell;

/// A New Vegas bench whose one recipe exchanges what the Skyrim forge fixture's does.
fn nv_exchange() -> (World, EntityId, Station) {
    let (mut world, player, bench) = fnv_world(70.0);
    let mut index = EsmIndex::default();
    index.recipe_records.insert(
        RECIPE,
        RcpeRecord {
            form_id: RECIPE,
            editor_id: "RecipeDagger".into(),
            category: CAT_CAMP,
            sub_category: SUB_CATEGORY,
            skill: -1,
            ingredients: vec![(IRON_INGOT, 1), (LEATHER, 1)],
            outputs: vec![(IRON_DAGGER, 1)],
            ..Default::default()
        },
    );
    install_crafting(&mut world, &index);
    give(&mut world, player, IRON_INGOT, 2);
    give(&mut world, player, LEATHER, 2);
    (world, player, Station::in_category(bench, CAT_CAMP))
}

fn totals(world: &World, player: EntityId) -> [u32; 3] {
    let inventory = world.get::<Inventory>(player).unwrap();
    [IRON_INGOT, LEATHER, IRON_DAGGER].map(|item| inventory.count_of(item))
}

/// One preview and commit, as the stages the transaction passes and what is held at each.
fn trace(world: &World, player: EntityId, station: Station) -> Vec<(&'static str, [u32; 3])> {
    let stages = RefCell::new(Vec::new());
    let stage = |name: &'static str, world: &World| stages.borrow_mut().push((name, totals(world, player)));
    let (planned, ticket) = preview(world, RECIPE, station).unwrap();
    assert_eq!((planned.spend.len(), planned.outputs.clone()), (2, vec![(IRON_DAGGER, 1)]));
    stage("previewed", world);
    let after_plan = |world: &World| stage("re-planned", world);
    let after_output = |world: &World| stage("output staged", world);
    let hooks = Hooks { after_plan: Some(&after_plan), after_output: Some(&after_output), ..Default::default() };
    assert!(matches!(confirm_with(world, ticket, &hooks).unwrap(), Confirmation::Done(_)));
    stage("committed", world);
    stages.into_inner()
}

/// A Skyrim `COBJ` and a New Vegas `RCPE` for the same exchange translate into one runtime recipe: preview and
/// commit pass the same handlers in the same order, holding the same items at each (CRFT-DATA-005).
#[test]
fn skyrim_and_new_vegas_exchanges_trace_the_same_operations() {
    let (world, player, forge) = stocked(2);
    let skyrim = trace(&world, player, Station::at(forge));
    let (world, player, station) = nv_exchange();
    let new_vegas = trace(&world, player, station);
    assert_eq!(
        skyrim,
        vec![("previewed", [2, 2, 0]), ("re-planned", [2, 2, 0]), ("output staged", [2, 2, 1]), ("committed", [1, 1, 1])]
    );
    assert_eq!(new_vegas, skyrim);
}

/// `CMPO` component forms of the Fallout 4 fixture, each held as a loose scrap item.
const C_STEEL: u32 = 0x6A00;
const C_RUBBER: u32 = 0x6A01;

/// A Fallout 4 cooking stove (`WBDT` Alchemy, no skill) whose one `COBJ` exchanges what the Skyrim forge fixture's
/// does, with a component row (`CMPO` → its scrap item) and an item row (as `co_food_VegetableStarch` has),
/// and `yield_count` as its `INTV` yield.
fn fo4_exchange(yield_count: u32) -> (World, EntityId, Station) {
    let mut index = EsmIndex { game: GameKind::Fallout4, ..Default::default() };
    index.recipes.insert(
        RECIPE,
        CobjRecord {
            form_id: RECIPE,
            created_form: IRON_DAGGER,
            workbench_form: COOK_KW,
            components: vec![(C_STEEL, 1), (LEATHER, 1)],
            created_count: yield_count,
            ..Default::default()
        },
    );
    index.component_records.extend([(C_STEEL, ComponentRecord { scrap_item: IRON_INGOT, value: 0 }), (C_RUBBER, ComponentRecord { scrap_item: LEATHER, value: 0 })]);
    index.record_types.insert(IRON_DAGGER, *b"ALCH");
    furniture(&mut index, COOKPOT, COOK_KW, WorkbenchData::ALCHEMY, SKILL_NONE);
    let (mut world, player) = crafting_world(&index);
    let stove = place(&mut world, COOKPOT);
    give(&mut world, player, IRON_INGOT, 2);
    give(&mut world, player, LEATHER, 2);
    (world, player, Station::at(stove))
}

/// A Fallout 4 `COBJ` takes the same handlers as the Skyrim and New Vegas exchanges: preview and commit pass the
/// same stages holding the same items at each, the component paid in its scrap item (CRFT-DATA-005,
/// CRFT-TXN-005).
#[test]
fn a_fallout_4_exchange_traces_the_same_operations() {
    let (world, player, forge) = stocked(2);
    let skyrim = trace(&world, player, Station::at(forge));
    let (world, player, station) = fo4_exchange(1);
    assert_eq!(trace(&world, player, station), skyrim);
}

/// The authored count is what a craft creates, and a component row spends its scrap item and nothing else.
#[test]
fn a_fallout_4_craft_creates_the_authored_count() {
    let (world, player, station) = fo4_exchange(3);
    let (planned, ticket) = preview(&world, RECIPE, station).unwrap();
    assert_eq!(planned.outputs, vec![(IRON_DAGGER, 3)]);
    assert!(matches!(confirm(&world, ticket).unwrap(), Confirmation::Done(_)));
    assert_eq!(totals(&world, player), [1, 1, 3]);
}

/// `(Smithing XP awards queued, CRFT story events raised, New Vegas's Items Crafted)`.
fn rewards(world: &World, player: EntityId) -> (usize, usize, i32) {
    let experience = world.try_resource::<PendingSkillAdvances>().map_or(0, |pending| pending.0.len());
    let raised = usize::from(world.get::<StoryEvent>(player).is_some_and(|event| event.mnemonic == *b"CRFT"))
        + world.try_resource::<PendingScriptStoryEvents>().map_or(0, |pending| pending.0.len());
    (experience, raised, byroredux_scripting::obscript_more::misc_stat(world, "Items Crafted"))
}

/// A refused commit, one rolled back after the output was added, the retry and a replay of its ticket: only the
/// retry pays, once (CRFT-TXN-007).
fn pays_once_per_commit(world: &World, player: EntityId, station: Station, paid: impl Fn((usize, usize, i32))) {
    assert_eq!(rewards(world, player), (0, 0, 0), "before");
    let (_, ticket) = preview(world, RECIPE, station).unwrap();
    assert!(confirm_with(world, ticket, &Hooks { fail_output: true, ..Default::default() }).is_err());
    assert_eq!(rewards(world, player), (0, 0, 0), "a failed commit");

    let (_, ticket) = preview(world, RECIPE, station).unwrap();
    let held = world.get::<Inventory>(player).unwrap().clone();
    let consume = |world: &World| {
        world.query_mut::<Inventory>().unwrap().get_mut(player).unwrap().items.retain(|row| row.base_form_id != LEATHER);
    };
    assert!(confirm_with(world, ticket, &Hooks { after_output: Some(&consume), ..Default::default() }).is_err());
    assert_eq!(rewards(world, player), (0, 0, 0), "a rolled-back commit");
    *world.query_mut::<Inventory>().unwrap().get_mut(player).unwrap() = held;

    let (_, ticket) = preview(world, RECIPE, station).unwrap();
    assert!(matches!(confirm(world, ticket).unwrap(), Confirmation::Done(_)), "the retry");
    paid(rewards(world, player));
    let once = rewards(world, player);
    assert!(confirm(world, ticket).is_err());
    assert_eq!(rewards(world, player), once, "a replay pays nothing");
}

#[test]
fn a_skyrim_craft_pays_its_event_and_experience_once() {
    let (mut world, player, forge) = stocked(2);
    world.insert_resource(crate::inventory::InventoryCatalog::with_pickup_bases(&[IRON_DAGGER]));
    world.insert_resource(PendingSkillAdvances::default());
    pays_once_per_commit(&world, player, Station::at(forge), |paid| assert_eq!(paid, (1, 1, 0)));
}

/// New Vegas pays `Items Crafted` and no experience (corpus §6, retail trace).
#[test]
fn a_new_vegas_craft_pays_its_stat_once() {
    let (mut world, player, station) = nv_exchange();
    world.insert_resource(PendingSkillAdvances::default());
    pays_once_per_commit(&world, player, station, |(experience, _, stat)| assert_eq!((experience, stat), (0, 1)));
}

/// The retail trace (corpus §6, #7760): `Items Crafted` rises once per run, not once per commit, and one commit
/// takes at most 100 runs however much is held.
#[test]
fn a_new_vegas_batch_raises_the_stat_once_per_run_and_stops_at_a_hundred() {
    let (mut world, player, station) = nv_exchange();
    let stat = |world: &World| byroredux_scripting::obscript_more::misc_stat(world, "Items Crafted");
    craft_batch(&world, RECIPE, station, 2).unwrap();
    assert_eq!((totals(&world, player), stat(&world)), ([0, 0, 2], 2));

    give(&mut world, player, IRON_INGOT, 150);
    give(&mut world, player, LEATHER, 150);
    assert_eq!(recipes_in(&world, station)[0].max_batch, 100);
    assert!(craft_batch(&world, RECIPE, station, 101).unwrap_err().contains("at most 100"));
    craft_batch(&world, RECIPE, station, 100).unwrap();
    assert_eq!((totals(&world, player), stat(&world)), ([50, 50, 102], 102));
}

/// Commits that add an item and commits that raise a pooled copy run while other threads read the inventory the
/// ways the engine does: the recipe listing, and the save capture, which takes the instance pool before the
/// inventory. Debug builds track every lock; `BYRO_LOCK_ORDER_CHECK=1` (a CI lane) also fails on an order that
/// could only deadlock under other timing (CRFT-TXN-008).
#[test]
fn commits_run_beside_inventory_readers() {
    const CRAFTS: u32 = 64;
    let (mut forge_world, forge_player, forge) = stocked(CRAFTS);
    let (mut wheel_world, wheel_player, wheel) = tempering_world(45.0, false);
    give(&mut wheel_world, wheel_player, STEEL_SWORD, CRAFTS);
    give(&mut wheel_world, wheel_player, STEEL_INGOT, CRAFTS);
    for world in [&mut forge_world, &mut wheel_world] {
        world.insert_resource(byroredux_core::form_id::FormIdPool::new());
        world.insert_resource(byroredux_core::string::StringPool::new());
        world.insert_resource(byroredux_scripting::LoadOrderIdentity::new(vec![(
            byroredux_plugin::esm::reader::GlobalSlot::Regular(0),
            byroredux_core::form_id::PluginId::from_filename("Fixture.esm"),
        )]));
        world.init_resource::<byroredux_core::ecs::resources::ItemInstancePool>();
    }
    let registry = crate::save_io::build_save_registry();
    for (world, player, bench, recipe) in [(&forge_world, forge_player, forge, RECIPE), (&wheel_world, wheel_player, wheel, TEMPER)] {
        let done = std::sync::atomic::AtomicBool::new(false);
        // Both threads are running before the first commit.
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                start.wait();
                let mut reads = 0u32;
                while !done.load(std::sync::atomic::Ordering::Acquire) || reads == 0 {
                    byroredux_save::save_world(world, &registry).unwrap();
                    assert!(!recipes_at(world, bench).is_empty());
                    reads += 1;
                }
            });
            start.wait();
            for _ in 0..CRAFTS {
                craft(world, recipe, bench).unwrap();
            }
            done.store(true, std::sync::atomic::Ordering::Release);
            reader.join().expect("the reader met no lock-order violation");
        });
        assert!(world.get::<Inventory>(player).is_some());
    }
    assert_eq!(forge_world.get::<Inventory>(forge_player).unwrap().count_of(IRON_DAGGER), CRAFTS);
}
