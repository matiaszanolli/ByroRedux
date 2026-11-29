//! WRLD (worldspace) parsing tests.
//!
//! Oblivion root worldspace fields, derived worldspace parent link,
//! truncated-payload defaults.

use super::super::super::reader::EsmReader;
use super::super::*;

pub(super) type SyntheticWrldParse = (
    HashMap<String, super::super::WorldspaceRecord>,
    HashMap<String, u32>,
    HashMap<String, HashMap<(i32, i32), CellData>>,
    HashMap<String, CellData>,
);

/// Append one sub-record (4-CC + u16 length + payload) to a buffer.
pub(super) fn put_sub(buf: &mut Vec<u8>, ty: &[u8; 4], payload: &[u8]) {
    buf.extend_from_slice(ty);
    buf.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    buf.extend_from_slice(payload);
}

/// Build a synthetic 24-byte-header WRLD record from a sub-record
/// list. The record header is a stock FNV/Skyrim layout (no
/// timestamp / version-control fields populated).
pub(super) fn build_wrld_record(form_id: u32, subs: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut sub_data = Vec::new();
    for (ty, payload) in subs {
        put_sub(&mut sub_data, ty, payload);
    }
    let mut buf = Vec::new();
    buf.extend_from_slice(b"WRLD");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&form_id.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]); // timestamp + VC + unknown
    buf.extend_from_slice(&sub_data);
    buf
}

/// Wrap a sequence of WRLD records in a top-level GRUP-WRLD group
/// header (24-byte). Mirrors the on-disk layout the fused walker
/// dispatches through.
pub(super) fn build_wrld_group(records: &[Vec<u8>]) -> Vec<u8> {
    let payload_len: usize = records.iter().map(|r| r.len()).sum();
    let mut group = Vec::new();
    group.extend_from_slice(b"GRUP");
    group.extend_from_slice(&((24 + payload_len) as u32).to_le_bytes());
    group.extend_from_slice(b"WRLD"); // label
    group.extend_from_slice(&0u32.to_le_bytes()); // group_type = 0 (top-level)
    group.extend_from_slice(&[0u8; 8]); // timestamp + VC
    for rec in records {
        group.extend_from_slice(rec);
    }
    group
}

/// Drive `parse_wrld_group` over a synthetic GRUP-WRLD buffer.
pub(super) fn parse_synthetic_wrld(buf: &[u8]) -> SyntheticWrldParse {
    parse_synthetic_wrld_for_game(buf, crate::esm::reader::GameKind::Skyrim)
}

/// #5516 — the game-parameterized variant: the #5374 inherit-all stamp
/// (and other game-aware parse arms) need driving as their own era.
pub(super) fn parse_synthetic_wrld_for_game(
    buf: &[u8],
    game: crate::esm::reader::GameKind,
) -> SyntheticWrldParse {
    let mut reader = EsmReader::new(buf);
    let gh = reader.read_group_header().expect("WRLD group header");
    let end = reader.group_content_end(&gh);
    let mut exterior = HashMap::new();
    let mut worldspaces = HashMap::new();
    let mut climates = HashMap::new();
    let mut persistent = HashMap::new();
    super::super::wrld::parse_wrld_group(
        &mut reader,
        end,
        &mut exterior,
        &mut persistent,
        &mut worldspaces,
        &mut climates,
        game,
    )
    .expect("parse_wrld_group");
    (worldspaces, climates, exterior, persistent)
}

fn parse_synthetic_wrld_with_remap(
    buf: &[u8],
    remap: Option<crate::esm::reader::FormIdRemap>,
) -> SyntheticWrldParse {
    let mut reader = EsmReader::new(buf);
    if let Some(remap) = remap {
        reader.set_form_id_remap(remap);
    }
    let gh = reader.read_group_header().expect("WRLD group header");
    let end = reader.group_content_end(&gh);
    let mut exterior = HashMap::new();
    let mut worldspaces = HashMap::new();
    let mut climates = HashMap::new();
    let mut persistent = HashMap::new();
    super::super::wrld::parse_wrld_group(
        &mut reader,
        end,
        &mut exterior,
        &mut persistent,
        &mut worldspaces,
        &mut climates,
        crate::esm::reader::GameKind::Skyrim,
    )
    .expect("parse_wrld_group");
    (worldspaces, climates, exterior, persistent)
}

#[test]
fn parse_wrld_captures_oblivion_root_worldspace_fields() {
    // Synthetic Tamriel-shaped WRLD: object bounds (f32 world units),
    // climate, default water, default music, ICON, DATA flag byte.
    // No WNAM (root worldspace), no PNAM (TES4 doesn't author it).
    // World-unit values pin to round cell offsets so the
    // `usable_cell_bounds()` helper has clean asserts.
    let nam0 = {
        let mut v = Vec::with_capacity(8);
        v.extend_from_slice(&(-122_880.0_f32).to_le_bytes()); // -30 cells
        v.extend_from_slice(&(-204_800.0_f32).to_le_bytes()); // -50 cells
        v
    };
    let nam9 = {
        let mut v = Vec::with_capacity(8);
        v.extend_from_slice(&143_360.0_f32.to_le_bytes()); //  35 cells
        v.extend_from_slice(&225_280.0_f32.to_le_bytes()); //  55 cells
        v
    };
    let wrld = build_wrld_record(
        0x0000_003C,
        &[
            (b"EDID", b"Tamriel\0".to_vec()),
            (b"CNAM", 0xDEAD_BEEF_u32.to_le_bytes().to_vec()),
            (b"NAM2", 0x0000_BABE_u32.to_le_bytes().to_vec()),
            (b"ICON", b"textures/menus80/tamriel.dds\0".to_vec()),
            (b"ZNAM", 0x0009_0908_u32.to_le_bytes().to_vec()),
            (b"NAM0", nam0),
            (b"NAM9", nam9),
            // #3506 — 0x40 is *unnamed* in the TES4 column this
            // Oblivion fixture belongs to; it is "Fixed Dimensions" only
            // under TES5. The old "no-grass bit" label came from the
            // shifted list this finding corrected.
            (b"DATA", vec![0x40]),
        ],
    );
    let buf = build_wrld_group(&[wrld]);

    let (worldspaces, climates, _exterior, _persistent) = parse_synthetic_wrld(&buf);
    let tam = worldspaces.get("tamriel").expect("tamriel decoded");
    assert_eq!(tam.form_id, 0x0000_003C);
    assert_eq!(tam.editor_id, "Tamriel");
    assert_eq!(tam.usable_min, (-122_880.0, -204_800.0));
    assert_eq!(tam.usable_max, (143_360.0, 225_280.0));
    assert_eq!(
        tam.usable_cell_bounds(),
        Some(((-30, -50), (35, 55))),
        "world-unit bounds should snap to cell-grid via /4096"
    );
    assert_eq!(tam.parent_worldspace, None, "root worldspace has no WNAM");
    assert_eq!(tam.parent_flags, 0, "TES4 omits PNAM");
    assert_eq!(tam.water_form, Some(0x0000_BABE));
    assert_eq!(tam.default_music, Some(0x0009_0908));
    assert_eq!(tam.map_texture, "textures/menus80/tamriel.dds");
    assert_eq!(
        tam.flags, 0x40,
        "the DATA byte is carried verbatim; naming its bits needs the game (#3506)"
    );
    // CNAM still mirrors into the legacy climate lookup the cell
    // loader reads from.
    assert_eq!(climates.get("tamriel"), Some(&0xDEAD_BEEF));
}

