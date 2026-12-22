//! GRUP-tree walkers shared by the top-level record dispatch in
//! `plugin_loader::parse_esm_with_load_order`.
//!
//! Lifted out of the pre-#1118 monolithic `records/mod.rs` (TD9-003).
//! The walker signatures and bodies are byte-identical; only their
//! module location changed. Visibility is `pub(super)` so the parent
//! `records::mod` can dispatch into them without leaking these
//! internal walkers outside the crate.

use super::super::cell::{build_static_object_from_subs, StaticObject};
use super::super::reader::{EsmReader, GameKind, RecordHeader, SubRecord};
use super::misc::{parse_dial, parse_dlbr, parse_info, parse_qust, parse_scen};
use super::{DialRecord, DlbrRecord, QustRecord, ScenRecord};
use anyhow::Result;
use std::collections::HashMap;

pub(super) fn extract_records_with_modl(
    reader: &mut EsmReader,
    end: usize,
    expected_type: &[u8; 4],
    statics: &mut HashMap<u32, StaticObject>,
    f: &mut dyn FnMut(u32, &[SubRecord]),
) -> Result<()> {
    extract_records_with_modl_and_flags(
        reader,
        end,
        expected_type,
        statics,
        &mut |form_id, _, subs| f(form_id, subs),
    )
}

/// As [`extract_records_with_modl`], retaining record-header presentation
/// flags — the `MODL`-carrying twin of [`extract_records_with_flags`]
/// (#5013: Oblivion's base-actor "Starts Dead" lives on the `NPC_`/`CREA`
/// record header, which the flag-less closure cannot see).
pub(super) fn extract_records_with_modl_and_flags(
    reader: &mut EsmReader,
    end: usize,
    expected_type: &[u8; 4],
    statics: &mut HashMap<u32, StaticObject>,
    f: &mut dyn FnMut(u32, u32, &[SubRecord]),
) -> Result<()> {
    extract_records_with_modl_and_header(reader, end, expected_type, statics, &mut |header, subs| {
        f(header.form_id, header.flags, subs)
    })
}

/// As [`extract_records_with_modl_and_flags`], handing the closure the whole record header: a layout that
/// moved with the record's form version (the `FURN` `SNAM` marker stride, AIP-SEAT-007) reads
/// [`RecordHeader::form_version`] from it.
pub(super) fn extract_records_with_modl_and_header(
    reader: &mut EsmReader,
    end: usize,
    expected_type: &[u8; 4],
    statics: &mut HashMap<u32, StaticObject>,
    f: &mut dyn FnMut(&RecordHeader, &[SubRecord]),
) -> Result<()> {
    extract_records_with_modl_inner(reader, end, expected_type, statics, f, 0)
}

fn extract_records_with_modl_inner(
    reader: &mut EsmReader,
    end: usize,
    expected_type: &[u8; 4],
    statics: &mut HashMap<u32, StaticObject>,
    f: &mut dyn FnMut(&RecordHeader, &[SubRecord]),
    depth: u32,
) -> Result<()> {
    let remap = reader.get_form_id_remap();
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub_group = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub_group, depth, end, "extract_records_with_modl")
            else {
                continue;
            };
            extract_records_with_modl_inner(reader, sub_end, expected_type, statics, f, depth + 1)?;
            continue;
        }
        let header = reader.read_record_header()?;
        if &header.record_type == expected_type {
            let subs = reader.read_sub_records(&header)?;
            // Cell-side: build the StaticObject from the same subs.
            if let Some(stat) = build_static_object_from_subs(
                header.form_id,
                &header.record_type,
                header.is_visible_when_distant(),
                &subs,
                &remap,
                reader.game(),
            ) {
                statics.insert(header.form_id, stat);
            }
            // Records-side: typed parser.
            f(&header, &subs);
        } else {
            reader.skip_record(&header);
        }
    }
    Ok(())
}

