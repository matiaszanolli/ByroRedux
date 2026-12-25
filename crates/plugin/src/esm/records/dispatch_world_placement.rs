//! MODL-only static-placement dispatch — split out of
//! `parse_esm_with_load_order` (#2060) to shrink that 949-line, 110-arm
//! dispatch table. STAT/MSTT/FURN/DOOR/FLOR/IDLM/BNDS/ADDN/TACT carry
//! a MODL but no dedicated record-side parser; TREE is dual-target (typed
//! `EsmIndex.trees` entry + `cells.statics`).

use super::*;
use super::common::kwda_keywords;
use crate::esm::cell::support::parse_modl_group;

/// Handles one of the world-placement labels; the caller has already
/// verified `label` is one of this domain's via the outer dispatch match.
pub(super) fn dispatch_world_placement_group(
    label: &[u8; 4],
    reader: &mut EsmReader,
    end: usize,
    statics: &mut HashMap<u32, StaticObject>,
    index: &mut EsmIndex,
) -> Result<()> {
    match label {
        // MODL-only labels — populate `cells.statics` for visual
        // placement, no typed map. STAT / MSTT / FURN / DOOR /
        // FLOR / IDLM / BNDS / ADDN / TACT all carry a MODL
        // but no record-side parser yet. TREE was here too pre-#TREE
        // (SpeedTree Phase 1.1) but split out below so ICON / SNAM /
        // CNAM / BNAM / PFIG don't silently fall on the floor.
        b"STAT" | b"MSTT" | b"DOOR" | b"IDLM" | b"BNDS" | b"ADDN" | b"TACT" => {
            parse_modl_group(reader, end, statics)?;
        }
        // FLOR — the same placement entry, plus the `KWDA` keywords an attraction object is recognised by.
        b"FLOR" => {
            let remap = reader.get_form_id_remap();
            extract_records_with_modl(reader, end, b"FLOR", statics, &mut |fid, subs| {
                index.placed_object_keywords.insert(fid, kwda_keywords(subs, &remap));
            })?
        }
        // FURN — the same placement entry, plus the `KWDA` keywords a crafting bench is recognised
        // by (a `COBJ`'s `BNAM` names one of them) and Skyrim's `WBDT`, which says what the bench
        // does (Fallout 4 and Starfield author its Bench Type alone), and Fallout 4's and Starfield's `SNAM` marker
        // parameters with the `MNAM` sleep flag (AIP-SEAT-007; the entry layout follows the record's form
        // version). Every Skyrim, Fallout 4 and Starfield base gets a workbench entry, and every Fallout 4 and Starfield
        // base a marker entry, so an override that drops `WBDT` or `SNAM` replaces it.
        b"FURN" => {
            let remap = reader.get_form_id_remap();
            let workbench_data = matches!(index.game, GameKind::Skyrim | GameKind::Fallout4 | GameKind::Starfield);
            let authored_markers = authors_furniture_markers(index.game);
            extract_records_with_modl_and_header(reader, end, b"FURN", statics, &mut |header, subs| {
                let fid = header.form_id;
                index.placed_object_keywords.insert(fid, kwda_keywords(subs, &remap));
                if workbench_data {
                    index.workbenches.insert(fid, parse_workbench(subs));
                }
                if authored_markers {
                    index.furniture_markers.insert(fid, parse_furniture_markers(subs, header.form_version, &remap));
                }
            })?
        }
        // TREE — dual-target: typed `EsmIndex.trees` entry AND
        // `cells.statics` for the existing REFR placement path.
        // Same fused-walk pattern as WEAP / ARMO etc. so we don't
        // pay for the sub-record decode twice.
        b"TREE" => {
            // #3401 — `PFIG` names the harvested INGR/ALCH.
            let remap = reader.get_form_id_remap();
            extract_records_with_modl(reader, end, b"TREE", statics, &mut |fid, subs| {
                index.trees.insert(fid, parse_tree(fid, subs, &remap));
            })?
        }
        _ => unreachable!("dispatch_world_placement_group: unexpected label {label:?}"),
    }
    Ok(())
}
