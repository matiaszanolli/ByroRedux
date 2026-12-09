//! CELL (interior + exterior cell) parsing tests.
//!
//! XCLW water height, RCLR regional color override, Skyrim extended
//! subrecords (FULL string, XCCM climate/region, XCLL directional ambient
//! cube), FNV XCLL color decode + 40-byte tail.

use super::super::walkers::parse_cell_group;
use super::super::*;

#[test]
fn parse_cell_xclw_populates_water_height() {
    // Regression: #397 — CELL XCLW (f32 water plane height) was
    // silently dropped by the walker, so flooded Ayleid ruins /
    // sewer interiors / coastal exteriors rendered without water.
    // Build an interior CELL record with EDID + DATA(interior) +
    // XCLW(10.0) and run it through `parse_cell_group`, which is
    // reachable directly once the CELL record is followed by no
    // further groups.
    let water_bytes = 10.0_f32.to_le_bytes();

    // Sub-record payload (type(4) + size(2) + bytes).
    let mut sub_data = Vec::new();
    let edid = "FloodedRuin\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x81); // interior + Show Sky / Behave Like Exterior.

    sub_data.extend_from_slice(b"XCLW");
    sub_data.extend_from_slice(&4u16.to_le_bytes());
    sub_data.extend_from_slice(&water_bytes);

    // CELL record (Tes5Plus layout — 24-byte header).
    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&0xDEADBEEFu32.to_le_bytes()); // form_id
    buf.extend_from_slice(&[0u8; 8]); // padding
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();

    assert_eq!(cells.len(), 1, "interior CELL must be registered");
    let cell = cells.get("floodedruin").expect("lowercase key");
    assert!(cell.is_interior);
    assert_eq!(cell.show_sky, Some(true));
    assert_eq!(
        cell.water_height,
        Some(10.0),
        "XCLW water height must flow through to CellData"
    );
    assert!(cell.water_height_is_explicit);
}

/// #2911 — 231 Fallout4.esm interiors omit EDID. They still need a stable
/// lookup identity and, critically, their following child GRUP must remain
/// attached so its REFR/ACHR/NAVM records are not discarded.
#[test]
fn parse_interior_without_edid_uses_form_id_identity_and_keeps_children() {
    let cell_form_id: u32 = 0x00AB_CDEF;
    let actor_form_id: u32 = 0x0012_3456;

    let mut cell_subs = Vec::new();
    cell_subs.extend_from_slice(b"DATA");
    cell_subs.extend_from_slice(&1u16.to_le_bytes());
    cell_subs.push(0x01); // is_interior; deliberately no EDID

    let mut cell = Vec::new();
    cell.extend_from_slice(b"CELL");
    cell.extend_from_slice(&(cell_subs.len() as u32).to_le_bytes());
    cell.extend_from_slice(&0u32.to_le_bytes());
    cell.extend_from_slice(&cell_form_id.to_le_bytes());
    cell.extend_from_slice(&[0u8; 8]);
    cell.extend_from_slice(&cell_subs);

    let mut actor_subs = Vec::new();
    actor_subs.extend_from_slice(b"NAME");
    actor_subs.extend_from_slice(&4u16.to_le_bytes());
    actor_subs.extend_from_slice(&0x0000_0007u32.to_le_bytes());
    actor_subs.extend_from_slice(b"DATA");
    actor_subs.extend_from_slice(&24u16.to_le_bytes());
    actor_subs.extend_from_slice(&[0u8; 24]);
    let mut actor = Vec::new();
    actor.extend_from_slice(b"ACHR");
    actor.extend_from_slice(&(actor_subs.len() as u32).to_le_bytes());
    actor.extend_from_slice(&0u32.to_le_bytes());
    actor.extend_from_slice(&actor_form_id.to_le_bytes());
    actor.extend_from_slice(&[0u8; 8]);
    actor.extend_from_slice(&actor_subs);

    let mut child_group = Vec::new();
    child_group.extend_from_slice(b"GRUP");
    child_group.extend_from_slice(&((24 + actor.len()) as u32).to_le_bytes());
    child_group.extend_from_slice(&cell_form_id.to_le_bytes());
    child_group.extend_from_slice(&8u32.to_le_bytes());
    child_group.extend_from_slice(&[0u8; 8]);
    child_group.extend_from_slice(&actor);
    cell.extend_from_slice(&child_group);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &cell,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        cell.len(),
        &mut cells,
        crate::esm::reader::GameKind::Fallout4,
    )
    .unwrap();

    let parsed = cells
        .get("cell_00abcdef")
        .expect("FormID fallback must be a stable lowercase map key");
    assert_eq!(parsed.editor_id, "cell_00ABCDEF");
    assert_eq!(parsed.form_id, cell_form_id);
    assert_eq!(parsed.show_sky, Some(false));
    assert_eq!(parsed.references.len(), 1);
    assert_eq!(parsed.references[0].form_id, actor_form_id);
}

/// Regression: #3728 (ESM-2026-08-30-D5-01), rebuilt under #4169 —
/// a REFR's Persistent (8) / Temporary (9) / Visible Distant (10) group
/// membership must survive onto its `PlacedRef`, not be discarded at parse
/// time.
///
/// The original fixture built the three groups as *direct children of the
/// CELL*, which is a shape that occurs zero times in shipped content: a
/// parent→child GRUP census of Oblivion, FNV, Skyrim SE and Fallout 4
/// finds 8/9/10 exclusively nested inside a type-6 `Cell Children`
/// container, and no placement record directly inside a type 6. Because
/// the walker only ever mis-stamped placements it reached *through* a
/// type-6 container, the flat fixture exercised the one path the bug
/// could not reach — it stayed green for the whole life of the defect
/// while every placement in every real master was stamped `6`.
///
/// This fixture uses the real nesting, so the assertions below fail
/// against the pre-#4169 walker.
#[test]
fn persistent_and_temporary_refrs_carry_distinct_group_type() {
    let cell_form_id: u32 = 0x00AB_CDEF;
    let temp_refr_form: u32 = 0x0000_1111;
    let persistent_refr_form: u32 = 0x0000_2222;
    let distant_refr_form: u32 = 0x0000_3333;

    let mut cell_subs = Vec::new();
    cell_subs.extend_from_slice(b"DATA");
    cell_subs.extend_from_slice(&1u16.to_le_bytes());
    cell_subs.push(0x01); // is_interior

    let mut cell = Vec::new();
    cell.extend_from_slice(b"CELL");
    cell.extend_from_slice(&(cell_subs.len() as u32).to_le_bytes());
    cell.extend_from_slice(&0u32.to_le_bytes());
    cell.extend_from_slice(&cell_form_id.to_le_bytes());
    cell.extend_from_slice(&[0u8; 8]);
    cell.extend_from_slice(&cell_subs);

    let build_refr = |form_id: u32| -> Vec<u8> {
        let mut subs = Vec::new();
        subs.extend_from_slice(b"NAME");
        subs.extend_from_slice(&4u16.to_le_bytes());
        subs.extend_from_slice(&0x0000_0007u32.to_le_bytes()); // base form (STAT etc.)
        subs.extend_from_slice(b"DATA");
        subs.extend_from_slice(&24u16.to_le_bytes());
        subs.extend_from_slice(&[0u8; 24]);
        let mut record = Vec::new();
        record.extend_from_slice(b"REFR");
        record.extend_from_slice(&(subs.len() as u32).to_le_bytes());
        record.extend_from_slice(&0u32.to_le_bytes());
        record.extend_from_slice(&form_id.to_le_bytes());
        record.extend_from_slice(&[0u8; 8]);
        record.extend_from_slice(&subs);
        record
    };

    let wrap_child_group = |group_type: u32, record: &[u8]| -> Vec<u8> {
        let mut group = Vec::new();
        group.extend_from_slice(b"GRUP");
        group.extend_from_slice(&((24 + record.len()) as u32).to_le_bytes());
        group.extend_from_slice(&cell_form_id.to_le_bytes());
        group.extend_from_slice(&group_type.to_le_bytes());
        group.extend_from_slice(&[0u8; 8]);
        group.extend_from_slice(record);
        group
    };

    // The real topology: CELL → GRUP 6 → { GRUP 8, GRUP 9, GRUP 10 }.
    let mut children = Vec::new();
    children.extend_from_slice(&wrap_child_group(8, &build_refr(persistent_refr_form)));
    children.extend_from_slice(&wrap_child_group(9, &build_refr(temp_refr_form)));
    children.extend_from_slice(&wrap_child_group(10, &build_refr(distant_refr_form)));
    cell.extend_from_slice(&wrap_child_group(6, &children));

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &cell,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        cell.len(),
        &mut cells,
        crate::esm::reader::GameKind::Fallout4,
    )
    .unwrap();

    let parsed = cells.get("cell_00abcdef").expect("FormID fallback key");
    assert_eq!(parsed.references.len(), 3);

    let group_of = |form_id: u32| -> u8 {
        parsed
            .references
            .iter()
            .find(|r| r.form_id == form_id)
            .unwrap_or_else(|| panic!("REFR 0x{form_id:08X} must be present"))
            .group_type
    };

    assert_eq!(
        group_of(persistent_refr_form),
        8,
        "persistent REFR must carry group_type 8"
    );
    assert_eq!(
        group_of(temp_refr_form),
        9,
        "temporary REFR must carry group_type 9"
    );
    assert_eq!(
        group_of(distant_refr_form),
        10,
        "visible-distant REFR must carry group_type 10"
    );

    // The container type must never survive onto a placement. This is the
    // assertion the pre-#4169 walker fails on all three: it stamped the
    // outer container's 6 on everything it reached.
    assert!(
        parsed.references.iter().all(|r| r.group_type != 6),
        "group_type 6 is the Cell Children container, not a membership value: {:?}",
        parsed
            .references
            .iter()
            .map(|r| (r.form_id, r.group_type))
            .collect::<Vec<_>>()
    );
}

