//! Container and leveled-list parsers — CONT, LVLI, LVLN.
//!
//! Containers and leveled lists share an inventory-entry sub-record format
//! (`CNTO` for containers, `LVLO` for leveled lists). Each entry references
//! a base item form by ID and gives a count or a level/chance.

use super::common::{read_zstring, remap_fid, CommonNamedFields};
use super::script_instance::ScriptInstanceData;
use crate::esm::reader::{FormIdRemap, GameKind, SubRecord};
use crate::esm::sub_reader::SubReader;

/// One entry in a container's inventory list.
#[derive(Debug, Clone, Copy)]
pub struct InventoryEntry {
    pub item_form_id: u32,
    pub count: i32,
    /// Fallout `COED` condition, from 0.0 to 1.0.
    pub condition: Option<f32>,
}

pub(super) fn inventory_condition(bytes: &[u8]) -> Option<f32> {
    let condition = SubReader::new(bytes.get(8..12)?).f32().ok()?;
    (0.0..=1.0).contains(&condition).then_some(condition)
}

impl InventoryEntry {
    /// On-disk CNTO sub-record size: item form ID (u32) + count (i32).
    /// Shared by the CONT and NPC_ parsers, which both gate on it. (#1631)
    pub const WIRE_SIZE: usize = 8;
}

/// One entry in a leveled list (LVLI / LVLN).
#[derive(Debug, Clone, Copy)]
pub struct LeveledEntry {
    /// Player level at which this entry can appear.
    pub level: u16,
    /// Form ID of the item or NPC to spawn.
    pub form_id: u32,
    /// How many copies (1 for most NPC entries, more for arrows/ammo).
    pub count: u16,
    /// Fallout `LVLO` companion `COED` condition.
    pub condition: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct ContainerRecord {
    pub form_id: u32,
    pub editor_id: String,
    pub full_name: String,
    pub model_path: String,
    /// Total weight (used as carry-weight cap for player containers).
    pub weight: f32,
    /// CONT DATA flags byte, the first byte of the 5-byte `flags (u8) +
    /// weight (f32)` payload every game ships (Oblivion, FO3, FNV, Skyrim,
    /// FO4; xEdit and UESP agree). Bit 1 (`0x02`, [`CONT_FLAG_RESPAWNS`]) =
    /// respawns. #376 read the byte at offset 4 and the weight at 0 (#7886).
    pub flags: u8,
    /// Open/close sound form IDs.
    pub open_sound: u32,
    pub close_sound: u32,
    /// Form ID of an attached script (if any).
    pub script_form_id: u32,
    /// Decoded `VMAD` script attachments + property bindings (Skyrim+).
    /// `None` when the record has no `VMAD`. Consumed by the M47.2
    /// scripting-translation layer to fetch + decompile the attached
    /// `.pex` and bind its per-instance `Quest` / `Object` properties.
    pub script_instance: Option<ScriptInstanceData>,
    pub contents: Vec<InventoryEntry>,
}

/// CONT DATA flag bit: the container respawns on cell reset (vendor
/// restock, looted-chest refresh). Bit `0x02` on every game: 436 of
/// `Oblivion.esm`'s 873 containers, 158 of `FalloutNV.esm`'s and 251 of
/// `Skyrim.esm`'s carry it (#7886).
pub const CONT_FLAG_RESPAWNS: u8 = 0x02;

#[derive(Debug, Clone)]
pub struct LeveledList {
    pub form_id: u32,
    pub editor_id: String,
    /// 0–100 chance the entire list rolls "nothing".
    pub chance_none: u8,
    /// `LVLG`: the GLOB whose value replaces [`Self::chance_none`] (xEdit "Chance None Global"; the Scrounger and
    /// Fortune Finder perks work only by setting one, #7830). Remapped into global FormID space.
    pub chance_none_global: Option<u32>,
    /// TES5 LVLF flags (bit 0: calculate from all levels, bit 1: calculate
    /// for each item, bit 2: use all eligible entries).
    pub flags: u8,
    pub entries: Vec<LeveledEntry>,
    /// Oblivion `LVLC` `TNAM` — the actor whose script and AI packages replace
    /// those of every actor the list generates (CS wiki *Leveled Creature*,
    /// #7935). `None` on other games and other list types.
    pub creature_template: Option<u32>,
    /// Oblivion `LVLC` `SCRI` — the marker script attached to the marker
    /// reference, which runs BEFORE the marker generates a creature.
    /// If it calls SetDestroyed, the marker is destroyed and generates nothing
    /// (CS wiki *Leveled Creature*, *SetDestroyed*, #7937).
    pub marker_script: Option<u32>,
}

impl LeveledList {
    /// The chance the list rolls "nothing" now: the value of its `LVLG` global when it names one that `global`
    /// resolves (clamped to 0–100), else the authored `LVLD`.
    pub fn effective_chance_none(&self, global: &dyn Fn(u32) -> Option<f32>) -> u8 {
        match self.chance_none_global.and_then(global) {
            Some(value) if value.is_finite() => value.clamp(0.0, 100.0).round() as u8,
            _ => self.chance_none,
        }
    }