#[test]
fn parse_wrld_captures_derived_worldspace_parent_link() {
    // Synthetic Shivering Isles → Tamriel. WNAM points at the parent
    // FormID; PNAM carries the inheritance-flag bitfield (FO3+ only —
    // included here to exercise the u16 read path).
    let nam0 = {
        let mut v = Vec::with_capacity(8);
        v.extend_from_slice(&(-40_960.0_f32).to_le_bytes()); // -10 cells
        v.extend_from_slice(&(-40_960.0_f32).to_le_bytes());
        v
    };
    let nam9 = {
        let mut v = Vec::with_capacity(8);
        v.extend_from_slice(&40_960.0_f32.to_le_bytes()); //  10 cells
        v.extend_from_slice(&40_960.0_f32.to_le_bytes());
        v
    };
    let wrld = build_wrld_record(
        0x0001_55C0,
        &[
            (b"EDID", b"SEWorld\0".to_vec()),
            (b"WNAM", 0x0000_003C_u32.to_le_bytes().to_vec()),
            (b"PNAM", 0x0011_u16.to_le_bytes().to_vec()), // Land + Climate
            (b"NAM0", nam0),
            (b"NAM9", nam9),
        ],
    );
    let buf = build_wrld_group(&[wrld]);
    let (worldspaces, _climates, _exterior, _persistent) = parse_synthetic_wrld(&buf);
    let se = worldspaces
        .get("seworld")
        .expect("derived worldspace decoded");
    assert_eq!(se.parent_worldspace, Some(0x0000_003C));
    assert_eq!(se.parent_flags, 0x0011);
    assert_eq!(se.usable_cell_bounds(), Some(((-10, -10), (10, 10))));
}

/// Build a synthetic CELL record (24-byte FNV/Skyrim header) from a
/// sub-record list. Mirrors `build_wrld_record`'s shape; broken out
/// so #1220's exterior precombined test can drop a CELL inside a
/// WRLD-children group.
pub(super) fn build_cell_record(form_id: u32, subs: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut sub_data = Vec::new();
    for (ty, payload) in subs {
        put_sub(&mut sub_data, ty, payload);
    }
    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&form_id.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]); // timestamp + VC + unknown
    buf.extend_from_slice(&sub_data);
    buf
}

/// Wrap a buffer in a GRUP-world-children header (group_type=1). The
/// `wrld_form_id` becomes the group label per ESM convention — the
/// walker uses this to bind the children back to their parent WRLD.
pub(super) fn build_world_children_group(wrld_form_id: u32, payload: &[u8]) -> Vec<u8> {
    let mut group = Vec::new();
    group.extend_from_slice(b"GRUP");
    group.extend_from_slice(&((24 + payload.len()) as u32).to_le_bytes());
    group.extend_from_slice(&wrld_form_id.to_le_bytes()); // label = parent WRLD form id
    group.extend_from_slice(&1u32.to_le_bytes()); // group_type = 1 (world children)
    group.extend_from_slice(&[0u8; 8]); // timestamp + VC
    group.extend_from_slice(payload);
    group
}

pub(super) fn build_cell_children_group(
    cell_form_id: u32,
    group_type: u32,
    payload: &[u8],
) -> Vec<u8> {
    let mut group = Vec::new();
    group.extend_from_slice(b"GRUP");
    group.extend_from_slice(&((24 + payload.len()) as u32).to_le_bytes());
    group.extend_from_slice(&cell_form_id.to_le_bytes());
    group.extend_from_slice(&group_type.to_le_bytes());
    group.extend_from_slice(&[0u8; 8]);
    group.extend_from_slice(payload);
    group
}

fn build_placed_actor_record(reference_form_id: u32, base_form_id: u32) -> Vec<u8> {
    let mut sub_data = Vec::new();
    put_sub(&mut sub_data, b"NAME", &base_form_id.to_le_bytes());
    put_sub(&mut sub_data, b"DATA", &[0u8; 24]);

    let mut record = Vec::new();
    record.extend_from_slice(b"ACHR");
    record.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    record.extend_from_slice(&0u32.to_le_bytes());
    record.extend_from_slice(&reference_form_id.to_le_bytes());
    record.extend_from_slice(&[0u8; 8]);
    record.extend_from_slice(&sub_data);
    record
}

#[test]
fn parse_wrld_indexes_persistent_cell_actor_references() {
    let wrld_fid = 0x0000_003c;
    let cell_fid = 0x0000_00d7;
    let hadvar_ref = 0x0002_bfa2;
    let hadvar_base = 0x0002_bf9f;

    let wrld = build_wrld_record(wrld_fid, &[(b"EDID", b"Tamriel\0".to_vec())]);
    // A worldspace persistent CELL deliberately has no XCLC grid. Its
    // group-type-8 children must not be discarded as an unowned group.
    let mut xclc = Vec::new();
    xclc.extend_from_slice(&0i32.to_le_bytes());
    xclc.extend_from_slice(&0i32.to_le_bytes());
    let cell = build_cell_record(
        cell_fid,
        &[(b"EDID", b"Wilderness\0".to_vec()), (b"XCLC", xclc)],
    );
    let actor = build_placed_actor_record(hadvar_ref, hadvar_base);
    let actor_group = build_cell_children_group(cell_fid, 8, &actor);
    // #4077 — this fixture used to wrap the CELL in an outer type-6 group
    // and called that "Real Skyrim layout". It is not one. A CELL-record
    // parent-group-type census over every `.esm`/`.esl` in all seven game
    // Data dirs found parents of exactly types 1, 3 and 5, never 6. The
    // fixture was the reason the walker's matching `6 if
    // current_cell.is_none()` arm looked justified: comment and test
    // asserted the same false premise, so each corroborated the other and
    // the pair read as verified.
    //
    // The real topology, and what this now builds: the worldspace
    // persistent CELL is a *direct* child of the type-1 World Children
    // group, and its children group follows it as a sibling.
    let mut children_payload = cell;
    children_payload.extend_from_slice(&actor_group);
    let children = build_world_children_group(wrld_fid, &children_payload);
    let buf = build_wrld_group(&[wrld, children]);

    let (_worldspaces, _climates, exterior, persistent) = parse_synthetic_wrld(&buf);
    assert!(exterior.get("tamriel").is_some_and(HashMap::is_empty));
    let cell = persistent
        .get("tamriel")
        .expect("Tamriel persistent CELL must be indexed");
    assert_eq!(cell.form_id, cell_fid);
    assert_eq!(cell.grid, Some((0, 0)));
    assert_eq!(cell.references.len(), 1);
    assert_eq!(cell.references[0].form_id, hadvar_ref);
    assert_eq!(cell.references[0].base_form_id, hadvar_base);
}

