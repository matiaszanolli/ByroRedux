//! Fallout 4 gear under a mod (crafting-support PRD §7.2 "FO4 components and gear" with "Mod wins and saved
//! identity", Phase 3's exit): plugin files with original `OMOD`, `COBJ`, `CMPO` and item records, read through the
//! load order's own parse and merge. The mod replaces a modification recipe's cost and its modification's loose
//! item, deletes another recipe and adds a modification of its own; the installed modification is saved by its
//! plugin and still resolves when an unrelated plugin is added ahead of the mod.

use super::saved::{save, session};
use super::*;
use crate::crafting::transaction::{plan_for_copy, preview};
use crate::save_io::live_reload_tests::load_slot_zero;
use byroredux_core::ecs::resources::ItemInstancePool;

/// `HEDR` 1.0: what makes a fixture plugin a Fallout 4 one.
const FALLOUT4: f32 = 1.0;

// The master: keywords (named only by their FormID), benches, a pistol and a chest piece, the steel component and
// its scrap item, two loose receiver items, two modifications and their recipes.
const BENCH_KW: u32 = 0x700;
const AP_RECEIVER: u32 = 0x710;
const AP_LINING: u32 = 0x711;
const MA_PISTOL: u32 = 0x712;
const WEAPONS_BENCH: u32 = 0x800;
const ARMOR_BENCH: u32 = 0x801;
const MOD_RECEIVER: u32 = 0x900;
const MOD_LINING: u32 = 0x901;
const RECEIVER_RECIPE: u32 = 0x910;
const LINING_RECIPE: u32 = 0x911;
const PISTOL: u32 = 0xA00;
const CHEST: u32 = 0xA01;
const LOOSE_A: u32 = 0xB00;
const LOOSE_B: u32 = 0xB01;
const STEEL: u32 = 0xD00;
const STEEL_SCRAP: u32 = 0xD01;

/// The mod's own records, in its light space.
const OWN_MOD: u32 = 0x800;
const OWN_RECIPE: u32 = 0x801;

/// An `OMOD` for `class` at `attach_point`, fitting items that carry `target`, held loose as `loose` when it is not 0.
fn omod(form: u32, edid: &str, class: &[u8; 4], attach_point: u32, target: &[u32], loose: u32) -> Vec<u8> {
    // Include count, property count, two flag bytes, the form type, max rank, step, the attach point, then the
    // parent slot count and the item count, all empty.
    let mut data = Vec::new();
    data.extend(words(&[0, 0]));
    data.extend([0, 0]);
    data.extend(class);
    data.extend([0, 0]);
    data.extend(words(&[attach_point, 0, 0]));
    let mut subs: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"EDID", cstr(edid)), (b"DATA", data), (b"MNAM", words(target))];
    if loose != 0 {
        subs.push((b"LNAM", words(&[loose])));
    }
    build_record(b"OMOD", form, &subs)
}

/// A Fallout 4 modification recipe: no bench (the selected item reaches it), `steel` steel components.
fn mod_recipe(form: u32, edid: &str, output: u32, steel: u32) -> Vec<u8> {
    let rows = words(&[STEEL, steel]);
    build_record(b"COBJ", form, &[(b"EDID", cstr(edid)), (b"CNAM", words(&[output])), (b"FVPA", rows), (b"INTV", vec![1, 0, 0, 0])])
}

/// A weapon or armor with its attach points, as `class`.
fn gear(class: &[u8; 4], form: u32, edid: &str, slots: &[u32], keywords: &[u32]) -> Vec<u8> {
    let mut subs: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"EDID", cstr(edid)), (b"APPR", words(slots))];
    if !keywords.is_empty() {
        subs.extend([(b"KSIZ", words(&[keywords.len() as u32])), (b"KWDA", words(keywords))]);
    }
    build_record(class, form, &subs)
}

