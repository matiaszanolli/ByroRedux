//! LAND (landscape heightmap) parsing tests — EX-10/11 item 5 (#2371).
//!
//! No test file exercised `parse_land_record` before this one: real per-game
//! LAND corpora weren't available to derive value-plausibility bounds
//! (height range, VNML unit-vector sanity, VCLR range) without guessing at
//! thresholds — the no-guessing policy applies to test fixtures too, not
//! just production heuristics. What real corpus data DID establish (per the
//! UESP VHGT algorithm this decoder implements, and the render-side decode
//! this file's own doc comment on `normals`/`vertex_colors` documents) is
//! covered here: the VHGT delta-decode arithmetic, VNML/VCLR raw-byte
//! storage, and the ATXT-then-VTXT pairing contract. BTXT/ATXT FormID
//! *existence* (referenced LTEX resolves against the loaded index) is
//! already checked downstream at consume time
//! (`cell_loader::terrain::spawn_terrain_mesh`, which `log::warn!`s and
//! skips a layer whose LTEX isn't in `landscape_textures`) — not a parse-time
//! gap, contrary to this issue's original framing.

use super::super::walkers::parse_land_record;
use super::super::*;

/// Append one sub-record (4-CC + u16 length + payload) to a buffer.
fn put_sub(buf: &mut Vec<u8>, ty: &[u8; 4], payload: &[u8]) {
    buf.extend_from_slice(ty);
    buf.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    buf.extend_from_slice(payload);
}

/// Build a synthetic Tes5Plus-header LAND record from a sub-record list.
fn build_land_record(form_id: u32, subs: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut sub_data = Vec::new();
    for (ty, payload) in subs {
        put_sub(&mut sub_data, ty, payload);
    }
    let mut buf = Vec::new();
    buf.extend_from_slice(b"LAND");
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&form_id.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]); // trailer
    buf.extend_from_slice(&sub_data);
    buf
}

/// Drive `parse_land_record` over a synthetic LAND record's bytes,
/// returning the decoded [`LandscapeData`].
fn parse_synthetic_land(subs: &[(&[u8; 4], Vec<u8>)]) -> LandscapeData {
    let record = build_land_record(0x0001_2345, subs);
    let mut reader = super::super::super::reader::EsmReader::with_variant(
        &record,
        super::super::super::reader::EsmVariant::Tes5Plus,
    );
    let header = reader.read_record_header().unwrap();
    parse_land_record(&mut reader, &header).unwrap().get().into_owned()
}

/// A flat VHGT payload: base offset 0.0, every row/column delta 0 —
/// decodes to a perfectly flat 33×33 grid at height 0.0.
fn flat_vhgt() -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&0.0f32.to_le_bytes()); // base offset
    payload.extend_from_slice(&[0u8; 33 * 33]); // every delta byte = 0
    payload.extend_from_slice(&[0u8; 3]); // trailing unknown bytes (real VHGT carries a few)
    payload
}

#[test]
fn vhgt_flat_grid_decodes_to_constant_height() {
    let land = parse_synthetic_land(&[(b"VHGT", flat_vhgt())]);
    assert_eq!(land.heights.len(), 33 * 33);
    assert!(
        land.heights.iter().all(|&h| h == 0.0),
        "an all-zero-delta VHGT must decode to a flat plane at the base offset"
    );
}

