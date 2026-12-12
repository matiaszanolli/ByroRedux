/// MRS-IDX-006 — the record index MUST NOT hold the placed references of
/// cells other than the loaded ones and the persistent references.
/// The locator stands in for them (Q2).
/// A test pins it.
use super::super::*;

use crate::esm::records;
use crate::esm::reader::GameKind;
use crate::esm::cell::PluginSource;
use crate::esm::records::PluginBacking;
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

fn refr(id: u32, flags: u32, base: u32, position: [f32; 3], extras: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut data = [0u8; 24];
    for (axis, value) in position.iter().enumerate() {
        data[axis * 4..axis * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    let name = base.to_le_bytes();
    let mut subs: Vec<(&[u8; 4], &[u8])> = vec![(b"NAME", &name), (b"DATA", &data)];
    subs.extend_from_slice(extras);
    record(b"REFR", id, flags, &subs)
}

fn plugin_with_cell(cell_id: u32, name: &str, children: &[Vec<u8>]) -> Vec<u8> {
    let edid = [name.as_bytes(), &[0]].concat();
    let cell = record(b"CELL", cell_id, 0, &[(b"EDID", &edid), (b"DATA", &[1])]);
    let kids = group(6, cell_id.to_le_bytes(), &[group(9, cell_id.to_le_bytes(), children)]);
    let hedr = [1.0f32.to_le_bytes(), [0; 4], [0; 4]].concat();
    let mut bytes = record(b"TES4", 0, 0, &[(b"HEDR", &hedr)]);
    bytes.extend(group(0, *b"CELL", &[group(2, [0; 4], &[group(3, [0; 4], &[cell, kids])])]));
    bytes
}

/// Build a small plugin with one interior cell and some placed references.
fn fixture_children() -> Vec<Vec<u8>> {
    let mut teleport = Vec::new();
    teleport.extend_from_slice(&0x7000u32.to_le_bytes());
    teleport.extend_from_slice(&[0u8; 24]);
    teleport.extend_from_slice(&0u32.to_le_bytes());
    vec![
        refr(0x101, 0, 0x500, [10.0, 20.0, 30.0], &[]),
        refr(0x102, 0, 0x501, [1.0, 2.0, 3.0], &[]),
        refr(0x103, 0, 0x502, [0.0, 0.0, 5.0], &[(b"XTEL", &teleport)]),
    ]
}

/// MRS-IDX-006 — the record index MUST NOT hold the placed references of
/// cells other than the loaded ones and the persistent references.
/// The locator stands in for them (Q2).
#[test]
fn session_index_holds_no_unloaded_cells_references() {
    let bytes = plugin_with_cell(0x100, "Room", &fixture_children());
    let options = records::ParseOptions {
        game: Some(GameKind::Fallout4),
        backing: Some(PluginBacking { index: 0, source: PluginSource::Memory(Arc::from(bytes.as_slice())) }),
        ..Default::default()
    };
    let mut index = records::parse_esm_with_options(&bytes, None, options).expect("the fixture parses").cells;

    // Before release, references exist and can be read while cell is held
    assert_eq!(index.cells["room"].references.len(), 3);
    let before: Vec<String> = [0x101, 0x102, 0x103]
        .iter()
        .map(|id| format!("{:?}", index.locate_refr(*id).expect("held").1))
        .collect();

    // Release the cell references (MRS-IDX-006 mechanism)
    let released = index.release_cell_references(CellRef::Interior { editor_id: "Room" });
    assert_eq!(released, 3, "three references released");

    // After release, the cell holds no references
    let cell = &index.cells["room"];
    assert!(cell.references.is_empty(), "cell references empty after release");
    assert!(cell.references_released, "cell references_released flag set");

    // Released references resolve through the locator, not from the cell
    for (id, expected) in [0x101, 0x102, 0x103].iter().zip(&before) {
        let (cell, placed) = index.locate_refr(*id).expect("the locator resolves an unloaded reference");
        // The cell should report the correct cell ref
        assert_eq!(cell, CellRef::Interior { editor_id: "Room" });
        // The placement should be owned (decoded from plugin file), not borrowed from cell
        assert!(matches!(placed, std::borrow::Cow::Owned(_)), "decoded, not borrowed from the cell");
        // The decoded placement should match what was read before release
        assert_eq!(&format!("{placed:?}"), expected, "reference {id:X} reads as it did when held");
    }

    // Misses still return none
    assert!(index.locate_refr(0x9999).is_none(), "a miss stays a miss");

    // cell_for_refr still works for the cell
    assert_eq!(index.cell_for_refr_form_id(0x103), Some(CellRef::Interior { editor_id: "Room" }));

    // Door's destination survives the round trip
    let door = index.locate_refr(0x103).unwrap().1;
    let teleport = door.teleport.as_ref().expect("the door's destination survives the round trip");
    assert_eq!(teleport.destination, 0x7000);
}