fn master(dir: &Path) -> PathBuf {
    plugin(
        dir,
        FALLOUT4,
        "Base.esm",
        0,
        &[],
        &[
            (b"CMPO", vec![build_record(b"CMPO", STEEL, &[(b"EDID", cstr("c_Steel")), (b"MNAM", words(&[STEEL_SCRAP]))])]),
            (b"MISC", vec![misc(STEEL_SCRAP, "c_Steel_scrap"), misc(LOOSE_A, "mod_Receiver_A"), misc(LOOSE_B, "mod_Receiver_B")]),
            (
                b"FURN",
                vec![furn(WEAPONS_BENCH, "WeaponsBench", BENCH_KW, WorkbenchData::SMITHING_WEAPON, -1), furn(ARMOR_BENCH, "ArmorBench", BENCH_KW, WorkbenchData::SMITHING_ARMOR, -1)],
            ),
            (b"WEAP", vec![gear(b"WEAP", PISTOL, "Pistol", &[AP_RECEIVER], &[MA_PISTOL])]),
            (b"ARMO", vec![gear(b"ARMO", CHEST, "Chest", &[AP_LINING], &[])]),
            (
                b"OMOD",
                vec![
                    omod(MOD_RECEIVER, "mod_Receiver", b"WEAP", AP_RECEIVER, &[MA_PISTOL], LOOSE_A),
                    omod(MOD_LINING, "mod_Lining", b"ARMO", AP_LINING, &[], 0),
                ],
            ),
            (b"COBJ", vec![mod_recipe(RECEIVER_RECIPE, "co_mod_Receiver", MOD_RECEIVER, 2), mod_recipe(LINING_RECIPE, "co_mod_Lining", MOD_LINING, 2)]),
        ],
    )
}

/// A light plugin over `Base.esm`: the receiver recipe now costs five steel and its modification is held as the
/// other loose item, the lining recipe is deleted, and a modification of its own fits the same slot for one steel.
fn modded(dir: &Path) -> PathBuf {
    let own = |object: u32| 0x0100_0000 | object;
    let mut recipes = vec![mod_recipe(RECEIVER_RECIPE, "co_mod_Receiver", MOD_RECEIVER, 5), deleted(b"COBJ", LINING_RECIPE), mod_recipe(own(OWN_RECIPE), "co_mod_Own", own(OWN_MOD), 1)];
    recipes.sort_by_key(|record| record[12..16].to_vec());
    let mut mods = vec![omod(MOD_RECEIVER, "mod_Receiver", b"WEAP", AP_RECEIVER, &[MA_PISTOL], LOOSE_B), omod(own(OWN_MOD), "mod_Own", b"WEAP", AP_RECEIVER, &[MA_PISTOL], 0)];
    mods.sort_by_key(|record| record[12..16].to_vec());
    plugin(dir, FALLOUT4, "ByroGearFixture.esp", LIGHT, &["Base.esm"], &[(b"OMOD", mods), (b"COBJ", recipes)])
}

fn listed(world: &World, station: Station) -> Vec<u32> {
    recipes_in(world, station).iter().map(|view| view.form_id).collect()
}

/// The installed modifications of the copy in the player's one pistol row.
fn pistol_mods(world: &World, player: EntityId) -> Vec<u32> {
    let stack = *world.get::<Inventory>(player).unwrap().items.iter().find(|row| row.base_form_id == PISTOL).unwrap();
    stack.instance.map_or_else(Vec::new, |id| world.resource::<ItemInstancePool>().get(id).unwrap().mods.clone())
}

