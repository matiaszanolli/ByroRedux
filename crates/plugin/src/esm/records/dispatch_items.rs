//! Item record dispatch — split out of `parse_esm_with_load_order`
//! (#2060). Every label here is dual-target: typed `EsmIndex.items`
//! entry AND `cells.statics` for visual placement (a REFR pointing at
//! the form still needs a model_path / VMAD-script flag). Pre-#527 these
//! were walked twice; `extract_records_with_modl` fuses both consumers
//! into one pass over the same `subs` slice.

use super::*;
use crate::esm::sub_reader::SubReader;

/// Handles one of the item labels; the caller has already verified
/// `label` is one of this domain's.
pub(super) fn dispatch_item_group(
    label: &[u8; 4],
    reader: &mut EsmReader,
    end: usize,
    statics: &mut HashMap<u32, StaticObject>,
    index: &mut EsmIndex,
    game: GameKind,
) -> Result<()> {
    let remap = reader.get_form_id_remap();
    if label == b"OMOD" {
        // The post-walk pass promotes the linked loose MISC to ItemKind::Mod.
        return extract_records(reader, end, b"OMOD", &mut |fid, subs| {
            index.object_mod_loose_items.insert(fid, parse_omod_loose_item(subs, &remap));
        });
    }

    if label == b"CMPO" {
        // A component is held as its scrap item; the recipe translator reads this map.
        return extract_records(reader, end, b"CMPO", &mut |fid, subs| {
            index.component_scrap_items.insert(fid, parse_cmpo_scrap_item(subs, &remap));
        });
    }

    // Fallout's GECK Quest Item checkbox is bit 10 of the base-record header.
    const QUEST_ITEM: u32 = 1 << 10;
    extract_records_with_modl_and_flags(reader, end, label, statics, &mut |fid, flags, subs| {
        let item = match label {
            b"APPA" => {
                index.apparatuses.insert(fid, parse_minimal_esm_record(fid, subs));
                parse_appa(fid, subs, game, &remap)
            }
            b"LIGH" => parse_carryable_light(fid, subs, game, &remap),
            b"WEAP" => Some(parse_weap(fid, subs, game, &remap)),
            b"ARMO" => Some(parse_armo(fid, subs, game, &remap)),
            b"AMMO" => Some(parse_ammo(fid, subs, game, &remap)),
            b"MISC" => Some(parse_misc(fid, subs, game, &remap)),
            b"KEYM" => Some(parse_keym(fid, subs, &remap)),
            b"ALCH" => Some(parse_alch_for_game(fid, subs, game, &remap)),
            b"INGR" => Some(parse_ingr(fid, subs, game, &remap)),
            b"BOOK" => Some(parse_book(fid, subs, game, &remap)),
            b"SCRL" => Some(parse_scrl(fid, subs, &remap)),
            b"NOTE" => Some(parse_note(fid, subs, &remap)),
            _ => unreachable!("dispatch_item_group: unexpected label {label:?}"),
        };
        if let Some(mut item) = item {
            item.common.quest_item = game == GameKind::Fallout3NV && flags & QUEST_ITEM != 0;
            if game == GameKind::Fallout3NV {
                item.common.fallout_equip_type = subs.iter().find(|sub| &sub.sub_type == b"ETYP")
                    .and_then(|sub| SubReader::new(&sub.data).u32().ok());
            }
            index.items.insert(fid, item);
        } else if label == b"LIGH" {
            // A later record in this file may clear Can Be Carried.
            index.items.remove(&fid);
        }
    })
}
