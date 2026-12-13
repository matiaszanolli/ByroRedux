//! Fallout 3's schematic workbench (CRFT-DATA-007): a synthetic workbench script run by the object
//! script system, with the crafting transaction making its exchange.

use super::*;
use byroredux_core::ecs::components::{ActorValues, FormIdComponent};
use byroredux_core::ecs::resources::ItemInstancePool;
use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
use byroredux_plugin::esm::records::{ActiRecord, AvifRecord, GlobalRecord, SettingValue};
use byroredux_scripting::obscript_schematics::fixture::{self, BONUS, CAPS, NOTE, SCRAP, WEAPON};
use byroredux_scripting::obscript_schematics::{Schematic, SchematicResult};
use byroredux_scripting::obscript_state::PipBoyNotes;

const BENCH_BASE: u32 = 0x7000;
const SCRIPT: u32 = 1;
const BUTTON: i32 = 2;
const REPAIR_AV: u32 = 0x2B8;

fn index() -> EsmIndex {
    let mut index = EsmIndex {
        game: GameKind::Fallout3NV,
        ..Default::default()
    };
    let script = fixture::workbench(Vec::new(), 10);
    assert_eq!(script.form_id, SCRIPT);
    index.scripts.insert(SCRIPT, script);
    index.activators.insert(
        BENCH_BASE,
        ActiRecord {
            form_id: BENCH_BASE,
            script_form_id: SCRIPT,
            ..Default::default()
        },
    );
    index.actor_values.insert(
        REPAIR_AV,
        AvifRecord {
            form_id: REPAIR_AV,
            editor_id: "AVRepair".into(),
            ..Default::default()
        },
    );
    index.globals.insert(
        BONUS,
        GlobalRecord {
            form_id: BONUS,
            editor_id: "bonus".into(),
            value: SettingValue::Float(1.25),
        },
    );
    index
}

/// A Fallout 3 world with the workbench placed and running its script, and a player of Repair 40.
fn world() -> (World, EntityId, EntityId) {
    let index = index();
    let (mut world, player) = crafting_world(&index);
    world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
    world.insert_resource(byroredux_scripting::quest_stages::QuestStageState::default());
    world.insert_resource(ItemInstancePool::default());
    // The VM finds `player` (0x14) here.
    world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(
        player,
    ));
    byroredux_scripting::install_actor_value_names(&mut world, &index);
    world.insert_resource(byroredux_scripting::Globals(
        std::collections::HashMap::from([(BONUS, 1.25)]),
    ));
    let mut values = ActorValues::default();
    values.set_base(REPAIR_AV, 40.0);
    world.insert(player, values);
    byroredux_scripting::obscript_objects::install_object_scripts(&mut world, &index.scripts);
    let bench = place(&mut world, BENCH_BASE);
    // The object-script system names the reference by its durable form id.
    let mut pool = FormIdPool::new();
    let id = pool.intern(FormIdPair {
        plugin: PluginId::from_filename("Fallout3.esm"),
        local: LocalFormId(0x9000),
    });
    world.insert_resource(pool);
    world.insert(bench, FormIdComponent(id));
    assert!(byroredux_scripting::obscript_objects::attach_object_script(
        &mut world, bench, SCRIPT
    ));
    (world, player, bench)
}

fn learn(world: &World) {
    world.resource_mut::<PipBoyNotes>().add(NOTE);
}

fn count(world: &World, player: EntityId, item: u32) -> u32 {
    world
        .get::<Inventory>(player)
        .map_or(0, |inventory| inventory.count_of(item))
}

fn stock(world: &World, player: EntityId) -> [u32; 3] {
    [SCRAP, CAPS, WEAPON].map(|item| count(world, player, item))
}

/// The player presses the workbench box's `button`, and the script's `GameMode` runs.
pub(super) fn press(world: &World, button: i32) {
    byroredux_scripting::messages::record_button(world, button as usize);
    byroredux_scripting::obscript_objects::obscript_object_system(world, 0.016);
}

