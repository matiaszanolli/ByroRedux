//! `parse_esm` and its load-order-aware sibling — the single-pass GRUP
//! walker behind every ESM read.
//!
//! Split out of `records/mod.rs` under #4219, which had grown into a
//! re-export barrel with a 435-line parsing entry point bolted on: the
//! setup, the 19-arm top-level GRUP dispatch and the post-walk assembly
//! all in one body, in a file whose other job is to be a table of
//! contents. The barrel is now only a barrel, and this module is only the
//! walk. Nothing moved but the text — `mod.rs` re-exports both entry
//! points, so every caller's path is unchanged.

use super::{
    common, dispatch_actor, dispatch_container, dispatch_global, dispatch_items,
    dispatch_misc_gameplay_a, dispatch_misc_gameplay_b, dispatch_misc_stub,
    dispatch_world_placement, EsmIndex, MaterialSwapRecord, MovableStaticRecord, PkinRecord,
    ScolRecord,
};
use crate::esm::cell::support::{
    parse_ltex_group, parse_movs_group, parse_mswp_group, parse_pkin_group, parse_scol_group,
    parse_txst_group,
};
use crate::esm::cell::walkers::parse_cell_group;
use crate::esm::cell::wrld::parse_wrld_group;
use crate::esm::cell::{CellData, EsmCellIndex, StaticObject, TextureSet};
use crate::esm::plugin_file::PluginFile;
use crate::esm::reader::{EsmReader, FormIdRemap, GameKind};
use anyhow::{Context, Result};
use byroredux_core::character::CharacterRulesProfile;
use std::collections::{HashMap, HashSet};

/// Every top-level GRUP FourCC `parse_esm_with_load_order`'s dispatch
/// routes to a parser, for tools that report routing coverage.
///
/// #4278 — `sf_smoke` kept its own hand-written copy of this list and it
/// drifted twice (SECH/AOPF, then OMOD/LVSP/SCEN), each time reporting
/// live dispatch arms as "skip" and understating coverage. (#4437 listed
/// LCTN in an earlier version of this history when it had no arm; it has
/// one now — the misc-stub arm below routes it, so it belongs in the list,
/// and removing it would under-report coverage — #5830, #6451.)
/// The list lives next to the match it describes, and
/// `dispatch_handled_fourccs_matches_the_live_dispatch_arms` fails if the
/// two ever disagree.
///
/// Era-gated arms (SCOL, PKIN, MOVS, MSWP) count as handled: the dispatch
/// routes them on the eras that have them and warn-skips them elsewhere,
/// which is a routing decision rather than a gap. `PDCL` is deliberately
/// absent — it has a dedicated arm that skips consciously and routes
/// nowhere (no decal-projection consumer exists yet), so a tool reporting
/// it as handled would be wrong.
pub const DISPATCH_HANDLED_FOURCCS: &[[u8; 4]] = &[
    *b"ACTI", *b"ADDN", *b"ALCH", *b"ALOC", *b"AMEF", *b"AMMO", *b"ANIO", *b"AOPF", *b"AORU", *b"APPA",
    *b"ARMA", *b"ARMO", *b"ASPC", *b"AVIF", *b"BNDS", *b"BOOK", *b"BPTD", *b"BSGN", *b"CAMS",
    *b"CCRD", *b"CDCK", *b"CELL", *b"CHAL", *b"CHIP", *b"CLAS", *b"CLMT", *b"CLOT", *b"CMNY", *b"CMPO", *b"CNDF",
    *b"COBJ", *b"CONT", *b"CPTH", *b"CREA", *b"CSNO", *b"CSTY", *b"DEBR", *b"DEHY", *b"DIAL",
    *b"DLBR", *b"DOBJ", *b"DOOR", *b"ECZN", *b"EFSH", *b"ENCH", *b"EQUP", *b"EXPL", *b"EYES", *b"FACT", *b"FLOR",
    *b"FLST", *b"FURN", *b"GDRY", *b"GLOB", *b"GMST", *b"GRAS", *b"HAIR", *b"HDPT", *b"HUNG", *b"IDLE",
    *b"IDLM", *b"IMAD", *b"IMGS", *b"IMOD", *b"INGR", *b"IPCT", *b"IPDS", *b"IRES", *b"KEYM", *b"KYWD", *b"LCRT", *b"LCTN",
    *b"LGTM", *b"LIGH", *b"LMSW", *b"LSCR", *b"LSCT", *b"LTEX", *b"LVLC", *b"LVLI", *b"LVLN", *b"LVSP", *b"MATT", *b"MESG",
    *b"MGEF", *b"MICN", *b"MISC", *b"MOVS", *b"MOVT", *b"MSET", *b"MSTT", *b"MSWP", *b"MTPT", *b"MUSC", *b"MUST", *b"NAVI",
    *b"NAVM", *b"NOTE", *b"NPC_", *b"OMOD", *b"OTFT", *b"PACK", *b"PERK", *b"PKIN", *b"PROJ",
    *b"PWAT", *b"QUST", *b"RACE", *b"RADS", *b"RCCT", *b"RCPE", *b"REGN", *b"RELA", *b"REPU", *b"RGDL",
    *b"RSPJ",
    *b"SCEN", *b"SCOL", *b"SCPT", *b"SCRL", *b"SECH", *b"SGST", *b"SLGM", *b"SLPD", *b"SMBN",
    *b"SMEN", *b"SMQN", *b"SNDR", *b"SOUN",
    *b"SPEL", *b"STAT", *b"TACT", *b"TERM", *b"TREE", *b"TRNS", *b"TXST", *b"VOLI", *b"VTYP", *b"WATR",
    *b"WEAP",
    *b"WRLD", *b"WTHS", *b"WTHR",
];

