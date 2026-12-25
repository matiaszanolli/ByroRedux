//! Saved crafting results across a reload and a changed load order (crafting-support PRD §5.5): the fixture
//! plugins, the engine's own `save` command, and the load's restore and overlay.

use super::*;
use crate::crafting::transaction::{confirm, preview};
use crate::save_io::live_reload_tests::{load_slot_zero, plugin_session, spawn_saved_player};
use byroredux_core::ecs::components::ActorValues;
use byroredux_core::ecs::resources::ItemInstancePool;
use byroredux_scripting::obscript_state::PipBoyNotes;

/// A session over `paths` as a boot leaves it for crafting, saving under `dir`, with an empty-handed player.
pub(super) fn session(paths: &[&Path], dir: &Path) -> (World, EsmIndex, EntityId) {
    let paths: Vec<&str> = paths.iter().map(|path| path.to_str().unwrap()).collect();
    let (mut world, index) = plugin_session(&paths, dir);
    install_crafting_stores(&mut world, &index);
    byroredux_scripting::install_actor_value_names(&mut world, &index);
    world.register::<ActorValues>();
    world.insert_resource(byroredux_scripting::ScriptGame(index.game));
    world.insert_resource(byroredux_scripting::MiscStats::default());
    world.insert_resource(ItemInstancePool::new());
    world.insert_resource(PipBoyNotes::default());
    world.insert_resource(ActiveCrafting::default());
    world.insert_resource(CraftingRequest::default());
    world.insert_resource(CraftingSession::default());
    let player = spawn_saved_player(&mut world);
    world.insert(player, Inventory::new());
    (world, index, player)
}

pub(super) fn save(world: &World) {
    use byroredux_core::console::ConsoleCommand;
    let saved = crate::save_io::SaveCommand.execute(world, "0");
    assert!(!crate::save_io::command_output_is_failure(&saved), "{:?}", saved.lines);
}

/// `(base, count, quality)` of each held row.
fn held_rows(world: &World, player: EntityId) -> Vec<(u32, u32, u8)> {
    let rows = world.get::<Inventory>(player).unwrap().items.clone();
    rows.iter().map(|row| (row.base_form_id, row.count, crate::smithing::stack_quality(world, row))).collect()
}

/// A craft and an improvement are saved with the mod at the first light slot and loaded with another light
/// plugin ahead of it: the made items and the improved copy's quality are there, the mod's own item under its new
/// FormID, and its recipe still finds it (CRFT-SAVE-001, CRFT-SAVE-002). The page and the preview that were open
/// at the load are gone and their ticket spends nothing; the catalog is the new load order's (CRFT-SAVE-003).
#[test]
fn crafted_results_follow_their_plugin_and_an_open_preview_expires_on_load() {
    let dir = tempfile::tempdir().unwrap();
    let base = master_plugin(dir.path());
    let targets = Targets { replaced: (STRIPS_RECIPE, STRIPS, HIDE, RACK_KW), removed: BOOTS_RECIPE, removed_station: None };
    let modded = mod_plugin(dir.path(), "Base.esm", &targets);
    let earlier = plugin(dir.path(), SKYRIM, "Earlier.esp", LIGHT, &["Base.esm"], &[]);
    // Light slots 0 and 1.
    let (own, moved) = (0xFE00_0000, 0xFE00_1000);

    let (mut source, _, player) = session(&[&base, &modded], dir.path());
    source.insert(player, ActorValues::from_pairs([(SMITHING, 45.0)]));
    let rack = place(&mut source, RACK);
    let wheel = place(&mut source, own | OWN_STATION);
    give(&mut source, player, HIDE, 4);
    give(&mut source, player, own | OWN_BLADE, 2);
    craft(&source, own | ADDED, rack).unwrap();
    craft(&source, own | OWN_IMPROVE, wheel).unwrap();
    let saved = held_rows(&source, player);
    assert_eq!(saved, vec![(HIDE, 2, 0), (own | OWN_BLADE, 1, 0), (STRIPS, 1, 0), (own | OWN_BLADE, 1, 2)]);
    save(&source);

    let (mut live, _, player) = session(&[&base, &earlier, &modded], dir.path());
    let rack = place(&mut live, RACK);
    give(&mut live, player, HIDE, 2);
    begin_crafting(&live, Station::at(rack)).unwrap();
    apply_action(&live, byroredux_native_ui::CraftingAction::Preview { recipe: STRIPS_RECIPE, quantity: 1 }).unwrap();
    assert!(snapshot(&live).unwrap().preview.is_some());
    let (_, ticket) = preview(&live, STRIPS_RECIPE, rack).unwrap();

    load_slot_zero(&mut live);

    let loaded: Vec<(u32, u32, u8)> = saved.iter().map(|&(base, count, quality)| (if base == own | OWN_BLADE { moved | OWN_BLADE } else { base }, count, quality)).collect();
    assert_eq!(held_rows(&live, player), loaded);
    assert!(snapshot(&live).is_none(), "no page survives a load");
    assert_eq!(confirm(&live, ticket).unwrap_err(), "the crafting session ended", "nor its ticket");
    assert_eq!(held_rows(&live, player), loaded, "and nothing was spent");

    let wheel = place(&mut live, moved | OWN_STATION);
    live.insert(player, ActorValues::from_pairs([(SMITHING, 45.0)]));
    let listed = recipes_at(&live, wheel);
    assert_eq!(listed.iter().map(|view| view.form_id).collect::<Vec<_>>(), vec![moved | OWN_IMPROVE]);
    craft(&live, moved | OWN_IMPROVE, wheel).unwrap();
    assert!(held_rows(&live, player).iter().filter(|row| row.0 == moved | OWN_BLADE).all(|row| row.2 == 2), "the other copy, from the saved one");
}

/// A New Vegas note and item a mod's recipes made are still the mod's after an unrelated plugin is added ahead
/// of it (CRFT-SAVE-001, CRFT-SAVE-002).
#[test]
fn a_crafted_note_and_item_follow_their_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let base = nv_master(dir.path());
    let modded = nv_mod(dir.path());
    let unrelated = plugin(dir.path(), NEW_VEGAS, "Unrelated.esp", 0, &["FalloutNV.esm"], &[]);
    let moved = |form: u32| form + 0x0100_0000;

    let (mut source, _, player) = session(&[&base, &modded], dir.path());
    let bench = place(&mut source, 0x9201);
    give(&mut source, player, MEAT, 2);
    let station = Station::in_category(bench, CAMP);
    craft(&source, NV_GADGET_RECIPE, station).unwrap();
    craft(&source, NV_NOTE_RECIPE, station).unwrap();
    save(&source);

    let (mut live, _, player) = session(&[&base, &unrelated, &modded], dir.path());
    load_slot_zero(&mut live);
    assert_eq!(live.resource::<PipBoyNotes>().notes(), &[moved(NV_NOTE)]);
    assert_eq!(held_rows(&live, player).into_iter().filter(|row| row.1 > 0).collect::<Vec<_>>(), vec![(moved(NV_GADGET), 1, 0)]);
}