/// #2909 — Oblivion's ICMarketDistrict has a real type-1 persistent CELL
/// (0002C12B, 58 persistent refs) followed by nested XCLC-less CELL 0002C134.
/// The nested record is temporary topology, not a second persistent CELL.
#[test]
fn nested_xclc_less_cell_does_not_replace_worldspace_persistent_cell() {
    let wrld_fid = 0x0002_C12A;
    let persistent_fid = 0x0002_C12B;
    let nested_fid = 0x0002_C134;
    let persistent_ref = 0x0002_C12C;

    let wrld = build_wrld_record(wrld_fid, &[(b"EDID", b"ICMarketDistrict\0".to_vec())]);
    let persistent = build_cell_record(
        persistent_fid,
        &[(b"EDID", b"ICMarketDistrictPersistent\0".to_vec())],
    );
    let actor = build_placed_actor_record(persistent_ref, 0x0000_0007);
    let persistent_children = build_cell_children_group(persistent_fid, 8, &actor);
    let mut nested = build_cell_record(
        nested_fid,
        &[(b"EDID", b"ICMarketDistrictNested\0".to_vec())],
    );
    let nested_ref = 0x0002_C135;
    let actor = build_placed_actor_record(nested_ref, 0x0000_0007);
    nested.extend_from_slice(&build_cell_children_group(nested_fid, 9, &actor));
    let nested_sub_block = build_cell_children_group(0, 5, &nested);
    let nested_block = build_cell_children_group(0, 4, &nested_sub_block);

    let mut world_payload = persistent;
    world_payload.extend_from_slice(&persistent_children);
    world_payload.extend_from_slice(&nested_block);
    let children = build_world_children_group(wrld_fid, &world_payload);
    let buf = build_wrld_group(&[wrld, children]);

    let (_worldspaces, _climates, exterior, persistent) =
        parse_synthetic_wrld_for_game(&buf, crate::esm::reader::GameKind::Oblivion);
    let tile = &exterior["icmarketdistrict"][&(0, 0)];
    assert_eq!(tile.form_id, nested_fid);
    assert_eq!(tile.grid, None);
    assert_eq!(tile.references.len(), 1);
    assert_eq!(tile.references[0].form_id, nested_ref);
    let kept = &persistent["icmarketdistrict"];
    assert_eq!(kept.form_id, persistent_fid);
    assert_eq!(kept.references.len(), 1);
    assert_eq!(kept.references[0].form_id, persistent_ref);
}

#[test]
fn oblivion_authored_origin_wins_over_a_different_inferred_cell() {
    fn index(block: u32, sub_block: u32, cells: &[&[u8]]) -> EsmCellIndex {
        let wrld_fid = 0x100;
        let wrld = build_wrld_record(wrld_fid, &[(b"EDID", b"OriginTest\0".to_vec())]);
        let sub_block = build_cell_children_group(sub_block, 5, &cells.concat());
        let block = build_cell_children_group(block, 4, &sub_block);
        let children = build_world_children_group(wrld_fid, &block);
        let (_, _, exterior_cells, _) = parse_synthetic_wrld_for_game(
            &build_wrld_group(&[wrld, children]),
            crate::esm::reader::GameKind::Oblivion,
        );
        EsmCellIndex {
            exterior_cells,
            ..Default::default()
        }
    }

    let mut inferred = build_cell_record(0x101, &[]);
    let mut authored = build_cell_record(0x102, &[(b"XCLC", vec![0; 8])]);
    for (cell, id, actor) in [(&mut inferred, 0x101, 0x111), (&mut authored, 0x102, 0x112)] {
        let child = build_placed_actor_record(actor, 7);
        cell.extend_from_slice(&build_cell_children_group(id, 9, &child));
    }
    for (block, sub_block) in [(1, 0), (0, 1)] {
        assert!(index(block, sub_block, &[&inferred]).exterior_cells["origintest"].is_empty());
    }
    let mut authored_first = index(0, 0, &[&authored]);
    authored_first.merge_from(index(0, 0, &[&inferred]));
    let mut inferred_first = index(0, 0, &[&inferred]);
    inferred_first.merge_from(index(0, 0, &[&authored]));

    for result in [
        index(0, 0, &[&inferred, &authored]),
        index(0, 0, &[&authored, &inferred]),
        authored_first,
        inferred_first,
    ] {
        let cell = &result.exterior_cells["origintest"][&(0, 0)];
        assert_eq!(cell.form_id, 0x102);
        assert_eq!(cell.grid, Some((0, 0)));
        assert_eq!(cell.references.len(), 1);
        assert_eq!(cell.references[0].form_id, 0x112);
    }
}

/// #1220 / D3-NEW-01 / #5484 regression — exterior CELL XCRI sub-records
/// must populate `precombined_mesh_hashes` + `absorbed_ref_bakes`, and XPRI
/// must populate nothing. Pre-#1220 the exterior walker hardcoded both to
/// empty on the wrong premise that FO4 precombines are interior-only;
/// pre-#5484 the skip set was fed from XPRI (the previs participant list)
/// instead of the XCRI pair tail (the actual baked refs).
#[test]
fn parse_wrld_exterior_cell_captures_precombined_xcri_xpri() {
    let wrld_fid: u32 = 0x0000_003C;
    let cell_fid: u32 = 0x0001_2345;

    // XCLC: grid (x, y) = (0, 0) for a Sanctuary-shaped tile.
    let xclc = {
        let mut v = Vec::with_capacity(8);
        v.extend_from_slice(&0i32.to_le_bytes());
        v.extend_from_slice(&0i32.to_le_bytes());
        v
    };
    // XCRI: 2 mesh hashes + 2×(ref formid, bake hash) pairs. Layout
    // matches `CellSubrecordFields::absorb`'s XCRI arm exactly
    // (helpers.rs): u32 mesh_count + u32 ref_count (2 members/entry,
    // per xEdit's wbCELLCombinedRefsCounter) + mesh_count × u32 hashes
    // + (ref_count/2) pairs.
    let xcri = {
        let mut v = Vec::with_capacity(8 + 2 * 4 + 2 * 8);
        v.extend_from_slice(&2u32.to_le_bytes()); // mesh_count
        v.extend_from_slice(&4u32.to_le_bytes()); // ref_count (2 entries × 2 members)
        v.extend_from_slice(&0xDEAD_BEEF_u32.to_le_bytes()); // hash 0
        v.extend_from_slice(&0xCAFE_BABE_u32.to_le_bytes()); // hash 1
        v.extend_from_slice(&0x0100_1001_u32.to_le_bytes()); // baked ref → bake 0
        v.extend_from_slice(&0xDEAD_BEEF_u32.to_le_bytes());
        v.extend_from_slice(&0x0100_1002_u32.to_le_bytes()); // baked ref → bake 1
        v.extend_from_slice(&0xCAFE_BABE_u32.to_le_bytes());
        v
    };
    // XPRI: 2 previs participants that MUST NOT land in the baked set.
    let xpri = {
        let mut v = Vec::with_capacity(2 * 4);
        v.extend_from_slice(&0x0100_0001_u32.to_le_bytes());
        v.extend_from_slice(&0x0100_0002_u32.to_le_bytes());
        v
    };

    let cell = build_cell_record(
        cell_fid,
        &[
            (b"EDID", b"SanctuaryTile00\0".to_vec()),
            (b"XCLC", xclc),
            (b"XCRI", xcri),
            (b"XPRI", xpri),
        ],
    );
    // Normal streamed tiles sit under exterior block/sub-block groups;
    // only the CELL directly owned by the type-1 group is persistent.
    let sub_block = build_cell_children_group(0, 5, &cell);
    let block = build_cell_children_group(0, 4, &sub_block);
    let children = build_world_children_group(wrld_fid, &block);

    let wrld = build_wrld_record(wrld_fid, &[(b"EDID", b"Commonwealth\0".to_vec())]);

    // Layout the WRLD-GRUP payload as [WRLD record] + [children GRUP].
    let mut wrld_grup_payload = Vec::new();
    wrld_grup_payload.extend_from_slice(&wrld);
    wrld_grup_payload.extend_from_slice(&children);
    let mut buf = Vec::new();
    buf.extend_from_slice(b"GRUP");
    buf.extend_from_slice(&((24 + wrld_grup_payload.len()) as u32).to_le_bytes());
    buf.extend_from_slice(b"WRLD"); // label
    buf.extend_from_slice(&0u32.to_le_bytes()); // group_type = 0 (top-level)
    buf.extend_from_slice(&[0u8; 8]); // timestamp + VC
    buf.extend_from_slice(&wrld_grup_payload);

    let (_worldspaces, _climates, exterior, _persistent) = parse_synthetic_wrld_with_remap(
        &buf,
        Some(crate::esm::reader::FormIdRemap::regular(2, vec![0])),
    );
    let commonwealth = exterior
        .get("commonwealth")
        .expect("Commonwealth WRLD's children must be indexed");
    let cell = commonwealth
        .get(&(0, 0))
        .expect("Sanctuary (0,0) exterior CELL must be decoded");

    assert_eq!(
        cell.precombined_mesh_hashes,
        vec![0xDEAD_BEEF, 0xCAFE_BABE],
        "exterior XCRI must populate precombined_mesh_hashes (pre-#1220 was always empty)",
    );
    assert_eq!(
        cell.absorbed_ref_bakes,
        vec![(0x0200_1001, 0xDEAD_BEEF), (0x0200_1002, 0xCAFE_BABE)],
        "exterior XCRI pairs must land remapped in absorbed_ref_bakes, \
         each keyed by its bake hash (#5484)",
    );
    assert!(
        !cell
            .absorbed_ref_bakes
            .iter()
            .any(|(fid, _)| *fid == 0x0100_0001 || *fid == 0x0100_0002),
        "XPRI entries are previs participants, not baked refs — pre-#5484 \
         treated them as absorbed and deleted ~9.9k vanilla statics"
    );
}