/// Parse an entire ESM/ESP file in a single pass.
///
/// Scene placements, light ranges and decoded navigation geometry in the
/// returned index use common Bethesda units (70/m), including Starfield's
/// metric source data. Rotations and authored object scales are unchanged.
/// Individual record readers retain their source-format values.
pub fn parse_esm(data: &[u8]) -> Result<EsmIndex> {
    parse_esm_with_load_order(data, None)
}

/// Translate the parser's binary-layout family into the character-policy row.
/// This is the only FO3/FNV rules split: their record layouts share
/// `GameKind::Fallout3NV`, while the measured master HEDRs remain distinct
/// (FO3 0.85/0.94, New Vegas 1.34).
pub(crate) fn character_rules_profile(game: GameKind, hedr_version: f32) -> CharacterRulesProfile {
    match game {
        GameKind::Oblivion => CharacterRulesProfile::OBLIVION,
        // `0.0` is the "no HEDR read" default (`from_header` then falls back to
        // `Fallout3NV`), not a detected FO3 header — only a real 0.85/0.94 is FO3 (#6780).
        GameKind::Fallout3NV if hedr_version > 0.0 && hedr_version < 1.0 => CharacterRulesProfile::FALLOUT3,
        GameKind::Fallout3NV => CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        GameKind::Skyrim => CharacterRulesProfile::SKYRIM,
        GameKind::Fallout4 => CharacterRulesProfile::FALLOUT4,
        GameKind::Fallout76 => CharacterRulesProfile::FALLOUT76,
        GameKind::Starfield => CharacterRulesProfile::STARFIELD,
    }
}

/// Parse an ESM/ESP with an explicit load-order remap.
///
/// `remap` rewrites every record's FormID top byte into the global
/// load order so maps in [`EsmIndex`] stay collision-free across
/// plugins. Pass `None` for single-plugin loads (the default today);
/// pass `Some(FormIdRemap { plugin_slot, master_slots, scheme })` when
/// loading a DLC or mod in a multi-plugin stack so Anchorage's new
/// form 0x01012345 doesn't collide with BrokenSteel's 0x01012345 in
/// the same map. See #445. Do not build the remap by hand: `scheme` is
/// per game (`FormIdScheme::Starfield` addresses small / medium masters in
/// their own `0xFE` / `0xFD` spaces, #6118), and a caller that leaves it at the
/// positional default mis-resolves every Starfield master reference. The
/// production constructor is `build_remap_for_plugin` in
/// `byroredux/src/cell_loader/load_order.rs`.
///
/// Multi-plugin loading is live since M46.0: `--master` is repeatable
/// on the CLI, and `byroredux/src/cell_loader/load_order.rs` builds a
/// real `FormIdRemap` per plugin and passes it to this function — see
/// `CLAUDE.md`'s usage section for the multi-master invocation shape
/// (`--master Skyrim.esm --master Update.esm --esm Dawnguard.esm`).
/// Every embedded FormID read anywhere in `records/` must go through
/// `common::remap_fid` so it participates in this remap.
pub fn parse_esm_with_load_order(data: &[u8], remap: Option<FormIdRemap>) -> Result<EsmIndex> {
    parse_esm_with_options(data, remap, ParseOptions::default())
}

