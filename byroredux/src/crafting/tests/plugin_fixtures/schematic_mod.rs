//! Fallout 3 schematics from plugin files (crafting-support PRD §7.2 "FO3 schematics", Phase 2): a
//! written master with one workbench, and an independently authored mod that overrides that workbench's
//! script and adds a workbench of its own, read through the load order's own parse and merge.

use super::saved::{save, session};
use super::*;
use crate::crafting::tests::schematics::press;
use crate::save_io::live_reload_tests::load_slot_zero;
use byroredux_core::ecs::components::{ActorValues, FormIdComponent};
use byroredux_core::ecs::resources::ItemInstancePool;
use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
use byroredux_plugin::esm::records::{ScriptRecord, ScriptRef};
use byroredux_scripting::obscript_ledger::ObScriptLedger;
use byroredux_scripting::obscript_schematics::fixture::{self, BONUS, CAPS, NOTE, SCRAP, WEAPON};
use byroredux_scripting::obscript_state::PipBoyNotes;

/// The `HEDR` version that makes a fixture plugin a Fallout 3 one.
const FALLOUT_3: f32 = 0.94;
const BUTTON: i32 = 2;
const REPAIR_AV: u32 = 0x2B8;

// The master.
const SCRIPT: u32 = 0x900;
const BENCH: u32 = 0x901;
// The mod's own records (one master, so its own are written at master index 1).
const MOD_SCRIPT: u32 = 0x0100_0800;
const MOD_BENCH: u32 = 0x0100_0801;
const MOD_NOTE: u32 = 0x0100_0802;
/// What the mod's override of the master's workbench makes instead.
const MOD_UPGRADE: u32 = 0x0100_0803;
/// What the mod's own workbench makes.
const MOD_WEAPON: u32 = 0x0100_0804;

/// A form of the mod once an unrelated plugin loads ahead of it.
fn moved(form: u32) -> u32 {
    form + 0x0100_0000
}

/// The fixture workbench as an `SCPT` record: button 2 takes one scrap and ten caps for one weapon,
/// with `swap` replacing the forms its references name.
fn workbench_record(form: u32, edid: &str, swap: &[(u32, u32)]) -> Vec<u8> {
    let script: ScriptRecord = fixture::workbench(Vec::new(), 10);
    let header = words(&[0, script.refs.len() as u32, script.compiled.len() as u32, 0, 0]);
    let mut subs: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", cstr(edid)),
        (b"SCHR", header),
        (b"SCDA", script.compiled.clone()),
    ];
    for reference in &script.refs {
        let ScriptRef::Object(named) = *reference else {
            panic!("the fixture references objects only");
        };
        let named = swap
            .iter()
            .find(|(from, _)| *from == named)
            .map_or(named, |&(_, to)| to);
        subs.push((b"SCRO", words(&[named])));
    }
    build_record(b"SCPT", form, &subs)
}

fn named(typ: &[u8; 4], form: u32, edid: &str) -> Vec<u8> {
    build_record(typ, form, &[(b"EDID", cstr(edid))])
}

fn activator(form: u32, edid: &str, script: u32) -> Vec<u8> {
    build_record(
        b"ACTI",
        form,
        &[(b"EDID", cstr(edid)), (b"SCRI", words(&[script]))],
    )
}

fn master(dir: &Path) -> PathBuf {
    let bonus = build_record(
        b"GLOB",
        BONUS,
        &[
            (b"EDID", cstr("SchematicBonus")),
            (b"FNAM", vec![b'f']),
            (b"FLTV", 1.25f32.to_le_bytes().to_vec()),
        ],
    );
    plugin(
        dir,
        FALLOUT_3,
        "Fallout3.esm",
        0,
        &[],
        &[
            (b"SCPT", vec![workbench_record(SCRIPT, "WorkbenchScript", &[])]),
            (b"MISC", vec![misc(SCRAP, "Scrap"), misc(CAPS, "Caps")]),
            (b"WEAP", vec![named(b"WEAP", WEAPON, "MasterWeapon")]),
            (b"NOTE", vec![named(b"NOTE", NOTE, "MasterNote")]),
            (b"AVIF", vec![named(b"AVIF", REPAIR_AV, "AVRepair")]),
            (b"GLOB", vec![bonus]),
            (b"ACTI", vec![activator(BENCH, "WorkBench", SCRIPT)]),
        ],
    )
}

/// Overrides the master's workbench script, and adds a workbench with its own note and weapon.
fn schematic_mod(dir: &Path) -> PathBuf {
    let scripts = vec![
        workbench_record(SCRIPT, "WorkbenchScript", &[(WEAPON, MOD_UPGRADE)]),
        workbench_record(
            MOD_SCRIPT,
            "ModWorkbenchScript",
            &[(NOTE, MOD_NOTE), (WEAPON, MOD_WEAPON)],
        ),
    ];
    let weapons = vec![
        named(b"WEAP", MOD_UPGRADE, "ModUpgrade"),
        named(b"WEAP", MOD_WEAPON, "ModWeapon"),
    ];
    plugin(
        dir,
        FALLOUT_3,
        "ByroSchematicFixture.esp",
        0,
        &["Fallout3.esm"],
        &[
            (b"SCPT", scripts),
            (b"WEAP", weapons),
            (b"NOTE", vec![named(b"NOTE", MOD_NOTE, "ModNote")]),
            (b"ACTI", vec![activator(MOD_BENCH, "ModWorkBench", MOD_SCRIPT)]),
        ],
    )
}