#[test]
fn parse_wrld_exterior_cell_xclw_sentinel_is_explicit_no_water() {
    // #3827 / ESM-D5-01 — the exterior-walker counterpart to
    // `parse_cell_xclw_sentinel_is_explicit_no_water` (interior walker,
    // `tests/cell.rs`). `gated_water_height` is already unit-tested at the
    // helper boundary; this drives a full `parse_wrld_group` call with an
    // authored `#INT_MIN#` sentinel and asserts the resulting `CellData`
    // keeps the tri-state distinct: `water_height == None` (the author
    // suppressed water) but `water_height_is_explicit == true` (XCLW WAS
    // present), not the "XCLW absent" shape a future length-guarded match
    // arm could silently collapse it into.
    let wrld_fid: u32 = 0x0000_003D;
    let cell_fid: u32 = 0x0001_2346;
    let sentinel_bytes = (-2_147_483_648.0_f32).to_le_bytes(); // #INT_MIN#

    let xclc = {
        let mut v = Vec::with_capacity(8);
        v.extend_from_slice(&1i32.to_le_bytes());
        v.extend_from_slice(&1i32.to_le_bytes());
        v
    };

    let cell = build_cell_record(
        cell_fid,
        &[
            (b"EDID", b"DrainedQuarry00\0".to_vec()),
            (b"XCLC", xclc),
            (b"XCLW", sentinel_bytes.to_vec()),
        ],
    );
    let sub_block = build_cell_children_group(0, 5, &cell);
    let block = build_cell_children_group(0, 4, &sub_block);
    let children = build_world_children_group(wrld_fid, &block);

    let wrld = build_wrld_record(wrld_fid, &[(b"EDID", b"CapitalWasteland\0".to_vec())]);

    let mut wrld_grup_payload = Vec::new();
    wrld_grup_payload.extend_from_slice(&wrld);
    wrld_grup_payload.extend_from_slice(&children);
    let mut buf = Vec::new();
    buf.extend_from_slice(b"GRUP");
    buf.extend_from_slice(&((24 + wrld_grup_payload.len()) as u32).to_le_bytes());
    buf.extend_from_slice(b"WRLD");
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&wrld_grup_payload);

    let (_worldspaces, _climates, exterior, _persistent) = parse_synthetic_wrld(&buf);
    let capital_wasteland = exterior
        .get("capitalwasteland")
        .expect("Capital Wasteland WRLD's children must be indexed");
    let cell = capital_wasteland
        .get(&(1, 1))
        .expect("DrainedQuarry (1,1) exterior CELL must be decoded");

    assert_eq!(
        cell.water_height, None,
        "an authored #INT_MIN# sentinel decodes to no water"
    );
    assert!(
        cell.water_height_is_explicit,
        "but the tri-state must still record that XCLW was present and explicit"
    );
}

/// A CELL whose XCLW is a "default" placeholder reads exactly like one with
/// no XCLW, so it inherits the worldspace water. Reading it as a dry cell
/// removed the sea from FO4 and Skyrim.
#[test]
fn parse_wrld_exterior_cell_xclw_default_placeholder_inherits() {
    for placeholder in [f32::MAX, f32::from_bits(0x4F7F_FFC9)] {
        let xclc = [1i32.to_le_bytes(), 1i32.to_le_bytes()].concat();
        let cell = build_cell_record(
            0x0001_2346,
            &[
                (b"EDID", b"HarbourCell\0".to_vec()),
                (b"XCLC", xclc),
                (b"XCLW", placeholder.to_le_bytes().to_vec()),
            ],
        );
        let sub_block = build_cell_children_group(0, 5, &cell);
        let block = build_cell_children_group(0, 4, &sub_block);
        let children = build_world_children_group(0x0000_003C, &block);
        let wrld = build_wrld_record(0x0000_003C, &[(b"EDID", b"Commonwealth\0".to_vec())]);
        let mut payload = wrld;
        payload.extend_from_slice(&children);
        let mut buf = Vec::new();
        buf.extend_from_slice(b"GRUP");
        buf.extend_from_slice(&((24 + payload.len()) as u32).to_le_bytes());
        buf.extend_from_slice(b"WRLD");
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(&payload);

        let (_worldspaces, _climates, exterior, _persistent) = parse_synthetic_wrld(&buf);
        let cell = &exterior["commonwealth"][&(1, 1)];

        assert_eq!(cell.water_height, None, "{placeholder} is not a height");
        assert!(
            !cell.water_height_is_explicit,
            "{placeholder} must leave the cell inheriting the worldspace water"
        );
    }
}

#[test]
fn parse_wrld_truncated_payloads_default_safely() {
    // Defensive: a 1-byte PNAM (pre-Skyrim variant), an empty DATA,
    // and a NAM0 short by 1 byte must not panic. The walker should
    // fold whatever it can read and leave the rest at default.
    let wrld = build_wrld_record(
        0x0000_0BAD,
        &[
            (b"EDID", b"TruncatedWorld\0".to_vec()),
            (b"PNAM", vec![0x07]),   // single-byte form
            (b"NAM0", vec![0u8; 7]), // too short → ignored
            (b"NAM9", vec![]),       // empty → ignored
            (b"DATA", vec![]),       // empty → ignored
            (b"ICON", vec![]),       // empty zstring
        ],
    );
    let buf = build_wrld_group(&[wrld]);
    let (worldspaces, _climates, _exterior, _persistent) = parse_synthetic_wrld(&buf);
    let w = worldspaces.get("truncatedworld").expect("decoded");
    assert_eq!(w.parent_flags, 0x07, "1-byte PNAM folds into the low byte");
    assert_eq!(w.usable_min, (0.0, 0.0), "short NAM0 stays at default");
    assert_eq!(w.usable_max, (0.0, 0.0), "missing NAM9 stays at default");
    assert_eq!(
        w.usable_cell_bounds(),
        None,
        "default-zero bounds yield None so the consumer falls back to explicit cells"
    );
    assert_eq!(w.flags, 0, "empty DATA stays at default");
    assert!(w.map_texture.is_empty());
}