/// Walk a top-level group and call `f(form_id, subs)` for every record
/// matching `expected_type`. Recurses into nested groups so worldspace
/// children and persistent/temporary cell children are handled too.
///
/// `f` takes a closure rather than returning a parsed value so the caller
/// can route the record into a type-specific HashMap without an extra
/// boxing/erasure layer.
pub(super) fn extract_records(
    reader: &mut EsmReader,
    end: usize,
    expected_type: &[u8; 4],
    f: &mut dyn FnMut(u32, &[SubRecord]),
) -> Result<()> {
    extract_records_with_flags(reader, end, expected_type, &mut |id, _, subs| f(id, subs))
}

/// As `extract_records`, retaining record-header presentation flags.
pub(super) fn extract_records_with_flags(
    reader: &mut EsmReader,
    end: usize,
    expected_type: &[u8; 4],
    f: &mut dyn FnMut(u32, u32, &[SubRecord]),
) -> Result<()> {
    extract_records_inner(reader, end, expected_type, f, 0)
}

fn extract_records_inner(
    reader: &mut EsmReader,
    end: usize,
    expected_type: &[u8; 4],
    f: &mut dyn FnMut(u32, u32, &[SubRecord]),
    depth: u32,
) -> Result<()> {
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub_group = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub_group, depth, end, "extract_records")
            else {
                continue;
            };
            extract_records_inner(reader, sub_end, expected_type, f, depth + 1)?;
            continue;
        }
        let header = reader.read_record_header()?;
        if &header.record_type == expected_type {
            let subs = reader.read_sub_records(&header)?;
            f(header.form_id, header.flags, &subs);
        } else {
            reader.skip_record(&header);
        }
    }
    Ok(())
}

/// Walk a top-level DIAL group, parsing each DIAL record and its
/// child INFO sub-group (group_type == 7 Topic Children). Each
/// sub-GRUP's `label` field carries the parent DIAL's form_id u32 —
/// the walker matches it against the most recent DIAL it parsed and
/// pushes decoded INFOs onto `DialRecord.infos`.
///
/// Layout:
/// ```text
/// GRUP type=0 label="DIAL"  (top-level — caller already entered)
///   DIAL record (form_id=A)
///   GRUP type=7 label=A     (Topic Children for DIAL A)
///     INFO record
///     INFO record
///     ...
///   DIAL record (form_id=B)
///   GRUP type=7 label=B
///     INFO record
///   ...
/// ```
///
/// Pre-#631 the generic `extract_records` walker ignored INFO bytes
/// because it filtered on `expected_type == "DIAL"`. Dedicated walker
/// stays SSE-correct and avoids parameterising the generic walker
/// with a multi-type closure map (the only record with this shape
/// today). See audit `AUDIT_FNV_2026-04-24.md` D2-03.
pub(super) fn extract_dial_with_info(
    reader: &mut EsmReader,
    end: usize,
    dialogues: &mut HashMap<u32, DialRecord>,
    game: GameKind,
) -> Result<()> {
    extract_dial_with_info_inner(reader, end, dialogues, game, 0)
}