/// The mod's recipe cost, replaced loose item, deleted recipe and added modification win over the master's, for the
/// weapon and the armor bench (CRFT-DATA-001, CRFT-TXN-005, CRFT-TXN-006).
#[test]
fn a_mods_override_decides_the_cost_the_loose_return_and_what_is_offered() {
    let dir = tempfile::tempdir().unwrap();
    let paths = [master(dir.path()), modded(dir.path())];
    let paths: Vec<&str> = paths.iter().map(|path| path.to_str().unwrap()).collect();
    let (index, _) = parse_record_indexes_in_load_order(&paths).unwrap();
    assert_eq!(index.game, byroredux_plugin::esm::reader::GameKind::Fallout4);
    let own = 0xFE00_0000;

    let (mut world, player) = crafting_world(&index);
    world.insert_resource(ItemInstancePool::new());
    let weapons = Station::at(place(&mut world, WEAPONS_BENCH));
    let armor = Station::at(place(&mut world, ARMOR_BENCH));
    give(&mut world, player, PISTOL, 1);
    give(&mut world, player, CHEST, 1);
    give(&mut world, player, STEEL_SCRAP, 20);

    assert_eq!(listed(&world, weapons), vec![RECEIVER_RECIPE, own | OWN_RECIPE]);
    assert!(listed(&world, armor).is_empty(), "the mod deleted the only lining recipe");

    let (plan, _) = preview(&world, RECEIVER_RECIPE, weapons).unwrap();
    assert_eq!(plan.spend, vec![(STEEL_SCRAP, 5)], "the mod's cost, not the master's two");
    crate::crafting::craft_for_copy(&world, RECEIVER_RECIPE, weapons, None).unwrap();
    assert_eq!(pistol_mods(&world, player), vec![MOD_RECEIVER]);
    assert_eq!(world.get::<Inventory>(player).unwrap().count_of(STEEL_SCRAP), 15);

    // The mod's modification takes the same slot: a swap returns the loose item the mod's override names.
    assert_eq!(plan_for_copy(&world, own | OWN_RECIPE, weapons, None).unwrap().outputs, vec![(LOOSE_B, 1)]);
    crate::crafting::craft_for_copy(&world, own | OWN_RECIPE, weapons, None).unwrap();
    assert_eq!(pistol_mods(&world, player), vec![own | OWN_MOD]);
    let held = world.get::<Inventory>(player).unwrap();
    assert_eq!((held.count_of(LOOSE_B), held.count_of(LOOSE_A), held.count_of(STEEL_SCRAP)), (1, 0, 14));
}

/// A modification a mod added is saved with the copy and found again when an unrelated plugin is loaded ahead of
/// the mod and the mod's light slot moves (CRFT-SAVE-001, CRFT-SAVE-002); the other copy is unchanged.
#[test]
fn an_installed_modification_follows_its_plugin_when_the_load_order_shifts() {
    let dir = tempfile::tempdir().unwrap();
    let (base, modded) = (master(dir.path()), modded(dir.path()));
    let earlier = plugin(dir.path(), FALLOUT4, "Earlier.esp", LIGHT, &["Base.esm"], &[]);
    let (own, moved) = (0xFE00_0000, 0xFE00_1000);

    let (mut source, _, player) = session(&[&base, &modded], dir.path());
    let weapons = Station::at(place(&mut source, WEAPONS_BENCH));
    give(&mut source, player, PISTOL, 1);
    give(&mut source, player, STEEL_SCRAP, 20);
    crate::crafting::craft_for_copy(&source, own | OWN_RECIPE, weapons, None).unwrap();
    assert_eq!(pistol_mods(&source, player), vec![own | OWN_MOD]);
    save(&source);

    let (mut live, _, player) = session(&[&base, &earlier, &modded], dir.path());
    load_slot_zero(&mut live);
    assert_eq!(pistol_mods(&live, player), vec![moved | OWN_MOD], "the same modification, at its new FormID");
    assert_eq!(live.get::<Inventory>(player).unwrap().count_of(STEEL_SCRAP), 19);
    // The recipe it came from is still offered for a second pistol, and the installed one is not.
    let weapons = Station::at(place(&mut live, WEAPONS_BENCH));
    give(&mut live, player, PISTOL, 1);
    let plan = plan_for_copy(&live, moved | OWN_RECIPE, weapons, None).unwrap();
    assert_eq!(plan.modify.map(|copy| copy.replaces), Some(None), "the new copy is plain, so its install replaces nothing");
}
