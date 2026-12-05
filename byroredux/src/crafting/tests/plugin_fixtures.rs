//! Mod-wins fixtures (crafting-support PRD §7.2 "Mod wins and saved identity"): plugin files with original
//! rows, read through the load order's own parse and merge. The same writer emits the live gate's mod over
//! `Skyrim.esm` (`docs/smoke-tests/crafting-mods.sh`), so the two cannot drift apart.

use super::*;
use crate::cell_loader::load_order::{build_record, build_tes4_with_masters, parse_record_indexes_in_load_order, wrap_group};
use std::path::{Path, PathBuf};

/// TES4 record flag: a light plugin.
const LIGHT: u32 = 0x200;
/// Record header flag: deleted.
const DELETED: u32 = 0x20;

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn cstr(text: &str) -> Vec<u8> {
    [text.as_bytes(), b"\0"].concat()
}

/// A Skyrim `COBJ`: `output` × `count` from `ingredients`, at benches carrying `keyword`.
fn cobj(form: u32, edid: &str, (output, count): (u32, u16), keyword: u32, ingredients: &[(u32, u32)]) -> Vec<u8> {
    let mut subs: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"EDID", cstr(edid))];
    subs.extend(ingredients.iter().map(|&(item, need)| (b"CNTO", words(&[item, need]))));
    subs.extend([(b"CNAM", words(&[output])), (b"BNAM", words(&[keyword])), (b"NAM1", count.to_le_bytes().to_vec())]);
    build_record(b"COBJ", form, &subs)
}

/// A Skyrim `FURN` carrying `keyword`, with the `WBDT` that makes it a bench.
fn furn(form: u32, edid: &str, keyword: u32, bench_type: u8, uses_skill: i8) -> Vec<u8> {
    build_record(
        b"FURN",
        form,
        &[(b"EDID", cstr(edid)), (b"KSIZ", words(&[1])), (b"KWDA", words(&[keyword])), (b"WBDT", vec![bench_type, uses_skill as u8])],
    )
}

/// The record `form` of type `typ`, deleted.
fn deleted(typ: &[u8; 4], form: u32) -> Vec<u8> {
    let mut record = build_record(typ, form, &[]);
    record[8..12].copy_from_slice(&DELETED.to_le_bytes());
    record
}