/// UESP VHGT algorithm: each row accumulates from the PREVIOUS row's
/// starting height (not from the base offset directly) via the row's own
/// first delta byte, then each column accumulates from the row start.
/// A +1 delta (encoded as `1u8` = +8.0 game units per the `* 8.0` scale)
/// on row 1's first byte must raise every vertex in row 1 by 8.0 relative
/// to row 0, and rows 2+ inherit that same offset since their own first
/// delta is 0.
#[test]
fn vhgt_row_delta_accumulates_forward_not_just_within_row() {
    let mut payload = Vec::new();
    payload.extend_from_slice(&0.0f32.to_le_bytes());
    let mut deltas = vec![0u8; 33 * 33];
    deltas[33] = 1; // row 1's first byte: +8.0
    payload.extend_from_slice(&deltas);
    payload.extend_from_slice(&[0u8; 3]);

    let land = parse_synthetic_land(&[(b"VHGT", payload)]);
    assert_eq!(land.heights[0], 0.0, "row 0 is untouched by row 1's delta");
    assert_eq!(
        land.heights[33], 8.0,
        "row 1 col 0 rises by the encoded 8.0"
    );
    assert_eq!(
        land.heights[33 + 32],
        8.0,
        "row 1's whole row inherits its own first-delta offset (col deltas are all 0 here)"
    );
    assert_eq!(
        land.heights[33 * 2],
        8.0,
        "row 2's first delta is 0, so it inherits row 1's accumulated offset — \
         proves the accumulator carries FORWARD across rows, not just within one"
    );
}

/// A too-short VHGT payload (below the 1093-byte minimum: 4-byte offset +
/// 33*33 delta bytes) must be silently skipped, not panic or corrupt the
/// heightmap — matches the sub-length guard already on every other
/// sub-record arm in `parse_land_record`.
#[test]
fn vhgt_short_payload_is_skipped_not_decoded() {
    let land = parse_synthetic_land(&[(b"VHGT", vec![0u8; 100])]);
    assert!(
        land.heights.iter().all(|&h| h == 0.0),
        "a truncated VHGT must leave the default zeroed heightmap untouched"
    );
}

#[test]
fn vnml_and_vclr_store_raw_bytes_verbatim() {
    let mut vnml = vec![0u8; 33 * 33 * 3];
    vnml[0] = 200;
    vnml[1] = 50;
    vnml[2] = 255;
    let mut vclr = vec![0u8; 33 * 33 * 3];
    vclr[3] = 10;
    vclr[4] = 20;
    vclr[5] = 30;

    let land = parse_synthetic_land(&[(b"VNML", vnml.clone()), (b"VCLR", vclr.clone())]);
    assert_eq!(
        land.normals.as_deref(),
        Some(&vnml[..3267]),
        "VNML must be stored as raw undecoded bytes (decode happens at consume time)"
    );
    assert_eq!(land.vertex_colors.as_deref(), Some(&vclr[..3267]));
}

#[test]
fn vnml_and_vclr_absent_when_no_sub_record_authored() {
    let land = parse_synthetic_land(&[(b"VHGT", flat_vhgt())]);
    assert!(land.normals.is_none());
    assert!(land.vertex_colors.is_none());
}

/// BTXT assigns the quadrant's base texture; the quadrant byte selects
/// which of the 4 quadrants (0=SW, 1=SE, 2=NW, 3=NE) it lands in.
#[test]
fn btxt_assigns_base_texture_to_its_quadrant() {
    let mut sw = Vec::new();
    sw.extend_from_slice(&0xAAAAu32.to_le_bytes());
    sw.push(0); // quadrant 0 = SW
    sw.extend_from_slice(&[0u8; 3]);
    let mut ne = Vec::new();
    ne.extend_from_slice(&0xBBBBu32.to_le_bytes());
    ne.push(3); // quadrant 3 = NE
    ne.extend_from_slice(&[0u8; 3]);

    let land = parse_synthetic_land(&[(b"BTXT", sw), (b"BTXT", ne)]);
    assert_eq!(land.quadrants[0].base, Some(0xAAAA));
    assert_eq!(land.quadrants[3].base, Some(0xBBBB));
    assert_eq!(land.quadrants[1].base, None);
    assert_eq!(land.quadrants[2].base, None);
}

