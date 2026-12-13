//! The locator (MRS-IDX-006, -007): a placement whose cell released its references is decoded again from its plugin.
//!
//! Each test builds a small plugin, parses it with its bytes as the backing, and compares what the locator decodes with
//! what the walk read.

use super::super::*;
use crate::esm::reader::{EsmReader, GameKind, FLAG_DELETED, FLAG_INITIALLY_DISABLED};
use crate::esm::records::{parse_esm_with_options, EsmIndex, ParseOptions, PluginBacking};
use std::sync::Arc;

fn record(tag: &[u8; 4], id: u32, flags: u32, subs: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let size: usize = subs.iter().map(|(_, bytes)| 6 + bytes.len()).sum();
    let mut out = tag.to_vec();
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    for (tag, bytes) in subs {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

fn group(kind: u32, label: [u8; 4], records: &[Vec<u8>]) -> Vec<u8> {
    let size = 24 + records.iter().map(Vec::len).sum::<usize>();
    let mut out = b"GRUP".to_vec();
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&label);
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    records.iter().for_each(|r| out.extend_from_slice(r));
    out
}

/// A REFR of `base` placed at `position`, with the optional sub-records a test asks for.
pub(super) fn refr(id: u32, flags: u32, base: u32, position: [f32; 3], extras: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut data = [0u8; 24];
    for (axis, value) in position.iter().enumerate() {
        data[axis * 4..axis * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    let name = base.to_le_bytes();
    let mut subs: Vec<(&[u8; 4], &[u8])> = vec![(b"NAME", &name), (b"DATA", &data)];
    subs.extend_from_slice(extras);
    record(b"REFR", id, flags, &subs)
}

/// A plugin holding one interior cell `cell_id` named `name`, with `children` placed under its temporary group.
pub(super) fn plugin_with_cell(cell_id: u32, name: &str, children: &[Vec<u8>]) -> Vec<u8> {
    plugin_with_cell_groups(cell_id, name, &[], children)
}

/// [`plugin_with_cell`] with `persistent` references under the cell's persistent group as well.
pub(super) fn plugin_with_cell_groups(cell_id: u32, name: &str, persistent: &[Vec<u8>], temporary: &[Vec<u8>]) -> Vec<u8> {
    let edid = [name.as_bytes(), &[0]].concat();
    let cell = record(b"CELL", cell_id, 0, &[(b"EDID", &edid), (b"DATA", &[1])]);
    let label = cell_id.to_le_bytes();
    let kids = group(6, label, &[group(8, label, persistent), group(9, label, temporary)]);
    let hedr = [1.0f32.to_le_bytes(), [0; 4], [0; 4]].concat();
    let mut bytes = record(b"TES4", 0, 0, &[(b"HEDR", &hedr)]);
    bytes.extend(group(0, *b"CELL", &[group(2, [0; 4], &[group(3, [0; 4], &[cell, kids])])]));
    bytes
}

pub(super) fn parse(bytes: &[u8], plugin: u16, source: PluginSource) -> EsmIndex {
    let options = ParseOptions {
        game: Some(GameKind::Fallout4),
        backing: Some(PluginBacking { index: plugin, source }),
        ..Default::default()
    };
    parse_esm_with_options(bytes, None, options).expect("the fixture parses")
}

/// The placements the tests use: a plain one, one with a flag and an item count, one with a teleport.
pub(super) fn fixture_children() -> Vec<Vec<u8>> {
    let mut teleport = Vec::new();
    teleport.extend_from_slice(&0x7000u32.to_le_bytes());
    teleport.extend_from_slice(&[0u8; 24]);
    teleport.extend_from_slice(&0u32.to_le_bytes());
    vec![
        refr(0x101, 0, 0x500, [10.0, 20.0, 30.0], &[]),
        refr(0x102, FLAG_INITIALLY_DISABLED, 0x501, [1.0, 2.0, 3.0], &[(b"XCNT", &7u32.to_le_bytes()), (b"XSCL", &1.5f32.to_le_bytes())]),
        refr(0x103, 0, 0x502, [0.0, 0.0, 5.0], &[(b"XTEL", &teleport)]),
    ]
}

/// What the walk read and what the locator decodes must be the same placement, field by field.
#[test]
fn a_reference_decoded_again_equals_the_one_the_walk_read() {
    let bytes = plugin_with_cell(0x100, "Room", &fixture_children());
    let index = parse(&bytes, 4, PluginSource::Memory(Arc::from(bytes.as_slice())));
    let cell = &index.cells.cells["room"];
    assert_eq!(cell.references.len(), 3);
    let decoder = index.cells.plugin_sources[4].as_ref().expect("the plugin has a decoder");
    for held in &cell.references {
        assert!(held.source.is_backed(), "{:08X} carries its source", held.form_id);
        assert_eq!(held.source.plugin, 4);
        let again = decoder.decode(held.source, held.group_type).expect("decodes").expect("places something");
        assert_eq!(format!("{held:?}"), format!("{again:?}"), "reference {:08X}", held.form_id);
    }
}

/// MRS-IDX-007 — a reference its cell let go resolves through the locator, to the same placement and the same cell.
/// The load door stays held.
#[test]
fn unloaded_cell_reference_resolves_through_the_locator() {
    let bytes = plugin_with_cell(0x100, "Room", &fixture_children());
    let mut index = parse(&bytes, 0, PluginSource::Memory(Arc::from(bytes.as_slice()))).cells;
    let before: Vec<String> = [0x101, 0x102, 0x103]
        .iter()
        .map(|id| format!("{:?}", index.locate_refr(*id).expect("held").1))
        .collect();

    let released = index.release_cell_references(CellRef::Interior { editor_id: "Room" });
    assert_eq!(released, 2, "the load door stays");
    let cell = &index.cells["room"];
    let held: Vec<u32> = cell.references.iter().map(|placed| placed.form_id).collect();
    assert_eq!((held, cell.released.len()), (vec![0x103], 2));

    for (id, expected) in [0x101, 0x102, 0x103].iter().zip(&before) {
        let (cell, placed) = index.locate_refr(*id).expect("the locator resolves an unloaded reference");
        assert_eq!(cell, CellRef::Interior { editor_id: "Room" });
        assert_eq!(matches!(placed, std::borrow::Cow::Borrowed(_)), *id == 0x103, "only the door is still held");
        assert_eq!(&format!("{placed:?}"), expected, "reference {id:X} reads as it did when held");
    }
    // The three kinds of lookup the PRD names all go through `locate_refr`: the cell of a reference, a door's
    // destination and the placement itself.
    assert_eq!(index.cell_for_refr_form_id(0x103), Some(CellRef::Interior { editor_id: "Room" }));
    let door = index.locate_refr(0x103).unwrap().1;
    let teleport = door.teleport.as_ref().expect("the door's destination survives the round trip");
    assert_eq!(teleport.destination, 0x7000);
    assert!(index.locate_refr(0x9999).is_none(), "a miss stays a miss");
}

/// A plugin nothing can read again keeps its references: dropping them would lose them.
#[test]
fn a_cell_no_decoder_backs_keeps_its_references() {
    let bytes = plugin_with_cell(0x100, "Room", &fixture_children());
    let options = ParseOptions { game: Some(GameKind::Fallout4), ..Default::default() };
    let mut index = parse_esm_with_options(&bytes, None, options).expect("parses").cells;
    assert!(index.cells["room"].references.iter().all(|placed| !placed.source.is_backed()));
    assert_eq!(index.release_cell_references(CellRef::Interior { editor_id: "Room" }), 0);
    assert_eq!(index.cells["room"].references.len(), 3);
    assert!(index.cells["room"].released.is_empty());
}

/// A plugin read from its file decodes what a plugin read from memory does.
#[test]
fn a_plugin_file_decodes_like_the_plugin_in_memory() {
    let bytes = plugin_with_cell(0x100, "Room", &fixture_children());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Fixture.esm");
    std::fs::write(&path, &bytes).unwrap();

    let from_file = parse(&bytes, 0, PluginSource::File(Arc::new(path))).cells;
    let from_memory = parse(&bytes, 0, PluginSource::Memory(Arc::from(bytes.as_slice()))).cells;
    for held in &from_memory.cells["room"].references {
        let by_file = from_file.plugin_sources[0].as_ref().unwrap().decode(held.source, held.group_type).unwrap().unwrap();
        assert_eq!(format!("{held:?}"), format!("{by_file:?}"));
    }
}

/// An offset that names no record, or a deletion tombstone, is an error or nothing, never a wrong placement.
#[test]
fn a_bad_offset_or_a_tombstone_decodes_to_nothing() {
    let mut children = fixture_children();
    children.push(refr(0x104, FLAG_DELETED, 0x503, [0.0; 3], &[]));
    let bytes = plugin_with_cell(0x100, "Room", &children);
    let index = parse(&bytes, 0, PluginSource::Memory(Arc::from(bytes.as_slice()))).cells;
    let decoder = index.plugin_sources[0].as_ref().unwrap();

    // The tombstone is a deletion, not a placement: the walk dropped it.
    assert!(index.cells["room"].references.iter().all(|placed| placed.form_id != 0x104));
    let tombstone_at = bytes
        .windows(4)
        .position(|window| window == 0x104u32.to_le_bytes())
        .map(|at| at - 12)
        .expect("the tombstone is in the bytes");
    assert!(decoder.decode(RefSource::at(0, tombstone_at), 9).unwrap().is_none());
    assert!(decoder.decode(RefSource::at(0, bytes.len() + 100), 9).is_err(), "past the end of the plugin");
    assert!(decoder.decode(RefSource::NONE, 9).is_err(), "a reference no plugin backs");
}

/// A merge keeps each plugin's decoder where the load order put it: a reference a later plugin overrides decodes from
/// that plugin, one it leaves alone from the earlier.
#[test]
fn a_merged_index_decodes_each_reference_from_the_plugin_that_won_it() {
    let master = plugin_with_cell(0x100, "Room", &fixture_children());
    let patch = plugin_with_cell(
        0x100,
        "Room",
        &[refr(0x102, 0, 0x501, [99.0, 98.0, 97.0], &[]), refr(0x105, 0, 0x504, [4.0, 4.0, 4.0], &[])],
    );
    let mut index = parse(&master, 0, PluginSource::Memory(Arc::from(master.as_slice()))).cells;
    index.merge_from(parse(&patch, 1, PluginSource::Memory(Arc::from(patch.as_slice()))).cells);

    let held: Vec<String> = [0x101, 0x102, 0x103, 0x105]
        .iter()
        .map(|id| format!("{:?}", index.locate_refr(*id).expect("held").1))
        .collect();
    assert_eq!(index.cells["room"].references.len(), 4);
    let sources: Vec<u16> = [0x101, 0x102, 0x103, 0x105]
        .iter()
        .map(|id| index.locate_refr(*id).unwrap().1.source.plugin)
        .collect();
    assert_eq!(sources, [0, 1, 0, 1], "0x102 is the patch's, 0x101 and 0x103 the master's");

    assert_eq!(index.release_cell_references(CellRef::Interior { editor_id: "Room" }), 3, "all but the load door");
    for (id, expected) in [0x101, 0x102, 0x103, 0x105].iter().zip(&held) {
        assert_eq!(&format!("{:?}", index.locate_refr(*id).expect("decoded").1), expected, "reference {id:X}");
    }
}

/// Two interiors may share an editor ID, and the second is then held under its FormID key. Each reads its own
/// references back (INC-09).
#[test]
fn namesake_interiors_each_read_their_own_references_back() {
    let first = plugin_with_cell(0x100, "Room", &fixture_children());
    let second = plugin_with_cell(0x200, "Room", &[refr(0x201, 0, 0x504, [4.0, 4.0, 4.0], &[])]);
    let mut index = parse(&first, 0, PluginSource::Memory(Arc::from(first.as_slice()))).cells;
    index.merge_from(parse(&second, 1, PluginSource::Memory(Arc::from(second.as_slice()))).cells);

    assert_eq!(index.release_all_references(), 3);
    let ids = |key: &str| -> Vec<u32> {
        index.references_of(&index.cells[key]).iter().map(|placed| placed.form_id).collect()
    };
    assert_eq!(ids("room"), [0x101, 0x102, 0x103]);
    assert_eq!(ids("cell_00000200"), [0x201]);
}

/// The reader stamps a source only when a decoder backs the plugin.
#[test]
fn the_reader_stamps_a_source_only_for_a_backed_plugin() {
    let mut reader = EsmReader::new(&[]);
    assert_eq!(reader.source_at(100), RefSource::NONE);
    reader.set_backed_plugin(Some(3));
    assert_eq!(reader.source_at(100), RefSource { plugin: 3, offset: 100 });
    assert_eq!(reader.source_at(usize::MAX), RefSource::NONE, "an offset past u32 is not backed");
}

/// MRS-IDX-008 — a parse over the mapped file, releasing the pages it passes, builds the index a parse over the file's
/// bytes in memory builds, and the locator decodes from it all the same. The fixture is past several release steps, so
/// the walk does release while it reads.
#[test]
fn a_parse_over_the_mapped_file_builds_the_same_index() {
    use crate::esm::plugin_file::PluginFile;
    use crate::esm::record_digest::record_digest;
    use crate::esm::records::parse_esm_file;

    let children: Vec<Vec<u8>> =
        (0..6000u32).map(|i| refr(0x1000 + i, 0, 0x500 + i % 7, [i as f32, 2.0 * i as f32, 3.0], &[])).collect();
    let bytes = plugin_with_cell(0x100, "Room", &children);
    assert!(bytes.len() > 4 * 64 * 1024, "the fixture spans several release steps: {} bytes", bytes.len());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Fixture.esm");
    std::fs::write(&path, &bytes).unwrap();
    let file = PluginFile::open(&path).expect("map the fixture");
    let backing = || Some(PluginBacking { index: 2, source: PluginSource::File(file.path().clone()) });
    let options = |backing| ParseOptions { game: Some(GameKind::Fallout4), backing, ..Default::default() };

    let mapped = parse_esm_file(&file, None, options(backing())).expect("the mapped fixture parses");
    let in_memory = parse_esm_with_options(&bytes, None, options(backing())).expect("the fixture parses");
    assert_eq!(mapped.cells.cells["room"].references.len(), 6000);
    assert_eq!(record_digest(&mapped), record_digest(&in_memory));
    for (held, other) in mapped.cells.cells["room"].references.iter().zip(&in_memory.cells.cells["room"].references) {
        assert_eq!(format!("{held:?}"), format!("{other:?}"));
    }
    let decoder = mapped.cells.plugin_sources[2].as_ref().expect("the mapped parse registers its plugin");
    for held in mapped.cells.cells["room"].references.iter().step_by(97) {
        let again = decoder.decode(held.source, held.group_type).expect("decodes").expect("places something");
        assert_eq!(format!("{held:?}"), format!("{again:?}"), "reference {:08X}", held.form_id);
    }
}