    /// Whether this visit yields nothing, by [`Self::effective_chance_none`].
    /// `roll` is drawn only when that chance is above zero, so a list that
    /// cannot yield nothing leaves a seeded pick's sequence alone.
    #[must_use]
    pub fn rolls_nothing(&self, globals: &dyn Fn(u32) -> Option<f32>, roll: &mut impl FnMut() -> u64) -> bool {
        let chance = self.effective_chance_none(globals);
        chance > 0 && roll() % 100 < u64::from(chance)
    }
}

/// `remap` promotes every embedded FormID (`CNTO.item_form_id`, `SNAM`,
/// `QNAM`, and — overriding `CommonNamedFields`'s raw `SCRI` — the
/// container's own script) from plugin-local to global FormID space,
/// matching how `EsmIndex.items` are keyed (#1996 / FNV-D4-01 / #2079).
/// Without it, a container defined in a non-base plugin whose entries
/// reference content in that same plugin resolves against the wrong
/// (global-keyed) map and the container spawns empty.
pub fn parse_cont(
    form_id: u32,
    subs: &[SubRecord],
    remap: &Option<FormIdRemap>,
) -> ContainerRecord {
    parse_cont_for_game(form_id, subs, remap, GameKind::Skyrim)
}

pub fn parse_cont_for_game(
    form_id: u32,
    subs: &[SubRecord],
    remap: &Option<FormIdRemap>,
    game: GameKind,
) -> ContainerRecord {
    // Pre-populate the universal named fields (EDID / FULL / MODL / SCRI /
    // VMAD) in one pass via the shared helper (TD3-006 / #1045). #4067 —
    // `SCRI` is now remapped inside `from_subs_with_remap` itself, so
    // `common.script_form_id` already carries the composed global id; this
    // used to remap it a second time here, which was harmless only because
    // `parse_container` happened to be the one caller that also remapped
    // correctly (every other `from_subs_with_remap` caller passed the raw
    // value straight through, unremapped — the bug #4067 fixed).
    let common = CommonNamedFields::from_subs_with_remap(subs, remap);
    let mut record = ContainerRecord {
        form_id,
        editor_id: common.editor_id,
        full_name: common.full_name,
        model_path: common.model_path,
        weight: 0.0,
        flags: 0,
        open_sound: 0,
        close_sound: 0,
        script_form_id: common.script_form_id,
        script_instance: common.script_instance,
        contents: Vec::new(),
    };
    for (position, sub) in subs.iter().enumerate() {
        match &sub.sub_type {
            // CNTO: item form ID (u32) + count (i32)
            b"CNTO" if sub.data.len() >= InventoryEntry::WIRE_SIZE => {
                let mut r = SubReader::new(&sub.data);
                let item_form_id = remap_fid(r.u32_or_default(), remap);
                let count = r.i32_or_default();
                record.contents.push(InventoryEntry {
                    item_form_id,
                    count,
                    condition: (game == GameKind::Fallout3NV).then(|| next_inventory_condition(subs, position)).flatten(),
                });
            }
            // DATA: flags(u8) + weight(f32), 5 bytes on every game
            // (every CONT in Oblivion.esm, FalloutNV.esm and Skyrim.esm).
            // #376 read them in the opposite order, so the weight was the
            // flags byte plus three bytes of the float (#7886).
            b"DATA" if sub.data.len() >= 5 => {
                let mut r = SubReader::new(&sub.data);
                record.flags = r.u8_or_default();
                record.weight = r.f32_or_default();
            }
            // SNAM: open sound form ID
            b"SNAM" if sub.data.len() >= 4 => {
                record.open_sound = remap_fid(SubReader::new(&sub.data).u32_or_default(), remap);
            }
            // QNAM: close sound form ID
            b"QNAM" if sub.data.len() >= 4 => {
                record.close_sound = remap_fid(SubReader::new(&sub.data).u32_or_default(), remap);
            }
            _ => {}
        }
    }
    record
}

pub(super) fn next_inventory_condition(subs: &[SubRecord], position: usize) -> Option<f32> {
    let next = subs.get(position + 1)?;
    (&next.sub_type == b"COED").then(|| inventory_condition(&next.data)).flatten()
}

/// Shared parser for CONT-adjacent leveled lists — LVLI, LVLN, and the
/// legacy LVLC (leveled creature) alias all share this sub-record layout.
///
/// `remap` promotes each `LVLO.form_id` entry from plugin-local to global
/// FormID space, matching how `EsmIndex.leveled_items` / `.leveled_npcs`
/// / `.leveled_creatures` are keyed (#1996 / FNV-D4-01 / #2079). Without
/// it, a leveled list defined in a non-base plugin whose entries
/// reference content in that same plugin resolves against the wrong
/// (global-keyed) map: `expand_leveled_form_id` treats the unresolved
/// FormID as "not an item, not a list" and pushes nothing.
pub fn parse_leveled_list(
    form_id: u32,
    subs: &[SubRecord],
    remap: &Option<FormIdRemap>,
) -> LeveledList {
    parse_leveled_list_for_game(form_id, subs, remap, GameKind::Skyrim)
}

/// FO76 form-version 174+ splits LVLO into a reference and float-valued
/// LVLV (minimum level) / LVIV (quantity) companions. Keep this decoding
/// game-gated: a truncated legacy LVLO must not become a valid reference.
/// Source: xEdit dev-4.1.6 Core/wbDefinitionsFO76.pas, definitions of
/// wbLeveledListEntryItem/NPC and wbLVLV/wbLVIV (lines 3918–3923).
/// <https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsFO76.pas>
/// Global/curve overrides and entry conditions still require runtime support.
pub fn parse_leveled_list_for_game(
    form_id: u32,
    subs: &[SubRecord],
    remap: &Option<FormIdRemap>,
    game: GameKind,
) -> LeveledList {
    let mut record = LeveledList {
        form_id,
        editor_id: String::new(),
        chance_none: 0,
        chance_none_global: None,
        flags: 0,
        entries: Vec::new(),
        creature_template: None,
        marker_script: None,
    };
    let mut split_entry = None;
    // #4638 — bit 7 of `LVLD` seen on this record (post-loop it is OR'd
    // into `flags` as bit 0). Tracked separately rather than folded into
    // the `LVLD` arm so an `LVLF` that arrives *after* the `LVLD` cannot
    // overwrite the synthesized bit with its assignment.
    let mut lvld_all_levels_bit = false;
    for (position, sub) in subs.iter().enumerate() {
        // Even a malformed LVLO begins a new entry; its companions must
        // never overwrite the preceding valid entry.
        if sub.sub_type == *b"LVLO" {
            split_entry = None;
        }
        match &sub.sub_type {
            b"EDID" => record.editor_id = read_zstring(&sub.data),
            // #4638 — xEdit's TES4 `wbLVLAfterLoad` (wbDefinitionsTES4.pas)
            // treats bit 7 of the LVLD byte as the legacy "Calculate from
            // all levels" flag: it masks the bit off the chance and ORs
            // `0x01` into LVLF. Storing the raw 128 made `chance_none`
            // read as >= 100, which `equip.rs`'s expansion treats as
            // always-empty — 11 `Oblivion.esm` lists collapsed to nothing.
            // Other masters never author LVLD above 100, so the mask is
            // applied unconditionally.
            b"LVLD" if !sub.data.is_empty() => {
                let chance = sub.data[0];
                record.chance_none = chance & 0x7F;
                lvld_all_levels_bit |= chance & 0x80 != 0;
            }
            b"LVLF" if !sub.data.is_empty() => record.flags = sub.data[0],
            b"LVLG" if sub.data.len() == 4 => {
                record.chance_none_global =
                    Some(remap_fid(SubReader::new(&sub.data).u32_or_default(), remap)).filter(|&id| id != 0);
            }
            b"TNAM" if game == GameKind::Oblivion && sub.data.len() == 4 => {
                record.creature_template = Some(remap_fid(SubReader::new(&sub.data).u32_or_default(), remap)).filter(|&id| id != 0);
            }
            // SCRI: marker script form ID (Oblivion LVLC only).
            // Attached to the marker reference and runs BEFORE the marker generates.
            b"SCRI" if game == GameKind::Oblivion && sub.data.len() == 4 => {
                record.marker_script = Some(remap_fid(SubReader::new(&sub.data).u32_or_default(), remap)).filter(|&id| id != 0);
            }
            b"LVLO" if game == GameKind::Fallout76 && sub.data.len() == 4 => {
                split_entry = Some(record.entries.len());
                record.entries.push(LeveledEntry {
                    level: 1,
                    form_id: remap_fid(SubReader::new(&sub.data).u32_or_default(), remap),
                    count: 1,
                    condition: None,
                });
            }
            b"LVLV" | b"LVIV" if game == GameKind::Fallout76 && sub.data.len() == 4 => {
                if let Some(entry_index) = split_entry {
                    let value = SubReader::new(&sub.data).f32_or_default();
                    if value.is_finite() {
                        let entry = &mut record.entries[entry_index];
                        if sub.sub_type == *b"LVLV" {
                            // Preserve a fractional minimum as an integer gate:
                            // level 5 must not satisfy an authored minimum 5.5.
                            entry.level = value.ceil().clamp(0.0, u16::MAX as f32) as u16;
                        } else {
                            entry.count = value.clamp(0.0, u16::MAX as f32) as u16;
                        }
                    }
                }
            }
            b"LVCV" if game == GameKind::Fallout76 && sub.data.len() == 4 => {
                let value = SubReader::new(&sub.data).f32_or_default();
                if value.is_finite() {
                    record.chance_none = value.clamp(0.0, 100.0) as u8;
                }
            }
            // LVLO: level(u16) + pad(u16) + form_id(u32) + count(u16) + pad(u16).
            // #4638 — xEdit's shared `wbLeveledListEntry`
            // (wbDefinitionsCommon.pas:9062-9076) makes `Count` optional
            // (`SetOptionalFrom(3)`, default 1), so a TES4 row may be just
            // 8 bytes (Level, pad, Reference) with no trailing Count:
            // 94 such rows across 14 `Oblivion.esm` lists (FGC03Thief*
            // gear, Arena combatant outfits, Dark Brotherhood rewards,
            // Oblivion-gate containers) matched neither this arm nor the
            // FO76 split arm and decoded to an empty list. Accept >= 8
            // and default Count to 1 when the row carries no count field
            // (< 10 bytes).
            b"LVLO" if sub.data.len() >= 8 => {
                let mut r = SubReader::new(&sub.data);
                let level = r.u16_or_default();
                r.skip_or_eof(2); // pad u16 at offset 2..4
                let entry_form = remap_fid(r.u32_or_default(), remap);
                let count = if sub.data.len() >= 10 {
                    r.u16_or_default()
                } else {
                    1
                };
                record.entries.push(LeveledEntry {
                    level,
                    form_id: entry_form,
                    count,
                    condition: (game == GameKind::Fallout3NV).then(|| next_inventory_condition(subs, position)).flatten(),
                });
            }
            _ => {}
        }
    }
    if lvld_all_levels_bit {
        record.flags |= 0x01;
    }
    record
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::test_support::sub;

    fn cnto_bytes(form_id: u32, count: i32) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&form_id.to_le_bytes());
        d.extend_from_slice(&count.to_le_bytes());
        d
    }

    fn lvlo_bytes(level: u16, form_id: u32, count: u16) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&level.to_le_bytes());
        d.extend_from_slice(&0u16.to_le_bytes()); // pad
        d.extend_from_slice(&form_id.to_le_bytes());
        d.extend_from_slice(&count.to_le_bytes());
        d.extend_from_slice(&0u16.to_le_bytes()); // pad
        d
    }

    #[test]
    fn cont_extracts_inventory_and_weight() {
        let mut data = vec![0]; // flags
        data.extend_from_slice(&50.0f32.to_le_bytes());

        let subs = vec![
            sub(b"EDID", b"TestChest\0"),
            sub(b"FULL", b"Big Chest\0"),
            sub(b"MODL", b"meshes\\furn\\chest.nif\0"),
            sub(b"DATA", &data),
            sub(b"CNTO", cnto_bytes(0x100, 5)),
            sub(b"CNTO", cnto_bytes(0x200, -1)),
        ];
        let r = parse_cont(0xABCD, &subs, &None);
        assert_eq!(r.editor_id, "TestChest");
        assert_eq!(r.full_name, "Big Chest");
        assert_eq!(r.model_path, "meshes\\furn\\chest.nif");
        assert!((r.weight - 50.0).abs() < 1e-6);
        assert_eq!(r.contents.len(), 2);
        assert_eq!(r.contents[0].item_form_id, 0x100);
        assert_eq!(r.contents[0].count, 5);
        assert_eq!(r.contents[1].count, -1);
        // Synthetic flags=0 above; the dedicated #376 / F2-02
        // regression tests below cover non-zero respawn.
        assert_eq!(r.flags, 0);
    }

    /// #7886 — CONT DATA is `flags (u8) + weight (f32)`. The bytes are a
    /// vanilla FalloutNV.esm respawning container (`02 00 00 00 00`: flags
    /// 0x02, weight 0.0) and a weighted one built the same way. #376 read the
    /// weight first, so `02 00 00 00` became a denormal weight and the flags
    /// byte was the float's top byte.
    #[test]
    fn cont_data_reads_flags_then_weight() {
        let vanilla = [0x02, 0x00, 0x00, 0x00, 0x00];
        let r = parse_cont(0xCAFE, &[sub(b"EDID", b"GenericTrashbag01\0"), sub(b"DATA", vanilla)], &None);
        assert_eq!(r.flags, CONT_FLAG_RESPAWNS);
        assert_eq!(r.weight, 0.0);

        let mut weighted = vec![0x00];
        weighted.extend_from_slice(&12.5f32.to_le_bytes());
        let r = parse_cont(0xBEEF, &[sub(b"EDID", b"HeavyChest\0"), sub(b"DATA", &weighted)], &None);
        assert_eq!(r.flags, 0);
        assert!((r.weight - 12.5).abs() < 1e-6);
    }

    /// A DATA shorter than the 5 bytes every game ships is not read: no
    /// guessed half of it.
    #[test]
    fn cont_data_shorter_than_five_bytes_is_not_read() {
        let r = parse_cont(0x1234, &[sub(b"EDID", b"Short\0"), sub(b"DATA", 5.0f32.to_le_bytes())], &None);
        assert_eq!(r.weight, 0.0);
        assert_eq!(r.flags, 0);
    }

    /// The flags byte goes through verbatim, not just the respawn bit:
    /// Skyrim.esm authors `0x01`, `0x03` and `0x04` too.
    #[test]
    fn cont_data_preserves_full_flags_byte_not_just_the_respawn_bit() {
        let mut data = vec![0b0000_0011];
        data.extend_from_slice(&0.0f32.to_le_bytes());

        let subs = vec![sub(b"DATA", &data)];
        let r = parse_cont(0, &subs, &None);
        assert_eq!(r.flags, 0b0000_0011);
    }

    #[test]
    fn lvli_extracts_entries_and_chance() {
        let subs = vec![
            sub(b"EDID", b"LL_Test\0"),
            sub(b"LVLD", [25u8]),
            sub(b"LVLF", [0x01u8]),
            sub(b"LVLO", lvlo_bytes(1, 0x100, 1)),
            sub(b"LVLO", lvlo_bytes(10, 0x200, 3)),
            sub(b"LVLO", lvlo_bytes(20, 0x300, 1)),
        ];
        let r = parse_leveled_list(0x9999, &subs, &None);
        assert_eq!(r.chance_none, 25);
        assert_eq!(r.flags, 0x01);
        assert_eq!(r.entries.len(), 3);
        assert_eq!(r.entries[1].level, 10);
        assert_eq!(r.entries[1].form_id, 0x200);
        assert_eq!(r.entries[1].count, 3);
    }

    /// #4638 (a) — Oblivion's legacy 8-byte LVLO row (Level, pad,
    /// Reference — Count omitted, xEdit `wbLeveledListEntry` marks it
    /// optional with default 1) must decode instead of being dropped.
    /// Real shape: `Oblivion.esm` ships 94 such rows over 14 lists
    /// (FGC03ThiefWeapons, Arena combatant outfits, Dark Brotherhood
    /// rewards, …), every one of which decoded to `entries = []`.
    #[test]
    fn oblivion_8byte_lvlo_rows_decode_with_default_count() {
        let mut row = Vec::new();
        row.extend_from_slice(&1u16.to_le_bytes()); // level
        row.extend_from_slice(&0u16.to_le_bytes()); // pad
        row.extend_from_slice(&0x0001_2345u32.to_le_bytes()); // reference
        assert_eq!(row.len(), 8);
        let subs = vec![
            sub(b"EDID", b"FGC03ThiefWeapons\0"),
            sub(b"LVLO", &row),
            sub(b"LVLO", &row),
        ];
        let r = parse_leveled_list_for_game(0x1234, &subs, &None, GameKind::Oblivion);
        assert_eq!(
            r.entries.len(),
            2,
            "8-byte LVLO rows must not be silently dropped"
        );
        assert_eq!(r.entries[0].level, 1);
        assert_eq!(r.entries[0].form_id, 0x0001_2345);
        assert_eq!(r.entries[0].count, 1, "omitted Count defaults to 1");
    }

    /// #4638 (a) sibling — a 10-byte row (Count present, trailing pad
    /// omitted) still reads its authored count.
    #[test]
    fn lvlo_row_with_count_but_no_trailing_pad_reads_count() {
        let mut row = Vec::new();
        row.extend_from_slice(&5u16.to_le_bytes()); // level
        row.extend_from_slice(&0u16.to_le_bytes()); // pad
        row.extend_from_slice(&0x0000_0ABCu32.to_le_bytes()); // reference
        row.extend_from_slice(&3u16.to_le_bytes()); // count, no trailing pad
        assert_eq!(row.len(), 10);
        let subs = vec![sub(b"LVLO", &row)];
        let r = parse_leveled_list(0x5678, &subs, &None);
        assert_eq!(r.entries.len(), 1);
        assert_eq!(r.entries[0].count, 3);
    }

    /// #4638 (b) — bit 7 of LVLD is the legacy "Calculate from all
    /// levels" flag (xEdit `wbLVLAfterLoad`), not chance-none. Real shape:
    /// 11 `Oblivion.esm` lists author `LVLD = 128`; the raw byte made
    /// `chance_none = 128 >= 100`, which the leveled-expansion treats as
    /// always-empty.
    #[test]
    fn lvld_high_bit_is_flag_not_chance_none() {
        let subs = vec![
            sub(b"EDID", b"ArenaLeveledGoldGrandRecur\0"),
            sub(b"LVLD", [128u8]), // 0x80, no LVLF authored
        ];
        let r = parse_leveled_list(0xABCD, &subs, &None);
        assert_eq!(r.chance_none, 0, "bit 7 must be masked off the chance");
        assert_eq!(
            r.flags & 0x01,
            0x01,
            "bit 7 must synthesize LVLF's calculate-from-all-levels bit"
        );
    }

    /// #4638 (b) ordering — an LVLF that arrives AFTER the LVLD must not
    /// clobber the synthesized flag with its plain assignment, and an
    /// LVLD that arrives after the LVLF still ORs the bit in.
    #[test]
    fn lvld_flag_synthesis_survives_lvlf_ordering_both_ways() {
        // LVLF first, LVLD second.
        let subs = vec![sub(b"LVLF", [0x02u8]), sub(b"LVLD", [0x80 | 10u8])];
        let r = parse_leveled_list(1, &subs, &None);
        assert_eq!(r.chance_none, 10);
        assert_eq!(r.flags, 0x03, "synthesized bit ORs onto authored LVLF");

        // LVLD first, LVLF second — the pre-fix assignment shape.
        let subs = vec![sub(b"LVLD", [0x80u8]), sub(b"LVLF", [0x02u8])];
        let r = parse_leveled_list(2, &subs, &None);
        assert_eq!(
            r.flags, 0x03,
            "a later LVLF must not overwrite the synthesized all-levels bit"
        );
    }

    #[test]
    fn fo76_split_entries_decode_scoped_values_and_remap() {
        let subs = vec![
            sub(b"LVCV", 25.0f32.to_le_bytes()),
            sub(b"LVIV", 99.0f32.to_le_bytes()), // orphan
            sub(b"LVLO", 0x0100_1234u32.to_le_bytes()),
            sub(b"LVLV", 5.5f32.to_le_bytes()),
            sub(b"LVIV", 3.0f32.to_le_bytes()),
            sub(b"LVLO", 0x100u32.to_le_bytes()),
            sub(b"LVLO", [0, 0, 0]), // malformed next entry
            sub(b"LVIV", 99.0f32.to_le_bytes()),
        ];
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let list = parse_leveled_list_for_game(1, &subs, &remap, GameKind::Fallout76);
        assert_eq!(list.chance_none, 25);
        assert_eq!(list.entries.len(), 2);
        assert_eq!(list.entries[0].form_id, 0x0200_1234);
        assert_eq!((list.entries[0].level, list.entries[0].count), (6, 3));
        assert_eq!((list.entries[1].level, list.entries[1].count), (1, 1));
        for game in [
            GameKind::Oblivion,
            GameKind::Fallout3NV,
            GameKind::Skyrim,
            GameKind::Fallout4,
            GameKind::Starfield,
        ] {
            assert!(parse_leveled_list_for_game(1, &subs, &remap, game)
                .entries
                .is_empty());
        }
    }

    #[test]
    fn fo76_split_entry_values_are_finite_bounded_and_legacy_entries_survive() {
        let subs = vec![
            sub(b"LVLO", lvlo_bytes(10, 0x100, 2)),
            sub(b"LVLO", 0x200u32.to_le_bytes()),
            sub(b"LVIV", f32::NAN.to_le_bytes()),
            sub(b"LVLV", f32::INFINITY.to_le_bytes()),
            sub(b"LVLO", 0x300u32.to_le_bytes()),
            sub(b"LVIV", (-10.0f32).to_le_bytes()),
            sub(b"LVLV", 1e20f32.to_le_bytes()),
        ];
        let list = parse_leveled_list_for_game(1, &subs, &None, GameKind::Fallout76);
        assert_eq!(list.entries.len(), 3);
        assert_eq!((list.entries[0].level, list.entries[0].count), (10, 2));
        assert_eq!((list.entries[1].level, list.entries[1].count), (1, 1));
        assert_eq!(
            (list.entries[2].level, list.entries[2].count),
            (u16::MAX, 0)
        );
    }

    /// FNV-D4-01 / #2079 — every embedded FormID on `ContainerRecord`
    /// (`CNTO.item_form_id`, `SNAM`, `QNAM`, and the `SCRI` script) must
    /// land in global load-order space, matching how `EsmIndex.items` is
    /// keyed. Pre-fix, `parse_cont` never threaded a remap at all, so a
    /// container defined in a non-base plugin whose entries referenced
    /// content in that same plugin resolved against the wrong
    /// (global-keyed) map and the container spawned empty.
    #[test]
    fn cont_embedded_form_ids_remap_to_global_space() {
        // Plugin slot 2, one master at slot 0.
        let remap = crate::esm::reader::FormIdRemap::regular(2, vec![0]);
        // mod_index 1 == master_slots.len() → self-reference (an item
        // this override plugin defines itself).
        let self_ref = (1u32 << 24) | 0x0000_1234;
        // mod_index 0 → the master's slot (a base-game item/sound/script).
        let master_ref: u32 = 0x0000_5678;

        let subs = vec![
            sub(b"EDID", b"OverridePluginChest\0"),
            sub(b"SCRI", master_ref.to_le_bytes()),
            sub(b"CNTO", cnto_bytes(self_ref, 1)),
            sub(b"SNAM", master_ref.to_le_bytes()),
            sub(b"QNAM", self_ref.to_le_bytes()),
        ];
        let r = parse_cont(0x000A_0001, &subs, &Some(remap));

        assert_eq!(
            r.script_form_id, master_ref,
            "master-slot SCRI reference (mod_index 0) stays at slot 0's byte"
        );
        assert_eq!(
            r.contents[0].item_form_id,
            (2u32 << 24) | 0x0000_1234,
            "self-reference CNTO (mod_index == master count) remaps to this plugin's own slot 2"
        );
        assert_eq!(r.open_sound, master_ref);
        assert_eq!(r.close_sound, (2u32 << 24) | 0x0000_1234);
    }

    /// FNV-D4-01 / #2079 — `LVLO.form_id` must land in global load-order
    /// space, matching how `EsmIndex.leveled_items` / `.leveled_npcs` /
    /// `.leveled_creatures` are keyed. Pre-fix, `parse_leveled_list` never
    /// threaded a remap at all: `expand_leveled_form_id` treats an
    /// unresolved FormID as "not an item, not a list" and silently pushes
    /// nothing, so an override-plugin leveled list referencing its own
    /// same-plugin content rolled empty.
    #[test]
    fn leveled_list_embedded_form_ids_remap_to_global_space() {
        let remap = crate::esm::reader::FormIdRemap::regular(2, vec![0]);
        let self_ref = (1u32 << 24) | 0x0000_1234;
        let master_ref: u32 = 0x0000_5678;

        let subs = vec![
            sub(b"EDID", b"OverridePluginLvli\0"),
            sub(b"LVLO", lvlo_bytes(1, master_ref, 1)),
            sub(b"LVLO", lvlo_bytes(2, self_ref, 1)),
        ];
        let r = parse_leveled_list(0x000A_0002, &subs, &Some(remap));

        assert_eq!(r.entries[0].form_id, master_ref);
        assert_eq!(r.entries[1].form_id, (2u32 << 24) | 0x0000_1234);
    }

    /// #7830 — `LVLG` names the GLOB that replaces `LVLD`; it is remapped like every other embedded FormID, and the
    /// global's value, not the authored byte, is the chance once it resolves.
    #[test]
    fn a_chance_none_global_replaces_the_authored_chance() {
        let remap = crate::esm::reader::FormIdRemap::regular(2, vec![0]);
        let subs = vec![
            sub(b"LVLD", [0u8]),
            sub(b"LVLG", ((1u32 << 24) | 0x0000_0777).to_le_bytes()),
        ];
        let list = parse_leveled_list(0x000A_0003, &subs, &Some(remap));
        assert_eq!(list.chance_none, 0);
        assert_eq!(list.chance_none_global, Some((2u32 << 24) | 0x0000_0777));

        let global = list.chance_none_global.unwrap();
        assert_eq!(list.effective_chance_none(&|id| (id == global).then_some(100.0)), 100);
        assert_eq!(list.effective_chance_none(&|id| (id == global).then_some(25.0)), 25);
        assert_eq!(list.effective_chance_none(&|id| (id == global).then_some(250.0)), 100, "clamped");
        assert_eq!(list.effective_chance_none(&|_| None), 0, "an unresolved global keeps the authored chance");
        assert_eq!(parse_leveled_list(1, &[sub(b"LVLD", [40u8])], &None).effective_chance_none(&|_| Some(100.0)), 40);
    }

    /// #7935 — `LVLC` `TNAM` is Oblivion's creature template.
    #[test]
    fn leveled_creature_template_decodes_on_oblivion_only() {
        let subs = vec![sub(b"TNAM", 0x0001_2345u32.to_le_bytes())];
        let template = |game| parse_leveled_list_for_game(1, &subs, &None, game).creature_template;
        assert_eq!(template(GameKind::Oblivion), Some(0x0001_2345));
        assert_eq!(template(GameKind::Fallout3NV), None);
    }
}