/// ATXT opens a layer section; the immediately-following VTXT carries that
/// layer's sparse per-vertex alpha (position(u16) + unused(u16) +
/// opacity(f32) rows). A VTXT with no preceding ATXT is dropped — there's
/// no layer for it to attach to.
#[test]
fn atxt_then_vtxt_produces_one_alpha_layer_at_the_right_position() {
    let mut atxt = Vec::new();
    atxt.extend_from_slice(&0xCCCCu32.to_le_bytes()); // LTEX form
    atxt.push(1); // quadrant 1 = SE
    atxt.push(0); // unused
    atxt.extend_from_slice(&2u16.to_le_bytes()); // layer index

    let mut vtxt = Vec::new();
    vtxt.extend_from_slice(&5u16.to_le_bytes()); // position = 5
    vtxt.extend_from_slice(&0u16.to_le_bytes()); // unused
    vtxt.extend_from_slice(&0.75f32.to_le_bytes()); // opacity

    let land = parse_synthetic_land(&[(b"ATXT", atxt), (b"VTXT", vtxt)]);
    let layers = &land.quadrants[1].layers;
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].ltex_form_id, 0xCCCC);
    assert_eq!(layers[0].layer, 2);
    let alpha = layers[0].alpha.as_ref().expect("VTXT must populate alpha");
    assert_eq!(alpha.len(), 17 * 17);
    assert_eq!(alpha[5], 0.75);
    assert!(
        alpha.iter().enumerate().all(|(i, &a)| i == 5 || a == 0.0),
        "only the authored sparse position should be non-zero"
    );
}

#[test]
fn vtxt_without_a_preceding_atxt_is_dropped() {
    let mut vtxt = Vec::new();
    vtxt.extend_from_slice(&0u16.to_le_bytes());
    vtxt.extend_from_slice(&0u16.to_le_bytes());
    vtxt.extend_from_slice(&1.0f32.to_le_bytes());

    let land = parse_synthetic_land(&[(b"VTXT", vtxt)]);
    assert!(
        land.quadrants.iter().all(|q| q.layers.is_empty()),
        "an orphan VTXT (no preceding ATXT) must not fabricate a layer"
    );
}

/// Two ATXT/VTXT pairs in the same quadrant append as two distinct layers
/// in authored order, not overwrite each other.
#[test]
fn multiple_atxt_vtxt_pairs_append_as_distinct_layers() {
    let mut atxt1 = Vec::new();
    atxt1.extend_from_slice(&0x1111u32.to_le_bytes());
    atxt1.push(2); // NW
    atxt1.push(0);
    atxt1.extend_from_slice(&0u16.to_le_bytes());
    let mut vtxt1 = Vec::new();
    vtxt1.extend_from_slice(&0u16.to_le_bytes());
    vtxt1.extend_from_slice(&0u16.to_le_bytes());
    vtxt1.extend_from_slice(&0.5f32.to_le_bytes());

    let mut atxt2 = Vec::new();
    atxt2.extend_from_slice(&0x2222u32.to_le_bytes());
    atxt2.push(2); // NW
    atxt2.push(0);
    atxt2.extend_from_slice(&1u16.to_le_bytes());
    let mut vtxt2 = Vec::new();
    vtxt2.extend_from_slice(&1u16.to_le_bytes());
    vtxt2.extend_from_slice(&0u16.to_le_bytes());
    vtxt2.extend_from_slice(&0.25f32.to_le_bytes());

    let land = parse_synthetic_land(&[
        (b"ATXT", atxt1),
        (b"VTXT", vtxt1),
        (b"ATXT", atxt2),
        (b"VTXT", vtxt2),
    ]);
    let layers = &land.quadrants[2].layers;
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0].ltex_form_id, 0x1111);
    assert_eq!(layers[1].ltex_form_id, 0x2222);
}

