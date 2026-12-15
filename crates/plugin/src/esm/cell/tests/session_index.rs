//! MRS-IDX-006 — after a load order is parsed, the index holds no unloaded cell's references but the ones that stay
//! resident, and what the walks over every cell read is the same from the released index (MRS-IDX-009).

use super::super::*;
use super::locator::{fixture_children, parse, plugin_with_cell, plugin_with_cell_groups, refr};
use crate::esm::records::{EsmIndex, NpcRecord, PkinRecord};
use std::sync::Arc;

/// An interior with one persistent reference, and in its temporary group an actor that links to the prop after the
/// load door, the door, and that prop with the door as its enable parent.
fn session_plugin() -> Vec<u8> {
    let link = [0u32.to_le_bytes(), 0x102u32.to_le_bytes()].concat();
    let enable_parent = [0x103u32.to_le_bytes(), 0u32.to_le_bytes()].concat();
    let ref_type = 0x8000u32.to_le_bytes();
    let [_, _, door]: [Vec<u8>; 3] = fixture_children().try_into().expect("three placements");
    plugin_with_cell_groups(
        0x100,
        "Room",
        &[refr(0x104, 0, 0x503, [7.0, 8.0, 9.0], &[])],
        &[
            refr(0x101, 0, 0x500, [10.0, 20.0, 30.0], &[(b"XLKR", &link), (b"XLRT", &ref_type)]),
            door,
            refr(0x102, 0, 0x501, [1.0, 2.0, 3.0], &[(b"XESP", &enable_parent)]),
        ],
    )
}

fn session_index(bytes: &[u8]) -> EsmIndex {
    let mut index = parse(bytes, 0, PluginSource::Memory(Arc::from(bytes)));
    index.npcs.insert(0x500, NpcRecord { form_id: 0x500, ..Default::default() });
    index
}

#[test]
fn session_index_holds_no_unloaded_cells_references() {
    let bytes = session_plugin();
    let whole = session_index(&bytes);
    let mut index = session_index(&bytes);

    assert_eq!(index.release_unloaded_references(), 2);
    let cell = &index.cells.cells["room"];
    let held: Vec<u32> = cell.references.iter().map(|placed| placed.form_id).collect();
    assert_eq!(held, [0x104, 0x103], "the persistent reference and the load door stay");
    assert_eq!(cell.reference_count(), 4);
    // The cell reads back what the walk read, in its order.
    assert_eq!(
        format!("{:?}", index.cells.references_of(cell)),
        format!("{:?}", std::borrow::Cow::Borrowed(whole.cells.cells["room"].references.as_slice()))
    );
    assert_eq!(index.release_unloaded_references(), 0, "nothing is left to let go");

    // MRS-G-007 — the report splits what is held by what keeps it. The load door here is placed outside the
    // persistent group, which no vanilla master does, so it is counted among the others.
    assert_eq!(whole.heap_bytes_by_owner().other_refs, 3, "nothing released: the actor, the door and the prop");
    let held = index.heap_bytes_by_owner();
    assert_eq!((held.other_refs, held.placed_refs_prefab), (1, 0));
    assert!(held.placed_refs_persistent > 0 && held.placed_refs_other > 0);
    assert_eq!(held.placed_refs_released, 2 * std::mem::size_of::<ReleasedRef>());
}

/// MRS-IDX-009 — the walks over every cell read the placement facts, which a release leaves as they were.
#[test]
fn a_released_index_gives_the_walks_the_same_facts() {
    let bytes = session_plugin();
    let whole = session_index(&bytes);
    let mut index = session_index(&bytes);
    index.release_unloaded_references();

    // Read before the release, and read again from the released cells.
    let before = index.placement_facts();
    let again = PlacementFacts::collect(&index.cells, |base| index.npcs.contains_key(&base), |_| false);
    for facts in [before, &again] {
        let whole = whole.placement_facts();
        assert_eq!(format!("{:?}", facts.links), format!("{:?}", whole.links));
        assert_eq!(format!("{:?}", facts.enable), format!("{:?}", whole.enable));
        assert_eq!(facts.location_ref_types, whole.location_ref_types);
        assert_eq!(facts.link_poses, whole.link_poses);
        assert_eq!(facts.actors, [(0x101, 0x500)]);
        assert_eq!((facts.links.len(), facts.enable.len(), facts.location_ref_types.len()), (1, 1, 1));
        assert_eq!(facts.link_poses[&0x102].position, [1.0, 2.0, 3.0], "a released link target keeps its pose");
    }
}

/// A pack-in's template cell is a prefab the loader instances anywhere, and a worldspace's persistent cell stays
/// loaded: neither lets its references go. An exterior cell does.
#[test]
fn a_release_spares_pack_in_templates_and_persistent_cells() {
    let bytes = plugin_with_cell(0x100, "Prefab", &fixture_children());
    let parsed = || parse(&bytes, 0, PluginSource::Memory(Arc::from(bytes.as_slice())));
    let cell = || parsed().cells.cells.remove("prefab").expect("the fixture's cell");
    let mut index = parsed();
    index.cells.packins.insert(
        0x900,
        PkinRecord {
            form_id: 0x900,
            editor_id: String::new(),
            full_name: String::new(),
            contents: vec![0x100],
            version: 0,
            flags: 0,
            filter: String::new(),
        },
    );
    index.cells.worldspace_persistent_cells.insert("wastes".into(), cell());
    index.cells.exterior_cells.entry("wastes".into()).or_default().insert((0, 0), cell());

    assert_eq!(index.release_unloaded_references(), 2, "only the exterior cell's two that are not the door");
    assert_eq!(index.cells.cells["prefab"].references.len(), 3);
    assert_eq!(index.cells.worldspace_persistent_cells["wastes"].references.len(), 3);
    assert_eq!(index.cells.exterior_cells["wastes"][&(0, 0)].references.len(), 1);
    let held = index.heap_bytes_by_owner();
    assert!(held.placed_refs_prefab > 0, "the template's references count as the pack-in's");
    assert_eq!(held.other_refs, 1, "the exterior cell's door alone");
}