/// Regression: #970 / OBL-D3-NEW-06 — Oblivion CELL RCLR
/// (3-byte RGB regional tint) was silently dropped by the walker;
/// editor-authored cell-level colour overrides never surfaced to
/// the downstream renderer. The audit's typical authoring site is
/// Oblivion exterior cells but the parse arm is cross-game (rare
/// in vanilla, modder-portable).
#[test]
fn parse_cell_rclr_populates_regional_color_override() {
    let mut sub_data = Vec::new();
    let edid = "OblivionFog\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01); // is_interior

    // RCLR = 3 bytes RGB.
    sub_data.extend_from_slice(b"RCLR");
    sub_data.extend_from_slice(&3u16.to_le_bytes());
    sub_data.extend_from_slice(&[0x40, 0x80, 0xC0]); // tint = (64, 128, 192)

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&0xDEAD_BEEFu32.to_le_bytes()); // form_id
    buf.extend_from_slice(&[0u8; 8]); // padding
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();

    let cell = cells.get("oblivionfog").expect("lowercase key");
    assert_eq!(
        cell.regional_color_override,
        Some([0x40, 0x80, 0xC0]),
        "RCLR must populate regional_color_override on CellData"
    );
}

/// Companion: a CELL without RCLR keeps `regional_color_override =
/// None`. Pins that the parse path doesn't fabricate a default value.
#[test]
fn parse_cell_without_rclr_leaves_regional_color_override_none() {
    let mut sub_data = Vec::new();
    let edid = "NoRclrCell\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xCAFE_BABEu32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();
    assert!(
        cells
            .get("norclrcell")
            .unwrap()
            .regional_color_override
            .is_none()
    );
}

#[test]
fn parse_cell_skyrim_extended_subrecords() {
    // Regression: #356 — Skyrim CELL extended sub-records were
    // dropped on the walker's `_` arm. Build an interior CELL with
    // every extended FormID + a 3-entry XCLR region list and assert
    // they all flow through to `CellData`.
    let mut sub_data = Vec::new();
    let edid = "SkyrimRoom\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01); // is_interior

    // Helper to append a 4-byte FormID sub-record.
    fn push_form_sub(out: &mut Vec<u8>, ty: &[u8; 4], form_id: u32) {
        out.extend_from_slice(ty);
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&form_id.to_le_bytes());
    }
    push_form_sub(&mut sub_data, b"XCIM", 0x000A1234); // image space
    push_form_sub(&mut sub_data, b"XCWT", 0x000B5678); // water type
    push_form_sub(&mut sub_data, b"XCAS", 0x000C9ABC); // acoustic space
    push_form_sub(&mut sub_data, b"XCMO", 0x000DEF01); // music type
    push_form_sub(&mut sub_data, b"XLCN", 0x000E2345); // location
    // #4173 — XEZN encounter zone: the CELL-side half of the ECZN pair.
    push_form_sub(&mut sub_data, b"XEZN", 0x000F6789); // encounter zone

    // XCLR: variable-length packed FormID array — three entries.
    let regions = [0x111u32, 0x222u32, 0x333u32];
    sub_data.extend_from_slice(b"XCLR");
    sub_data.extend_from_slice(&(regions.len() as u16 * 4).to_le_bytes());
    for r in regions {
        sub_data.extend_from_slice(&r.to_le_bytes());
    }

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&0xCAFEBABEu32.to_le_bytes()); // form_id
    buf.extend_from_slice(&[0u8; 8]); // padding
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();

    let cell = cells.get("skyrimroom").expect("interior CELL present");
    assert_eq!(cell.image_space_form, Some(0x000A1234));
    assert_eq!(cell.water_type_form, Some(0x000B5678));
    assert_eq!(cell.acoustic_space_form, Some(0x000C9ABC));
    assert_eq!(cell.music_type_form, Some(0x000DEF01));
    assert_eq!(cell.location_form, Some(0x000E2345));
    assert_eq!(
        cell.encounter_zone_form,
        Some(0x000F6789),
        "XEZN must populate the encounter-zone link (#4173)"
    );
    assert_eq!(cell.regions, vec![0x111, 0x222, 0x333]);
    // Sanity: `water_height` stays None because no XCLW present.
    assert_eq!(cell.water_height, None);
}

/// #7121 — FO76's `XCRI` has u64 counts, 8-byte meshes and 16-byte references
/// (`wbDefinitionsFO76.pas:8069-8085`); read at FO4's shape it mismatched and
/// was dropped on every vanilla cell.
#[test]
fn parse_cell_fo76_xcri_reads_its_wide_entries() {
    let mut sub_data = Vec::new();
    let edid = b"Fo76PrecombineInterior\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid);
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01); // interior
    sub_data.extend_from_slice(b"XCRI");
    sub_data.extend_from_slice(&((16 + 8 + 16) as u16).to_le_bytes());
    sub_data.extend_from_slice(&1u64.to_le_bytes()); // mesh count
    sub_data.extend_from_slice(&2u64.to_le_bytes()); // ref count (2 members / entry)
    sub_data.extend_from_slice(&0x0000_0BEEu32.to_le_bytes()); // mesh hash
    sub_data.extend_from_slice(&[0xAA; 4]); // unknown
    sub_data.extend_from_slice(&0x0100_0101u32.to_le_bytes()); // ref form id
    sub_data.extend_from_slice(&[0xBB; 4]); // unknown
    sub_data.extend_from_slice(&0x0000_0BEEu32.to_le_bytes()); // its combined mesh
    sub_data.extend_from_slice(&[0xCC; 4]); // unknown

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0x0100_0010u32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader =
        crate::esm::reader::EsmReader::with_variant(&buf, crate::esm::reader::EsmVariant::Tes5Plus);
    reader.set_form_id_remap(crate::esm::reader::FormIdRemap::regular(2, vec![0]));
    let mut cells = HashMap::new();
    parse_cell_group(&mut reader, buf.len(), &mut cells, crate::esm::reader::GameKind::Fallout76).unwrap();

    let cell = cells.get("fo76precombineinterior").expect("CELL indexed");
    assert_eq!(cell.precombined_mesh_hashes, vec![0x0000_0BEE]);
    assert_eq!(cell.absorbed_ref_bakes, vec![(0x0200_0101, 0x0000_0BEE)]);
}

/// #2698 / #5484 — interior CELL XCRI pair entries must be promoted into
/// the same global FormID space as the REFR record headers they suppress,
/// and each pair must keep its combined-mesh hash (the per-bake un-skip
/// key). Raw self index 1 is loaded at slot 2 so an identity-only
/// implementation fails this fixture. The XPRI sibling stays empty: XPRI
/// is the previs participant list, not the baked-ref list (#5484).
#[test]
fn parse_cell_xcri_pairs_remap_and_keep_their_bake_hash() {
    let mut sub_data = Vec::new();
    let edid = b"DlcPrecombineInterior\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid);
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01); // interior
    // XCRI: 1 mesh hash, 2×1 entries (xEdit counts both struct members).
    sub_data.extend_from_slice(b"XCRI");
    let xcri_len = 8 + 4 + 8;
    sub_data.extend_from_slice(&(xcri_len as u16).to_le_bytes());
    sub_data.extend_from_slice(&1u32.to_le_bytes()); // mesh count
    sub_data.extend_from_slice(&2u32.to_le_bytes()); // ref count (2 members/entry)
    sub_data.extend_from_slice(&0x0000_0BEEu32.to_le_bytes()); // mesh hash
    sub_data.extend_from_slice(&0x0100_0101u32.to_le_bytes()); // ref form id
    sub_data.extend_from_slice(&0x0000_0BEEu32.to_le_bytes()); // its bake hash
    // XPRI names a previs participant — must NOT land in the baked set.
    sub_data.extend_from_slice(b"XPRI");
    sub_data.extend_from_slice(&8u16.to_le_bytes());
    sub_data.extend_from_slice(&0x0100_0102u32.to_le_bytes());
    sub_data.extend_from_slice(&0x0100_0103u32.to_le_bytes());

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0x0100_0010u32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader =
        crate::esm::reader::EsmReader::with_variant(&buf, crate::esm::reader::EsmVariant::Tes5Plus);
    reader.set_form_id_remap(crate::esm::reader::FormIdRemap::regular(2, vec![0]));
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        buf.len(),
        &mut cells,
        crate::esm::reader::GameKind::Fallout4,
    )
    .unwrap();

    let cell = cells.get("dlcprecombineinterior").expect("CELL indexed");
    assert_eq!(
        cell.precombined_mesh_hashes,
        vec![0x0000_0BEE],
        "the XCRI mesh half must decode",
    );
    assert_eq!(
        cell.absorbed_ref_bakes,
        vec![(0x0200_0101, 0x0000_0BEE)],
        "the XCRI pair must remap its ref into global space and keep \
         its bake hash un-remapped (it is a mesh key, not a FormID)",
    );
    assert!(
        !cell
            .absorbed_ref_bakes
            .iter()
            .any(|(fid, _)| *fid == 0x0100_0101),
        "un-remapped local form id must not appear"
    );
    assert!(
        !cell
            .absorbed_ref_bakes
            .iter()
            .any(|(fid, _)| *fid == 0x0100_0102 || *fid == 0x0100_0103),
        "XPRI entries are previs participants, not baked refs (#5484)"
    );
}

