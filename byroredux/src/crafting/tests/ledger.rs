//! The Fallout 4 cost and surplus ledger (crafting-support PRD CRFT-TXN-005, interim rule §6.1, #7664): loose
//! components first, then the cheapest whole junk items, and what a broken item gives beyond the need comes back
//! loose.

use super::*;
use crate::crafting::transaction::{confirm_with, preview, Confirmation, Hooks};
use byroredux_plugin::esm::records::common::CommonItemFields;
use byroredux_plugin::esm::records::{GameSetting, ItemKind, ItemRecord, SettingValue};
use byroredux_scripting::story_manager::PendingPlayerXp;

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
    bench_with(steel, rubber, keyword, |_| {})
}

/// [`bench_of`], with `tweak` applied to the index before the world is built from it.
fn bench_with(steel: u32, rubber: u32, keyword: &str, tweak: impl FnOnce(&mut EsmIndex)) -> (World, EntityId, Station) {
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
    index.component_records.extend([(STEEL, ComponentRecord { scrap_item: STEEL_SCRAP, value: 0 }), (RUBBER, ComponentRecord { scrap_item: RUBBER_SCRAP, value: 0 })]);
    index.record_types.insert(FOOD, *b"ALCH");
    junk(&mut index, WRENCH, &[(STEEL, 3), (RUBBER, 1)]);
    junk(&mut index, CLOCK, &[(STEEL, 1)]);
    junk(&mut index, TOY, &[(STEEL, 1), (NO_SCRAP, 1)]);
    furniture(&mut index, STOVE, COOK_KW, WorkbenchData::ALCHEMY, SKILL_NONE);
    tweak(&mut index);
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

/// Sets what the clock and the wrench are worth, before the catalog is built.
fn priced(clock: u32, wrench: u32) -> impl FnOnce(&mut EsmIndex) {
    move |index| {
        index.items.get_mut(&CLOCK).unwrap().common.value = clock;
        index.items.get_mut(&WRENCH).unwrap().common.value = wrench;
    }
}

/// What a craft costing `steel` breaks down, for a player given `held` in that order and no loose components.
fn breaks(steel: u32, clock: u32, wrench: u32, held: &[u32]) -> Vec<(u32, u32)> {
    let (mut world, player, station) = bench_with(steel, 0, "WorkbenchCooking", priced(clock, wrench));
    for &item in held {
        give(&mut world, player, item, 1);
    }
    preview(&world, RECIPE, station).unwrap().0.breakdown
}

/// The cheapest junk is broken first, wherever it sits in the inventory, whichever yields more.
#[test]
fn the_cheapest_junk_is_broken_first() {
    for held in [[CLOCK, WRENCH], [WRENCH, CLOCK]] {
        assert_eq!(breaks(1, 3, 5, &held), vec![(CLOCK, 1)], "{held:?}");
        assert_eq!(breaks(1, 5, 3, &held), vec![(WRENCH, 1)], "{held:?}");
    }
}

/// Junk of equal value is taken in the order the inventory stores it.
#[test]
fn junk_of_equal_value_is_taken_in_stored_order() {
    assert_eq!(breaks(1, 4, 4, &[CLOCK, WRENCH]), vec![(CLOCK, 1)]);
    assert_eq!(breaks(1, 4, 4, &[WRENCH, CLOCK]), vec![(WRENCH, 1)]);
}

/// A cheap item that a later, larger pick makes unnecessary is left whole; when both are needed, both go.
#[test]
fn a_pick_the_later_junk_makes_unnecessary_is_left_whole() {
    assert_eq!(breaks(2, 3, 5, &[CLOCK, WRENCH]), vec![(WRENCH, 1)]);
    assert_eq!(breaks(4, 3, 5, &[CLOCK, WRENCH]), vec![(WRENCH, 1), (CLOCK, 1)]);
}

/// Several of one junk item are broken as whole items, and the surplus of the last comes back.
#[test]
fn several_junk_items_are_broken_and_the_surplus_returns() {
    let (mut world, player, station) = bench_with(5, 0, "WorkbenchCooking", priced(1, 9));
    give(&mut world, player, WRENCH, 2);
    give(&mut world, player, CLOCK, 1);
    let (plan, _) = preview(&world, RECIPE, station).unwrap();
    assert_eq!(plan.breakdown, vec![(WRENCH, 2)], "two wrenches cover all five steel, so the clock stays");
    assert_eq!(plan.returns, vec![(STEEL_SCRAP, 1), (RUBBER_SCRAP, 2)]);
    make(&world, station).unwrap();
    assert_eq!(held_now(&world, player), [1, 2, 0, 1, 1]);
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

/// Retail never breaks a quest object for its components (#7664, corpus §5). The clock a running quest's
/// Quest Object alias held stays whole once picked up; an ordinary copy beside it, or the same copy after the
/// quest stops, is broken like any junk.
#[test]
fn a_picked_up_quest_object_is_not_broken_while_its_quest_runs() {
    use byroredux_plugin::esm::records::{AliasFlags, QuestAlias, QustRecord, ALIAS_FLAG_QUEST_OBJECT};
    use byroredux_scripting::quest_stages::{QuestFormId, QuestStageState};

    const QUEST: QuestFormId = QuestFormId(0x9001);
    let (mut world, player, station) = kitchen(1, 0);
    let alias = QuestAlias { alias_id: 0, flags: AliasFlags(ALIAS_FLAG_QUEST_OBJECT), ..Default::default() };
    byroredux_scripting::install_scene_quest_aliases(&mut world, [QustRecord { form_id: QUEST.0, aliases: vec![alias], ..Default::default() }]);
    let reference = world.spawn();
    world.insert(reference, byroredux_scripting::SceneAliasCandidate { reference_form_id: 0x9002, base_form_id: CLOCK, ..Default::default() });
    world.resource_mut::<byroredux_scripting::SceneActorBindings>().bind(QUEST, 0, reference);
    let mut stages = QuestStageState::default();
    stages.start_quest(QUEST, None);
    world.insert_resource(stages);
    assert!(crate::inventory::pickup_loot(&world, player, reference));
    assert_eq!(count(&world, player, CLOCK), 1);

    let reason = make(&world, station).unwrap_err();
    assert!(reason.contains("not enough"), "{reason}");

    give(&mut world, player, CLOCK, 1);
    assert_eq!(preview(&world, RECIPE, station).unwrap().0.breakdown, vec![(CLOCK, 1)], "the ordinary copy");
    make(&world, station).unwrap();
    assert_eq!(count(&world, player, CLOCK), 1, "the quest's copy stays");

    world.resource_mut::<QuestStageState>().stop(QUEST);
    make(&world, station).unwrap();
    assert_eq!(count(&world, player, CLOCK), 0);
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
    assert_eq!(book.junk.get(&WRENCH).map(|junk| &junk.yields), Some(&vec![(STEEL_SCRAP, 3), (RUBBER_SCRAP, 1)]));
    assert_eq!(book.junk.get(&CLOCK).map(|junk| &junk.yields), Some(&vec![(STEEL_SCRAP, 1)]));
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

/// The cooking settings `Fallout4.esm` authors: Base 1, Mult 0.15, Max 10.
fn cooking_settings(index: &mut EsmIndex) {
    for (form_id, name, value) in [(0x9001, "fCookingExpBase", 1.0), (0x9002, "fCookingExpMult", 0.15), (0x9003, "fCookingExpMax", 10.0)] {
        index.insert_game_setting(GameSetting { form_id, editor_id: name.into(), value: SettingValue::Float(value) });
    }
}

/// The two components valued `steel` and `rubber`; their scrap items carry 1000, which a recipe's experience must not read.
fn valued(index: &mut EsmIndex, steel: u32, rubber: u32) {
    index.component_records.extend([
        (STEEL, ComponentRecord { scrap_item: STEEL_SCRAP, value: steel }),
        (RUBBER, ComponentRecord { scrap_item: RUBBER_SCRAP, value: rubber }),
    ]);
    for scrap in [STEEL_SCRAP, RUBBER_SCRAP] {
        index.items.insert(scrap, ItemRecord { form_id: scrap, common: CommonItemFields { value: 1000, ..Default::default() }, kind: ItemKind::Junk });
    }
}

fn queued_xp(world: &World) -> Vec<(u32, bool)> {
    world.resource::<PendingPlayerXp>().0.clone()
}

/// A chemistry lab or cooking stove craft awards `floor(min(Base + Mult × the summed value of its ingredients, Max))`
/// experience, queued as a modified grant the experience system scales by Intelligence (corpus §6, #7761). The
/// components are valued by their own record, not by the scrap item that pays for them.
#[test]
fn a_chemistry_or_cooking_craft_queues_its_experience_as_a_modified_grant() {
    // (steel, rubber, steel value, rubber value, experience)
    for (steel, rubber, steel_value, rubber_value, xp) in [
        (1, 0, 0, 0, 1),  // 1 + 0.15 × 0: the base
        (2, 0, 5, 0, 2),  // 1 + 0.15 × 10 = 2.5: floored, not rounded
        (1, 0, 20, 0, 4), // 1 + 0.15 × 20 = 4: an exact step the single-precision setting must not drop below
        (3, 1, 20, 5, 10), // 1 + 0.15 × 65 = 10.75: the cap
    ] {
        for keyword in ["WorkbenchCooking", "WorkbenchChemlab"] {
            let (mut world, player, station) = bench_with(steel, rubber, keyword, |index| {
                cooking_settings(index);
                valued(index, steel_value, rubber_value);
            });
            world.insert_resource(PendingPlayerXp::default());
            give(&mut world, player, STEEL_SCRAP, steel);
            if rubber > 0 {
                give(&mut world, player, RUBBER_SCRAP, rubber);
            }
            make(&world, station).unwrap();
            assert_eq!(queued_xp(&world), vec![(xp, false)], "{keyword}: {steel} × {steel_value} + {rubber} × {rubber_value}");
        }
    }
}

/// The queued grant takes the factor a script's `RewardPlayerXP` does, `fXPModBase + fXPModMult × Intelligence`
/// rounded, before the level roll (corpus §6, #7761): the engine's experience system drains it, not the craft.
#[test]
fn a_crafts_experience_is_scaled_by_the_players_intelligence() {
    use crate::combat::{install_xp_modifier_rules, scripted_experience_system};
    use byroredux_core::character::CharacterLevel;
    use byroredux_core::ecs::components::ActorValues;
    use byroredux_plugin::esm::records::AvifRecord;
    const INTELLIGENCE: u32 = 0x2C6;
    // (Intelligence, experience gained): the stove craft is worth 10 before the factor, whose modifier reads
    // 1 + 0.03 × Intelligence. No row sits on a .5, which single precision would put either side of it.
    for (intelligence, gained) in [(1.0, 10), (4.0, 11), (8.0, 12), (10.0, 13)] {
        let (mut world, player, station) = bench_with(1, 0, "WorkbenchCooking", |index| {
            cooking_settings(index);
            valued(index, 83, 0); // 1 + 0.15 × 83 = 13.45, held to the cap of 10
        });
        let mut master = EsmIndex::default();
        master.actor_values.insert(INTELLIGENCE, AvifRecord { form_id: INTELLIGENCE, editor_id: "AVIntelligence".into(), ..Default::default() });
        for (form_id, name, value) in [(0x9101, "fXPModBase", 1.0), (0x9102, "fXPModMult", 0.03)] {
            master.insert_game_setting(GameSetting { form_id, editor_id: name.into(), value: SettingValue::Float(value) });
        }
        world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&master));
        assert!(install_xp_modifier_rules(&mut world, &master));
        world.insert_resource(PendingPlayerXp::default());
        world.register::<ActorValues>();
        world.register::<CharacterLevel>();
        let mut values = ActorValues::default();
        values.set_base(INTELLIGENCE, intelligence);
        world.insert(player, values);
        world.insert(player, CharacterLevel { level: 1, xp: 0 });
        give(&mut world, player, STEEL_SCRAP, 1);
        make(&world, station).unwrap();
        assert_eq!(queued_xp(&world), vec![(10, false)], "Intelligence {intelligence}: the craft's own amount");
        scripted_experience_system(&world, 0.0);
        assert_eq!(world.get::<CharacterLevel>(player).unwrap().xp, gained, "Intelligence {intelligence}");
        assert!(queued_xp(&world).is_empty(), "the system drains the queue");
    }
}

/// The queued grant is not direct, so the player's *Mod Exp* perks scale it too (hook 22 is
/// "all EXP earned by the perk owner", FO4 CK): Well Rested's ×1.1 takes the stove craft's 10 to 11. A perk the
/// player does not hold does nothing.
#[test]
fn a_crafts_experience_is_scaled_by_the_players_mod_exp_perks() {
    use crate::combat::scripted_experience_system;
    use byroredux_core::character::{CharacterLevel, CharacterRulesProfile, Perks};
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::{PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord};
    const WELL_RESTED: u32 = 0x5C526;
    for (held, gained) in [(false, 10), (true, 11)] {
        let (mut world, player, station) = bench_with(1, 0, "WorkbenchCooking", |index| {
            cooking_settings(index);
            valued(index, 83, 0); // 1 + 0.15 × 83 = 13.45, held to the cap of 10
        });
        let mut master = EsmIndex { game: GameKind::Fallout4, character_rules: CharacterRulesProfile::FALLOUT4, ..Default::default() };
        master.perks.insert(
            WELL_RESTED,
            PerkRecord {
                form_id: WELL_RESTED,
                entries: vec![PerkEntry {
                    rank: 0,
                    priority: 0,
                    body: PerkEntryBody::EntryPoint {
                        entry_point_index: 22,
                        function: 3,
                        tab_count: 3,
                        param_type: 1,
                        function_data: PerkFunctionData::Float(1.1),
                        formatter: Vec::new(),
                        extra_flags: Vec::new(),
                        details: Default::default(),
                    },
                    condition_tabs: Vec::new(),
                }],
                ..Default::default()
            },
        );
        byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &master);
        world.insert_resource(PendingPlayerXp::default());
        world.register::<Perks>();
        world.register::<CharacterLevel>();
        let mut perks = Perks::default();
        if held {
            perks.set_rank(WELL_RESTED, 1);
        }
        world.insert(player, perks);
        world.insert(player, CharacterLevel { level: 1, xp: 0 });
        give(&mut world, player, STEEL_SCRAP, 1);
        make(&world, station).unwrap();
        assert_eq!(queued_xp(&world), vec![(10, false)], "the craft's own amount");
        scripted_experience_system(&world, 0.0);
        assert_eq!(world.get::<CharacterLevel>(player).unwrap().xp, gained, "Well Rested held: {held}");
    }
}