/// Regression for #4078. An ATXT immediately followed by ANOTHER ATXT
/// (no VTXT in between — measured 14 times on Oblivion.esm) must not
/// vanish: the first header is flushed with `alpha: None`, the documented
/// "header authored, no alpha rows" shape, before the second header
/// replaces `pending_atxt`.
#[test]
fn atxt_immediately_followed_by_another_atxt_flushes_the_first_with_no_alpha() {
    let mut atxt1 = Vec::new();
    atxt1.extend_from_slice(&0x1111u32.to_le_bytes());
    atxt1.push(0); // SW
    atxt1.push(0);
    atxt1.extend_from_slice(&0u16.to_le_bytes()); // layer 0

    let mut atxt2 = Vec::new();
    atxt2.extend_from_slice(&0x2222u32.to_le_bytes());
    atxt2.push(0); // same quadrant, SW
    atxt2.push(0);
    atxt2.extend_from_slice(&1u16.to_le_bytes()); // layer 1
    let mut vtxt2 = Vec::new();
    vtxt2.extend_from_slice(&0u16.to_le_bytes());
    vtxt2.extend_from_slice(&0u16.to_le_bytes());
    vtxt2.extend_from_slice(&0.5f32.to_le_bytes());

    let land = parse_synthetic_land(&[(b"ATXT", atxt1), (b"ATXT", atxt2), (b"VTXT", vtxt2)]);
    let layers = &land.quadrants[0].layers;
    assert_eq!(
        layers.len(),
        2,
        "the orphaned first ATXT must still produce a layer, not vanish"
    );
    assert_eq!(layers[0].ltex_form_id, 0x1111);
    assert_eq!(layers[0].layer, 0);
    assert!(
        layers[0].alpha.is_none(),
        "a flushed ATXT with no VTXT of its own must carry alpha: None, \
         not a fabricated all-zero Vec"
    );
    assert_eq!(layers[1].ltex_form_id, 0x2222);
    assert!(
        layers[1].alpha.is_some(),
        "the second ATXT still got its own VTXT"
    );
}

/// Regression for #4078, the end-of-record half: the LAST sub-record in a
/// LAND body is an ATXT with no VTXT at all (not even a following ATXT to
/// trigger the mid-loop flush) — must still surface as a layer.
#[test]
fn atxt_as_the_final_sub_record_still_flushes() {
    let mut atxt = Vec::new();
    atxt.extend_from_slice(&0x3333u32.to_le_bytes());
    atxt.push(3); // NE
    atxt.push(0);
    atxt.extend_from_slice(&0u16.to_le_bytes());

    let land = parse_synthetic_land(&[(b"ATXT", atxt)]);
    let layers = &land.quadrants[3].layers;
    assert_eq!(
        layers.len(),
        1,
        "a trailing ATXT with no VTXT must still surface"
    );
    assert_eq!(layers[0].ltex_form_id, 0x3333);
    assert!(layers[0].alpha.is_none());
}

/// Secondary half of #4078: an ATXT with an out-of-range quadrant must not
/// leave a stale `pending_atxt` for a LATER, unrelated VTXT to wrongly
/// attach to.
#[test]
fn out_of_range_quadrant_atxt_does_not_leak_into_a_later_vtxt() {
    let mut atxt_bad = Vec::new();
    atxt_bad.extend_from_slice(&0x4444u32.to_le_bytes());
    atxt_bad.push(9); // out of range (valid quadrants are 0..=3)
    atxt_bad.push(0);
    atxt_bad.extend_from_slice(&0u16.to_le_bytes());

    let mut vtxt = Vec::new();
    vtxt.extend_from_slice(&0u16.to_le_bytes());
    vtxt.extend_from_slice(&0u16.to_le_bytes());
    vtxt.extend_from_slice(&1.0f32.to_le_bytes());

    let land = parse_synthetic_land(&[(b"ATXT", atxt_bad), (b"VTXT", vtxt)]);
    assert!(
        land.quadrants.iter().all(|q| q.layers.is_empty()),
        "an out-of-range-quadrant ATXT must not leave a stale pending header \
         for the following VTXT to attach to"
    );
}

