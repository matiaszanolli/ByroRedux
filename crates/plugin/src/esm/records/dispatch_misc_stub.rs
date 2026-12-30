//! Long-tail supplementary-record dispatch — split out of
//! `parse_esm_with_load_order` (#2060). #810 / FNV-D2-NEW-03: 31
//! record types bulk-dispatched via the shared `parse_minimal_esm_record`
//! (EDID + optional FULL only), typed IMAD image-space curves, and five
//! Oblivion-unique base records (BSGN/CLOT/APPA/SGST/SLGM — the last four
//! dual-target for `cells.statics`). SOUN graduated to a dedicated
//! `parse_soun` (FNAM sound-path decode, EX-16 item 1 / #2372) and GRAS to
//! `parse_gras` (EXAL ground-cover Phase 5 / #3807). LSCR now retains
//! game-authored presentation and selection data through `parse_lscr`.
//! APPA now dispatches through `dispatch_items`, retaining its legacy map
//! while decoding inventory economics and apparatus quality per game.

use super::*;
use super::vats_camera::{parse_cams, parse_cpth};

/// Handles one of this domain's labels; the caller has already
/// verified `label` is one of them.
pub(super) fn dispatch_misc_stub_group(
    label: &[u8; 4],
    reader: &mut EsmReader,
    end: usize,
    game: GameKind,
    statics: &mut HashMap<u32, StaticObject>,
    index: &mut EsmIndex,
) -> Result<()> {
    let remap = reader.get_form_id_remap();
    match label {
        // #810 / FNV-D2-NEW-03 — long-tail records that fell
        // through the catch-all skip. Bulk-dispatched here using
        // the shared `parse_minimal_esm_record` (EDID + optional
        // FULL). When a real consumer arrives for any one of
        // these, replace the dispatch arm + `MinimalEsmRecord`
        // map with a dedicated parser pair via the established
        // #808 / #809 pattern. IMAD has made that transition because
        // cinematic presentation now consumes its curves.
        //
        // Audio metadata (11):
        // #6882 — the FNV media location controller an audio marker names. See `media_location.rs`.
        b"ALOC" => extract_records(reader, end, b"ALOC", &mut |fid, subs| {
            index.media_locations.insert(fid, parse_aloc(fid, subs, &remap));
        })?,
        b"ANIO" => extract_records(reader, end, b"ANIO", &mut |fid, subs| {
            index
                .animation_objects
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"ASPC" => extract_records(reader, end, b"ASPC", &mut |fid, subs| {
            index
                .acoustic_spaces
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        // #2636 / SF-D4-05 — Starfield-era audio metadata. Both are genuine
        // FourCCs (confirmed against Gibbed `FormType.cs`), not garbage, and
        // both previously fell to the bare `_ => skip_group` catch-all: no
        // typed capture, no counter, no `skipped_unconsumed_groups` entry,
        // unlike every one of their audio-metadata siblings here. Neither
        // carries a mesh, so this is diagnostic rather than visible-content
        // recovery — but a future FourCC repurposing or content patch would
        // otherwise be invisible.
        b"SECH" => extract_records(reader, end, b"SECH", &mut |fid, subs| {
            index
                .sound_echoes
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"AOPF" => extract_records(reader, end, b"AOPF", &mut |fid, subs| {
            index
                .audio_occlusion_primitives
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"CAMS" => extract_records(reader, end, b"CAMS", &mut |fid, subs| {
            index.camera_shots.insert(fid, parse_cams(fid, subs, &remap));
        })?,
        b"CPTH" => extract_records(reader, end, b"CPTH", &mut |fid, subs| {
            index.camera_paths.insert(fid, parse_cpth(fid, subs, &remap));
        })?,
        b"DOBJ" => extract_records(reader, end, b"DOBJ", &mut |fid, subs| {
            // `DNAM` is a run of (4-char code, FormID) pairs; `CMPX` is the Complex Scene Object.
            if let Some(object) = complex_scene_object(subs, &remap) {
                index.complex_scene_object = Some(object);
            }
            // #6870 — FO3 / FNV keep the five default music objects in `DATA` entries 9 to 13.
            if game == GameKind::Fallout3NV
                && let Some(music) = parse_default_music(subs, &remap) {
                    index.default_music = Some(music);
                }
            if matches!(game, GameKind::Skyrim | GameKind::Fallout4)
                && let Some(music) = super::misc::parse_named_default_music(subs, &remap) {
                    index.default_music = Some(music);
                }
            if game == GameKind::Fallout3NV
                && let Some(explosion) = super::misc::parse_default_meltdown_explosion(subs, &remap) {
                    index.default_meltdown_explosion = Some(explosion);
                }
            index
                .default_objects
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"MICN" => extract_records(reader, end, b"MICN", &mut |fid, subs| {
            index
                .menu_icons
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        // #3816 — the FNV music container REGN `RDSI`/`RDSB` name. See `media_set.rs`.
        b"MSET" => extract_records(reader, end, b"MSET", &mut |fid, subs| {
            index.media_sets.insert(fid, parse_mset(fid, subs, &remap));
        })?,
        b"MUSC" => extract_records(reader, end, b"MUSC", &mut |fid, subs| {
            index.music_types.insert(fid, parse_musc(fid, subs, game, &remap));
        })?,
        // #3816 — the music track: the file and loop points a `MUSC.TNAM` entry names. Skyrim, FO4 and FO76
        // share one layout (`wbDefinitionsFO4.pas:12602`, `wbDefinitionsFO76.pas:13685`; 552 / 1,825 vanilla
        // records, #6790); only Starfield authors `MUST` differently (`MSTF` / `MTSH`, no `ANAM`), and that
        // layout is not decoded.
        b"MUST" => extract_records(reader, end, b"MUST", &mut |fid, subs| {
            if matches!(game, GameKind::Skyrim | GameKind::Fallout4 | GameKind::Fallout76) {
                index.music_tracks.insert(fid, parse_must(fid, subs, &remap));
            }
        })?,
        // SOUN gets a real decode (FNAM sound path) rather than the
        // minimal-stub treatment its 30 long-tail siblings still use —
        // EX-16 item 1 (#2372) needs a FormID → archive-path resolution
        // path for REGN `RegionDataKind::Sound`. See `soun.rs`.
        b"SOUN" => extract_records(reader, end, b"SOUN", &mut |fid, subs| {
            index.sounds.insert(fid, parse_soun(fid, subs, &remap));
        })?,
        // Skyrim+ SNDR: the sound descriptor `Sound.Play` plays — same map,
        // same record shape as SOUN, with its `ANAM` files.
        b"SNDR" => extract_records(reader, end, b"SNDR", &mut |fid, subs| {
            index.sounds.insert(fid, parse_sndr(fid, subs));
        })?,
        b"VTYP" => extract_records(reader, end, b"VTYP", &mut |fid, subs| {
            index
                .voice_types
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        // Visual / world (8):
        b"AMEF" => extract_records(reader, end, b"AMEF", &mut |fid, subs| {
            index
                .ammo_effects
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"DEBR" => extract_records(reader, end, b"DEBR", &mut |fid, subs| {
            index
                .debris
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"GRAS" => extract_records(reader, end, b"GRAS", &mut |fid, subs| {
            index.grasses.insert(fid, parse_gras(fid, subs));
        })?,
        b"IMAD" => extract_records(reader, end, b"IMAD", &mut |fid, subs| {
            index
                .imagespace_modifiers
                .insert(fid, parse_imad(fid, subs, game));
        })?,
        b"RELA" => extract_records(reader, end, b"RELA", &mut |fid, subs| {
            index.relationships.insert(fid, parse_rela(fid, subs, &remap));
        })?,
        b"LCRT" => extract_records(reader, end, b"LCRT", &mut |fid, subs| {
            index
                .location_ref_types
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"LCTN" => extract_records(reader, end, b"LCTN", &mut |fid, subs| {
            index.locations.insert(fid, parse_lctn(fid, subs, &remap, game));
        })?,
        b"LSCR" => {
            super::grup_walker::extract_records_with_flags(
                reader,
                end,
                b"LSCR",
                &mut |fid, flags, subs| {
                    index
                        .load_screens
                        .insert(fid, parse_lscr(fid, flags, subs, game, &remap));
                },
            )?;
        }
        // FO4+ load-screen stage transforms — the records LSCR.TNAM points
        // at. Skyrim has none (its LSCRs author the pose inline via
        // SNAM/RNAM/XNAM), so the arm simply never fires there.
        b"TRNS" => {
            super::grup_walker::extract_records_with_flags(
                reader,
                end,
                b"TRNS",
                &mut |fid, flags, subs| {
                    index
                        .load_screen_transforms
                        .insert(fid, parse_trns(fid, flags, subs));
                },
            )?;
        }
        b"LSCT" => extract_records(reader, end, b"LSCT", &mut |fid, subs| {
            index
                .load_screen_types
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"PWAT" => extract_records(reader, end, b"PWAT", &mut |fid, subs| {
            index
                .placeable_waters
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"RGDL" => extract_records(reader, end, b"RGDL", &mut |fid, subs| {
            index
                .ragdolls
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        // FNV Hardcore mode (4):
        b"DEHY" => extract_records(reader, end, b"DEHY", &mut |fid, subs| {
            index
                .dehydration_stages
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"HUNG" => extract_records(reader, end, b"HUNG", &mut |fid, subs| {
            index
                .hunger_stages
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"RADS" => extract_records(reader, end, b"RADS", &mut |fid, subs| {
            index
                .radiation_stages
                .insert(fid, parse_rads(fid, subs, &remap));
        })?,
        b"SLPD" => extract_records(reader, end, b"SLPD", &mut |fid, subs| {
            index
                .sleep_deprivation_stages
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        // FNV Caravan + Casino (6):
        b"CCRD" => extract_records_with_modl_and_flags(reader, end, b"CCRD", statics, &mut |fid, flags, subs| {
            // xEdit wbDefinitionsFNV.pas: DATA is value(u32), with no
            // weight field. The shared item decoder leaves weight at zero.
            let mut item = parse_misc(fid, subs, GameKind::Fallout3NV, &remap);
            item.common.quest_item = common::CommonItemFields::header_quest_item(game, flags);
            index.items.insert(fid, item);
            index
                .caravan_cards
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"CDCK" => extract_records(reader, end, b"CDCK", &mut |fid, subs| {
            index
                .caravan_decks
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        // #6298 — `parse_chal` is the FNV layout (`DATA` / `SNAM`). Starfield's CHAL is
        // `EDID` + `wbBaseFormComponents` (`DNAM` / `CITC` / `ATAN` / `ATAV` / `CTDA`, no `DATA`),
        // so its 8 records were zeroed `ChalRecord`s; like `parse_musc`, only the layout this
        // decoder knows is read.
        b"CHAL" => extract_records(reader, end, b"CHAL", &mut |fid, subs| {
            if game == GameKind::Fallout3NV {
                index.challenges.insert(fid, parse_chal(fid, subs, &remap));
            }
        })?,
        b"CHIP" => extract_records(reader, end, b"CHIP", &mut |fid, subs| {
            index
                .poker_chips
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"CMNY" => extract_records_with_modl_and_flags(reader, end, b"CMNY", statics, &mut |fid, flags, subs| {
            let mut item = parse_misc(fid, subs, GameKind::Fallout3NV, &remap);
            item.common.quest_item = common::CommonItemFields::header_quest_item(game, flags);
            index.items.insert(fid, item);
            index
                .caravan_money
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"CSNO" => extract_records(reader, end, b"CSNO", &mut |fid, subs| {
            index
                .casinos
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        // FNV's recipe format (CRFT-DATA-002): typed, with every output and the category.
        b"RCCT" => extract_records(reader, end, b"RCCT", &mut |fid, subs| {
            index.recipe_categories.insert(fid, parse_rcct(fid, subs));
        })?,
        b"RCPE" => extract_records(reader, end, b"RCPE", &mut |fid, subs| {
            index.recipe_records.insert(fid, parse_rcpe(fid, subs, &remap));
        })?,
        // #966 / OBL-D3-NEW-02 — Oblivion-unique base records.
        // BSGN has no MODL (birthsign — UI / starting-bonus only)
        // so it's a plain minimal dispatch. CLOT / APPA / SGST /
        // SLGM all carry MODL and need cells.statics for visual
        // placement when a REFR points at them (e.g. world-placed
        // sigil stones in Oblivion Gates).
        b"BSGN" => extract_records(reader, end, b"BSGN", &mut |fid, subs| {
            index
                .birthsigns
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        // CLOT, SGST and SLGM bypass `dispatch_item_group`, so they read the Quest Item flag themselves (#7842); so do
        // CCRD and CMNY above, and IMOD in `dispatch_misc_gameplay_b` (#8047).
        b"CLOT" => extract_records_with_modl_and_flags(reader, end, b"CLOT", statics, &mut |fid, flags, subs| {
            let mut item = items::parse_clot(fid, subs, &remap);
            item.common.quest_item = common::CommonItemFields::header_quest_item(game, flags);
            index.items.insert(fid, item);
            index
                .clothing
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"SGST" => extract_records_with_modl_and_flags(reader, end, b"SGST", statics, &mut |fid, flags, subs| {
            let mut item = items::parse_sgst(fid, subs, &remap);
            item.common.quest_item = common::CommonItemFields::header_quest_item(game, flags);
            index.items.insert(fid, item);
            index
                .sigil_stones
                .insert(fid, parse_minimal_esm_record(fid, subs));
        })?,
        b"SLGM" => extract_records_with_modl_and_flags(reader, end, b"SLGM", statics, &mut |fid, flags, subs| {
            let gem = parse_slgm(fid, subs);
            // Inventory/equipment consumers resolve through `items`; keeping
            // gems only in `soul_gems` made authored loot appear unknown and
            // caused the NPC inventory resolver to discard it entirely.
            // Soul state remains in the typed table for enchanting consumers.
            let mut common = common::CommonItemFields::from_subs_with_remap(subs, &remap);
            common.value = gem.value.max(0) as u32;
            common.weight = gem.weight;
            common.quest_item = common::CommonItemFields::header_quest_item(game, flags);
            index.items.insert(
                fid,
                ItemRecord {
                    form_id: fid,
                    common,
                    kind: ItemKind::Misc,
                },
            );
            index.soul_gems.insert(fid, gem);
        })?,
        _ => unreachable!("dispatch_misc_stub_group: unexpected label {label:?}"),
    }
    Ok(())
}

/// The `CMPX` entry of a `DOBJ` record's `DNAM` (pairs of a 4-char code and a FormID), load-order remapped.
fn complex_scene_object(subs: &[crate::esm::reader::SubRecord], remap: &Option<crate::esm::reader::FormIdRemap>) -> Option<u32> {
    let dnam = subs.iter().find(|sub| &sub.sub_type == b"DNAM")?;
    dnam.data
        .as_chunks::<8>().0.iter()
        .find(|pair| &pair[..4] == b"CMPX")
        .map(|pair| super::common::remap_fid(u32::from_le_bytes([pair[4], pair[5], pair[6], pair[7]]), remap))
        .filter(|form| *form != 0)
}

#[cfg(test)]
mod complex_scene_tests {
    use super::*;

    fn dnam(pairs: &[(&[u8; 4], u32)]) -> crate::esm::reader::SubRecord {
        let mut data = Vec::new();
        for (code, form) in pairs {
            data.extend_from_slice(*code);
            data.extend_from_slice(&form.to_le_bytes());
        }
        crate::esm::reader::SubRecord { sub_type: *b"DNAM", data }
    }

    #[test]
    fn the_complex_scene_object_is_the_cmpx_pair() {
        let subs = [dnam(&[(b"WMAL", 0x11), (b"CMPX", 0x1C035), (b"LKPT", 0x22)])];
        assert_eq!(complex_scene_object(&subs, &None), Some(0x1C035));
        assert_eq!(complex_scene_object(&[dnam(&[(b"WMAL", 0x11)])], &None), None);
        assert_eq!(complex_scene_object(&[dnam(&[(b"CMPX", 0)])], &None), None, "a null entry is none");
    }
}