fn extract_dial_with_info_inner(
    reader: &mut EsmReader,
    end: usize,
    dialogues: &mut HashMap<u32, DialRecord>,
    game: GameKind,
    depth: u32,
) -> Result<()> {
    /// Topic Children group_type from the ESM format (TES4 / FO3 /
    /// FNV / Skyrim / FO4 all share the value).
    const GROUP_TYPE_TOPIC_CHILDREN: u32 = 7;

    let remap = reader.get_form_id_remap();
    let mut last_dial_form_id: Option<u32> = None;

    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub_group = reader.read_group_header()?;
            let Some(sub_end) =
                reader.bounded_group_content_end(&sub_group, depth, end, "extract_dial_with_info")
            else {
                continue;
            };

            if sub_group.group_type == GROUP_TYPE_TOPIC_CHILDREN {
                // Sub-group label is the parent DIAL's form_id u32, in
                // plugin-local space — remap it before comparing against
                // `last_dial_form_id`, which `read_record_header` has
                // already remapped to global space (#4079). Comparing the
                // two unremapped guaranteed a mismatch on every non-identity
                // load order, turning the #631 drift diagnostic into pure
                // noise and defeating its purpose.
                let parent_form_id =
                    super::common::remap_fid(u32::from_le_bytes(sub_group.label), &remap);
                // Tolerate sub-group / last-DIAL label drift —
                // shipped content has been observed with off-by-one
                // dispositions across patches. We accept the most-
                // recent DIAL as parent when the labels disagree, and
                // log at debug; mismatch is rare enough to warrant
                // visibility but never bytes-throwing.
                let target = last_dial_form_id.unwrap_or(parent_form_id);
                if Some(parent_form_id) != last_dial_form_id {
                    log::debug!(
                        "DIAL Topic Children sub-group label {:#x} doesn't match \
                         most-recent DIAL form_id {:?}; routing INFOs to \
                         most-recent DIAL — see #631",
                        parent_form_id,
                        last_dial_form_id,
                    );
                }
                walk_info_records(reader, sub_end, target, dialogues, &remap, game)?;
                continue;
            }

            // Any other nested group inside the DIAL tree (rare —
            // shouldn't happen in vanilla content): recurse with the
            // same handler so a stray DIAL or another Topic Children
            // tier still gets walked. Bytes accounting stays sound.
            extract_dial_with_info_inner(reader, sub_end, dialogues, game, depth + 1)?;
            continue;
        }

        let header = reader.read_record_header()?;
        if &header.record_type == b"DIAL" {
            let subs = reader.read_sub_records(&header)?;
            let dial = parse_dial(header.form_id, &subs, &remap, game);
            dialogues.insert(header.form_id, dial);
            last_dial_form_id = Some(header.form_id);
        } else {
            // Non-DIAL record at this tier — skip and keep walking.
            reader.skip_record(&header);
        }
    }
    Ok(())
}

/// Inner helper for `extract_dial_with_info` — walks a Topic Children
/// sub-GRUP, decoding each INFO record onto the parent DIAL's
/// `infos` vec. Skips non-INFO records (defensive — shipped content
/// may include nested QSTR / NAVI tiers in some patches).
fn walk_info_records(
    reader: &mut EsmReader,
    end: usize,
    parent_dial_form_id: u32,
    dialogues: &mut HashMap<u32, DialRecord>,
    remap: &Option<crate::esm::reader::FormIdRemap>,
    game: GameKind,
) -> Result<()> {
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            // Nested group inside a Topic Children sub-GRUP —
            // unusual but tolerated. Skip wholesale rather than
            // recursing further; the runtime consumer doesn't need
            // the deeper tiers today.
            let inner = reader.read_group_header()?;
            // #4644 — clamp the wholesale skip to this tier's own end:
            // a crafted inner GRUP declaring more bytes than the Topic
            // Children group has left must not move the cursor past the
            // parent bound into the next DIAL's records.
            let inner_end = reader.group_content_end(&inner).min(end);
            reader.seek_to(inner_end);
            continue;
        }
        let header = reader.read_record_header()?;
        if &header.record_type == b"INFO" {
            let subs = reader.read_sub_records(&header)?;
            let info = parse_info(header.form_id, &subs, remap, game);
            if let Some(dial) = dialogues.get_mut(&parent_dial_form_id) {
                dial.infos.push(info);
            }
        } else {
            reader.skip_record(&header);
        }
    }
    Ok(())
}