/// #1305 follow-up — FO3/FNV/Skyrim+ WRLD carry a DNAM "Land Data"
/// (`[default_land_height: f32, default_water_height: f32]`, 8 bytes).
/// The parser must capture the SECOND f32 as `default_water_height` so
/// no-XCLW exterior cells inherit the worldspace default water plane.
/// Layout verified against FalloutNV.esm (WastelandNV -2300) and
/// Skyrim.esm (Tamriel -14000).
#[test]
fn wrld_dnam_captures_default_water_height() {
    let mut dnam = Vec::new();
    dnam.extend_from_slice(&(-2500.0f32).to_le_bytes()); // default land height
    dnam.extend_from_slice(&(-2300.0f32).to_le_bytes()); // default water height
    let wrld = build_wrld_record(
        0x0000_0099,
        &[
            (b"EDID", b"WastelandNV\0".to_vec()),
            (b"NAM2", 0x0000_BABE_u32.to_le_bytes().to_vec()),
            (b"DNAM", dnam),
        ],
    );
    let buf = build_wrld_group(&[wrld]);
    let (worldspaces, _climates, _exterior, _persistent) = parse_synthetic_wrld(&buf);
    let w = worldspaces.get("wastelandnv").expect("WastelandNV decoded");
    assert_eq!(
        w.default_water_height,
        Some(-2300.0),
        "DNAM second f32 is the default water height (not the land height -2500)"
    );
    assert_eq!(w.water_form, Some(0x0000_BABE));
}

/// A short / absent DNAM leaves `default_water_height` at `None` (the
/// loader then falls back appropriately — Oblivion to Z=0, others to dry).
#[test]
fn wrld_short_dnam_leaves_default_water_none() {
    let wrld = build_wrld_record(
        0x0000_009A,
        &[
            (b"EDID", b"NoDnamWorld\0".to_vec()),
            (b"DNAM", vec![0u8; 4]), // only 4 bytes — too short for the water f32
        ],
    );
    let buf = build_wrld_group(&[wrld]);
    let (worldspaces, _c, _e, _persistent) = parse_synthetic_wrld(&buf);
    let w = worldspaces.get("nodnamworld").expect("decoded");
    assert_eq!(w.default_water_height, None);
}

/// #4487 / EXT-D5-2026-09-19-03 — a corrupt or hostile DNAM water f32
/// must not become the worldspace-default height. `default_water_height`
/// is inherited by every water-less cell of the worldspace, so a NaN
/// culls the inherited plane's every triangle (NaN `<=` is always false
/// → silently dry ocean) and a huge magnitude spawns an impossible plane
/// — the exact failure mode the XCLW gate already prevents one record
/// over. Mirrors `gated_water_height_short_or_nonfinite_is_none` at
/// parse level: NaN / ±Inf / FLT_MAX / ±huge all decode to `None`; the
/// sane-payload positive case is `wrld_dnam_captures_default_water_height`.
#[test]
fn wrld_dnam_nonfinite_or_huge_water_height_is_none() {
    let dnam = |water: f32| {
        let mut v = Vec::new();
        v.extend_from_slice(&(-2500.0f32).to_le_bytes()); // default land height
        v.extend_from_slice(&water.to_le_bytes());
        v
    };
    for (case, water) in [
        ("NaN", f32::NAN),
        ("+Inf", f32::INFINITY),
        ("-Inf", f32::NEG_INFINITY),
        ("FLT_MAX sentinel", f32::MAX),
        ("huge positive", 2.0e9f32),
        ("huge negative", -2.0e9f32),
    ] {
        let wrld = build_wrld_record(
            0x0000_009B,
            &[
                (b"EDID", b"CorruptWater\0".to_vec()),
                (b"DNAM", dnam(water)),
            ],
        );
        let buf = build_wrld_group(&[wrld]);
        let (worldspaces, _c, _e, _persistent) = parse_synthetic_wrld(&buf);
        let w = worldspaces.get("corruptwater").expect("decoded");
        assert_eq!(
            w.default_water_height, None,
            "{case} DNAM water height must gate to None, not become the \
             worldspace default every water-less cell inherits"
        );
    }
}

/// DLOD-BAND-005 / V9 -- WRLD `NAMA` "Distant LOD Multiplier" is decoded (0.25 on Whiterun, 1.0 elsewhere); a
/// non-finite value is dropped rather than carried.
#[test]
fn wrld_nama_distant_lod_multiplier_is_decoded() {
    let wrld = |edid: &[u8], nama: Option<f32>| {
        let mut subs = vec![(b"EDID", edid.to_vec())];
        if let Some(v) = nama {
            subs.push((b"NAMA", v.to_le_bytes().to_vec()));
        }
        build_wrld_record(0x0000_0100, &subs)
    };
    let buf = build_wrld_group(&[wrld(b"WhiterunWorld\0", Some(0.25))]);
    let (worldspaces, _c, _e, _persistent) = parse_synthetic_wrld(&buf);
    assert_eq!(worldspaces["whiterunworld"].distant_lod_multiplier, Some(0.25));
    let buf = build_wrld_group(&[wrld(b"Tamriel\0", None)]);
    let (worldspaces, _c, _e, _persistent) = parse_synthetic_wrld(&buf);
    assert_eq!(worldspaces["tamriel"].distant_lod_multiplier, None);
    let buf = build_wrld_group(&[wrld(b"Bad\0", Some(f32::NAN))]);
    let (worldspaces, _c, _e, _persistent) = parse_synthetic_wrld(&buf);
    assert_eq!(worldspaces["bad"].distant_lod_multiplier, None, "a non-finite multiplier is dropped");
}

/// #1849 — WRLD `NAM3` (LOD water type FormID) and `NAM4` (LOD water
/// height f32) previously fell to the walker's `_ => {}` default arm
/// and were dropped. `OFST` stays in the fixture on purpose: #2454
/// stopped capturing it (no consumer ever materialised), so this now
/// also pins that an unconsumed OFST is walked past without disturbing
/// the sub-records around it.
///
/// Values are the real FO3 `Wasteland` shape: NAM3 diverging from NAM2
/// and NAM4 diverging from the DNAM water height, which is the case
/// that proves the LOD fields need their own storage rather than
/// aliasing the full-detail siblings (18/28 Fallout3.esm worldspaces
/// author a NAM3 ≠ NAM2; 22/30 Skyrim.esm author a NAM4 ≠ DNAM water).
#[test]
fn wrld_nam3_nam4_captured_across_an_unconsumed_ofst() {
    let mut dnam = Vec::new();
    dnam.extend_from_slice(&(-2048.0f32).to_le_bytes()); // default land height
    dnam.extend_from_slice(&(10_500.0f32).to_le_bytes()); // default water height
    let ofst: Vec<u8> = [0x0000_0000u32, 0x0000_8E6F, 0xDEAD_BEEF]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let wrld = build_wrld_record(
        0x0000_003C,
        &[
            (b"EDID", b"Wasteland\0".to_vec()),
            (b"NAM2", 0x0003_0009_u32.to_le_bytes().to_vec()),
            (b"NAM3", 0x0000_0018_u32.to_le_bytes().to_vec()),
            (b"NAM4", (-14_000.0f32).to_le_bytes().to_vec()),
            // OFST deliberately sits BETWEEN two consumed sub-records:
            // the DNAM assertion below is what proves the walker steps
            // over the unconsumed table by its declared size.
            (b"OFST", ofst),
            (b"DNAM", dnam),
        ],
    );
    let buf = build_wrld_group(&[wrld]);
    let (worldspaces, _c, _e, _persistent) = parse_synthetic_wrld(&buf);
    let w = worldspaces.get("wasteland").expect("Wasteland decoded");

    assert_eq!(w.lod_water_form, Some(0x0000_0018), "NAM3 captured");
    assert_eq!(
        w.water_form,
        Some(0x0003_0009),
        "NAM2 untouched — the LOD water type must not overwrite it"
    );
    assert_eq!(w.lod_water_height, Some(-14_000.0), "NAM4 captured");
    assert_eq!(
        w.default_water_height,
        Some(10_500.0),
        "DNAM water height untouched by NAM4"
    );
}