/// Write `name` under `dir`: its header, then one top group per record type.
fn plugin(dir: &Path, name: &str, flags: u32, masters: &[&str], groups: &[(&[u8; 4], Vec<Vec<u8>>)]) -> PathBuf {
    let mut bytes = build_tes4_with_masters(flags, masters);
    for (typ, records) in groups {
        bytes.extend(wrap_group(typ, &records.concat()));
    }
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// What the mod changes in its master.
struct Targets {
    /// A recipe the mod replaces whole, with the output it keeps, the ingredient it now takes two of and the bench.
    replaced: (u32, u32, u32, u32),
    /// A recipe the mod deletes.
    removed: u32,
    /// A station base the mod deletes, if any.
    removed_station: Option<u32>,
}

/// The mod's own records, in its light space (`FE000xxx` when it is the only light plugin).
const ADDED: u32 = 0x800;
const OWN_STATION: u32 = 0x801;
const OWN_KEYWORD: u32 = 0x802;
const OWN_IMPROVE: u32 = 0x803;
const OWN_BLADE: u32 = 0x804;

/// A light plugin over `master`: the replaced recipe now makes 7 from 2, one recipe is deleted, a second recipe
/// makes what the replaced one makes, and a station of its own improves its own blade.
fn mod_plugin(dir: &Path, master: &str, targets: &Targets) -> PathBuf {
    // One master: the plugin's own records are written with master index 1.
    let own = |object: u32| 0x0100_0000 | object;
    let (replaced, output, ingredient, keyword) = targets.replaced;
    let mut recipes = vec![
        cobj(replaced, "ModReplaced", (output, 7), keyword, &[(ingredient, 2)]),
        deleted(b"COBJ", targets.removed),
        cobj(own(ADDED), "ModAdded", (output, 1), keyword, &[(ingredient, 1)]),
        cobj(own(OWN_IMPROVE), "ModImprove", (own(OWN_BLADE), 1), own(OWN_KEYWORD), &[(ingredient, 1)]),
    ];
    recipes.sort_by_key(|record| record[12..16].to_vec());
    let mut furniture = vec![furn(own(OWN_STATION), "ModStation", own(OWN_KEYWORD), WorkbenchData::SMITHING_WEAPON, 10)];
    furniture.extend(targets.removed_station.map(|station| deleted(b"FURN", station)));
    plugin(dir, "ByroCraftingFixture.esp", LIGHT, &[master], &[(b"FURN", furniture), (b"COBJ", recipes)])
}

// The synthetic master.
const RACK: u32 = 0x800;
const RACK_KW: u32 = 0x700;
const OLD_BENCH: u32 = 0x801;
const OLD_KW: u32 = 0x701;
const STRIPS_RECIPE: u32 = 0x900;
const BOOTS_RECIPE: u32 = 0x901;
const OLD_RECIPE: u32 = 0x902;
const STRIPS: u32 = 0xA00;
const BOOTS: u32 = 0xA01;
const HIDE: u32 = 0xB00;

fn master_plugin(dir: &Path) -> PathBuf {
    plugin(
        dir,
        "Base.esm",
        0,
        &[],
        &[
            (b"FURN", vec![furn(RACK, "Rack", RACK_KW, WorkbenchData::CREATE_OBJECT, -1), furn(OLD_BENCH, "OldBench", OLD_KW, WorkbenchData::CREATE_OBJECT, -1)]),
            (
                b"COBJ",
                vec![
                    cobj(STRIPS_RECIPE, "Strips", (STRIPS, 4), RACK_KW, &[(HIDE, 1)]),
                    cobj(BOOTS_RECIPE, "Boots", (BOOTS, 1), RACK_KW, &[(HIDE, 1)]),
                    cobj(OLD_RECIPE, "Old", (BOOTS, 1), OLD_KW, &[(HIDE, 1)]),
                ],
            ),
        ],
    )
}

/// A full plugin that adds a recipe at a bench nobody places.
fn unrelated_plugin(dir: &Path) -> PathBuf {
    plugin(dir, "Unrelated.esp", 0, &["Base.esm"], &[(b"COBJ", vec![cobj(0x0100_0900, "Elsewhere", (BOOTS, 1), 0x7FF, &[(HIDE, 1)])])])
}

struct Order {
    _dir: tempfile::TempDir,
    index: EsmIndex,
    order: crate::cell_loader::load_order::LoadOrder,
    /// The mod's light slot, as a FormID prefix.
    own: u32,
}

/// Base, then the mod and the unrelated plugin in the order asked.
fn load(mod_first: bool) -> Order {
    let dir = tempfile::tempdir().unwrap();
    let base = master_plugin(dir.path());
    let targets = Targets { replaced: (STRIPS_RECIPE, STRIPS, HIDE, RACK_KW), removed: BOOTS_RECIPE, removed_station: Some(OLD_BENCH) };
    let modded = mod_plugin(dir.path(), "Base.esm", &targets);
    let unrelated = unrelated_plugin(dir.path());
    let mut paths = [base, modded, unrelated];
    if !mod_first {
        paths.swap(1, 2);
    }
    let paths: Vec<&str> = paths.iter().map(|path| path.to_str().unwrap()).collect();
    let (index, order) = parse_record_indexes_in_load_order(&paths).unwrap();
    Order { _dir: dir, index, order, own: 0xFE00_0000 }
}

/// The rack's list as `(recipe, output count, needed of each ingredient)`.
fn listed(world: &World, bench: EntityId) -> Vec<(u32, u32, Vec<u32>)> {
    recipes_at(world, bench)
        .into_iter()
        .map(|recipe| (recipe.form_id, recipe.output_count, recipe.ingredients.iter().map(|(_, need, _)| *need).collect()))
        .collect()
}

/// A whole override wins, a deleted winner leaves the station, an added recipe with an equal output stays a
/// distinct operation, and a reload of the same files in another order of unrelated plugins lists the same
/// identities (CRFT-DATA-001, CRFT-DATA-006).
#[test]
fn the_winning_plugin_decides_what_a_station_offers() {
    for mod_first in [true, false] {
        let order = load(mod_first);
        let (mut world, player) = crafting_world(&order.index);
        let rack = place(&mut world, RACK);
        give(&mut world, player, HIDE, 3);
        assert_eq!(
            listed(&world, rack),
            vec![(STRIPS_RECIPE, 7, vec![2]), (order.own | ADDED, 1, vec![1])],
            "mod first: {mod_first}"
        );
        craft(&world, STRIPS_RECIPE, rack).unwrap();
        craft(&world, order.own | ADDED, rack).unwrap();
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(STRIPS), 8, "7 from the override, 1 from the addition");
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(HIDE), 0);
    }
}