/// An ingredient that is an item, not a component, counts at its own value.
#[test]
fn an_item_ingredient_counts_at_its_own_value() {
    let (mut world, player, station) = bench_with(1, 0, "WorkbenchChemlab", |index| {
        cooking_settings(index);
        index.recipes.get_mut(&RECIPE).unwrap().components = vec![(WRENCH, 1)];
        index.items.get_mut(&WRENCH).unwrap().common.value = 30;
    });
    world.insert_resource(PendingPlayerXp::default());
    give(&mut world, player, WRENCH, 1);
    make(&world, station).unwrap();
    assert_eq!(queued_xp(&world), vec![(5, false)], "1 + 0.15 × 30 = 5.5");
}

/// Only a committed chemistry or cooking craft awards it: another bench, a refusal, and a master that authors no
/// cooking setting award none.
#[test]
fn another_bench_a_refusal_or_missing_settings_award_no_experience() {
    let (mut world, player, station) = bench_with(1, 0, "GeneralWorkBench", |index| {
        cooking_settings(index);
        valued(index, 20, 0);
    });
    world.insert_resource(PendingPlayerXp::default());
    give(&mut world, player, STEEL_SCRAP, 1);
    make(&world, station).unwrap();
    assert!(queued_xp(&world).is_empty(), "a bench that is not the lab or the stove");

    let (mut world, _player, station) = bench_with(1, 0, "WorkbenchCooking", |index| {
        cooking_settings(index);
        valued(index, 20, 0);
    });
    world.insert_resource(PendingPlayerXp::default());
    assert!(make(&world, station).is_err(), "no materials held");
    assert!(queued_xp(&world).is_empty(), "a refusal");

    let (mut world, player, station) = bench_with(1, 0, "WorkbenchCooking", |index| valued(index, 20, 0));
    world.insert_resource(PendingPlayerXp::default());
    give(&mut world, player, STEEL_SCRAP, 1);
    make(&world, station).unwrap();
    assert!(queued_xp(&world).is_empty(), "the master authors no cooking setting");
}
