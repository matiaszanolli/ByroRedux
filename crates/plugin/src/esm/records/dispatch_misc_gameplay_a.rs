//! Misc-gameplay dispatch, part A — split out of
//! `parse_esm_with_load_order` (#2060). Weather/climate/world-state
//! (WTHR/CLMT/SCPT/WATR/NAVI/NAVM/REGN/ECZN/LGTM/IMGS/HDPT/EYES/HAIR)
//! plus AI/dialogue records (PACK/QUST/SCEN/DIAL/MESG/PERK) — all typed-only,
//! no `cells.statics` placement. See `dispatch_misc_gameplay_b.rs` for
//! the combat/magic/supporting half of this domain.

use super::*;

/// Handles one of this domain's labels; the caller has already
/// verified `label` is one of them.
pub(super) fn dispatch_misc_gameplay_a_group(
    label: &[u8; 4],
    reader: &mut EsmReader,
    end: usize,
    index: &mut EsmIndex,
    game: GameKind,
) -> Result<()> {
    match label {
        // Weather records — sky colors, fog, wind, clouds.
        b"WTHR" => {
            // #4069 — the Skyrim path's MNAM/NNAM are SPGD/RFCT
            // cross-references and need the load-order remap.
            let wthr_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"WTHR", &mut |fid, subs| {
                // `game` threaded through (#539 / M33-07) — Skyrim WTHR
                // has a different sub-record schema and the FNV-only
                // arm needs gating so a 320-B Skyrim NAM0 doesn't get
                // truncated to "first 240 B = FNV colours" silently
                // once M32.5 routes Skyrim.esm through this dispatch.
                index
                    .weathers
                    .insert(fid, parse_wthr(fid, subs, game, &wthr_remap));
            })?
        }
        // Climate records — weather probability tables. The WLST
        // entry size dispatches off `game` (M33-08 / #540) so
        // multi-of-3-entry Oblivion CLMTs don't autodetect to the
        // 12-byte FO3+ schema and mis-thread their FormID slots.
        b"CLMT" => {
            // #4066 — WLST carries cross-record WTHR FormIDs that need the
            // same load-order remap as every other cross-reference. Hoisted
            // ahead of `extract_records` because the closure borrows
            // `reader` mutably, exactly as the `WATR` arm below does.
            let clmt_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"CLMT", &mut |fid, subs| {
                index
                    .climates
                    .insert(fid, parse_clmt(fid, subs, game, &clmt_remap));
            })?
        }
        // #5364 — Starfield's WTHS weather-settings records: the
        // EDID + BGS-reflection-blob replacement for WTHR. RFDP (the
        // parent WTHS) is a cross-record FormID, so the remap threads
        // through like CLMT's WLST above. Only Starfield ships the
        // label, so no `game` gate is needed.
        b"WTHS" => {
            let wths_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"WTHS", &mut |fid, subs| {
                index
                    .weather_settings
                    .insert(fid, parse_wths(fid, subs, &wths_remap));
            })?
        }
        // FO3 / FNV / Oblivion pre-Papyrus SCPT scripts — bytecode
        // blob + source text + local-var table. Pre-#443 the group
        // fell through to the catch-all skip and every NPC / item
        // SCRI cross-reference dangled. Runtime execution is out
        // of scope for this fix — extraction only.
        b"SCPT" => {
            // #4069 — SCRO carries object cross-references. (SCRV is a
            // variable index, not a FormID, and is deliberately left raw.)
            let scpt_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"SCPT", &mut |fid, subs| {
                index
                    .scripts
                    .insert(fid, parse_scpt(fid, subs, &scpt_remap));
            })?
        }
        // Supplementary records previously catch-all-skipped (#458).
        // Stubs capture EDID + form refs + scalar fields; full
        // per-record decoding lands with the consuming subsystem.
        b"WATR" => {
            // #3200 — XNAM carries a cross-record SPEL FormID that needs
            // the same load-order remap as every other cross-reference.
            let watr_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"WATR", &mut |fid, subs| {
                index
                    .waters
                    .insert(fid, parse_watr(fid, subs, game, &watr_remap));
            })?
        }
        b"NAVI" => {
            // XCT-ROUTE-003 — `NVCI` door links name door REFRs.
            let remap = reader.get_form_id_remap();
            extract_records(reader, end, b"NAVI", &mut |fid, subs| {
                index.navi_info.insert(fid, parse_navi(fid, subs, &remap));
            })?
        }
        // #3401 — both carry embedded FormIDs (NAVM: parent cell,
        // cross-tile mesh, door REFR; REGN: weather / sound / object /
        // imposter forms).
        b"NAVM" => {
            let remap = reader.get_form_id_remap();
            let keep_body = reader.keeps_navmesh_bodies();
            extract_records(reader, end, b"NAVM", &mut |fid, subs| {
                index.navmeshes.insert(fid, parse_navm_for_index(fid, subs, &remap, keep_body));
            })?
        }
        b"REGN" => {
            let remap = reader.get_form_id_remap();
            extract_records(reader, end, b"REGN", &mut |fid, subs| {
                index.regions.insert(fid, parse_regn(fid, subs, &remap));
            })?
        }
        // #3715 — DATA carries an embedded owner (faction/actor) FormID.
        b"ECZN" => {
            let eczn_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"ECZN", &mut |fid, subs| {
                index
                    .encounter_zones
                    .insert(fid, parse_eczn(fid, subs, game, &eczn_remap));
            })?
        }
        // Starfield condition forms (`ConditionForm.IsTrue`).
        b"CNDF" => {
            let cndf_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"CNDF", &mut |fid, subs| {
                index.condition_forms.insert(fid, parse_cndf(fid, subs, &cndf_remap));
            })?
        }
        // Fallout 4 attraction rules: radius, delays and flags (CK *AttractionRule*).
        b"AORU" => extract_records(reader, end, b"AORU", &mut |fid, subs| {
            index.attraction_rules.insert(fid, parse_aoru(fid, subs));
        })?,
        // Keyword editor ids: the animation-archetype keywords are told
        // apart by name (`AnimArchetype…`).
        // Hand Equipment PRD (HND-SLOT-001) — equip slots: which body position an item takes.
        b"EQUP" => {
            let equp_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"EQUP", &mut |fid, subs| {
                index.equip_slots.insert(fid, parse_equp(fid, subs, &equp_remap));
            })?
        }
        b"KYWD" => {
            let kywd_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"KYWD", &mut |fid, subs| {
                index.keywords.insert(fid, parse_kywd(fid, subs, &kywd_remap));
            })?
        }
        // LGTM lighting templates — consumer lands alongside #379
        // (per-field inheritance fallback on cells without XCLL).
        b"LGTM" => {
            // VLM-HF-011 — `WGDR` is a `GDRY` cross-reference, so it takes the load-order remap.
            let lgtm_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"LGTM", &mut |fid, subs| {
                index
                    .lighting_templates
                    .insert(fid, parse_lgtm(fid, subs, game, &lgtm_remap));
            })?
        }
        // VLM-HF-010 / -011 — the authored god-ray records: Skyrim SE `VOLI` and FO4 `GDRY`.
        // Decoded for the census and a future consumer; nothing reads them yet (§10 Q8).
        // Skyrim SE's and FO76's layout (single-float sub-records; FO76 omits `LNAM`, `wbDefinitionsFO76.pas:18855`)
        // is decoded, so the FO76 weathers' `HNAM` references resolve (#6791). Starfield's `VOLI` is a
        // 1,832-byte `BETH` reflection blob (`REFL`, `BGSVolumetricLighting`, 42 records in
        // `Starfield.esm`), a different record that needs the reflection decoder, so it is walked
        // and not stored rather than misread through Skyrim's tags.
        b"VOLI" => extract_records(reader, end, b"VOLI", &mut |fid, subs| {
            if matches!(game, GameKind::Skyrim | GameKind::Fallout76) {
                index.volumetric_lighting.insert(fid, parse_voli(fid, subs));
            }
        })?,
        b"GDRY" => extract_records(reader, end, b"GDRY", &mut |fid, subs| {
            index.god_rays.insert(fid, parse_gdry(fid, subs));
        })?,
        // #624 / #4416 — IMGS image spaces, decoded to the canonical
        // grade per game (`parse_imgs`). CELL.XCIM, WRLD.INAM and
        // WTHR.IMSP resolve here.
        b"IMGS" => extract_records(reader, end, b"IMGS", &mut |fid, subs| {
            index.image_spaces.insert(fid, parse_imgs(fid, subs, game));
        })?,
        b"HDPT" => {
            // #5408 — `HNAM` extra-part FormIDs are plugin-local.
            let hdpt_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"HDPT", &mut |fid, subs| {
                index.head_parts.insert(fid, parse_hdpt(fid, subs, &hdpt_remap));
            })?
        }
        b"EYES" => extract_records(reader, end, b"EYES", &mut |fid, subs| {
            index.eyes.insert(fid, parse_eyes(fid, subs));
        })?,
        b"HAIR" => extract_records(reader, end, b"HAIR", &mut |fid, subs| {
            index.hair.insert(fid, parse_hair(fid, subs));
        })?,
        // AI / dialogue / effect stubs (#446, #447). Follow the
        // #458 supplementary-record pattern: minimal struct
        // (EDID + FULL + a few scalars), no deep decoding.
        b"PACK" => {
            // PLDT's Near Reference / In Cell / Object ID FormIDs are
            // plugin-local; remap to global here (same #1666 pattern
            // as QUST/PERK) so consumers compare against entities'
            // global FormIdComponents.
            let pack_remap = reader.get_form_id_remap();
            // The record header's form version rides along: the `PSDT` month byte is stored +1 from form
            // version 122 (AIP-SCHED-002).
            reader.for_each_record(end, Some(b"PACK"), |header, subs| {
                index.packages.insert(
                    header.form_id,
                    parse_pack_versioned(header.form_id, &subs, &pack_remap, game, header.form_version),
                );
            })?;
        }
        // #2908 / ESM-D4-02 — FO4 nests its entire dialogue/scene tree
        // (DIAL/INFO/SCEN, 117,230 records on FO4 alone) as children of
        // this GRUP instead of shipping separate top-level DIAL/SCEN
        // groups (Starfield ships the top-level DIAL/SCEN labels but
        // empty — its real content is under QUST too). The generic
        // single-type `extract_records` walker used here pre-fix
        // silently `skip_record`d every non-QUST record it found.
        // `extract_quest_dialogue_scene_tree` routes QUST/DIAL/INFO/SCEN
        // by record type regardless of nesting depth; stage CTDA params
        // and every other FormID field these parsers touch already go
        // through the plugin-local → global remap internally (#1666),
        // same as before.
        b"QUST" => extract_quest_dialogue_scene_tree(
            reader,
            end,
            &mut index.quests,
            &mut index.dialogues,
            &mut index.scenes,
            &mut index.dialogue_branches,
            game,
        )?,
        // #5366 — Story Manager nodes. Skyrim+ authors three flat
        // top-level groups (`SMBN` branch / `SMEN` event / `SMQN`
        // quest); the tree is pointer-encoded (PNAM parent + SNAM
        // next-sibling), so no nesting walk is needed. Pointer fields
        // remap inside `parse_sm_node`.
        b"SMBN" | b"SMEN" | b"SMQN" => {
            let sm_remap = reader.get_form_id_remap();
            let label_copy = *label;
            extract_records(reader, end, label, &mut |fid, subs| {
                let kind = match &label_copy {
                    b"SMBN" => SmNodeKind::Branch,
                    b"SMEN" => SmNodeKind::Event,
                    _ => SmNodeKind::Quest,
                };
                index
                    .story_manager_nodes
                    .insert(fid, parse_sm_node(kind, fid, subs, &sm_remap));
            })?;
        }
        // #5037 — Skyrim's top-level `DLBR` group (FO4 nests its branches
        // under `QUST`, routed above).
        b"DLBR" => {
            let dlbr_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"DLBR", &mut |fid, subs| {
                index
                    .dialogue_branches
                    .insert(fid, parse_dlbr(fid, subs, &dlbr_remap));
            })?;
        }
        b"SCEN" => {
            // Scene package/topic/quest references and CTDA parameters are
            // plugin-local. Normalize them at ingestion so the runtime scene
            // player can compare against the merged index directly.
            let scen_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"SCEN", &mut |fid, subs| {
                index.scenes.insert(fid, parse_scen(fid, subs, &scen_remap));
            })?;
        }
        // DIAL tops a nested GRUP tree: a top-level GRUP labelled
        // "DIAL" containing DIAL records, each (often) followed by
        // a Topic Children sub-GRUP (group_type == 7) whose label
        // is the parent DIAL's form_id u32 and whose contents are
        // INFO records. The generic `extract_records` walker
        // filters on a single `expected_type` and silently drops
        // every INFO. The dedicated walker below threads both
        // record types through. See #631 / #447.
        b"DIAL" => extract_dial_with_info(reader, end, &mut index.dialogues, game)?,
        b"MESG" => {
            // #4071 — QNAM ties the message to a QUST; cross-record.
            let mesg_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"MESG", &mut |fid, subs| {
                index
                    .messages
                    .insert(fid, parse_mesg(fid, subs, &mesg_remap));
            })?
        }
        b"PERK" => {
            // Entry CTDA params are plugin-local FormIDs; remap to global
            // (#1666) so `HasPerk` / `GetIsID` compare in the same space as
            // entities' global FormIdComponents.
            let perk_remap = reader.get_form_id_remap();
            extract_records(reader, end, b"PERK", &mut |fid, subs| {
                index.perks.insert(fid, parse_perk(fid, subs, game, &perk_remap));
            })?;
        }
        _ => unreachable!("dispatch_misc_gameplay_a_group: unexpected label {label:?}"),
    }
    Ok(())
}