#[test]
fn a_schematic_is_listed_only_once_its_note_is_held() {
    let (mut world, player, bench) = world();
    assert!(
        recipes_at(&world, bench).is_empty(),
        "locked without the note"
    );

    learn(&world);
    let listed = recipes_at(&world, bench);
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].form_id, listed[0].branch, listed[0].craftable),
        (SCRIPT, BUTTON, false)
    );

    give(&mut world, player, SCRAP, 1);
    give(&mut world, player, CAPS, 10);
    assert!(recipes_at(&world, bench)[0].craftable);
    // Only the workbench's own menu makes it: the form id alone names no recipe.
    assert!(
        craft(&world, SCRIPT, bench)
            .unwrap_err()
            .contains("no recipe")
    );
}

#[test]
fn the_script_branch_exchanges_once_through_the_transaction() {
    let (mut world, player, _) = world();
    learn(&world);
    give(&mut world, player, SCRAP, 2);
    give(&mut world, player, CAPS, 25);

    press(&world, BUTTON);

    // One removal and one add: the script's own did not run a second time (CRFT-DATA-007).
    assert_eq!(stock(&world, player), [1, 15, 1]);
    // Repair 40 / 100 x bonus 1.25, on the copy and where `GetWeaponHealthPerc` reads it.
    let instance = world
        .get::<Inventory>(player)
        .unwrap()
        .items
        .iter()
        .find(|stack| stack.base_form_id == WEAPON)
        .unwrap()
        .instance
        .unwrap();
    assert_eq!(
        world
            .resource::<ItemInstancePool>()
            .get(instance)
            .unwrap()
            .condition,
        Some(0.5)
    );
    let ledger = world.resource::<byroredux_scripting::obscript_ledger::ObScriptLedger>();
    assert_eq!(ledger.weapon_condition(0x14, WEAPON), 50.0);
    drop(ledger);

    // The press was read once.
    byroredux_scripting::obscript_objects::obscript_object_system(&world, 0.016);
    assert_eq!(stock(&world, player), [1, 15, 1]);
}

/// The interim rule until a retail trace (#7661): Repair 100 x bonus 1.25 is stored as full health.
#[test]
fn a_condition_above_full_is_stored_as_full() {
    let (mut world, player, _) = world();
    world
        .get_mut::<ActorValues>(player)
        .unwrap()
        .set_base(REPAIR_AV, 100.0);
    learn(&world);
    give(&mut world, player, SCRAP, 1);
    give(&mut world, player, CAPS, 10);

    // The planned condition, asserted here because the inventory and the script ledger each cap on their own.
    let book = CraftingBook::from_index(&index());
    let recipe = book.branch(SCRIPT, BUTTON).unwrap();
    assert_eq!(
        crate::crafting::schematics::health(&world, player, recipe),
        Ok(Some(1.0))
    );

    press(&world, BUTTON);

    let ledger = world.resource::<byroredux_scripting::obscript_ledger::ObScriptLedger>();
    assert_eq!(ledger.weapon_condition(0x14, WEAPON), 100.0);
    // A full copy carries no condition of its own.
    let inventory = world.get::<Inventory>(player).unwrap();
    assert!(
        inventory
            .items
            .iter()
            .any(|stack| stack.base_form_id == WEAPON && stack.instance.is_none())
    );
}

#[test]
fn a_refused_exchange_changes_nothing() {
    let (mut world, player, _) = world();
    learn(&world);
    give(&mut world, player, SCRAP, 1);
    give(&mut world, player, CAPS, 10);
    // The script's own checks pass; the transaction refuses a player who cannot act.
    world.insert(player, byroredux_core::ecs::components::Dead);

    press(&world, BUTTON);

    assert_eq!(stock(&world, player), [1, 10, 0]);
    assert_eq!(
        crate::notifications::drain(&world),
        ["you cannot craft now"],
        "the transaction was asked"
    );
}