/// #4487 — the NAM4 LOD-water height carries the same no-fabrication
/// rule: `spawn_lod_water_plane` uploads it straight to the GPU as the
/// distant-water ring, so a NaN or sentinel payload must decode to
/// `None` ("no LOD water") rather than NaN vertex Y positions. Same
/// gate as `wrld_dnam_nonfinite_or_huge_water_height_is_none`, at the
/// NAM4 arm's own read (first f32 of the payload).
#[test]
fn wrld_nam4_nonfinite_or_huge_lod_water_height_is_none() {
    for (case, height) in [
        ("NaN", f32::NAN),
        ("+Inf", f32::INFINITY),
        ("-Inf", f32::NEG_INFINITY),
        ("FLT_MAX sentinel", f32::MAX),
        ("huge positive", 2.0e9f32),
        ("huge negative", -2.0e9f32),
    ] {
        let wrld = build_wrld_record(
            0x0000_009C,
            &[
                (b"EDID", b"CorruptLodWater\0".to_vec()),
                (b"NAM4", height.to_le_bytes().to_vec()),
            ],
        );
        let buf = build_wrld_group(&[wrld]);
        let (worldspaces, _c, _e, _persistent) = parse_synthetic_wrld(&buf);
        let w = worldspaces.get("corruptlodwater").expect("decoded");
        assert_eq!(
            w.lod_water_height, None,
            "{case} NAM4 height must gate to None, not become the LOD \
             water plane uploaded to the GPU"
        );
    }
}

/// Oblivion authors no `NAM3`/`NAM4` at all (disk-sampled: 0 of 84
/// Oblivion.esm worldspaces carry either), and some of its worldspaces
/// ship a zero-length `OFST`. Both must leave the record at its
/// defaults rather than fabricating a LOD-water plane at Z=0. #1849.
#[test]
fn wrld_oblivion_shape_leaves_lod_water_none() {
    let wrld = build_wrld_record(
        0x0000_003D,
        &[
            (b"EDID", b"TamrielObl\0".to_vec()),
            (b"NAM2", 0x0000_0018_u32.to_le_bytes().to_vec()),
            (b"OFST", vec![]), // observed on real Oblivion.esm worldspaces
        ],
    );
    let buf = build_wrld_group(&[wrld]);
    let (worldspaces, _c, _e, _persistent) = parse_synthetic_wrld(&buf);
    let w = worldspaces.get("tamrielobl").expect("decoded");
    assert_eq!(w.lod_water_form, None);
    assert_eq!(w.lod_water_height, None);
    // NAM2 still decodes across the zero-length OFST that follows it.
    assert_eq!(w.water_form, Some(0x0000_0018));
}

/// #3314 / FNV-2026-08-26-D1-01 — WRLD sub-record FormIDs are cross-record
/// references and must go through the load-order remap, exactly like the REFR
/// walker beside them (`refr::remapped_refr_subrecord_form_ids`). Every
/// `EsmIndex` map they are looked up in (`climates`, `waters`,
/// `lighting_templates`, …) is keyed in remapped global space, so a raw read
/// misses every lookup the moment a third plugin shifts the indices — which
/// every FNV DLC does, since each carries exactly one master and therefore
/// authors its own forms at local index `0x01`.
#[test]
fn remapped_wrld_subrecord_form_ids() {
    let fid = |local: u32| (0x0100_0000u32 | local).to_le_bytes().to_vec();

    let wrld = build_wrld_record(
        0x0100_0001,
        &[
            (b"EDID", b"TestWorld\0".to_vec()),
            (b"WNAM", fid(0x200)),
            (b"CNAM", fid(0x201)),
            (b"NAM2", fid(0x202)),
            (b"ZNAM", fid(0x203)),
            (b"NAM3", fid(0x204)),
        ],
    );
    let buf = build_wrld_group(&[wrld]);

    let (worldspaces, climates, _exterior, _persistent) = parse_synthetic_wrld_with_remap(
        &buf,
        Some(crate::esm::reader::FormIdRemap::regular(2, vec![0])),
    );

    let global = |local: u32| 0x0200_0000u32 | local;
    let ws = worldspaces
        .get("testworld")
        .expect("synthetic worldspace must be indexed");

    assert_eq!(
        ws.parent_worldspace,
        Some(global(0x200)),
        "WNAM parent worldspace must be remapped"
    );
    assert_eq!(
        ws.water_form,
        Some(global(0x202)),
        "NAM2 default water must be remapped"
    );
    assert_eq!(
        ws.default_music,
        Some(global(0x203)),
        "ZNAM default music must be remapped"
    );
    assert_eq!(
        ws.lod_water_form,
        Some(global(0x204)),
        "NAM3 LOD water must be remapped"
    );
    assert!(
        climates.values().any(|c| *c == global(0x201)),
        "CNAM climate must be remapped before it is indexed; got {climates:?}"
    );
}

/// #3506 (FO3-2026-08-27-D3-01) — the `DATA` byte's two bit layouts.
///
/// The docblock on `WorldspaceRecord` used to carry the TES5 *names* at
/// positions one bit below their TES5 values, which was wrong for both
/// families at once. `worldspace_flags::{tes4, tes5}` is now the map;
/// this pins the part of it that actually bit on real data, so a
/// "simplification" back to one flat list fails here rather than in a
/// renderer months later.
#[test]
fn worldspace_data_flag_layouts_differ_between_tes4_and_tes5() {
    use super::super::worldspace_flags::{tes4, tes5};

    // The only two bits the families agree on.
    assert_eq!(tes4::SMALL_WORLD, tes5::SMALL_WORLD);
    assert_eq!(tes4::NO_FAST_TRAVEL, tes5::NO_FAST_TRAVEL);

    // …and the one that made the old list wrong: `No LOD Water` sits at
    // 0x10 on TES4 and 0x08 on TES5, where TES4 has nothing named.
    assert_ne!(tes4::NO_LOD_WATER, tes5::NO_LOD_WATER);
    assert_eq!(tes4::NO_LOD_WATER, tes5::NO_LANDSCAPE);

    // Live `Fallout3.esm` census bytes (FO3 is TES4-layout). MegatonWorld
    // is the one that falsifies the old reading: 0x51 decoded with the
    // TES5 names would claim "no sky" for an exterior that renders one.
    let megaton = 0x51u8;
    assert_ne!(megaton & tes4::SMALL_WORLD, 0);
    assert_ne!(
        megaton & tes4::NO_LOD_WATER,
        0,
        "0x10 is No LOD Water on FO3 — a crater settlement with no distant water plane"
    );
    assert_eq!(
        megaton & tes5::NO_SKY,
        0,
        "0x20 (TES5 No Sky) is not set at all; the old docblock reached it by shifting"
    );

    // The rest of the census: 0x11 on CitadelWorld / MonumentWorld /
    // WashMonTop / tLandscape, 0x13 on ParadiseFalls / TranquilityLane,
    // 0x03 on StatesmanRoofWorld, 0x00 on Wasteland. Every one of them
    // reads as Small World (+ No LOD Water, + Can't Fast Travel) under
    // TES4; none of them sets a TES5-only high bit.
    for flags in [0x11u8, 0x13, 0x03, 0x00] {
        assert_eq!(
            flags & (tes5::FIXED_DIMENSIONS | tes5::NO_GRASS),
            0,
            "no FO3 worldspace sets the TES5-only high bits"
        );
    }
}