/// What a walk gathers beyond the index's records.
#[derive(Debug, Clone, Default)]
pub struct ParseOptions {
    /// Keep the sub-records no parser decodes in [`EsmIndex::opaque_subrecords`] (LMC-REC-010). Off for a game's own
    /// master, whose records are on disk and numerous; on for the plugins a mod adds.
    pub collect_opaque: bool,
    /// The game to read the plugin as: a profile's game, which decides every plugin's dialect (LMC-REC-009). `None`
    /// reads it as its own header's game, for a file parsed on its own.
    pub game: Option<GameKind>,
    /// Keep each navmesh body no decoder reads ([`NavmRecord::packed_geometry`], Fallout 4) in the index. Off by
    /// default: nothing in the engine reads them, and they are the bulk of an FO4 index's navmesh bytes
    /// (Memory Residency PRD MRS-IDX-001). The `dump_navmesh` example asks for them.
    ///
    /// [`NavmRecord::packed_geometry`]: super::NavmRecord::packed_geometry
    pub keep_navmesh_bodies: bool,
    /// Where the plugin can be read again, and its index in the load order. With it every placement the walk reads
    /// carries a [`RefSource`](crate::esm::cell::RefSource) and the index holds a decoder for them
    /// ([`EsmCellIndex::plugin_sources`]), so the locator can resolve a reference whose cell is not held
    /// (MRS-IDX-006, -007). Without it nothing can be decoded later and every reference stays held.
    pub backing: Option<PluginBacking>,
}

/// A plugin the locator can read again: its load-order index and its bytes.
#[derive(Debug, Clone)]
pub struct PluginBacking {
    /// The plugin's index in the load order, the one every placement's `RefSource` names.
    pub index: u16,
    /// Where the plugin's records are read from.
    pub source: crate::esm::cell::PluginSource,
}

/// [`parse_esm_with_load_order`] with `options`.
pub fn parse_esm_with_options(data: &[u8], remap: Option<FormIdRemap>, options: ParseOptions) -> Result<EsmIndex> {
    parse_with_reader(EsmReader::new(data), remap, options)
}

/// [`parse_esm_with_options`] over a mapped plugin that gives back the pages the walk has passed (MRS-IDX-008): the
/// parse holds about a step of the file at a time, where the slice form's caller holds all of it. The index is the
/// same.
pub fn parse_esm_file(file: &PluginFile, remap: Option<FormIdRemap>, options: ParseOptions) -> Result<EsmIndex> {
    parse_with_reader(EsmReader::over_file(file), remap, options)
}