/// Walk the top-level `QUST` group, routing `QUST` / `DIAL` / `INFO` /
/// `SCEN` records into their typed maps regardless of nesting depth.
///
/// #2908 / ESM-D4-02 — Oblivion→Skyrim ship `DIAL` and `SCEN` as their
/// OWN top-level GRUPs, so the generic single-type [`extract_records`]
/// worked for them. FO4 nests the entire dialogue/scene tree as
/// children of the `QUST` GRUP instead (FO4 ships no top-level
/// `DIAL`/`SCEN` label at all; Starfield ships both, but empty — the
/// real content is under `QUST` there too), and `extract_records`
/// filtering on a single `expected_type` silently `skip_record`s
/// every non-`QUST` record it finds — 117,230 / 202,193 records on
/// FO4 / Starfield respectively.
///
/// The exact nesting shape under `QUST` (which `group_type` wraps a
/// quest's `DIAL`/`SCEN` children, and how deep `INFO` sits under its
/// parent `DIAL`) isn't independently confirmed against a spec here,
/// so — like [`extract_dial_with_info`] already does for its own
/// group_type-drift case — this walker doesn't gate on a specific
/// `group_type` at all: it recurses into every nested group
/// unconditionally (same posture as [`extract_records`]) and tracks
/// "the most recently parsed `DIAL`" as plain walk-order state,
/// threaded through the recursion via `last_dial_form_id` so an
/// `INFO` attaches correctly no matter how many group levels separate
/// it from its parent `DIAL`.
///
/// `DLBR` (Dialog Branch) is parsed here too (#5037): FO4 nests all of its
/// branches under `QUST` (132 in `Fallout4.esm`), while Skyrim ships a
/// top-level `DLBR` group. The layout is xEdit's `DLBR` definition, shared
/// by TES5 / FO4 / FO76 / SF1 — see [`DlbrRecord`].
pub(super) fn extract_quest_dialogue_scene_tree(
    reader: &mut EsmReader,
    end: usize,
    quests: &mut HashMap<u32, QustRecord>,
    dialogues: &mut HashMap<u32, DialRecord>,
    scenes: &mut HashMap<u32, ScenRecord>,
    branches: &mut HashMap<u32, DlbrRecord>,
    game: GameKind,
) -> Result<()> {
    let remap = reader.get_form_id_remap();
    let mut last_dial_form_id: Option<u32> = None;
    extract_quest_dialogue_scene_tree_inner(
        reader,
        end,
        quests,
        dialogues,
        scenes,
        branches,
        game,
        &remap,
        &mut last_dial_form_id,
        0,
    )
}