/// #4076 — a type-1 world-children group whose declared `total_size`
/// overruns the enclosing top-level GRUP must not read past that parent.
///
/// #3721 added the `.min(parent_end)` clamp and threaded it through all 13
/// `bounded_group_content_end` sites. `parse_wrld_group` was the one
/// production caller still on the raw `group_content_end` for a group it
/// then recurses into, so it kept the pre-#3721 behaviour.
///
/// **The assertion is on the cursor, and that is the point.** A content
/// assertion does not catch this: the next top-level group is a type-0
/// GRUP, so the runaway walker hits `_ => skip_group` and files nothing —
/// it just silently *consumes* it. Nothing is mis-attributed and nothing
/// errors; the damage is that `parse_wrld_group` returns with the cursor
/// parked past its own group. `records/mod.rs`'s dispatcher does not
/// re-seek after a walker returns — it reads the next header from wherever
/// the arm left the cursor — so every remaining top-level group is lost.
/// An earlier draft of this test asserted on cell attribution and passed
/// with the clamp removed, which is how that was found.
#[test]
fn world_children_group_cannot_overrun_its_top_level_parent() {
    let wrld_a = 0x0000_1000;
    let cell_a = 0x0000_1001;

    fn xclc(x: i32, y: i32) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&x.to_le_bytes());
        v.extend_from_slice(&y.to_le_bytes());
        v
    }

    let a = build_wrld_record(wrld_a, &[(b"EDID", b"WorldA\0".to_vec())]);
    let own_cell = build_cell_record(
        cell_a,
        &[(b"EDID", b"AOwn\0".to_vec()), (b"XCLC", xclc(7, 9))],
    );

    // A's children group, with a deliberately inflated `total_size`.
    let mut children = Vec::new();
    children.extend_from_slice(b"GRUP");
    children.extend_from_slice(&4096u32.to_le_bytes()); // lie: far past the parent
    children.extend_from_slice(&wrld_a.to_le_bytes());
    children.extend_from_slice(&1u32.to_le_bytes()); // world children
    children.extend_from_slice(&[0u8; 8]);
    children.extend_from_slice(&own_cell);

    // The top-level GRUP that owns A — its own size is honest.
    let top = build_wrld_group(&[a, children]);
    let top_len = top.len();

    // A second top-level group follows in the stream, standing in for the
    // rest of the file the dispatcher still has to walk.
    let next_top = build_wrld_group(&[build_cell_record(
        0x0000_2001,
        &[
            (b"EDID", b"NextGroupCell\0".to_vec()),
            (b"XCLC", xclc(1, 1)),
        ],
    )]);

    let mut buf = top;
    buf.extend_from_slice(&next_top);

    let mut reader = EsmReader::new(&buf);
    let gh = reader
        .read_group_header()
        .expect("top-level WRLD group header");
    let end = reader.group_content_end(&gh);
    assert_eq!(end, top_len, "the top-level group's own size is honest");

    let mut exterior = HashMap::new();
    let mut worldspaces = HashMap::new();
    let mut climates = HashMap::new();
    let mut persistent = HashMap::new();
    super::super::wrld::parse_wrld_group(
        &mut reader,
        end,
        &mut exterior,
        &mut persistent,
        &mut worldspaces,
        &mut climates,
        crate::esm::reader::GameKind::Skyrim,
    )
    .expect("parse_wrld_group");

    assert!(
        reader.position() <= end,
        "parse_wrld_group returned with the cursor at {}, past its own \
         top-level group's end at {end}. The dispatcher reads the next \
         top-level header from wherever the walker left off, so every \
         remaining group in the file is lost (#4076).",
        reader.position(),
    );

    // The clamp bounds the walk; it must not truncate A's own content.
    let own = persistent
        .get("worlda")
        .expect("A's own CELL must still be indexed");
    assert_eq!(own.form_id, cell_a);
}

/// #4644 — the skip arms of `parse_wrld_group` used to call the unclamped
/// `skip_group`, so an overrunning child GRUP landing in the `_` (unexpected
/// type) arm moved the cursor past the parent's own end. The clamp must
/// land exactly on the parent end, keeping the top-level dispatcher in
/// sync — and the skip arm must not swallow the WRLD record that follows
/// within the parent.
#[test]
fn overrunning_child_grup_in_a_skip_arm_seeks_to_parent_end() {
    // A WRLD record to index, then an unexpected-type child GRUP whose
    // declared total_size claims far more than the parent has left.
    let wrld = build_wrld_record(0x0003_0405, &[(b"EDID", b"SkipArmClampWorld".to_vec())]);
    // Child GRUP, group_type 99 (no arm), total_size deliberately
    // overruns the enclosing group: header (24) + declared content.
    let mut child = Vec::new();
    child.extend_from_slice(b"GRUP");
    child.extend_from_slice(&50_000u32.to_le_bytes()); // total_size — lies
    child.extend_from_slice(&0xDEAD_u32.to_le_bytes()); // label
    child.extend_from_slice(&99u32.to_le_bytes()); // group_type — unexpected
    child.extend_from_slice(&[0u8; 8]);

    let mut group = Vec::new();
    let content_len = wrld.len() + child.len();
    group.extend_from_slice(b"GRUP");
    group.extend_from_slice(&((24 + content_len) as u32).to_le_bytes());
    group.extend_from_slice(b"WRLD");
    group.extend_from_slice(&0u32.to_le_bytes());
    group.extend_from_slice(&[0u8; 8]);
    group.extend_from_slice(&wrld);
    group.extend_from_slice(&child);

    let mut reader = EsmReader::new(&group);
    let gh = reader.read_group_header().expect("WRLD group header");
    let end = reader.group_content_end(&gh);
    let mut exterior = HashMap::new();
    let mut worldspaces = HashMap::new();
    let mut climates = HashMap::new();
    let mut persistent = HashMap::new();
    super::super::wrld::parse_wrld_group(
        &mut reader,
        end,
        &mut exterior,
        &mut persistent,
        &mut worldspaces,
        &mut climates,
        crate::esm::reader::GameKind::Skyrim,
    )
    .expect("parse_wrld_group");

    assert_eq!(
        reader.position(),
        end,
        "the skip arm must clamp to the parent end, not the child's declared size"
    );
    assert!(
        worldspaces.contains_key("skiparmclampworld"),
        "the WRLD preceding the overrunning child must still be indexed"
    );
}