fn parse_with_reader(mut reader: EsmReader<'_>, remap: Option<FormIdRemap>, options: ParseOptions) -> Result<EsmIndex> {
    let mut index = EsmIndex::default();

    if let Some(r) = remap {
        reader.set_form_id_remap(r);
    }
    // Peek the TES4 file header so we can derive a GameKind from HEDR's
    // `Version` f32. ARMO/WEAP/AMMO DATA/DNAM layouts diverge across
    // FO3/FNV → Skyrim → FO4; without the HEDR discriminator every
    // Skyrim record would be parsed with the FO3/FNV schema and get
    // garbage stats (issue #347).
    let file_header = reader
        .read_file_header()
        .context("Failed to read ESM file header")?;
    let game = options.game.unwrap_or_else(|| {
        GameKind::from_header(reader.variant(), file_header.hedr_version, file_header.record_version)
    });
    // M41.0 Phase 1b — preserve game on the index so consumers
    // (NPC spawn dispatcher) can route per-version without
    // re-deriving from a HEDR they no longer have.
    index.game = game;
    reader.set_game(game);
    if options.collect_opaque {
        reader.enable_opaque_collection(game);
    }
    reader.set_keep_navmesh_bodies(options.keep_navmesh_bodies);
    reader.set_backed_plugin(options.backing.as_ref().map(|backing| backing.index));
    index.character_rules = character_rules_profile(game, file_header.hedr_version);
    let record_type_trace = reader.enable_record_type_trace();
    log::info!(
        "ESM file: {} records, {} master files",
        file_header.record_count,
        file_header.master_files.len(),
    );

    // Cell-side scratch state — fed directly into `index.cells` after
    // the unified walk. Pre-#527 these were owned by a separate first
    // pass through the file (`parse_esm_cells_with_load_order`); the
    // fused walker collapses both passes into one so a 70 MB ESM
    // doesn't go through the header decoder + sub-record walker
    // twice. See audit FNV-ESM-2.
    let mut cells: HashMap<String, CellData> = HashMap::new();
    let mut exterior_cells: HashMap<String, HashMap<(i32, i32), CellData>> = HashMap::new();
    let mut worldspace_persistent_cells: HashMap<String, CellData> = HashMap::new();
    let mut statics: HashMap<u32, StaticObject> = HashMap::new();
    let mut ltex = crate::esm::cell::support::LtexTables::default();
    let mut material_type_havok: HashMap<u32, u32> = HashMap::new();
    let mut worldspaces: HashMap<String, crate::esm::cell::WorldspaceRecord> = HashMap::new();
    let mut worldspace_climates: HashMap<String, u32> = HashMap::new();
    let mut texture_sets: HashMap<u32, TextureSet> = HashMap::new();
    let mut scols: HashMap<u32, ScolRecord> = HashMap::new();
    let mut packins: HashMap<u32, PkinRecord> = HashMap::new();
    let mut movables: HashMap<u32, MovableStaticRecord> = HashMap::new();
    let mut material_swaps: HashMap<u32, MaterialSwapRecord> = HashMap::new();
    let mut layered_material_swaps: HashMap<u32, super::LayeredMaterialSwapRecord> = HashMap::new();
    let mut material_path_forms: HashMap<u32, String> = HashMap::new();

    // #348 / #624 — push the TES4 `Localized` flag into a thread-local
    // so every record parser's FULL/DESC decoder can route through the
    // lstring helper. The RAII guard restores the previous value on
    // drop (including unwind from a panic mid-walk), so:
    //   * A subsequent parse of a non-localized plugin in the same
    //     process can't inherit a stale `Localized = true` flag.
    //   * Overlapping parses on the same thread (nested `parse_esm`
    //     calls) correctly stack — the outer parse's flag is restored
    //     when the inner guard drops.
    let _localized_guard = common::LocalizedPluginGuard::new(file_header.localized);
    let _game_guard = common::PluginGameGuard::new(game);

    // FO4-era record-type gate. PKIN (pack-ins), MOVS (movable statics), and
    // MSWP (material swaps) were introduced in Fallout 4 and don't exist in
    // vanilla Oblivion / FO3 / FNV / Skyrim masters (confirmed absent from
    // FalloutNV.esm by byte-scan). Pre-#1277-task3 these GRUPs were parsed
    // unconditionally, so a cross-game plugin stack injecting them into a
    // non-FO4 master would silently consume them — REFRs referencing those
    // form ids would then mis-resolve at cell-load time. The gate skips the
    // whole GRUP when game isn't FO4+ and warns once per record-type per
    // parse so a modder gets a single visible signal that their authoring
    // was dropped (and why) without log spam on every record.
    let is_fo4_plus = matches!(
        game,
        GameKind::Fallout4 | GameKind::Fallout76 | GameKind::Starfield,
    );
    // SCOL (static collections) is NOT FO4-only — it's a Gamebryo-Fallout
    // record present since FO3 (Oblivion 0, FO3 54, FNV 98, Skyrim 0,
    // FO4+ many). FalloutNV.esm carries 98 SCOL records referenced by 1084
    // REFRs (road segments, guardrails, debris LOD clusters — predominantly
    // exterior worldspace geometry). The FNV DATA layout is byte-identical to
    // the FO4 layout `parse_scol_group` already decodes, so the same arm
    // serves both eras; only the gate had wrongly excluded FNV/FO3 (#1538).
    let is_scol_era = is_fo4_plus || matches!(game, GameKind::Fallout3NV);
    let mut warned_scol = false;
    let mut warned_pkin = false;
    let mut warned_movs = false;
    let mut warned_mswp = false;
    let mut warned_pdcl = false;
    // #3722 — every OTHER label reaching the anonymous catch-all below
    // (i.e. every top-level GRUP with no dispatch arm at all) is
    // deduplicated through this set so `skipped_unconsumed_groups` gets
    // exactly one entry per distinct label, not one per group occurrence —
    // the routing-coverage signal, without per-record spam on a
    // multi-million-record master.
    let mut seen_unconsumed_labels: HashSet<[u8; 4]> = HashSet::new();

    // Walk top-level groups and dispatch by record-type label.
    while reader.remaining() > 0 {
        if !reader.is_group() {
            // Stray top-level record; skip it.
            let header = reader.read_record_header()?;
            reader.skip_record(&header);
            continue;
        }
        let group = reader.read_group_header()?;
        let end = reader.group_content_end(&group);
        let label = group.label;

        match &label {
            // ── Cell-only labels — formerly the entire first walker (#527 fusion). ──
            //
            // CELL / WRLD / LTEX / TXST / SCOL / PKIN / MOVS / MSWP have
            // no typed `EsmIndex.<map>` consumer; they only feed the
            // `cells` sub-tree. Calling the existing cell helpers
            // inline keeps the cell-loader's already-trusted parsing
            // path byte-identical while letting the unified walker
            // own the outer loop.
            b"CELL" => parse_cell_group(&mut reader, end, &mut cells, game)?,
            b"WRLD" => parse_wrld_group(
                &mut reader,
                end,
                &mut exterior_cells,
                &mut worldspace_persistent_cells,
                &mut worldspaces,
                &mut worldspace_climates,
                game,
            )?,
            b"LTEX" => {
                parse_ltex_group(&mut reader, end, game, &mut ltex)?
            }
            // #6048 — the material an LTEX `MNAM` names (Skyrim / FO4 / SF).
            b"MATT" => super::extract_records(&mut reader, end, b"MATT", &mut |fid, subs| {
                if let Some(id) = crate::esm::cell::support::matt_havok_material(game, subs) {
                    material_type_havok.insert(fid, id);
                }
            })?,
            b"TXST" => parse_txst_group(
                &mut reader,
                end,
                &mut texture_sets,
                game,
            )?,
            // FO3/FNV + FO4+ — see is_scol_era rationale above. Skipped only
            // for the eras that genuinely lack SCOL (Oblivion, Skyrim).
            b"SCOL" if is_scol_era => parse_scol_group(&mut reader, end, &mut statics, &mut scols)?,
            b"SCOL" => {
                if !warned_scol {
                    warned_scol = true;
                    log::warn!(
                        "ESM: SCOL GRUP encountered with GameKind::{:?} \
                         (HEDR {:.2}); SCOL doesn't exist in this era — skipping. \
                         Cross-game plugin risk: REFRs referencing the \
                         dropped form ids won't resolve at cell-load time.",
                        game,
                        file_header.hedr_version,
                    );
                }
                reader.skip_group(&group);
            }
            b"PKIN" if is_fo4_plus => {
                parse_pkin_group(&mut reader, end, &mut statics, &mut packins)?
            }
            b"PKIN" => {
                if !warned_pkin {
                    warned_pkin = true;
                    log::warn!(
                        "ESM: PKIN GRUP encountered with GameKind::{:?} \
                         (HEDR {:.2}); PKIN is FO4+ only — skipping. \
                         Cross-game plugin risk: pack-in contents won't resolve.",
                        game,
                        file_header.hedr_version,
                    );
                }
                reader.skip_group(&group);
            }
            b"MOVS" if is_fo4_plus => {
                parse_movs_group(&mut reader, end, &mut statics, &mut movables)?
            }
            b"MOVS" => {
                if !warned_movs {
                    warned_movs = true;
                    log::warn!(
                        "ESM: MOVS GRUP encountered with GameKind::{:?} \
                         (HEDR {:.2}); MOVS is FO4+ only — skipping. \
                         Cross-game plugin risk: movable-static REFRs \
                         referencing the dropped form ids won't resolve.",
                        game,
                        file_header.hedr_version,
                    );
                }
                reader.skip_group(&group);
            }
            b"MSWP" if is_fo4_plus => parse_mswp_group(&mut reader, end, &mut material_swaps)?,
            b"MSWP" => {
                if !warned_mswp {
                    warned_mswp = true;
                    log::warn!(
                        "ESM: MSWP GRUP encountered with GameKind::{:?} \
                         (HEDR {:.2}); MSWP is FO4+ only — skipping. \
                         Cross-game plugin risk: material-swap references \
                         won't resolve.",
                        game,
                        file_header.hedr_version,
                    );
                }
                reader.skip_group(&group);
            }
            // #5757 — Starfield's LMSW layered material swaps (what REFR
            // `XLMS` points at) and the MTPT material-path forms their
            // entries may name the source through. Both are EDID + REFL
            // reflection blobs whose Ref leaves are load-order remapped.
            // Only Starfield ships either label, so no `game` gate.
            b"LMSW" => {
                let remap = reader.get_form_id_remap();
                super::extract_records(&mut reader, end, b"LMSW", &mut |fid, subs| {
                    layered_material_swaps.insert(fid, super::parse_lmsw(fid, subs, &remap));
                })?
            }
            b"MTPT" => {
                let remap = reader.get_form_id_remap();
                super::extract_records(&mut reader, end, b"MTPT", &mut |fid, subs| {
                    if let Some(path) = super::parse_mtpt(subs, &remap) {
                        material_path_forms.insert(fid, path);
                    }
                })?
            }
            // PDCL (Starfield BGSProjectedDecal, #1568 / SF-D4-02) — the
            // single most frequent unresolved base type in Cydonia
            // (1846 REFRs / 67 forms). Decals are projected onto the
            // surrounding geometry and carry no MODL, so they could never
            // ride the `statics` path even if dispatched; a real
            // decal-projection consumer has to land before they mean
            // anything. Until then, skip consciously — name the skip in
            // telemetry (`skipped_unconsumed_groups`) so it stops
            // vanishing into the anonymous catch-all and warn once so a
            // Starfield load gets a single visible signal. Do NOT route
            // into `statics`.
            b"PDCL" => {
                if !warned_pdcl {
                    warned_pdcl = true;
                    index.skipped_unconsumed_groups.push(*b"PDCL");
                    log::warn!(
                        "ESM: PDCL GRUP encountered (Starfield \
                         BGSProjectedDecal, GameKind::{:?}, HEDR {:.2}); \
                         no decal-projection consumer exists yet — \
                         skipping. Placed decal REFRs won't resolve at \
                         cell-load time (cosmetic only: no collision or \
                         structural geometry is lost).",
                        game,
                        file_header.hedr_version,
                    );
                }
                reader.skip_group(&group);
            }
            // #2060 — everything below is grouped into per-domain dispatch
            // tables (mirroring the records/{actor,items,container,global,
            // misc}.rs split) instead of one 700-line flat arm list. Each
            // group below is a single OR-pattern that routes to a
            // `dispatch_*` function; the original per-label bodies moved
            // verbatim into those functions — see them for the per-record
            // history/rationale comments.
            b"STAT" | b"MSTT" | b"FURN" | b"DOOR" | b"FLOR" | b"IDLM" | b"BNDS"
            | b"ADDN" | b"TACT" | b"TREE" => {
                dispatch_world_placement::dispatch_world_placement_group(
                    &label,
                    &mut reader,
                    end,
                    &mut statics,
                    &mut index,
                )?;
            }
            b"WEAP" | b"ARMO" | b"AMMO" | b"MISC" | b"KEYM" | b"ALCH" | b"INGR" | b"BOOK"
            | b"SCRL" | b"NOTE" | b"OMOD" | b"CMPO" | b"IRES" | b"LIGH" | b"APPA" => {
                dispatch_items::dispatch_item_group(
                    &label,
                    &mut reader,
                    end,
                    &mut statics,
                    &mut index,
                    game,
                )?;
            }
            b"CONT" | b"LVLI" | b"LVLN" | b"LVLC" | b"LVSP" => {
                dispatch_container::dispatch_container_group(
                    &label,
                    &mut reader,
                    end,
                    &mut statics,
                    &mut index,
                )?;
            }
            b"NPC_" | b"CREA" | b"RACE" | b"CLAS" | b"FACT" => {
                dispatch_actor::dispatch_actor_group(
                    &label,
                    &mut reader,
                    end,
                    &mut statics,
                    &mut index,
                    game,
                )?;
            }
            b"GLOB" | b"GMST" | b"MOVT" => {
                dispatch_global::dispatch_global_group(&label, &mut reader, end, &mut index)?;
            }
            b"WTHR" | b"CLMT" | b"SCPT" | b"WATR" | b"NAVI" | b"NAVM" | b"REGN" | b"ECZN" | b"CNDF" | b"KYWD" | b"EQUP"
            | b"LGTM" | b"IMGS" | b"HDPT" | b"EYES" | b"HAIR" | b"PACK" | b"QUST" | b"DIAL"
            | b"DLBR" | b"SCEN" | b"MESG" | b"PERK" | b"SMBN" | b"SMEN" | b"SMQN" | b"WTHS" | b"AORU"
            | b"VOLI" | b"GDRY" => {
                dispatch_misc_gameplay_a::dispatch_misc_gameplay_a_group(
                    &label,
                    &mut reader,
                    end,
                    &mut index,
                    game,
                )?;
            }
            b"SPEL" | b"ENCH" | b"MGEF" | b"AVIF" | b"ACTI" | b"TERM" | b"FLST" | b"PROJ"
            | b"EFSH" | b"IMOD" | b"ARMA" | b"OTFT" | b"BPTD" | b"REPU" | b"EXPL" | b"CSTY"
            | b"IDLE" | b"IPCT" | b"IPDS" | b"COBJ" | b"RSPJ" => {
                dispatch_misc_gameplay_b::dispatch_misc_gameplay_b_group(
                    &label,
                    &mut reader,
                    end,
                    &mut statics,
                    &mut index,
                    game,
                )?;
            }
            b"ALOC" | b"ANIO" | b"ASPC" | b"CAMS" | b"CPTH" | b"DOBJ" | b"MICN" | b"MSET"
            | b"MUSC" | b"MUST" | b"SOUN" | b"SNDR" | b"VTYP" | b"AMEF" | b"DEBR" | b"GRAS" | b"IMAD" | b"LSCR"
            | b"LSCT" | b"PWAT" | b"RGDL" | b"TRNS" | b"DEHY" | b"HUNG" | b"RADS" | b"SLPD"
            | b"CCRD" | b"CDCK" | b"CHAL" | b"CHIP" | b"CMNY" | b"CSNO" | b"RCCT" | b"RCPE"
            | b"BSGN" | b"CLOT" | b"SGST" | b"SLGM" | b"SECH" | b"AOPF" | b"LCTN" | b"LCRT" | b"RELA" => {
                dispatch_misc_stub::dispatch_misc_stub_group(
                    &label,
                    &mut reader,
                    end,
                    game,
                    &mut statics,
                    &mut index,
                )?;
            }
            _ => {
                // #3722 — name every genuinely-unrouted label in
                // `skipped_unconsumed_groups` (not just PDCL's dedicated
                // arm above) so the routing-coverage signal is available
                // at runtime instead of needing an external walker.
                // Deduplicated per distinct label, matching the O(distinct
                // labels) cost the issue's own suggested fix calls for.
                if seen_unconsumed_labels.insert(label) {
                    index.skipped_unconsumed_groups.push(label);
                }
                reader.skip_group(&group);
            }
        }
    }
    index.opaque_subrecords = reader.take_opaque();
    let (reader_variant, reader_remap) = (reader.variant(), reader.shared_form_id_remap());
    drop(reader);
    let record_type_trace = std::rc::Rc::try_unwrap(record_type_trace)
        .expect("record metadata trace has one owner after ESM walk")
        .into_inner();
    index.record_types = record_type_trace.record_types;
    index.deleted_record_metadata = record_type_trace.deleted_records;
    index.partial_records = record_type_trace.partial_records;
    index.partial_form_payloads = record_type_trace.partial_form_payloads;
    // #1272 — drain per-cell navmeshes (collected by the cell walker's
    // child-GRUP loop) into the global `EsmIndex.navmeshes` map. The
    // top-level NAVM dispatch at the `b"NAVM"` arm above only ever
    // fires for non-vanilla mods that flatten NAVMs out of cell
    // children; vanilla Bethesda masters route every authored NAVM
    // through the cell tier. It runs before the #3543 prune below, so a
    // NAVM this plugin marks Deleted is pruned like any other tombstoned
    // record; drained after it, the tombstone re-entered the map and the
    // fold put it back over the master's pruned copy (71 navmeshes on
    // Skyrim SE + DLC, 8 on Fallout 4 + DLC, LMC-REC-011).
    for cell in cells.values_mut() {
        for navm in cell.navmeshes.drain(..) {
            index.navmeshes.insert(navm.form_id, navm);
        }
    }
    for wrld_cells in exterior_cells.values_mut() {
        for cell in wrld_cells.values_mut() {
            for navm in cell.navmeshes.drain(..) {
                index.navmeshes.insert(navm.form_id, navm);
            }
        }
    }
    for cell in worldspace_persistent_cells.values_mut()
        .chain(index.partial_form_payloads.unkeyed_cells.values_mut())
    {
        for navm in cell.navmeshes.drain(..) {
            index.navmeshes.insert(navm.form_id, navm);
        }
    }

    // #3543 — a base record this plugin marks Deleted (header flag 0x20)
    // was still parsed into its category map above; drop it now, so neither
    // this index nor anything it merges into carries the tombstoned
    // payload. `merge_from` applies the same set to the ACCUMULATED index,
    // which is what removes an earlier master's live copy.
    index.prune_deleted_records();

    // Fallout's Mods tab contains the loose MISC object referenced by an
    // OMOD's LNAM, not the OMOD definition itself. OMOD groups commonly
    // follow MISC, so classification is a post-walk pass rather than an
    // order-dependent mutation inside either dispatcher.
    index.classify_fallout_inventory_kinds();

    let total_exterior: usize = exterior_cells.values().map(|m| m.len()).sum();
    let wrld_names: Vec<&str> = exterior_cells.keys().map(|s| s.as_str()).collect();
    // An LTEX carries a direct ICON path (Oblivion) or a TNAM (FO3+); the
    // TNAM ones resolve against the merged TXSTs, so count both here.
    log::info!(
        "ESM parsed: {} interior cells, {} exterior cells across {} worldspaces, {} base objects, {} landscape textures",
        cells.len(),
        total_exterior,
        exterior_cells.len(),
        statics.len(),
        ltex.direct_paths.len() + ltex.ltex_to_txst.len(),
    );
    if !wrld_names.is_empty() {
        log::info!("  Worldspaces: {:?}", wrld_names);
    }

    index.cells = EsmCellIndex {
        cells,
        exterior_cells,
        worldspace_persistent_cells,
        statics,
        landscape_textures: ltex.direct_paths,
        landscape_texture_txsts: ltex.ltex_to_txst,
        landscape_grasses: ltex.ltex_to_grass,
        landscape_texture_names: ltex.editor_ids,
        landscape_texture_havok: ltex.havok,
        material_type_havok,
        worldspaces,
        worldspace_climates,
        texture_sets,
        scols,
        packins,
        movables,
        material_swaps,
        layered_material_swaps,
        material_path_forms,
        ..Default::default()
    };
    // LTEX.TNAM → TXST: resolved here against this plugin's own TXSTs, and
    // again by `merge_from` once a master's TXSTs are in the same index
    // (#6036). LAND needs the full set (TX01 normal, TX07 specular), not just
    // the TX00 diffuse `landscape_textures` carries.
    index.cells.resolve_landscape_texture_sets();
    if let Some(backing) = options.backing {
        let decoder = crate::esm::cell::PluginDecoder::new(
            backing.source,
            reader_variant,
            game,
            reader_remap,
        );
        index.cells.set_plugin_decoder(backing.index, decoder);
    }
    super::spatial_units::normalize(&mut index);
    // AIP-SCHED-004: the calendar's weekday origin is decided here, from the master read, and held as one value.
    index.weekday_origin =
        super::calendar::weekday_origin(game, file_header.hedr_version, super::calendar::start_date(&index.globals));

    // Single source of truth — both this line and `index.total()` walk
    // the same `EsmIndex::categories` table so adding a new record
    // category is a single-edit operation. See #634 / FNV-D2-06.
    log::info!("{}", index.category_breakdown());

    // Localized thread-local restored automatically when
    // `_localized_guard` drops — including on early-return paths and
    // panic unwinds. See #624.
    Ok(index)
}