/// #4484 / EXT-D2-2026-09-19-02 — VTXT opacity is a raw wire f32, and
/// both the doc on `TerrainTextureLayer::alpha` ("0.0–1.0") and the splat
/// sorter's "NaN cannot appear" comparator premise lean on the parser
/// providing that guarantee. The gate is pinned here at parse level:
/// non-finite opacities (NaN / ±Inf) decode to 0.0, finite out-of-range
/// ones clamp into [0.0, 1.0], and in-range ones pass through unchanged.
/// Without the gate a NaN alpha makes coverage ranking non-total (and
/// `sort_by` documented as may-panic on such input), silently and
/// nondeterministically reshuffling which splat lanes survive the cap.
#[test]
fn vtxt_nonfinite_and_out_of_range_opacity_is_gated() {
    let mut atxt = Vec::new();
    atxt.extend_from_slice(&0x5555u32.to_le_bytes());
    atxt.push(0); // SW
    atxt.push(0);
    atxt.extend_from_slice(&0u16.to_le_bytes());

    let mut vtxt = Vec::new();
    let row = |pos: u16, opacity: f32, buf: &mut Vec<u8>| {
        buf.extend_from_slice(&pos.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // unused
        buf.extend_from_slice(&opacity.to_le_bytes());
    };
    row(0, f32::NAN, &mut vtxt);
    row(1, f32::INFINITY, &mut vtxt);
    row(2, f32::NEG_INFINITY, &mut vtxt);
    row(3, 5.0, &mut vtxt);
    row(4, -3.0, &mut vtxt);
    row(5, 0.75, &mut vtxt);

    let land = parse_synthetic_land(&[(b"ATXT", atxt), (b"VTXT", vtxt)]);
    let layers = &land.quadrants[0].layers;
    assert_eq!(layers.len(), 1);
    let alpha = layers[0].alpha.as_ref().expect("VTXT must populate alpha");
    assert_eq!(
        alpha[0], 0.0,
        "NaN opacity must drop to 0.0, not poison coverage ranking"
    );
    assert_eq!(
        alpha[1], 0.0,
        "+Inf is non-finite and must drop to 0.0, not clamp to 1.0"
    );
    assert_eq!(alpha[2], 0.0, "-Inf is non-finite and must drop to 0.0");
    assert_eq!(alpha[3], 1.0, "finite opacity above 1.0 must clamp to 1.0");
    assert_eq!(alpha[4], 0.0, "negative finite opacity must clamp to 0.0");
    assert_eq!(alpha[5], 0.75, "in-range opacity passes through unchanged");
}

// ── Stored records (MRS-IDX-003 / -004) ───────────────────────────────────

/// A LAND record carrying every kind of sub-record the decoder reads: heights, normals, colours,
/// a base texture, and an additional layer with alpha.
fn rich_land_subs() -> Vec<(&'static [u8; 4], Vec<u8>)> {
    let mut vhgt = vec![0u8; 1093];
    vhgt[..4].copy_from_slice(&2.5f32.to_le_bytes());
    for (i, byte) in vhgt[4..].iter_mut().enumerate() {
        *byte = (i % 7) as u8;
    }
    let mut btxt = Vec::new();
    btxt.extend_from_slice(&0x0100_0123u32.to_le_bytes()); // LTEX, plugin-local top byte
    btxt.extend_from_slice(&[0, 0, 0, 0]); // quadrant 0 + unused
    let mut atxt = Vec::new();
    atxt.extend_from_slice(&0x0100_0456u32.to_le_bytes());
    atxt.extend_from_slice(&[1, 0]); // quadrant 1, unused
    atxt.extend_from_slice(&3u16.to_le_bytes()); // layer
    let mut vtxt = Vec::new();
    vtxt.extend_from_slice(&5u16.to_le_bytes());
    vtxt.extend_from_slice(&0u16.to_le_bytes());
    vtxt.extend_from_slice(&0.5f32.to_le_bytes());
    vec![
        (b"VHGT", vhgt),
        (b"VNML", vec![9u8; 3267]),
        (b"VCLR", vec![200u8; 3267]),
        (b"BTXT", btxt),
        (b"ATXT", atxt),
        (b"VTXT", vtxt),
    ]
}

/// The same record, zlib-compressed the way a master stores most of its LAND records.
fn build_compressed_land_record(form_id: u32, subs: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use std::io::Write;

    let mut sub_data = Vec::new();
    for (ty, payload) in subs {
        put_sub(&mut sub_data, ty, payload);
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&sub_data).unwrap();
    let zlib = encoder.finish().unwrap();
    let mut buf = Vec::new();
    buf.extend_from_slice(b"LAND");
    buf.extend_from_slice(&(4 + zlib.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0x0004_0000u32.to_le_bytes()); // FLAG_COMPRESSED
    buf.extend_from_slice(&form_id.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&zlib);
    buf
}

fn stored_from(record: &[u8], remap: Option<crate::esm::reader::FormIdRemap>) -> (StoredLandscape, usize) {
    let mut reader = crate::esm::reader::EsmReader::with_variant(record, crate::esm::reader::EsmVariant::Tes5Plus);
    if let Some(remap) = remap {
        reader.set_form_id_remap(remap);
    }
    let header = reader.read_record_header().unwrap();
    let data_size = header.data_size as usize;
    (parse_land_record(&mut reader, &header).unwrap(), data_size)
}

/// MRS-IDX-004: reading a stored record gives what decoding it at parse time gave, for a plain
/// record and for a compressed one, with the LTEX references remapped through the plugin's remap.
#[test]
fn a_stored_record_reads_back_the_values_the_parse_decoded() {
    let subs = rich_land_subs();
    for record in [build_land_record(0x1234, &subs), build_compressed_land_record(0x1234, &subs)] {
        let remap = || Some(crate::esm::reader::FormIdRemap::regular(2, vec![0]));
        let (stored, _) = stored_from(&record, remap());

        let mut reader = crate::esm::reader::EsmReader::with_variant(&record, crate::esm::reader::EsmVariant::Tes5Plus);
        reader.set_form_id_remap(remap().unwrap());
        let header = reader.read_record_header().unwrap();
        let subs = reader.read_sub_records(&header).unwrap();
        let direct = super::super::walkers::decode_land_subs(&subs, &|raw| reader.remap_form_id(raw));

        assert_eq!(format!("{:?}", *stored.get()), format!("{direct:?}"));
        let land = stored.get();
        assert_eq!(land.heights.len(), 33 * 33);
        assert_eq!(land.quadrants[0].base, Some(0x0200_0123), "the remap reaches the stored decode");
        assert_eq!(land.quadrants[1].layers[0].ltex_form_id, 0x0200_0456);
        assert_eq!(land.quadrants[1].layers[0].alpha.as_ref().unwrap()[5], 0.5);
    }
}

/// MRS-IDX-003: what the index holds for a cell is the record's payload as stored, never more,
/// and a compressed record stays compressed.
#[test]
fn a_cell_holds_at_most_its_stored_land_payload() {
    let subs = rich_land_subs();
    let plain = build_land_record(0x1234, &subs);
    let compressed = build_compressed_land_record(0x1234, &subs);
    let (plain_land, plain_size) = stored_from(&plain, None);
    let (compressed_land, compressed_size) = stored_from(&compressed, None);

    assert_eq!(plain_land.stored_len(), Some(plain_size));
    assert_eq!(compressed_land.stored_len(), Some(compressed_size));
    assert!(compressed_size < plain_size, "the stored form of a compressed record is its zlib stream");
    assert!(compressed_land.heap_bytes() <= compressed_size, "the held bytes are the payload and nothing else");
    assert_eq!(plain_land.heap_bytes(), plain_size);
}

#[test]
fn heights_scaled_while_stored_match_heights_scaled_decoded() {
    let record = build_compressed_land_record(0x1234, &rich_land_subs());
    let (mut stored, _) = stored_from(&record, None);
    let mut decoded = StoredLandscape::decoded(stored.get().into_owned());
    stored.scale_heights(0.01);
    decoded.scale_heights(0.01);
    assert_eq!(stored.get().heights, decoded.get().heights);
    assert_ne!(stored.get().heights, StoredLandscape::decoded(rich_decoded()).get().heights);
}

fn rich_decoded() -> LandscapeData {
    let record = build_land_record(0x1234, &rich_land_subs());
    stored_from(&record, None).0.get().into_owned()
}

#[test]
fn decoded_terrain_is_borrowed_and_stored_terrain_is_decoded_on_read() {
    let record = build_land_record(0x1234, &rich_land_subs());
    let (stored, _) = stored_from(&record, None);
    assert!(matches!(stored.get(), std::borrow::Cow::Owned(_)));
    assert!(matches!(StoredLandscape::decoded(rich_decoded()).get(), std::borrow::Cow::Borrowed(_)));
}