/// #5374 / #5516 — the pre-FO3 inherit-all stamp, pinned at the parse
/// boundary: an Oblivion child (WNAM set, no PNAM on disk) comes out
/// with the inherit-all word `0x1B` (LAND|LOD|WATER|CLIMATE) so the
/// bit-gated walks resolve its parent's water/climate/LOD with no
/// second, game-aware walk at the consumer side. A root stays 0, and
/// an authored zero PNAM on FO3+ stays a real zero — the stamp is
/// Oblivion-only.
#[test]
fn oblivion_child_gets_the_inherit_all_stamp_and_eras_stay_real() {
    let parent = build_wrld_record(
        0x0000_0100,
        &[
            (b"EDID", b"Tamriel\0".to_vec()),
            (b"NAM2", 0x0000_00ABu32.to_le_bytes().to_vec()),
        ],
    );
    let child = build_wrld_record(
        0x0000_0200,
        &[
            (b"EDID", b"ICMarketDistrict\0".to_vec()),
            // WNAM — the parent FormID. Oblivion authors no PNAM.
            (b"WNAM", 0x0000_0100u32.to_le_bytes().to_vec()),
        ],
    );
    let group = build_wrld_group(&[parent, child]);

    // Oblivion: child stamped 0x1B, root untouched.
    let (worldspaces, _, _, _) =
        parse_synthetic_wrld_for_game(&group, crate::esm::reader::GameKind::Oblivion);
    assert_eq!(
        worldspaces["icmarketdistrict"].parent_flags, 0x1B,
        "an Oblivion child with no PNAM carries the inherit-all word"
    );
    assert_eq!(
        worldspaces["tamriel"].parent_flags, 0,
        "a root worldspace is never stamped"
    );

    // The same buffer as Skyrim: the child's authored zero PNAM stays a
    // real zero — the stamp must not leak across eras.
    let (worldspaces, _, _, _) =
        parse_synthetic_wrld_for_game(&group, crate::esm::reader::GameKind::Skyrim);
    assert_eq!(
        worldspaces["icmarketdistrict"].parent_flags, 0,
        "FO3+ authored-zero PNAM is genuine (no inherit-all)"
    );
}

/// #5505 on the real corpus: after the pass, every LAND-less cell of
/// BrumaWorld / AnvilWorld / SkingradWorld that Tamriel has LAND under takes
/// it, and no cell of Tamriel itself changes. The audit counted 1,043
/// LAND-less child cells with the parent's LAND under 1,040 of them.
///
///   cargo test -p byroredux-plugin oblivion_children_inherit -- --ignored
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn oblivion_children_inherit_their_parents_land() {
    let path = crate::esm::test_paths::oblivion_esm();
    if !path.is_file() {
        crate::esm::test_paths::require_or_skip(&format!("{path:?}"));
        return;
    }
    let data = std::fs::read(&path).unwrap();
    let mut cells = crate::esm::records::parse_esm(&data).expect("Oblivion.esm parses").cells;
    let tamriel_before: usize = cells.exterior_cells["tamriel"].values().filter(|c| c.landscape.is_some()).count();
    let landless = |cells: &EsmCellIndex, world: &str| {
        cells.exterior_cells[world].values().filter(|c| c.landscape.is_none()).count()
    };
    let bruma_before = landless(&cells, "brumaworld");
    assert_eq!(cells.exterior_cells["brumaworld"].len() - bruma_before, 13, "Bruma authors 13 LAND cells");

    let filled = cells.inherit_parent_landscapes();
    eprintln!("filled {filled} cells; BrumaWorld LAND-less {bruma_before} -> {}", landless(&cells, "brumaworld"));
    assert!(filled >= 1_000, "the audit counted ~1,040 fillable cells, got {filled}");
    assert!(landless(&cells, "brumaworld") < bruma_before);
    assert_eq!(
        cells.exterior_cells["tamriel"].values().filter(|c| c.landscape.is_some()).count(),
        tamriel_before,
        "the parent itself is untouched"
    );
}

/// #6047 — an EDID-less WRLD used to leave the previous worldspace's name
/// current, so its type-1 children group merged into that worldspace's
/// cell map. Its children must be skipped instead.
#[test]
fn edid_less_wrld_children_are_not_filed_under_the_previous_worldspace() {
    fn exterior_children(wrld_fid: u32, cell_fid: u32, edid: &[u8], grid: (i32, i32)) -> Vec<u8> {
        let mut xclc = Vec::new();
        xclc.extend_from_slice(&grid.0.to_le_bytes());
        xclc.extend_from_slice(&grid.1.to_le_bytes());
        let cell = build_cell_record(cell_fid, &[(b"EDID", edid.to_vec()), (b"XCLC", xclc)]);
        let block = build_cell_children_group(0, 4, &build_cell_children_group(0, 5, &cell));
        build_world_children_group(wrld_fid, &block)
    }

    let buf = build_wrld_group(&[
        build_wrld_record(0x0000_3000, &[(b"EDID", b"WorldA\0".to_vec())]),
        exterior_children(0x0000_3000, 0x0000_3001, b"ACell\0", (1, 1)),
        build_wrld_record(0x0000_4000, &[(b"FULL", b"Nameless\0".to_vec())]),
        exterior_children(0x0000_4000, 0x0000_4001, b"Stray\0", (2, 2)),
    ]);
    let (worldspaces, _climates, exterior, _persistent) = parse_synthetic_wrld(&buf);

    assert_eq!(worldspaces.len(), 1, "only WorldA is indexable");
    let world_a = exterior.get("worlda").expect("WorldA's cells");
    assert!(world_a.contains_key(&(1, 1)));
    assert!(
        !world_a.contains_key(&(2, 2)),
        "the EDID-less WRLD's cell must not merge into WorldA"
    );
    assert_eq!(exterior.len(), 1);
}

/// #6043 — XCLC is `X s32, Y s32, Land Flags u8, unused[3]`; the flags byte
/// (Hide Quad 1–4 in bits 0–3) must survive, and an 8-byte XCLC reads 0.
#[test]
fn exterior_xclc_keeps_the_land_flags_byte() {
    fn xclc(x: i32, y: i32, tail: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&x.to_le_bytes());
        v.extend_from_slice(&y.to_le_bytes());
        v.extend_from_slice(tail);
        v
    }
    let cells = [
        build_cell_record(0x0000_5001, &[(b"XCLC", xclc(4, 4, &[0x0F, 0, 0, 0]))]),
        build_cell_record(0x0000_5002, &[(b"XCLC", xclc(5, 4, &[0x0C, 0xAB, 0xCD, 0xEF]))]),
        build_cell_record(0x0000_5003, &[(b"XCLC", xclc(6, 4, &[]))]),
    ]
    .concat();
    let block = build_cell_children_group(0, 4, &build_cell_children_group(0, 5, &cells));
    let buf = build_wrld_group(&[
        build_wrld_record(0x0000_5000, &[(b"EDID", b"Quads\0".to_vec())]),
        build_world_children_group(0x0000_5000, &block),
    ]);
    let (_worldspaces, _climates, exterior, _persistent) = parse_synthetic_wrld(&buf);
    let world = exterior.get("quads").expect("Quads cells");
    assert_eq!(world[&(4, 4)].land_flags, 0x0F);
    assert_eq!(world[&(5, 4)].land_flags, 0x0C);
    assert_eq!(world[&(6, 4)].land_flags, 0);
}

/// #6870 — Oblivion's `WRLD.SNAM` is the music category enum; the same bytes on another game are not.
#[test]
fn oblivion_snam_is_the_worldspace_music_category() {
    let wrld = build_wrld_record(
        0x0000_003C,
        &[(b"EDID", b"Tamriel\0".to_vec()), (b"SNAM", 1u32.to_le_bytes().to_vec())],
    );
    let buf = build_wrld_group(&[wrld]);
    let (worldspaces, ..) = parse_synthetic_wrld_for_game(&buf, crate::esm::reader::GameKind::Oblivion);
    assert_eq!(worldspaces.get("tamriel").unwrap().music_category, Some(1));
    let (worldspaces, ..) = parse_synthetic_wrld(&buf);
    assert_eq!(worldspaces.get("tamriel").unwrap().music_category, None);
}