#[test]
fn a_tiered_schematic_makes_the_held_notes_count() {
    let (world, _, _) = world();
    let tiers = [0xA1, 0xA2, 0xA3];
    let recipe = crate::crafting::schematics::recipe(
        SCRIPT,
        &Schematic {
            button: 1,
            notes: tiers.to_vec(),
            ingredients: vec![(SCRAP, 1)],
            output: WEAPON,
            result: SchematicResult::CountByNote(vec![(tiers[0], 1), (tiers[1], 2), (tiers[2], 3)]),
            commit: 0,
            mutations: Vec::new(),
        },
    );
    let made = |world: &World| {
        crate::crafting::schematics::unlocked(world, &recipe).map(|recipe| recipe.output_count)
    };
    assert_eq!(made(&world), None, "locked");
    for (tier, count) in tiers.into_iter().zip([1, 2, 3]) {
        let mut notes = world.resource_mut::<PipBoyNotes>();
        for held in tiers {
            notes.remove(held);
        }
        notes.add(tier);
        drop(notes);
        assert_eq!(made(&world), Some(count));
    }
}

/// CRFT-DATA-008: preflight lists each branch with its disposition.
#[test]
fn preflight_lists_each_workbench_branch() {
    use crate::crafting::report::{RecipeStatus, recipe_entries, report_lines};
    let mut index = index();
    for (form, kind) in [(SCRAP, *b"MISC"), (CAPS, *b"MISC"), (WEAPON, *b"WEAP")] {
        index.record_types.insert(form, kind);
    }
    let entries = recipe_entries(&index, |_| "Fallout3.esm".to_owned());
    assert_eq!(entries.len(), 1);
    assert_eq!(
        (entries[0].form_id, entries[0].branch, entries[0].form),
        (SCRIPT, BUTTON, "SCPT")
    );
    assert_eq!(entries[0].status, RecipeStatus::Supported);

    // A commit that also grants experience (`player.RewardXP`) is left to the script, and says so.
    index.scripts.insert(
        SCRIPT,
        fixture::workbench(fixture::on_player(0x1204, &[1, 0, 5, 0]), 10),
    );
    let entries = recipe_entries(&index, |_| "Mod.esp".to_owned());
    assert!(
        matches!(&entries[0].status, RecipeStatus::Unsupported(reason) if reason.contains("the script runs it"))
    );
    let lines = report_lines("fo3", &entries).join("\n");
    assert!(
        lines.contains("SCPT 00000001:2") && lines.contains("unsupported"),
        "{lines}"
    );
}

/// The shipped master: its workbench activator carries the seven recipes.
#[test]
#[ignore = "needs Fallout3.esm on disk"]
fn fallout3_catalogs_the_seven_schematics_at_the_workbench() {
    use byroredux_plugin::esm::test_paths;
    let Ok(bytes) = std::fs::read(test_paths::fo3_data_dir().join("Fallout3.esm")) else {
        test_paths::require_or_skip("Fallout3.esm");
        return;
    };
    let index = byroredux_plugin::esm::parse_esm(&bytes).expect("Fallout3.esm parses");
    let book = CraftingBook::from_index(&index);
    let script = 0x0001_B01E;
    for button in 1..=7 {
        assert!(book.branch(script, button).is_some(), "button {button}");
    }
    assert_eq!(book.len(), 7, "Fallout 3 has no other recipe");
    let bases: Vec<u32> = index
        .activators
        .values()
        .filter(|activator| activator.script_form_id == script)
        .map(|a| a.form_id)
        .collect();
    assert!(
        !bases.is_empty() && bases.iter().all(|&base| book.is_station_base(base)),
        "{bases:08X?}"
    );
    let entries = crate::crafting::report::recipe_entries(&index, |_| String::new());
    let supported = entries.iter().filter(|entry| {
        entry.form == "SCPT" && entry.status == crate::crafting::report::RecipeStatus::Supported
    });
    assert_eq!(supported.count(), 7, "{entries:#?}");
}