#[allow(clippy::too_many_arguments)] // Depth is an explicit parser-safety budget.
fn extract_quest_dialogue_scene_tree_inner(
    reader: &mut EsmReader,
    end: usize,
    quests: &mut HashMap<u32, QustRecord>,
    dialogues: &mut HashMap<u32, DialRecord>,
    scenes: &mut HashMap<u32, ScenRecord>,
    branches: &mut HashMap<u32, DlbrRecord>,
    game: GameKind,
    remap: &Option<crate::esm::reader::FormIdRemap>,
    last_dial_form_id: &mut Option<u32>,
    depth: u32,
) -> Result<()> {
    while reader.position() < end && reader.remaining() > 0 {
        if reader.is_group() {
            let sub_group = reader.read_group_header()?;
            let Some(sub_end) = reader.bounded_group_content_end(
                &sub_group,
                depth,
                end,
                "extract_quest_dialogue_scene_tree_inner",
            ) else {
                continue;
            };
            extract_quest_dialogue_scene_tree_inner(
                reader,
                sub_end,
                quests,
                dialogues,
                scenes,
                branches,
                game,
                remap,
                last_dial_form_id,
                depth + 1,
            )?;
            continue;
        }
        let header = reader.read_record_header()?;
        match &header.record_type {
            b"QUST" => {
                let subs = reader.read_sub_records(&header)?;
                quests.insert(header.form_id, parse_qust(header.form_id, &subs, remap));
            }
            b"DIAL" => {
                let subs = reader.read_sub_records(&header)?;
                dialogues.insert(
                    header.form_id,
                    parse_dial(header.form_id, &subs, remap, game),
                );
                *last_dial_form_id = Some(header.form_id);
            }
            b"INFO" => {
                let subs = reader.read_sub_records(&header)?;
                let info = parse_info(header.form_id, &subs, remap, game);
                if let Some(parent) = last_dial_form_id.and_then(|fid| dialogues.get_mut(&fid)) {
                    parent.infos.push(info);
                }
                // No `last_dial_form_id` yet (malformed/reordered
                // content) — the INFO has nowhere to attach. Same
                // silent-drop posture `walk_info_records` already has
                // for its unresolvable-parent case.
            }
            b"SCEN" => {
                let subs = reader.read_sub_records(&header)?;
                scenes.insert(header.form_id, parse_scen(header.form_id, &subs, remap));
            }
            b"DLBR" => {
                let subs = reader.read_sub_records(&header)?;
                branches.insert(header.form_id, parse_dlbr(header.form_id, &subs, remap));
            }
            _ => reader.skip_record(&header),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::reader::MAX_GRUP_NESTING_DEPTH;

    fn tes5_record(record_type: &[u8; 4], form_id: u32) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(24);
        bytes.extend_from_slice(record_type);
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&form_id.to_le_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes
    }

    fn tes5_group(payload: Vec<u8>) -> Vec<u8> {
        tes5_group_typed(payload, 0)
    }

    /// `group_type` selects which walker arm the nesting drives: the
    /// `records/` walkers and the `support.rs` family recurse on any group,
    /// but `parse_cell_group` only recurses on block/sub-block (2/3) and
    /// `parse_wrld_children` on exterior block/sub-block (4/5).
    fn tes5_group_typed(payload: Vec<u8>, group_type: u32) -> Vec<u8> {
        let total_size = 24u32 + u32::try_from(payload.len()).expect("synthetic group fits u32");
        let mut bytes = Vec::with_capacity(total_size as usize);
        bytes.extend_from_slice(b"GRUP");
        bytes.extend_from_slice(&total_size.to_le_bytes());
        bytes.extend_from_slice(b"TEST");
        bytes.extend_from_slice(&group_type.to_le_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&payload);
        bytes
    }

    /// Like [`tes5_group_typed`], but with an explicit `label` instead of
    /// the literal `b"TEST"` — needed to build a Topic Children (group_type
    /// 7) GRUP whose label is a DIAL form ID rather than a record-type tag.
    fn tes5_group_labeled(payload: Vec<u8>, group_type: u32, label: u32) -> Vec<u8> {
        let total_size = 24u32 + u32::try_from(payload.len()).expect("synthetic group fits u32");
        let mut bytes = Vec::with_capacity(total_size as usize);
        bytes.extend_from_slice(b"GRUP");
        bytes.extend_from_slice(&total_size.to_le_bytes());
        bytes.extend_from_slice(&label.to_le_bytes());
        bytes.extend_from_slice(&group_type.to_le_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&payload);
        bytes
    }

    /// Regression for #4079. The Topic Children (group_type 7) sub-group
    /// label is the parent DIAL's form ID in PLUGIN-LOCAL space; it must be
    /// remapped before use, the same way `read_record_header` already
    /// remaps `last_dial_form_id`. Exercised via the `last_dial_form_id ==
    /// None` path (`walk_info_records`' `dialogues.get_mut` silently drops
    /// an INFO whose target key doesn't exist — no DIAL immediately
    /// precedes this Topic Children group in the byte stream, only a
    /// pre-existing entry in the map, simulating a DIAL parsed earlier by
    /// another top-level pass): pre-fix, the raw local label never matches
    /// the global-keyed map and the INFO is silently dropped; post-fix, the
    /// remapped label matches and the INFO attaches.
    #[test]
    fn topic_children_label_is_remapped_before_dial_lookup() {
        use crate::esm::reader::FormIdRemap;

        // Plugin slot 2, one master at slot 0 — mirrors the shipped-title
        // shape other remap regression tests in this crate use.
        let remap = FormIdRemap::regular(2, vec![0]);
        // Local id 0x001234 in the override plugin's own slot (mod_index 1)
        // remaps to global 0x02001234.
        let dial_local: u32 = (1u32 << 24) | 0x00_1234;
        let dial_global: u32 = (2u32 << 24) | 0x00_1234;
        let info_local: u32 = (1u32 << 24) | 0x00_5678;

        let info_bytes = tes5_record(b"INFO", info_local);
        let topic_children = tes5_group_labeled(info_bytes, 7, dial_local);

        let mut reader = EsmReader::new(&topic_children);
        reader.set_form_id_remap(remap);

        let mut dialogues = HashMap::new();
        dialogues.insert(
            dial_global,
            DialRecord {
                form_id: dial_global,
                ..Default::default()
            },
        );

        extract_dial_with_info(
            &mut reader,
            topic_children.len(),
            &mut dialogues,
            GameKind::Skyrim,
        )
        .expect("well-formed Topic Children group must parse");

        let dial = dialogues
            .get(&dial_global)
            .expect("the pre-existing DIAL entry must still be present");
        assert_eq!(
            dial.infos.len(),
            1,
            "the INFO must attach to the DIAL once the group label is remapped \
             to the same global space `dialogues` is keyed in — pre-#4079 this \
             was silently dropped instead"
        );
    }

    #[test]
    fn deeply_nested_grup_is_skipped_at_shared_limit() {
        let mut bytes = tes5_record(b"GMST", 0x1234);
        for _ in 0..(MAX_GRUP_NESTING_DEPTH + 128) {
            bytes = tes5_group(bytes);
        }

        let mut reader = EsmReader::new(&bytes);
        let mut seen = Vec::new();
        extract_records(&mut reader, bytes.len(), b"GMST", &mut |form_id, _| {
            seen.push(form_id)
        })
        .expect("over-depth GRUP input must be skipped without aborting the parse");

        assert!(
            seen.is_empty(),
            "records below the depth cap must be skipped"
        );
        assert_eq!(
            reader.position(),
            bytes.len(),
            "skipping the over-depth group must preserve outer byte accounting"
        );
    }
    /// #7404 — the opaque collector's descent under `skip_group` honours the shared cap. The table below cannot
    /// discriminate it (`note_skipped_content` stops quietly on the truncated header its fixture ends with), so this
    /// test puts a real record below the cap: an unguarded descent notes it as opaque, a guarded one never reaches it.
    /// The shallow control proves the collector does note a record it reaches.
    #[test]
    fn the_opaque_collector_honours_the_shared_depth_cap() {
        let mut record = Vec::new();
        record.extend_from_slice(b"GMST");
        record.extend_from_slice(&10u32.to_le_bytes()); // one 6-byte sub-record header + 4 bytes
        record.extend_from_slice(&0u32.to_le_bytes());
        record.extend_from_slice(&0x0000_1234u32.to_le_bytes());
        record.extend_from_slice(&[0; 8]);
        record.extend_from_slice(b"DATA");
        record.extend_from_slice(&4u16.to_le_bytes());
        record.extend_from_slice(&7u32.to_le_bytes());
        let nested = |levels: u32| {
            let mut bytes = record.clone();
            for _ in 0..levels {
                bytes = tes5_group(bytes);
            }
            bytes
        };
        let skip_all = |bytes: &[u8]| {
            let mut reader = EsmReader::new(bytes);
            reader.enable_opaque_collection(crate::esm::records::GameKind::Skyrim);
            let header = reader.read_group_header().expect("outer group header");
            reader.skip_group(&header);
            assert_eq!(reader.position(), bytes.len(), "skip_group must preserve byte accounting");
            reader.take_opaque()
        };

        let shallow = skip_all(&nested(3));
        assert!(shallow.contains_key(&0x0000_1234), "a record the collector reaches is noted as opaque");

        let deep = skip_all(&nested(MAX_GRUP_NESTING_DEPTH + 128));
        assert!(
            deep.is_empty(),
            "a record below the depth cap must not be reached by the opaque collector's descent"
        );
    }

    /// #3503 — every self-recursive GRUP walker in the parser must honour the
    /// shared cap, not just the four `records/` ones the #3237 fixture
    /// happened to point at. That fix wired `bounded_group_content_end` into
    /// 6 sites and left 8 self-recursive walkers calling the unguarded
    /// `group_content_end`, so the stack-overflow-on-crafted-plugin vector
    /// stayed live through `parse_refr_group` (reachable from both the
    /// interior-cell and the worldspace descents) and the seven
    /// `cell/support.rs` top-level walkers.
    ///
    /// Table-driven on purpose: the next walker added without a `depth`
    /// parameter fails here rather than shipping unguarded.
    #[test]
    fn every_recursive_grup_walker_honours_the_shared_depth_cap() {
        use crate::esm::cell::support::{
            parse_ltex_group, parse_modl_group, parse_movs_group, parse_mswp_group,
            parse_pkin_group, parse_scol_group, parse_txst_group,
        };
        use crate::esm::cell::walkers::{parse_cell_group, parse_refr_group};
        use crate::esm::cell::wrld::parse_wrld_children;
        use crate::esm::records::GameKind;

        // One fixture shape, three group types — see `tes5_group_typed`.
        //
        // The innermost payload is a deliberately TRUNCATED record header
        // (10 bytes, short of the 24 a TES5 header needs) — that is what
        // gives this test teeth. A walker that honours the cap calls
        // `skip_group` at the ceiling and never reads those bytes, so it
        // returns `Ok` with clean byte accounting. A walker that recurses
        // unguarded reaches the bottom and `read_record_header` fails
        // `ensure!(remaining >= header_size)`, so the `Err` arm below fires.
        // Byte accounting alone would NOT discriminate: an unguarded walker
        // that survived the descent still ends at `end`.
        let nest = |group_type: u32| {
            let mut bytes = vec![0xAAu8; 10];
            for _ in 0..(MAX_GRUP_NESTING_DEPTH + 128) {
                bytes = tes5_group_typed(bytes, group_type);
            }
            bytes
        };
        let any = nest(0); // walkers that recurse on any group
        let cell = nest(2); // parse_cell_group: interior block
        let wrld = nest(4); // parse_wrld_children: exterior block

        let check =
            |name: &str,
             bytes: &[u8],
             walk: &mut dyn FnMut(&mut EsmReader, usize) -> Result<()>| {
                let mut reader = EsmReader::new(bytes);
                walk(&mut reader, bytes.len()).unwrap_or_else(|e| {
                    panic!("{name}: over-depth GRUP input must be skipped without aborting: {e:#}")
                });
                assert_eq!(
                    reader.position(),
                    bytes.len(),
                    "{name}: skipping the over-depth group must preserve outer byte accounting"
                );
            };

        check("extract_records", &any, &mut |r, end| {
            extract_records(r, end, b"GMST", &mut |_, _| {})
        });
        check("extract_records_with_modl", &any, &mut |r, end| {
            let mut statics = HashMap::new();
            extract_records_with_modl(r, end, b"GMST", &mut statics, &mut |_, _| {})
        });
        check("extract_dial_with_info", &any, &mut |r, end| {
            let mut dialogues = HashMap::new();
            extract_dial_with_info(r, end, &mut dialogues, GameKind::Skyrim)
        });
        check("extract_quest_dialogue_scene_tree", &any, &mut |r, end| {
            let (mut quests, mut dialogues, mut scenes) =
                (HashMap::new(), HashMap::new(), HashMap::new());
            extract_quest_dialogue_scene_tree(
                r,
                end,
                &mut quests,
                &mut dialogues,
                &mut scenes,
                &mut HashMap::new(),
                GameKind::Skyrim,
            )
        });
        check("parse_refr_group", &any, &mut |r, end| {
            let (mut refs, mut land, mut navmeshes, mut pathgrids, mut deleted) =
                (Vec::new(), None, Vec::new(), Vec::new(), Vec::new());
            parse_refr_group(
                r,
                end,
                &mut refs,
                &mut land,
                &mut navmeshes,
                &mut pathgrids,
                &mut deleted,
                8, // arbitrary — this test only checks depth-guard byte accounting
                crate::esm::reader::GameKind::Skyrim,
            )
        });
        check("parse_modl_group", &any, &mut |r, end| {
            let mut statics = HashMap::new();
            parse_modl_group(r, end, &mut statics)
        });
        check("parse_ltex_group", &any, &mut |r, end| {
            let mut tables = crate::esm::cell::support::LtexTables::default();
            parse_ltex_group(r, end, GameKind::Fallout3NV, &mut tables)
        });
        check("parse_txst_group", &any, &mut |r, end| {
            let mut sets = HashMap::new();
            parse_txst_group(r, end, &mut sets, GameKind::Fallout3NV)
        });
        check("parse_scol_group", &any, &mut |r, end| {
            let (mut statics, mut scols) = (HashMap::new(), HashMap::new());
            parse_scol_group(r, end, &mut statics, &mut scols)
        });
        check("parse_pkin_group", &any, &mut |r, end| {
            let (mut statics, mut packins) = (HashMap::new(), HashMap::new());
            parse_pkin_group(r, end, &mut statics, &mut packins)
        });
        check("parse_movs_group", &any, &mut |r, end| {
            let (mut statics, mut movables) = (HashMap::new(), HashMap::new());
            parse_movs_group(r, end, &mut statics, &mut movables)
        });
        check("parse_mswp_group", &any, &mut |r, end| {
            let mut swaps = HashMap::new();
            parse_mswp_group(r, end, &mut swaps)
        });
        check("parse_cell_group", &cell, &mut |r, end| {
            let mut cells = HashMap::new();
            parse_cell_group(r, end, &mut cells, GameKind::Fallout3NV)
        });
        check("parse_wrld_children", &wrld, &mut |r, end| {
            let (mut exterior, mut persistent) = (HashMap::new(), None);
            parse_wrld_children(
                r,
                end,
                &mut exterior,
                &mut persistent,
                false,
                crate::esm::reader::GameKind::Skyrim,
            )
        });
    }
}

#[cfg(test)]
mod modl_flags_tests {
    use super::*;

    /// #5013 — `extract_records_with_modl_and_flags` must surface the
    /// record-header presentation flags alongside the subs; the
    /// Oblivion base-actor "Starts Dead" bit (0x80000) lives only on
    /// the header, which the flag-less variant cannot deliver.
    #[test]
    fn modl_walker_flags_variant_passes_record_header_flags() {
        // Header layout matches `tes5_record` above:
        // type(4) + size(4) + flags(4) + form_id(4) + 8 unknown. A
        // zero size means no sub-records to read.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"NPC_");
        bytes.extend_from_slice(&0u32.to_le_bytes()); // size: no subs
        bytes.extend_from_slice(&0x0008_0000u32.to_le_bytes()); // flags
        bytes.extend_from_slice(&0x0000_1234u32.to_le_bytes()); // form id
        bytes.extend_from_slice(&[0; 8]);

        let mut reader = EsmReader::new(&bytes);
        let mut statics = HashMap::new();
        let mut seen_flags: Vec<u32> = Vec::new();
        extract_records_with_modl_and_flags(
            &mut reader,
            bytes.len(),
            b"NPC_",
            &mut statics,
            &mut |_, flags, _| seen_flags.push(flags),
        )
        .expect("well-formed single NPC_ record must parse");
        assert_eq!(
            seen_flags,
            vec![0x0008_0000],
            "header flags must reach the closure"
        );
    }
}