/// A deleted station base is no bench, and a station the mod authors works from its own keyword and workbench
/// data with nothing registered in the engine (CRFT-DATA-006, CRFT-DATA-009, CRFT-GATE-001).
#[test]
fn a_mod_station_works_and_a_deleted_one_is_gone() {
    let order = load(true);
    let (mut world, player) = crafting_world(&order.index);
    let old = place(&mut world, OLD_BENCH);
    assert!(!world.resource::<CraftingBook>().is_bench_base(OLD_BENCH));
    assert!(recipes_at(&world, old).is_empty(), "the deleted station offers nothing");

    let station = place(&mut world, order.own | OWN_STATION);
    assert!(world.resource::<CraftingBook>().is_bench_base(order.own | OWN_STATION));
    assert!(recipes_at(&world, station).is_empty(), "an improving station lists only held items");
    give(&mut world, player, order.own | OWN_BLADE, 1);
    let recipes: Vec<u32> = recipes_at(&world, station).iter().map(|recipe| recipe.form_id).collect();
    assert_eq!(recipes, vec![order.own | OWN_IMPROVE]);
    assert!(world.resource::<CraftingBook>().workbench(&world, Station::at(station)).improves);
}

/// Preflight names each recipe's winning plugin, and a deleted recipe is no recipe (CRFT-DATA-003).
#[test]
fn preflight_attributes_each_recipe_to_the_winning_plugin() {
    use crate::crafting::report::recipe_entries;
    let order = load(true);
    let entries = recipe_entries(&order.index, |form| crate::commands::plugins::winning_plugin(&order.order, form));
    let winners: Vec<(u32, String)> = entries.iter().map(|entry| (entry.form_id, entry.plugin.to_ascii_lowercase())).collect();
    let at = |form: u32| winners.iter().find(|row| row.0 == form).map(|row| row.1.as_str());
    assert_eq!(at(STRIPS_RECIPE), Some("byrocraftingfixture.esp"), "{winners:?}");
    assert_eq!(at(order.own | ADDED), Some("byrocraftingfixture.esp"));
    assert_eq!(at(OLD_RECIPE), Some("base.esm"));
    assert_eq!(at(BOOTS_RECIPE), None, "deleted");
}

/// Writes the live gate's mod over the installed `Skyrim.esm` into `BYRO_CRAFT_FIXTURE_DIR`: leather strips
/// (000F7F43) now take 2 leather and yield 7, the wolf hide recipe (00078B54) is deleted, and a second recipe makes
/// strips (`docs/smoke-tests/crafting-mods.sh`).
#[test]
#[ignore = "writes the live gate's fixture plugin; set BYRO_CRAFT_FIXTURE_DIR"]
fn write_the_live_gate_mod() {
    let dir = std::env::var("BYRO_CRAFT_FIXTURE_DIR").expect("BYRO_CRAFT_FIXTURE_DIR");
    let targets = Targets {
        replaced: (0x000F_7F43, 0x0008_00E4, 0x000D_B5D2, 0x0007_866A),
        removed: 0x0007_8B54,
        removed_station: None,
    };
    let path = mod_plugin(Path::new(&dir), "Skyrim.esm", &targets);
    println!("{}", path.display());
}