/// A session over `paths` with `base`'s workbench placed and running `script`, and a player of
/// Repair 40.
fn workbench_session(
    paths: &[&Path],
    dir: &Path,
    base: u32,
    script: u32,
) -> (World, EntityId, EntityId) {
    let (mut world, index, player) = session(paths, dir);
    world.insert_resource(byroredux_scripting::quest_stages::QuestStageState::default());
    world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(
        player,
    ));
    world.insert_resource(byroredux_scripting::Globals::from_records(&index.globals));
    world.insert(player, ActorValues::from_pairs([(REPAIR_AV, 40.0)]));
    byroredux_scripting::obscript_objects::install_object_scripts(&mut world, &index.scripts);
    let bench = place(&mut world, base);
    let id = world.resource_mut::<FormIdPool>().intern(FormIdPair {
        plugin: PluginId::from_filename("Fallout3.esm"),
        local: LocalFormId(0x9000),
    });
    world.insert(bench, FormIdComponent(id));
    assert!(byroredux_scripting::obscript_objects::attach_object_script(
        &mut world, bench, script
    ));
    (world, player, bench)
}

fn learn(world: &World, note: u32) {
    world.resource_mut::<PipBoyNotes>().add(note);
}

fn listed_at(world: &World, bench: EntityId) -> Vec<(u32, i32)> {
    recipes_at(world, bench)
        .iter()
        .map(|recipe| (recipe.form_id, recipe.branch))
        .collect()
}

fn count(world: &World, player: EntityId, item: u32) -> u32 {
    world
        .get::<Inventory>(player)
        .map_or(0, |inventory| inventory.count_of(item))
}

/// The condition on the player's copy of `item`.
fn condition(world: &World, player: EntityId, item: u32) -> Option<f32> {
    let instance = world
        .get::<Inventory>(player)?
        .items
        .iter()
        .find(|stack| stack.base_form_id == item && stack.count > 0)?
        .instance?;
    world.resource::<ItemInstancePool>().get(instance)?.condition
}

/// The mod's override of the master's workbench and the mod's own workbench each make their weapon,
/// once per press, with the master's weapon never made (CRFT-DATA-001, CRFT-DATA-007).
#[test]
fn a_mods_override_and_addition_each_make_their_weapon_once() {
    let dir = tempfile::tempdir().unwrap();
    let (base, modded) = (master(dir.path()), schematic_mod(dir.path()));
    for (bench_base, script, note, made) in [
        (BENCH, SCRIPT, NOTE, MOD_UPGRADE),
        (MOD_BENCH, MOD_SCRIPT, MOD_NOTE, MOD_WEAPON),
    ] {
        let (mut world, player, bench) =
            workbench_session(&[&base, &modded], dir.path(), bench_base, script);
        assert_eq!(world.resource::<CraftingBook>().len(), 2, "no third recipe");
        give(&mut world, player, SCRAP, 2);
        give(&mut world, player, CAPS, 25);
        assert!(listed_at(&world, bench).is_empty(), "locked without {note:08X}");

        learn(&world, note);
        assert_eq!(listed_at(&world, bench), vec![(script, BUTTON)]);

        press(&world, BUTTON);
        byroredux_scripting::obscript_objects::obscript_object_system(&world, 0.016);

        assert_eq!(count(&world, player, SCRAP), 1);
        assert_eq!(count(&world, player, CAPS), 15);
        assert_eq!(count(&world, player, made), 1, "{script:08X}");
        assert_eq!(count(&world, player, WEAPON), 0, "the overridden output");
        assert_eq!(condition(&world, player, made), Some(0.5));
    }
}

/// The learned note and the made weapon's condition are saved with the mod at index 1 and loaded with
/// an unrelated plugin ahead of it: both are the mod's under its new index, and its workbench still
/// makes the weapon (CRFT-SAVE-001, CRFT-SAVE-002).
#[test]
fn a_mods_schematic_and_its_weapon_follow_their_plugin_across_a_load() {
    let dir = tempfile::tempdir().unwrap();
    let (base, modded) = (master(dir.path()), schematic_mod(dir.path()));
    let unrelated = plugin(
        dir.path(),
        FALLOUT_3,
        "Unrelated.esp",
        0,
        &["Fallout3.esm"],
        &[],
    );

    let (mut source, player, _) =
        workbench_session(&[&base, &modded], dir.path(), MOD_BENCH, MOD_SCRIPT);
    learn(&source, MOD_NOTE);
    give(&mut source, player, SCRAP, 2);
    give(&mut source, player, CAPS, 25);
    press(&source, BUTTON);
    assert_eq!(count(&source, player, MOD_WEAPON), 1);
    save(&source);

    let (mut live, player, bench) = workbench_session(
        &[&base, &unrelated, &modded],
        dir.path(),
        moved(MOD_BENCH),
        moved(MOD_SCRIPT),
    );
    assert!(listed_at(&live, bench).is_empty(), "nothing learned yet");
    load_slot_zero(&mut live);

    assert_eq!(live.resource::<PipBoyNotes>().notes(), &[moved(MOD_NOTE)]);
    assert_eq!(listed_at(&live, bench), vec![(moved(MOD_SCRIPT), BUTTON)]);
    assert_eq!(count(&live, player, moved(MOD_WEAPON)), 1);
    assert_eq!(condition(&live, player, moved(MOD_WEAPON)), Some(0.5));
    assert_eq!(
        live.resource::<ObScriptLedger>()
            .weapon_condition(0x14, moved(MOD_WEAPON)),
        50.0
    );
    assert_eq!(count(&live, player, SCRAP), 1);

    live.insert(player, ActorValues::from_pairs([(REPAIR_AV, 40.0)]));
    press(&live, BUTTON);
    assert_eq!(count(&live, player, moved(MOD_WEAPON)), 2);
    assert_eq!(count(&live, player, SCRAP), 0);
}