/// Regression for #624 / SK-D6-NEW-02. Skyrim cells DO ship FULL —
/// `WhiterunBanneredMare` carries `"The Bannered Mare"` per UESP. The
/// pre-fix walker dropped FULL on the catch-all `_` arm, so the
/// display name was lost. This test builds a non-localized CELL
/// record with an inline FULL and asserts the new
/// `CellData.display_name` field surfaces it.
#[test]
fn parse_cell_full_inline_zstring_populates_display_name() {
    // Non-localized plugin path — explicit clear via guard so any
    // earlier test that set the lstring flag can't leak through.
    use crate::esm::records::common::LocalizedPluginGuard;
    let _guard = LocalizedPluginGuard::new(false);

    let mut sub_data = Vec::new();
    let edid = "WhiterunBanneredMare\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    let full = "The Bannered Mare\0";
    sub_data.extend_from_slice(b"FULL");
    sub_data.extend_from_slice(&(full.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(full.as_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01); // is_interior

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&0xDEADBEEFu32.to_le_bytes()); // form_id
    buf.extend_from_slice(&[0u8; 8]); // padding
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();

    let cell = cells
        .get("whiterunbanneredmare")
        .expect("interior CELL present");
    assert_eq!(
        cell.display_name.as_deref(),
        Some("The Bannered Mare"),
        "FULL must surface on CellData.display_name (#624)"
    );
}

/// Companion to the FULL test — a localized plugin's 4-byte FULL
/// payload is a STRINGS-table index. Until the real loader lands
/// (#348 Phase 2), `read_lstring_or_zstring` renders it as a
/// `<lstring 0xNNNNNNNN>` placeholder. Pin that behaviour so a
/// future loader integration can flip the assertion to the resolved
/// string without a separate audit pass.
#[test]
fn parse_cell_full_lstring_index_renders_as_placeholder() {
    use crate::esm::records::common::LocalizedPluginGuard;
    let _guard = LocalizedPluginGuard::new(true);

    let mut sub_data = Vec::new();
    let edid = "DragonsreachJarl\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    // Localized FULL: 4-byte LE u32 = STRINGS-table index 0x00012345.
    sub_data.extend_from_slice(b"FULL");
    sub_data.extend_from_slice(&4u16.to_le_bytes());
    sub_data.extend_from_slice(&0x00012345u32.to_le_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xCAFEFEEDu32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();

    let cell = cells
        .get("dragonsreachjarl")
        .expect("interior CELL present");
    assert_eq!(
        cell.display_name.as_deref(),
        Some("<lstring 0x00012345>"),
        "localized FULL must render as the lstring placeholder until #348 Phase 2"
    );
}

#[test]
fn parse_cell_without_skyrim_extras_leaves_them_default() {
    // Sibling check for the new arms — a CELL with only EDID + DATA
    // must keep every extended FormID at None and `regions` empty.
    // Catches a regression where one of the new arms accidentally
    // captures another sub-record's payload.
    let mut sub_data = Vec::new();
    let edid = "BareRoom\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0x42u32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();

    let cell = cells.get("bareroom").expect("interior CELL present");
    assert_eq!(cell.image_space_form, None);
    assert_eq!(cell.water_type_form, None);
    assert_eq!(cell.acoustic_space_form, None);
    assert_eq!(cell.music_type_form, None);
    assert_eq!(cell.music_type_enum, None);
    assert_eq!(cell.climate_override, None);
    assert_eq!(cell.location_form, None);
    assert!(cell.regions.is_empty());
}

/// #693 / O3-N-05 — pre-Skyrim interior cells (Oblivion / FO3 /
/// FNV) carry XCMT (1-byte enum: 0=Default, 1=Public, 2=Dungeon,
/// 3=None) instead of the FormID-based XCMO. The walker dropped
/// XCMT on the catch-all `_` arm, so every interior music type
/// across the entire pre-Skyrim ESM library was lost.
#[test]
fn parse_cell_tes4_xcmt_populates_music_type_enum() {
    // 1-byte XCMT payload; value = 2 (Dungeon).
    let mut sub_data = Vec::new();
    let edid = "AyleidRuin\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01); // is_interior
    sub_data.extend_from_slice(b"XCMT");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x02); // Dungeon

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xCAFE_BABEu32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    // Tes5Plus covers FO3 / FNV which both author XCMT despite
    // their 24-byte header (the audit groups them with Oblivion as
    // the pre-Skyrim cohort that uses XCMT). Oblivion's 20-byte
    // header is structurally tested elsewhere; the XCMT sub-record
    // parses identically across variants.
    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();

    let cell = cells.get("ayleidruin").expect("interior CELL present");
    assert_eq!(cell.music_type_enum, Some(0x02));
    // Sanity: the FormID-based slot stays None when only XCMT is present.
    assert_eq!(cell.music_type_form, None);
}

/// Parse one interior CELL carrying a single `XCCM` (4-byte FormID) under
/// `game` and return the resulting `CellData`.
fn parse_interior_cell_with_xccm(game: crate::esm::reader::GameKind, form: u32) -> CellData {
    let mut sub_data = Vec::new();
    let edid = "BossArena\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01);
    sub_data.extend_from_slice(b"XCCM");
    sub_data.extend_from_slice(&4u16.to_le_bytes());
    sub_data.extend_from_slice(&form.to_le_bytes());

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    let variant = if game == crate::esm::reader::GameKind::Oblivion {
        crate::esm::reader::EsmVariant::Oblivion
    } else {
        crate::esm::reader::EsmVariant::Tes5Plus
    };
    if variant == crate::esm::reader::EsmVariant::Oblivion {
        buf.extend_from_slice(&[0u8; 4]);
    } else {
        buf.extend_from_slice(&[0u8; 8]);
    }
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(&buf, variant);
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(&mut reader, end, &mut cells, game).unwrap();
    cells.remove("bossarena").expect("interior CELL present")
}

/// #693 / O3-N-05 — on Oblivion and FO3 / FNV `XCCM` is a per-cell CLMT
/// override. Exercise both header variants through the interior walker;
/// the wrld.rs path shares the decode via `CellSubrecordFields::absorb`.
#[test]
fn parse_cell_oblivion_fo3nv_xccm_populates_climate_override() {
    for game in [
        crate::esm::reader::GameKind::Oblivion,
        crate::esm::reader::GameKind::Fallout3NV,
    ] {
        let cell = parse_interior_cell_with_xccm(game, 0x0001_A2B3);
        assert_eq!(cell.climate_override, Some(0x0001_A2B3), "{game:?}");
        assert_eq!(cell.sky_region, None, "{game:?}");
    }
}

/// #5463 — on TES5 / FO4 the same tag is "Sky/Weather from Region" and
/// targets a REGN (xEdit `wbDefinitionsTES5.pas` / `wbDefinitionsFO4.pas`;
/// all 214 vanilla Skyrim.esm authors are interior cells naming a REGN).
/// It must not land in `climate_override`, which the exterior consumer
/// resolves against the CLMT map.
#[test]
fn parse_cell_tes5_fo4_xccm_is_a_region_not_a_climate() {
    for game in [
        crate::esm::reader::GameKind::Skyrim,
        crate::esm::reader::GameKind::Fallout4,
        crate::esm::reader::GameKind::Fallout76,
        crate::esm::reader::GameKind::Starfield,
    ] {
        let cell = parse_interior_cell_with_xccm(game, 0x000C_5857);
        assert_eq!(cell.sky_region, Some(0x000C_5857), "{game:?}");
        assert_eq!(cell.climate_override, None, "{game:?}");
    }
}

#[test]
fn parse_cell_skyrim_xcll_extracts_directional_ambient_cube() {
    // Regression: #367 (S6-05) — the 92-byte Skyrim XCLL's
    // bytes 40-71 (6×RGBA ambient cube + specular RGBA + fresnel
    // f32) were parsed-past and dropped. Build a synthetic 92-byte
    // XCLL with distinctive per-face colours and assert all six
    // slots round-trip along with the specular / fresnel fields.
    let mut xcll = Vec::with_capacity(92);

    // Bytes 0-7: Ambient RGBA + Directional RGBA (just need valid bytes).
    xcll.extend_from_slice(&[80, 82, 85, 0]); // ambient
    xcll.extend_from_slice(&[200, 195, 180, 0]); // directional
    // Bytes 8-11: Fog color RGBA (fog_near color).
    xcll.extend_from_slice(&[50, 55, 60, 0]);
    // Byte 11 == 0 is the alpha; already appended above.
    // Bytes 12-15: fog near (f32).
    xcll.extend_from_slice(&100.0f32.to_le_bytes());
    // Bytes 16-19: fog far (f32).
    xcll.extend_from_slice(&5000.0f32.to_le_bytes());
    // Bytes 20-23: directional rot X (i32, degrees).
    xcll.extend_from_slice(&(45i32).to_le_bytes());
    // Bytes 24-27: directional rot Y.
    xcll.extend_from_slice(&(30i32).to_le_bytes());
    // Bytes 28-31: directional fade (f32).
    xcll.extend_from_slice(&1.25f32.to_le_bytes());
    // Bytes 32-35: fog clip.
    xcll.extend_from_slice(&7500.0f32.to_le_bytes());
    // Bytes 36-39: fog power.
    xcll.extend_from_slice(&1.5f32.to_le_bytes());

    // Bytes 40-63: 6 × RGBA ambient cube. CK order: +X, -X, +Y, -Y, +Z, -Z.
    //   Face colors chosen so every byte is distinct — catches a
    //   wrong-stride / wrong-offset bug that shuffles the cube.
    //   (r=10, g=20, b=30) for +X, +10 per channel per face.
    for face in 0u8..6 {
        let base = (face * 10) + 10;
        xcll.push(base); // R
        xcll.push(base + 1); // G
        xcll.push(base + 2); // B
        xcll.push(0); // A (vanilla-zero)
    }

    // Bytes 64-67: specular RGBA (255, 200, 150, 128).
    xcll.extend_from_slice(&[255, 200, 150, 128]);
    // Bytes 68-71: fresnel power (f32).
    xcll.extend_from_slice(&2.5f32.to_le_bytes());
    // Bytes 72-75: fog far color RGBA.
    xcll.extend_from_slice(&[120, 130, 140, 0]);
    // Bytes 76-79: fog max (f32).
    xcll.extend_from_slice(&0.85f32.to_le_bytes());
    // Bytes 80-83: light fade begin.
    xcll.extend_from_slice(&500.0f32.to_le_bytes());
    // Bytes 84-87: light fade end.
    xcll.extend_from_slice(&800.0f32.to_le_bytes());
    // Bytes 88-91: per-field LGTM inheritance flags. This exact mask is
    // authored by WinterholdCollegeArchMageQuarters in Skyrim.esm.
    xcll.extend_from_slice(&0x079fu32.to_le_bytes());
    assert_eq!(xcll.len(), 92, "Skyrim XCLL must be 92 bytes");

    let mut sub_data = Vec::new();
    let edid = "SkyrimCave\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01); // interior

    sub_data.extend_from_slice(b"XCLL");
    sub_data.extend_from_slice(&(xcll.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(&xcll);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xCAFEu32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Skyrim,
    )
    .unwrap();

    let cell = cells.get("skyrimcave").expect("interior CELL present");
    let lit = cell.lighting.as_ref().expect("XCLL must populate lighting");

    // Directional ambient cube — all 6 faces extracted with the
    // expected distinctive RGB per face. Per-face bytes written as
    // (base, base+1, base+2, 0) come back as rgb = (base, base+1, base+2).
    let cube = lit
        .directional_ambient
        .expect("Skyrim XCLL must populate directional_ambient");
    for (face, rgb) in cube.iter().enumerate() {
        let base = (face as u8 * 10) + 10;
        assert!(
            (rgb[0] - base as f32 / 255.0).abs() < 1e-6,
            "face {face} R mismatch: got {}, expected {}",
            rgb[0],
            base as f32 / 255.0,
        );
        assert!(
            (rgb[1] - (base + 1) as f32 / 255.0).abs() < 1e-6,
            "face {face} G mismatch"
        );
        assert!(
            (rgb[2] - (base + 2) as f32 / 255.0).abs() < 1e-6,
            "face {face} B mismatch"
        );
    }

    // Specular + fresnel. Raw bytes [255, 200, 150, 128] → RGB.
    assert_eq!(
        lit.specular_color,
        Some([255.0 / 255.0, 200.0 / 255.0, 150.0 / 255.0])
    );
    assert_eq!(lit.specular_alpha, Some(128.0 / 255.0));
    assert_eq!(lit.fresnel_power, Some(2.5));

    // Pre-existing extended fields still ride along unchanged.
    assert_eq!(lit.directional_fade, Some(1.25));
    assert_eq!(lit.fog_clip, Some(7500.0));
    assert_eq!(lit.fog_power, Some(1.5));
    assert_eq!(lit.inheritance_flags, Some(0x079f));
    assert_eq!(lit.fog_max, Some(0.85));
    assert_eq!(lit.light_fade_begin, Some(500.0));
    assert_eq!(lit.light_fade_end, Some(800.0));
}

#[test]
fn parse_cell_starfield_xcll_decodes_volumetric_height_fog_tail() {
    // #1293 — Starfield's 108-byte XCLL diverges from the Skyrim
    // layout at offset 40: bytes 40-107 are a volumetric height-fog
    // model (xEdit SF1 `wbStruct(XCLL,'Lighting')`), NOT the Skyrim
    // ambient-cube / specular / fresnel. Build a synthetic 108-byte
    // XCLL and assert the SF fields land in `CellLighting.starfield`
    // (with the 40-55 fog-far/max/light-fade on the base fields), and
    // that the Skyrim-only ambient cube / specular / fresnel stay None.
    let mut xcll = Vec::with_capacity(108);
    xcll.extend_from_slice(&[80, 82, 85, 0]); // 0  ambient
    xcll.extend_from_slice(&[200, 195, 180, 0]); // 4  directional
    xcll.extend_from_slice(&[50, 55, 60, 0]); // 8  fog color near
    xcll.extend_from_slice(&100.0f32.to_le_bytes()); // 12 fog near
    xcll.extend_from_slice(&5000.0f32.to_le_bytes()); // 16 fog far
    xcll.extend_from_slice(&(45i32).to_le_bytes()); // 20 rot XY
    xcll.extend_from_slice(&(30i32).to_le_bytes()); // 24 rot Z
    xcll.extend_from_slice(&0.7f32.to_le_bytes()); // 28 gravity scale
    xcll.extend_from_slice(&7500.0f32.to_le_bytes()); // 32 fog clip
    xcll.extend_from_slice(&1.5f32.to_le_bytes()); // 36 fog power
    xcll.extend_from_slice(&[120, 130, 140, 0]); // 40 fog color far
    xcll.extend_from_slice(&0.85f32.to_le_bytes()); // 44 fog max
    xcll.extend_from_slice(&500.0f32.to_le_bytes()); // 48 light fade begin
    xcll.extend_from_slice(&800.0f32.to_le_bytes()); // 52 light fade end
    xcll.extend_from_slice(&[10, 11, 12, 0]); // 56 unknown color
    xcll.extend_from_slice(&(-20.0f32).to_le_bytes()); // 60 near height mid
    xcll.extend_from_slice(&24.0f32.to_le_bytes()); // 64 near height range
    xcll.extend_from_slice(&[30, 31, 32, 0]); // 68 fog color high near
    xcll.extend_from_slice(&[40, 41, 42, 0]); // 72 fog color high far
    xcll.extend_from_slice(&0.5f32.to_le_bytes()); // 76 high density scale
    xcll.extend_from_slice(&1.1f32.to_le_bytes()); // 80 fog near scale
    xcll.extend_from_slice(&1.2f32.to_le_bytes()); // 84 fog far scale
    xcll.extend_from_slice(&1.3f32.to_le_bytes()); // 88 fog high near scale
    xcll.extend_from_slice(&0.8f32.to_le_bytes()); // 92 fog high far scale
    xcll.extend_from_slice(&20.0f32.to_le_bytes()); // 96 far height mid
    xcll.extend_from_slice(&10.0f32.to_le_bytes()); // 100 far height range
    xcll.push(2); // 104 interior type = Space Cell
    xcll.extend_from_slice(&[0xAB, 0xAB, 0xAB]); // 105 unused (CK garbage)
    assert_eq!(xcll.len(), 108, "Starfield XCLL must be 108 bytes");

    let mut sub_data = Vec::new();
    let edid = "CydoniaInt\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01); // interior
    sub_data.extend_from_slice(b"XCLL");
    sub_data.extend_from_slice(&(xcll.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(&xcll);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xCAFEu32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Starfield,
    )
    .unwrap();

    let cell = cells.get("cydoniaint").expect("interior CELL present");
    let lit = cell.lighting.as_ref().expect("XCLL must populate lighting");

    // Shared head decodes as on every game.
    assert_eq!(lit.fog_near, 100.0);
    assert_eq!(lit.fog_far, 5000.0);
    // 32/36 fog clip/power are shared offsets.
    assert_eq!(lit.fog_clip, Some(7500.0));
    assert_eq!(lit.fog_power, Some(1.5));
    // 40-55 fog-far-colour / max / light-fade map onto the base fields.
    assert_eq!(
        lit.fog_far_color,
        Some([120.0 / 255.0, 130.0 / 255.0, 140.0 / 255.0])
    );
    assert_eq!(lit.fog_max, Some(0.85));
    assert_eq!(lit.light_fade_begin, Some(500.0));
    assert_eq!(lit.light_fade_end, Some(800.0));

    // Skyrim-only fields MUST stay None — Starfield has no ambient
    // cube / specular / fresnel, and byte 28 is gravity_scale not fade.
    assert!(
        lit.directional_ambient.is_none(),
        "SF XCLL has no Skyrim ambient cube"
    );
    assert!(lit.specular_color.is_none());
    assert!(lit.specular_alpha.is_none());
    assert!(lit.fresnel_power.is_none());
    assert!(
        lit.directional_fade.is_none(),
        "SF reuses byte 28 as gravity_scale"
    );

    // SF-specific volumetric height-fog tail.
    let sf = lit
        .starfield
        .as_ref()
        .expect("Starfield XCLL must populate .starfield");
    assert_eq!(sf.gravity_scale, 0.7);
    assert_eq!(sf.unknown_color, [10.0 / 255.0, 11.0 / 255.0, 12.0 / 255.0]);
    assert_eq!(sf.near_height_mid, -20.0);
    assert_eq!(sf.near_height_range, 24.0);
    assert_eq!(
        sf.fog_color_high_near,
        [30.0 / 255.0, 31.0 / 255.0, 32.0 / 255.0]
    );
    assert_eq!(
        sf.fog_color_high_far,
        [40.0 / 255.0, 41.0 / 255.0, 42.0 / 255.0]
    );
    assert_eq!(sf.high_density_scale, 0.5);
    assert_eq!(sf.fog_near_scale, 1.1);
    assert_eq!(sf.fog_far_scale, 1.2);
    assert_eq!(sf.fog_high_near_scale, 1.3);
    assert_eq!(sf.fog_high_far_scale, 0.8);
    assert_eq!(sf.far_height_mid, 20.0);
    assert_eq!(sf.far_height_range, 10.0);
    assert_eq!(
        sf.interior_type, 2,
        "Space Cell — and the 3 garbage pad bytes are ignored"
    );
}

#[test]
fn parse_cell_fo4_136byte_xcll_decodes_shared_body() {
    // Render-bug regression: FO4 ships a 92-byte Skyrim body + height-fog
    // tail (here 136 bytes), NOT the FNV 40-byte tail it used to be bucketed
    // with. Field values lifted from the real `HalluciGen01` (form 0x000342CB)
    // XCLL in Fallout4.esm, byte-verified. The length-based dispatch must
    // decode the shared body (fog + ambient cube) at the Skyrim offsets — the
    // 44-byte FO4 height-fog tail (@92-135) is currently ignored.
    let mut xcll = vec![0u8; 136];
    xcll[0..4].copy_from_slice(&[24, 30, 23, 0]); // ambient
    xcll[8..12].copy_from_slice(&[26, 28, 27, 0]); // fog near colour
    xcll[12..16].copy_from_slice(&0.0f32.to_le_bytes()); // fog near
    xcll[16..20].copy_from_slice(&3000.0f32.to_le_bytes()); // fog far
    for face in 0..6 {
        xcll[40 + face * 4..43 + face * 4].copy_from_slice(&[1, 1, 1]); // ambient cube
    }
    xcll[72..76].copy_from_slice(&[44, 52, 50, 0]); // fog far colour
    xcll[76..80].copy_from_slice(&0.7f32.to_le_bytes()); // fog max

    let mut sub_data = Vec::new();
    let edid = "HalluciGen01\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01); // interior
    sub_data.extend_from_slice(b"XCLL");
    sub_data.extend_from_slice(&(xcll.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(&xcll);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0x342CBu32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout4,
    )
    .unwrap();

    let cell = cells.get("hallucigen01").expect("interior CELL present");
    let lit = cell.lighting.as_ref().expect("XCLL must populate lighting");
    // The rendered fog fields decode correctly from the Skyrim-aligned body.
    assert_eq!(lit.ambient, [24.0 / 255.0, 30.0 / 255.0, 23.0 / 255.0]);
    assert_eq!(lit.fog_color, [26.0 / 255.0, 28.0 / 255.0, 27.0 / 255.0]);
    assert_eq!(lit.fog_near, 0.0);
    assert_eq!(lit.fog_far, 3000.0);
    // FO4 reuses the Skyrim 92-byte body, so the ambient cube + fog-far
    // colour decode (unlike a 40-byte FNV cell, where they'd be None).
    assert!(
        lit.directional_ambient.is_some(),
        "FO4 136-byte XCLL has the Skyrim ambient cube"
    );
    assert_eq!(
        lit.fog_far_color,
        Some([44.0 / 255.0, 52.0 / 255.0, 50.0 / 255.0])
    );
}

#[test]
fn parse_cell_fnv_xcll_decodes_colors_as_rgba() {
    // Regression guard: XCLL color fields are RGBA byte order — bytes
    // 0=R, 1=G, 2=B, 3=unused — matching the LIGH DATA revert and
    // xEdit's record definition. The raw bytes here are lifted
    // verbatim from FalloutNV.esm's `GSProspectorSaloonInterior`:
    //
    //   bytes 0..4   1E 29 4D 00   → (R=30, G=41, B=77)
    //   bytes 4..8   1A 20 31 00   → (R=26, G=32, B=49)
    //   bytes 8..12  37 37 5E 00   → (R=55, G=55, B=94)
    //
    // The saloon's ambient is dim cool-blue by design — the warm
    // amber of oil lanterns is delivered by placed LIGH refs, not
    // the cell fill. Under the earlier BGR misread this ambient
    // was flipped to warm (appearing as daytime) which looked
    // "right" on inspection but was factually wrong per the file.
    let mut xcll = vec![0u8; 40];
    xcll[0..4].copy_from_slice(&[0x1E, 0x29, 0x4D, 0x00]);
    xcll[4..8].copy_from_slice(&[0x1A, 0x20, 0x31, 0x00]);
    xcll[8..12].copy_from_slice(&[0x37, 0x37, 0x5E, 0x00]);
    xcll[12..16].copy_from_slice(&64.0f32.to_le_bytes());
    xcll[16..20].copy_from_slice(&3750.0f32.to_le_bytes());
    xcll[24..28].copy_from_slice(&250i32.to_le_bytes());

    let mut sub_data = Vec::new();
    let edid = "GSProspectorSaloonInterior\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01);

    sub_data.extend_from_slice(b"XCLL");
    sub_data.extend_from_slice(&(xcll.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(&xcll);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0x0005B33Eu32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();

    let cell = cells
        .get("gsprospectorsalooninterior")
        .expect("FNV-shaped interior CELL present");
    let lit = cell.lighting.as_ref().expect("XCLL populated");

    // Ambient: bytes (0x1E, 0x29, 0x4D) → RGB → (R=30, G=41, B=77).
    assert!((lit.ambient[0] - 30.0 / 255.0).abs() < 1e-6, "ambient R");
    assert!((lit.ambient[1] - 41.0 / 255.0).abs() < 1e-6, "ambient G");
    assert!((lit.ambient[2] - 77.0 / 255.0).abs() < 1e-6, "ambient B");

    // Directional: bytes (0x1A, 0x20, 0x31) → (R=26, G=32, B=49).
    assert!((lit.directional_color[0] - 26.0 / 255.0).abs() < 1e-6);
    assert!((lit.directional_color[1] - 32.0 / 255.0).abs() < 1e-6);
    assert!((lit.directional_color[2] - 49.0 / 255.0).abs() < 1e-6);

    // Fog: bytes (0x37, 0x37, 0x5E) → (R=55, G=55, B=94).
    assert!((lit.fog_color[0] - 55.0 / 255.0).abs() < 1e-6);
    assert!((lit.fog_color[1] - 55.0 / 255.0).abs() < 1e-6);
    assert!((lit.fog_color[2] - 94.0 / 255.0).abs() < 1e-6);
    assert_eq!(lit.fog_near, 64.0);
    assert_eq!(lit.fog_far, 3750.0);
}

#[test]
fn parse_cell_non_canonical_92plus_xcll_on_pre_skyrim_games_stays_out_of_the_ambient_cube() {
    // W2.12 (light & shadow campaign) — the >=92 ambient-cube arm is
    // game-validated: it must fire only for games whose canonical XCLL
    // sets contain >=92 shapes (Skyrim/FO4/FO76). A non-canonical 92+
    // XCLL arriving on FO3/FNV or Oblivion (cross-game plugin injection,
    // corrupt authoring) previously misread its tail as a 6-face ambient
    // cube + specular + fresnel; now the tail stays unparsed and the
    // sanity warn is the signal. The shared 28-byte prefix and the
    // length-gated 32/36/40 fields still parse, so the base lighting is
    // intact either way.
    for (game, variant, edid) in [
        (
            crate::esm::reader::GameKind::Fallout3NV,
            super::super::super::reader::EsmVariant::Tes5Plus,
            "BadFnvCell\0",
        ),
        // The reader variant stays Tes5Plus for both — same shape as
        // parse_oblivion_xcll, which passes GameKind separately.
        (
            crate::esm::reader::GameKind::Oblivion,
            super::super::super::reader::EsmVariant::Tes5Plus,
            "BadObCell\0",
        ),
    ] {
        // A Skyrim-shaped 92-byte body: distinct ambient-cube bytes so a
        // misread cannot hide.
        let mut xcll = vec![0u8; 92];
        xcll[0..3].copy_from_slice(&[30, 41, 77]); // FNV-saloon ambient
        for face in 0u8..6 {
            let off = 40 + face as usize * 4;
            xcll[off..off + 3].copy_from_slice(&[face * 10 + 10, face * 10 + 11, face * 10 + 12]);
        }

        let mut sub_data = Vec::new();
        sub_data.extend_from_slice(b"EDID");
        sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
        sub_data.extend_from_slice(edid.as_bytes());
        sub_data.extend_from_slice(b"DATA");
        sub_data.extend_from_slice(&1u16.to_le_bytes());
        sub_data.push(0x01);
        sub_data.extend_from_slice(b"XCLL");
        sub_data.extend_from_slice(&(xcll.len() as u16).to_le_bytes());
        sub_data.extend_from_slice(&xcll);

        let mut buf = Vec::new();
        buf.extend_from_slice(b"CELL");
        buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0xDEADu32.to_le_bytes());
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(&sub_data);

        let mut reader = super::super::super::reader::EsmReader::with_variant(&buf, variant);
        let end = buf.len();
        let mut cells = HashMap::new();
        parse_cell_group(&mut reader, end, &mut cells, game).unwrap();

        let cell = cells
            .get(&edid[..edid.len() - 1].to_ascii_lowercase())
            .expect("interior CELL present");
        let lit = cell.lighting.as_ref().expect("XCLL populated");
        assert!(
            lit.directional_ambient.is_none(),
            "{game:?}: a 92+ XCLL must not read the ambient cube on a game \
             whose canonical set has no such shape"
        );
        assert!(
            lit.specular_color.is_none(),
            "{game:?}: specular tail unparsed"
        );
        assert!(
            lit.fresnel_power.is_none(),
            "{game:?}: fresnel tail unparsed"
        );
        // Base fields intact.
        assert!(
            (lit.ambient[0] - 30.0 / 255.0).abs() < 1e-6,
            "{game:?}: ambient R"
        );
    }
}

#[test]
fn parse_cell_fnv_xcll_extracts_40byte_tail_and_skips_skyrim_fields() {
    // The 40-byte FNV XCLL carries `directional_fade`, `fog_clip`,
    // and `fog_power` in the 28..40 tail per nif.xml + UESP. Pre-#379
    // those fields were only surfaced when the whole block was
    // Skyrim-extended (`d.len() >= 92`), so FNV cells silently
    // reported all three as `None` and fell back to hardcoded
    // renderer defaults.
    //
    // Post-#379 the 28..40 tail has its own `>= 40` gate, separate
    // from the Skyrim-only `>= 92` block that carries the ambient
    // cube / specular / fresnel / fog-far-color. This test pins
    // both halves.
    let mut xcll = vec![0u8; 40];
    xcll[0..4].copy_from_slice(&[80, 82, 85, 0]); // ambient
    xcll[4..8].copy_from_slice(&[200, 195, 180, 0]); // directional
    xcll[12..16].copy_from_slice(&100.0f32.to_le_bytes());
    xcll[16..20].copy_from_slice(&5000.0f32.to_le_bytes());
    // FNV extended tail (bytes 28-39).
    xcll[28..32].copy_from_slice(&0.75f32.to_le_bytes()); // directional_fade
    xcll[32..36].copy_from_slice(&6500.0f32.to_le_bytes()); // fog_clip
    xcll[36..40].copy_from_slice(&1.25f32.to_le_bytes()); // fog_power

    let mut sub_data = Vec::new();
    let edid = "FnvRoom\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01);

    sub_data.extend_from_slice(b"XCLL");
    sub_data.extend_from_slice(&(xcll.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(&xcll);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xF00Du32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();

    let cell = cells.get("fnvroom").expect("FNV-shaped interior CELL");
    let lit = cell.lighting.as_ref().unwrap();

    // FNV-extended tail — now populated for 40-byte XCLL.
    assert_eq!(lit.directional_fade, Some(0.75));
    assert_eq!(lit.fog_clip, Some(6500.0));
    assert_eq!(lit.fog_power, Some(1.25));

    // Skyrim-only fields are still None at 40 bytes.
    assert!(
        lit.directional_ambient.is_none(),
        "FNV XCLL has no ambient cube"
    );
    assert!(lit.specular_color.is_none());
    assert!(lit.specular_alpha.is_none());
    assert!(lit.fresnel_power.is_none());
    assert!(lit.fog_far_color.is_none());
    assert!(lit.fog_max.is_none());
    assert!(lit.light_fade_begin.is_none());
    assert!(lit.light_fade_end.is_none());
}

/// Helper: build a CELL buffer wrapping a single interior `XCLL` of the
/// given bytes, then parse it with `game` and return its `CellLighting`.
fn parse_oblivion_xcll(
    edid: &str,
    xcll: &[u8],
    game: crate::esm::reader::GameKind,
) -> CellLighting {
    let mut sub_data = Vec::new();
    let edid_z = format!("{edid}\0");
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid_z.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid_z.as_bytes());
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01); // interior
    sub_data.extend_from_slice(b"XCLL");
    sub_data.extend_from_slice(&(xcll.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(xcll);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xAB1Eu32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(&mut reader, end, &mut cells, game).unwrap();
    cells
        .get(&edid.to_ascii_lowercase())
        .expect("interior CELL present")
        .lighting
        .clone()
        .expect("XCLL must populate lighting")
}

#[test]
fn parse_cell_oblivion_36byte_xcll_extracts_dir_fade_and_fog_clip() {
    // #1312 — the full 36-byte TES4 XCLL is shared(28) +
    // `Directional Fade`(@28) + `Fog Clip Dist`(@32), with NO Fog Power
    // (that's the FO3/FNV 40-byte addition). The old `len >= 40` gate
    // silently dropped both extended fields on every Oblivion cell.
    // Verified layout vs xEdit TES4 `wbStruct(XCLL)` + OpenMW
    // `loadcell.cpp` `case 36`.
    let mut xcll = vec![0u8; 36];
    xcll[0..4].copy_from_slice(&[80, 82, 85, 0]); // ambient
    xcll[12..16].copy_from_slice(&100.0f32.to_le_bytes()); // fog_near
    xcll[16..20].copy_from_slice(&5000.0f32.to_le_bytes()); // fog_far
    xcll[28..32].copy_from_slice(&0.6f32.to_le_bytes()); // Directional Fade
    xcll[32..36].copy_from_slice(&7000.0f32.to_le_bytes()); // Fog Clip Dist

    let lit = parse_oblivion_xcll("OblRoom36", &xcll, crate::esm::reader::GameKind::Oblivion);
    assert_eq!(
        lit.directional_fade,
        Some(0.6),
        "dir_fade(@28) must be read at 36 bytes"
    );
    assert_eq!(
        lit.fog_clip,
        Some(7000.0),
        "fog_clip(@32) must be read at 36 bytes"
    );
    assert_eq!(
        lit.fog_power, None,
        "TES4 has no Fog Power — absent below 40 bytes"
    );
    assert!(lit.directional_ambient.is_none());
    assert!(lit.starfield.is_none());
}

#[test]
fn parse_cell_oblivion_32byte_xcll_extracts_dir_fade_only() {
    // #1312 per-field gating: a 32-byte XCLL (a valid TES4 size) carries
    // `Directional Fade`(@28) but not `Fog Clip Dist`(@32). The fix gates
    // each field on its own offset, so dir_fade survives where fog_clip
    // is correctly absent.
    let mut xcll = vec![0u8; 32];
    xcll[12..16].copy_from_slice(&80.0f32.to_le_bytes()); // fog_near
    xcll[28..32].copy_from_slice(&0.45f32.to_le_bytes()); // Directional Fade
    let lit = parse_oblivion_xcll("OblRoom32", &xcll, crate::esm::reader::GameKind::Oblivion);
    assert_eq!(
        lit.directional_fade,
        Some(0.45),
        "dir_fade(@28) must be read at 32 bytes"
    );
    assert_eq!(lit.fog_clip, None, "fog_clip(@32) absent below 36 bytes");
    assert_eq!(lit.fog_power, None);
}

#[test]
fn parse_cell_without_xclw_leaves_water_height_none() {
    // Sibling check for the XCLW match arm: a CELL with no XCLW
    // sub-record keeps `water_height = None`. Catches a regression
    // where the arm accidentally consumed some other sub-record.
    let mut sub_data = Vec::new();
    let edid = "DryRoom\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0x01u32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Fallout3NV,
    )
    .unwrap();

    let cell = cells.get("dryroom").expect("interior CELL present");
    assert_eq!(cell.water_height, None);
    assert!(!cell.water_height_is_explicit);
}

#[test]
fn parse_cell_xclw_sentinel_is_explicit_no_water() {
    // #3827 / ESM-D5-01 — walker-level regression for the XCLW tri-state.
    // `gated_water_height` is already unit-tested at the helper boundary for
    // all four cases (normal height, #INT_MIN#, FLT_MAX, too-short),
    // but nothing drove a full `parse_cell_group` call with an authored
    // sentinel payload and asserted the composed result: an explicit XCLW
    // that decodes to "no water" (author drained a reservoir / dry
    // basement) must NOT collapse to the same CellData shape as "XCLW
    // absent" (see `parse_cell_without_xclw_leaves_water_height_none`
    // above) — the two differ only in `water_height_is_explicit`, and a
    // future length-guarded match arm (`b"XCLW" if sub.data.len() >= 4`)
    // could silently reintroduce that collapse for this exact payload
    // without any test at the walker level catching it.
    let sentinel_bytes = (-2_147_483_648.0_f32).to_le_bytes(); // #INT_MIN#

    let mut sub_data = Vec::new();
    let edid = "DrainedReservoir\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());

    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01);

    sub_data.extend_from_slice(b"XCLW");
    sub_data.extend_from_slice(&4u16.to_le_bytes());
    sub_data.extend_from_slice(&sentinel_bytes);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0x02u32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(
        &mut reader,
        end,
        &mut cells,
        crate::esm::reader::GameKind::Skyrim,
    )
    .unwrap();

    let cell = cells
        .get("drainedreservoir")
        .expect("interior CELL present");
    assert_eq!(
        cell.water_height, None,
        "an authored sentinel decodes to no water, same as absent"
    );
    assert!(
        cell.water_height_is_explicit,
        "but the tri-state must still record that XCLW was present and explicit"
    );
}

/// #5581 — `CellData::default()` is the absent-everything cell every test
/// fixture now builds from. Pin the semantics a fixture relies on when it
/// omits a field: exterior-unflagged, no XCLW (so a worldspace fallback
/// applies), DATA-absent `show_sky`, and nothing placed or linked.
#[test]
fn cell_data_default_is_the_absent_everything_cell() {
    let cell = CellData::default();
    assert_eq!(cell.form_id, 0);
    assert!(cell.editor_id.is_empty());
    assert!(cell.display_name.is_none());
    assert!(!cell.is_interior);
    assert_eq!(
        cell.show_sky, None,
        "absent DATA must inherit, not force a flag"
    );
    assert!(cell.grid.is_none());
    assert!(cell.lighting.is_none() && cell.lighting_template_form.is_none());
    assert!(cell.landscape.is_none());
    assert_eq!(cell.water_height, None);
    assert!(
        !cell.water_height_is_explicit,
        "an omitted XCLW must not read as an authored dry-cell sentinel"
    );
    assert!(cell.references.is_empty() && cell.deleted_refs.is_empty());
    assert!(cell.regions.is_empty());
    assert!(cell.precombined_mesh_hashes.is_empty() && cell.absorbed_ref_bakes.is_empty());
    assert!(cell.navmeshes.is_empty() && cell.pathgrids.is_empty());
    assert!(cell.ownership.is_none() && cell.regional_color_override.is_none());
}


/// A Skyrim-shaped 92-byte XCLL body (Inherits at 88) with `tail` appended, for FO4 / FO76 shapes.
fn creation_xcll(tail: &[u8]) -> Vec<u8> {
    let mut xcll = vec![0u8; 92];
    xcll[0..4].copy_from_slice(&[80, 82, 85, 0]); // ambient
    xcll[12..16].copy_from_slice(&100.0f32.to_le_bytes()); // fog near
    xcll[16..20].copy_from_slice(&9000.0f32.to_le_bytes()); // fog far
    xcll[36..40].copy_from_slice(&0.5f32.to_le_bytes()); // fog power
    xcll.extend_from_slice(tail);
    xcll
}

/// The height-fog tail the FO4 / FO76 XCLL and LGTM `DATA` carry from byte 92, 136 bytes in all.
fn creation_height_tail(with_far_height: bool) -> Vec<u8> {
    let mut tail = Vec::new();
    tail.extend_from_slice(&64.0f32.to_le_bytes()); // 92 near height mid
    tail.extend_from_slice(&12000.0f32.to_le_bytes()); // 96 near height range
    tail.extend_from_slice(&[10, 20, 30, 0]); // 100 fog color high near
    tail.extend_from_slice(&[40, 50, 60, 0]); // 104 fog color high far
    tail.extend_from_slice(&0.9f32.to_le_bytes()); // 108 high density scale
    tail.extend_from_slice(&1.1f32.to_le_bytes()); // 112 fog near scale
    tail.extend_from_slice(&1.2f32.to_le_bytes()); // 116 fog far scale
    tail.extend_from_slice(&1.3f32.to_le_bytes()); // 120 fog high near scale
    tail.extend_from_slice(&1.4f32.to_le_bytes()); // 124 fog high far scale
    if with_far_height {
        tail.extend_from_slice(&(-6400.0f32).to_le_bytes()); // 128 far height mid
        tail.extend_from_slice(&15000.0f32.to_le_bytes()); // 132 far height range
    }
    tail
}

fn parse_interior_xcll(game: crate::esm::reader::GameKind, xcll: &[u8]) -> super::super::CellLighting {
    let mut sub_data = Vec::new();
    let edid = "HeightFogInt\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01);
    sub_data.extend_from_slice(b"XCLL");
    sub_data.extend_from_slice(&(xcll.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(xcll);
    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xCAFEu32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);
    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(&mut reader, end, &mut cells, game).unwrap();
    cells
        .get("heightfogint")
        .expect("interior CELL present")
        .lighting
        .clone()
        .expect("XCLL must populate lighting")
}

/// VLM-HF-004: the FO4 / FO76 XCLL carries the height-fog tail after the Skyrim-shaped body.
#[test]
fn parse_cell_fo4_xcll_decodes_height_fog_tail() {
    use crate::esm::reader::GameKind;
    for (game, size) in [(GameKind::Fallout4, 136usize), (GameKind::Fallout76, 136)] {
        let lit = parse_interior_xcll(game, &creation_xcll(&creation_height_tail(true)));
        assert_eq!(lit.fog_power, Some(0.5), "the shared body still decodes ({game:?}, {size} bytes)");
        let tail = lit.height_fog.expect("a 136-byte XCLL carries the tail");
        assert_eq!(tail.near_height_mid, 64.0);
        assert_eq!(tail.near_height_range, 12000.0);
        assert_eq!(tail.fog_color_high_near, [10.0 / 255.0, 20.0 / 255.0, 30.0 / 255.0]);
        assert_eq!(tail.fog_color_high_far, [40.0 / 255.0, 50.0 / 255.0, 60.0 / 255.0]);
        assert_eq!(tail.high_density_scale, 0.9);
        assert_eq!(
            (tail.fog_near_scale, tail.fog_far_scale, tail.fog_high_near_scale, tail.fog_high_far_scale),
            (1.1, 1.2, 1.3, 1.4)
        );
        assert_eq!((tail.far_height_mid, tail.far_height_range), (Some(-6400.0), Some(15000.0)));
        assert_eq!(lit.height_fog_tail(), Some(tail), "the accessor returns the decoded tail");
    }
}

/// FO4's 128-byte XCLL stops before the far height fields; its 92-byte one has no tail at all; a
/// pre-Skyrim game never reads one.
#[test]
fn the_height_fog_tail_follows_the_xcll_size_and_game() {
    use crate::esm::reader::GameKind;
    let short = parse_interior_xcll(GameKind::Fallout4, &creation_xcll(&creation_height_tail(false)));
    let tail = short.height_fog.expect("128 bytes carry the near layer");
    assert_eq!((tail.near_height_range, tail.far_height_mid, tail.far_height_range), (12000.0, None, None));
    let none = parse_interior_xcll(GameKind::Fallout4, &creation_xcll(&[]));
    assert!(none.height_fog.is_none() && none.height_fog_tail().is_none(), "92 bytes: no tail");
    // Skyrim's 92-byte shape never reads past its body, whatever follows.
    let skyrim = parse_interior_xcll(GameKind::Skyrim, &creation_xcll(&creation_height_tail(true)));
    assert!(skyrim.height_fog.is_none(), "the tail is a Creation-title shape, not Skyrim's");
}

/// VLM-HF-011: a CELL's `XGDR` is its `GDRY` god-ray profile.
#[test]
fn parse_cell_xgdr_god_rays() {
    let mut sub_data = Vec::new();
    let edid = "GodRayInt\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(0x01);
    sub_data.extend_from_slice(b"XGDR");
    sub_data.extend_from_slice(&4u16.to_le_bytes());
    sub_data.extend_from_slice(&0x0050_0009u32.to_le_bytes());
    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xBEADu32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&sub_data);
    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(&mut reader, end, &mut cells, crate::esm::reader::GameKind::Fallout4).unwrap();
    assert_eq!(cells.get("godrayint").expect("interior CELL present").god_rays_form, Some(0x0050_0009));
}

/// LMC-REC-011 — two CELL forms authored under one editor ID are two cells. Keyed by the case-folded name alone, the
/// second erased the first and every reference in it; the first keeps the name, the second takes its form-ID key.
#[test]
fn cells_sharing_an_editor_id_in_one_plugin_both_survive_the_walk() {
    use super::wrld::{build_cell_children_group, build_cell_record};
    let refr = |form_id: u32| {
        let mut sub_data = Vec::new();
        for (tag, payload) in [(b"NAME", 0x0000_0999_u32.to_le_bytes().to_vec()), (b"DATA", vec![0u8; 24])] {
            sub_data.extend_from_slice(tag);
            sub_data.extend_from_slice(&(payload.len() as u16).to_le_bytes());
            sub_data.extend_from_slice(&payload);
        }
        let mut record = Vec::new();
        record.extend_from_slice(b"REFR");
        record.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
        record.extend_from_slice(&0u32.to_le_bytes());
        record.extend_from_slice(&form_id.to_le_bytes());
        record.extend_from_slice(&[0u8; 8]);
        record.extend_from_slice(&sub_data);
        record
    };
    let mut buf = Vec::new();
    for (cell_id, ref_id) in [(0x0A_u32, 0x10_u32), (0x0B, 0x20)] {
        buf.extend(build_cell_record(cell_id, &[(b"EDID", b"TestTony\0".to_vec()), (b"DATA", vec![0x01])]));
        let temporary = build_cell_children_group(cell_id, 9, &refr(ref_id));
        buf.extend(build_cell_children_group(cell_id, 6, &temporary));
    }

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(&mut reader, end, &mut cells, crate::esm::reader::GameKind::Fallout4).unwrap();

    assert_eq!(cells.len(), 2, "both cells kept: {:?}", cells.keys().collect::<Vec<_>>());
    let refs = |cell: &CellData| cell.references.iter().map(|r| r.form_id).collect::<Vec<_>>();
    let first = &cells["testtony"];
    assert_eq!((first.form_id, refs(first)), (0x0A, vec![0x10]));
    let second = &cells["cell_0000000b"];
    assert_eq!((second.form_id, refs(second)), (0x0B, vec![0x20]));
    assert_eq!(second.editor_id, "TestTony", "the cell keeps its own name");
}

/// LMC-REC-011 / #7275 — a CELL in the interior block is an interior whatever its DATA bit says. Sim Settlements 2's
/// partial overrides (record flag 0x4000) of vanilla interiors carry `DATA 0000`; gating on the bit dropped the cell
/// and the references the plugin adds to it (89 on a Fallout 4 + SS2 profile).
#[test]
fn a_partial_override_with_a_zeroed_data_is_still_an_interior() {
    use super::wrld::{build_cell_children_group, build_cell_record};
    const CELL: u32 = 0x0006_8F7C;
    let mut refr = Vec::new();
    let mut sub_data = Vec::new();
    for (tag, payload) in [(b"NAME", 0x0000_0999_u32.to_le_bytes().to_vec()), (b"DATA", vec![0u8; 24])] {
        sub_data.extend_from_slice(tag);
        sub_data.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        sub_data.extend_from_slice(&payload);
    }
    refr.extend_from_slice(b"REFR");
    refr.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    refr.extend_from_slice(&0u32.to_le_bytes());
    refr.extend_from_slice(&0x0200_E816_u32.to_le_bytes());
    refr.extend_from_slice(&[0u8; 8]);
    refr.extend_from_slice(&sub_data);

    let mut cell = build_cell_record(CELL, &[(b"EDID", b"USAFSatellite01\0".to_vec()), (b"DATA", vec![0, 0])]);
    cell[8..12].copy_from_slice(&0x4000_u32.to_le_bytes()); // partial form
    let mut buf = cell;
    let persistent = build_cell_children_group(CELL, 8, &refr);
    buf.extend(build_cell_children_group(CELL, 6, &persistent));

    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &buf,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(&mut reader, end, &mut cells, crate::esm::reader::GameKind::Fallout4).unwrap();

    let cell = cells.get("usafsatellite01").expect("the partial override is kept as an interior");
    assert!(cell.is_interior);
    assert_eq!(cell.references.iter().map(|r| r.form_id).collect::<Vec<_>>(), vec![0x0200_E816]);
}

/// Parse one interior CELL with a DATA flags byte and an optional `XCLW` under `game`.
fn parse_interior_cell_with_water(game: crate::esm::reader::GameKind, data_flags: u8, xclw: Option<f32>) -> CellData {
    let mut sub_data = Vec::new();
    let edid = "FloodedCave\0";
    sub_data.extend_from_slice(b"EDID");
    sub_data.extend_from_slice(&(edid.len() as u16).to_le_bytes());
    sub_data.extend_from_slice(edid.as_bytes());
    sub_data.extend_from_slice(b"DATA");
    sub_data.extend_from_slice(&1u16.to_le_bytes());
    sub_data.push(data_flags);
    if let Some(height) = xclw {
        sub_data.extend_from_slice(b"XCLW");
        sub_data.extend_from_slice(&4u16.to_le_bytes());
        sub_data.extend_from_slice(&height.to_le_bytes());
    }
    let oblivion = game == crate::esm::reader::GameKind::Oblivion;
    let mut buf = Vec::new();
    buf.extend_from_slice(b"CELL");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    buf.extend_from_slice(if oblivion { &[0u8; 4][..] } else { &[0u8; 8][..] });
    buf.extend_from_slice(&sub_data);
    let variant = if oblivion { crate::esm::reader::EsmVariant::Oblivion } else { crate::esm::reader::EsmVariant::Tes5Plus };
    let mut reader = super::super::super::reader::EsmReader::with_variant(&buf, variant);
    let end = buf.len();
    let mut cells = HashMap::new();
    parse_cell_group(&mut reader, end, &mut cells, game).unwrap();
    cells.remove("floodedcave").expect("interior CELL present")
}

/// #7843 — Oblivion writes XCLW only when the surface is not at 0.0 (UESP *Oblivion Mod:Mod File
/// Format/CELL*), so a flooded interior at 0 sets only DATA's Has Water bit (0x02). Its height is 0.0,
/// implied rather than authored; an authored height, and a cell without the bit, are unchanged. On the
/// other titles the omitted XCLW is not given a meaning.
#[test]
fn an_oblivion_interior_with_has_water_and_no_xclw_is_flooded_at_zero() {
    use crate::esm::reader::GameKind;
    let flooded = parse_interior_cell_with_water(GameKind::Oblivion, 0x01 | 0x02, None);
    assert_eq!(flooded.has_water, Some(true));
    assert_eq!((flooded.water_height, flooded.water_height_is_explicit), (Some(0.0), false));

    let authored = parse_interior_cell_with_water(GameKind::Oblivion, 0x01 | 0x02, Some(-368.0));
    assert_eq!((authored.water_height, authored.water_height_is_explicit), (Some(-368.0), true));

    let dry = parse_interior_cell_with_water(GameKind::Oblivion, 0x01, None);
    assert_eq!((dry.has_water, dry.water_height), (Some(false), None));

    for game in [GameKind::Fallout3NV, GameKind::Skyrim] {
        let cell = parse_interior_cell_with_water(game, 0x01 | 0x02, None);
        assert_eq!((cell.has_water, cell.water_height), (Some(true), None), "{game:?}");
    }
}
