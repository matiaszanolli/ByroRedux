//! `EsmIndex` aggregate struct + per-category bookkeeping (`categories`,
//! `total`, `category_breakdown`, `merge_from`).
//!
//! A `pub use` re-export from `mod.rs` keeps
//! `byroredux_plugin::esm::records::EsmIndex` the path every external
//! caller uses (#1118, TD9-003).

use super::super::cell::EsmCellIndex;
use super::super::reader::GameKind;
use super::vats_camera::{CameraPathRecord, CameraShotRecord};
use super::{
    ActiRecord, ArmaRecord, AvifRecord, BptdRecord, ChalRecord, ClassRecord, ClimateRecord, CobjRecord,
    ContainerRecord, CstyRecord, DialRecord, DlbrRecord, CndfRecord, EqupRecord, KywdRecord, EcznRecord, EfshRecord, EnchRecord,
    ExplRecord, EyesRecord, FactionRecord, FlstRecord, GameSetting, GlobalRecord, MovementType, GrasRecord, HairRecord,
    HdptRecord,
    IdleRecord, ImadRecord, LctnRecord, ImgsRecord, ImodRecord, InfoRecord, IpctRecord, IpdsRecord, ItemRecord,
    GdryRecord, LeveledList, LgtmRecord, LoadScreenRecord, LoadScreenTransform, MesgRecord, MgefRecord,
    DefaultMusic, MediaLocationRecord, MediaSetRecord, MinimalEsmRecord, MuscRecord, MustRecord, RadiationStageRecord, ResolvedLoadScreenModel,
    NaviRecord, NavmRecord,
    NpcRecord, OtftRecord, PackRecord, PerkRecord, ProjRecord, QustRecord, RaceRecord, RcctRecord, RcpeRecord, RegnRecord,
    RepuRecord, ScenRecord, ScriptRecord, SlgmRecord, SmNodeRecord, SounRecord, SpelRecord,
    TermRecord, TreeRecord, VoliRecord, WatrRecord, WeatherRecord, WeatherSettingsRecord,
};
use std::collections::{HashMap, HashSet};

/// One entry in the [`EsmIndex::categories`] table: a display label, count
/// accessor, and merge operation. Keeping all three together makes the table
/// the single source of truth for top-level record maps.
pub type CategoryEntry = (
    &'static str,
    fn(&EsmIndex) -> usize,
    fn(&mut EsmIndex, &mut EsmIndex),
    // #3543 — drop every record whose FormID is tombstoned (header flag
    // `0x20`, Deleted). Part of the entry so a new category cannot be added
    // that silently ignores deletions, the same way the merge op stops one
    // being omitted from load-order folding (#2907).
    fn(&mut EsmIndex, &HashSet<u32>),
);

macro_rules! map_category {
    ($label:literal, $field:ident) => {
        (
            $label,
            |index: &EsmIndex| index.$field.len(),
            |target: &mut EsmIndex, source: &mut EsmIndex| {
                target.$field.extend(std::mem::take(&mut source.$field));
            },
            |index: &mut EsmIndex, deleted: &HashSet<u32>| {
                index.$field.retain(|form_id, _| !deleted.contains(form_id));
            },
        )
    };
}

/// As [`map_category`], but for a map keyed by something other than the
/// record's own FormID — the tombstone has to be matched against the
/// **value**. `magic_effects_by_code` is the only such table.
macro_rules! map_category_keyed_by_value {
    ($label:literal, $field:ident) => {
        (
            $label,
            |index: &EsmIndex| index.$field.len(),
            |target: &mut EsmIndex, source: &mut EsmIndex| {
                target.$field.extend(std::mem::take(&mut source.$field));
            },
            |index: &mut EsmIndex, deleted: &HashSet<u32>| {
                index.$field.retain(|_, form_id| !deleted.contains(form_id));
            },
        )
    };
}

/// A category held by the cell index. `EsmCellIndex::merge_from` folds it, so its merge is a no-op here; its prune is
/// not (LMC-REC-004): a deleted base record leaves the merged index whichever map holds it. The `cells` row prunes
/// cells by their own form ID ([`prune_deleted_cells`]); every other row is keyed by form ID. Placements inside a cell
/// have their own tombstone handling: the REFR walk drops Deleted records before they reach `over` (`walkers.rs`,
/// #1660), and `CellData::deleted_refs` (#2370) carries removals across masters.
macro_rules! cell_category {
    ($label:literal, cells) => {
        (
            $label,
            |index: &EsmIndex| index.cells.cells.len(),
            |_target: &mut EsmIndex, _source: &mut EsmIndex| {},
            prune_deleted_cells,
        )
    };
    ($label:literal, $field:ident) => {
        (
            $label,
            |index: &EsmIndex| index.cells.$field.len(),
            |_target: &mut EsmIndex, _source: &mut EsmIndex| {},
            |index: &mut EsmIndex, deleted: &HashSet<u32>| {
                index.cells.$field.retain(|form_id, _| !deleted.contains(form_id));
            },
        )
    };
}

/// LMC-REC-004 — a CELL whose record is deleted leaves the index: interior, exterior and worldspace-persistent cells
/// alike, keyed by name or grid but identified by their form ID. Its placed references go with it. Deleting plugins
/// delete those too (DLCCoast.esm deletes interior `001DFB07` and all 29 of its references); a reference that no
/// deletion covers is logged, because what the original engine does with one is not documented (Phase 0: verify).
fn prune_deleted_cells(index: &mut EsmIndex, deleted: &HashSet<u32>) {
    let keep = |cell: &super::super::cell::CellData| {
        let gone = cell.form_id != 0 && deleted.contains(&cell.form_id);
        if gone {
            let live = cell.references.iter().filter(|placed| !deleted.contains(&placed.form_id)).count();
            if live > 0 {
                log::warn!("deleted CELL {:08X} ('{}') still held {live} references no deletion covers; they leave with it", cell.form_id, cell.editor_id);
            }
        }
        !gone
    };
    let cells = &mut index.cells;
    cells.cells.retain(|_, cell| keep(cell));
    for grid in cells.exterior_cells.values_mut() {
        grid.retain(|_, cell| keep(cell));
    }
    cells.worldspace_persistent_cells.retain(|_, cell| keep(cell));
}

/// #5375 — fold one override plugin's INFO into the topic's composed
/// list. A same-FormID INFO replaces its master copy in place (keeping
/// the position the authored chain gives it); a new INFO inserts
/// directly after its `PNAM` (`previous_info`) predecessor when that
/// INFO is already in the list — the chain order Bethesda serializes
/// the Topic Children group in, which the dialogue selection's
/// file-order tie-break consumes.
///
/// #5494 — a run of `PNAM == 0` heads from one override composes in the
/// plugin's own file order: the first INFO of the run goes to the front
/// and each later head lands after the previous INFO this override
/// contributed (head or follower alike — authored runs interleave head
/// chains, so the cursor follows contributions, not just heads). Pre-fix
/// every head went to index 0, composing the run in REVERSE file order —
/// and since a plugin authors its catch-all fallback LAST in its group,
/// the fallback came out first, where `select_info`'s file-order rule
/// takes the first passing INFO: on The Pitt's GREETING the
/// unconditional "Go away." goodbye shadowed all 92 conditioned Downtown
/// greetings for every speaker. Where an override's head run sits
/// relative to the master's own heads (ahead of them, here) is an
/// unsourced engine choice — no dump or doc pins it; only the run's
/// internal order is observable in authored data. `last_from_plugin` is
/// per-override state keyed by FormID, not position, so interleaved
/// inserts cannot skew it.
fn fold_infos_into_topic(infos: &mut Vec<InfoRecord>, incoming: Vec<InfoRecord>) {
    // #5644 — one pass over the whole contribution. Folding the INFOs one
    // at a time re-scanned the composed list for every lookup (`position`
    // for the replace check, again for the predecessor), O(N×M) per
    // overridden topic, and `Vec::insert` shifted the tail on top of that.
    // Here a FormID → node map answers every lookup in O(1), replacements
    // write in place, and insertions are recorded against their anchor and
    // flattened once at the end. The placement rule is the one-at-a-time
    // fold's, unchanged: see `fold_info_into_topic_reference`.
    //
    // Node ids: `0..master_len` are the composed list's own entries (they
    // never move while folding), `master_len + k` the k-th added INFO.
    const HEAD: usize = usize::MAX;
    let master_len = infos.len();
    let mut node_of: HashMap<u32, usize> = HashMap::with_capacity(master_len + incoming.len());
    for (position, existing) in infos.iter().enumerate() {
        // The first occurrence wins, as `position` did.
        node_of.entry(existing.form_id).or_insert(position);
    }
    let mut added: Vec<InfoRecord> = Vec::new();
    // Added nodes anchored directly after a node, in insertion order. A
    // later insert after the same anchor lands nearer to it, so the final
    // order walks each anchor's list newest-first.
    let mut after: HashMap<usize, Vec<usize>> = HashMap::new();
    // Added nodes appended to the end, in order.
    let mut tail: Vec<usize> = Vec::new();
    // #5494 — the latest INFO this override contributed.
    let mut last_from_plugin: Option<u32> = None;

    for info in incoming {
        if let Some(&node) = node_of.get(&info.form_id) {
            // A re-authored INFO keeps its position but still counts as
            // this plugin's latest contribution, so the next new head
            // composes after it in authored order.
            last_from_plugin = Some(info.form_id);
            if node < master_len {
                infos[node] = info;
            } else {
                added[node - master_len] = info;
            }
            continue;
        }
        let anchor = if info.previous_info == 0 {
            match last_from_plugin {
                Some(prev) => node_of.get(&prev).copied(),
                None => Some(HEAD),
            }
        } else {
            node_of.get(&info.previous_info).copied()
        };
        let form_id = info.form_id;
        let node = master_len + added.len();
        added.push(info);
        node_of.insert(form_id, node);
        match anchor {
            Some(anchor) => {
                last_from_plugin = Some(form_id);
                after.entry(anchor).or_default().push(node);
            }
            None => tail.push(node),
        }
    }
    if added.is_empty() {
        return;
    }

    // Flatten: HEAD's inserts, then each master entry followed by its
    // inserts, then the appended run — every node followed by its own
    // anchored inserts, newest first.
    let mut master: Vec<Option<InfoRecord>> = std::mem::take(infos).into_iter().map(Some).collect();
    let mut added: Vec<Option<InfoRecord>> = added.into_iter().map(Some).collect();
    let mut composed = Vec::with_capacity(master_len + added.len());
    let mut stack: Vec<usize> = Vec::new();
    let roots = std::iter::once(HEAD)
        .chain(0..master_len)
        .chain(tail.iter().copied());
    for root in roots {
        if root == HEAD {
            // HEAD is not an INFO: only its anchored inserts are emitted.
            if let Some(children) = after.get(&HEAD) {
                stack.extend(children.iter().copied());
            }
        } else {
            stack.push(root);
        }
        while let Some(node) = stack.pop() {
            let record = if node < master_len {
                master[node].take()
            } else {
                added[node - master_len].take()
            };
            composed.extend(record);
            if let Some(children) = after.get(&node) {
                stack.extend(children.iter().copied());
            }
        }
    }
    *infos = composed;
}

/// The pre-#5644 one-INFO-at-a-time fold, kept verbatim as the oracle the
/// batched [`fold_infos_into_topic`] is checked against.
#[cfg(test)]
fn fold_info_into_topic_reference(
    infos: &mut Vec<InfoRecord>,
    info: InfoRecord,
    last_from_plugin: &mut Option<u32>,
) {
    if let Some(position) = infos
        .iter()
        .position(|existing| existing.form_id == info.form_id)
    {
        *last_from_plugin = Some(info.form_id);
        infos[position] = info;
        return;
    }
    let insert_at = if info.previous_info == 0 {
        match *last_from_plugin {
            Some(prev) => infos
                .iter()
                .position(|existing| existing.form_id == prev)
                .map(|position| position + 1),
            None => Some(0),
        }
    } else {
        infos
            .iter()
            .position(|existing| existing.form_id == info.previous_info)
            .map(|position| position + 1)
    };
    match insert_at {
        Some(at) => {
            *last_from_plugin = Some(info.form_id);
            infos.insert(at, info);
        }
        None => infos.push(info),
    }
}

/// Aggregated index of every record category we currently parse.
///
/// `cells` retains the existing structure used by the cell loader and
/// renderer. The other maps are new in M24.
#[derive(Debug, Default)]
pub struct EsmIndex {
    /// Game variant this index was parsed against, derived from the
    /// TES4 HEDR `Version` and record-header version by
    /// [`GameKind::from_header`]. Carried
    /// forward through [`merge_from`] (last-write-wins — multi-plugin
    /// loads always share a single game variant in practice).
    /// Consumed by the cell loader's NPC dispatch (M41.0 Phase 1b)
    /// to gate runtime-FaceGen vs pre-baked-FaceGen spawn paths.
    pub game: GameKind,
    /// Canonical character policy selected once from the source master header.
    /// Unlike `game`, this deliberately distinguishes FO3 from New Vegas.
    pub character_rules: byroredux_core::character::CharacterRulesProfile,
    /// The weekday (0 Sunday .. 6 Saturday) the game clock starts on, resolved once from the master (AIP-SCHED-004,
    /// [`super::calendar::weekday_origin`]); `None` where no source establishes it.
    pub weekday_origin: Option<u8>,
    /// #6227 — the plugin file names of the load order (lower-cased, in
    /// order), set by the load-order driver once every plugin is folded in.
    /// Rules the executable keys on a loaded plugin rather than a record
    /// read it (New Vegas's add-on level-cap raises). Empty for a lone parse.
    pub plugin_files: Vec<String>,
    /// Remapped FormID → four-byte signature for every consumed record.
    pub record_types: HashMap<u32, [u8; 4]>,
    /// Tombstones retained across plugin merges so deleted overrides remove
    /// metadata inherited from an earlier master.
    pub deleted_record_metadata: HashSet<u32>,
    /// This plugin's records that set record flag `0x4000`, xEdit's "Partial Form" (#7275). Per plugin: the fold reads
    /// it from the index it is folding in (a partial `LCTN` overlays the record it overrides, and the provenance marks
    /// the override) and never carries it into the merged index.
    pub partial_records: HashSet<u32>,
    /// Parsed members and grid-less exterior cells carried by this plugin's partial forms.
    #[doc(hidden)]
    pub partial_form_payloads: crate::esm::reader::PartialFormPayloads,
    /// The sub-records no parser decoded in the plugin this index was parsed from, by remapped FormID (LMC-REC-010).
    /// Empty unless the parse asked for them ([`super::ParseOptions::collect_opaque`]); the load-order fold takes them
    /// out per plugin, stamps them with the plugin ([`crate::esm::opaque::OpaqueStore`]) and does not merge them.
    pub opaque_subrecords: HashMap<u32, crate::esm::opaque::OpaqueRecord>,
    pub cells: EsmCellIndex,
    pub items: HashMap<u32, ItemRecord>,
    /// Fallout 4 / 76 OMOD FormID → the modification: its item class, attach point, association keywords and
    /// optional loose MISC item (`LNAM`).
    /// Kept separate from `items`: the OMOD is a modification definition,
    /// while the referenced MISC is the object carried in the Mods category.
    /// A zero `loose_item` records an override that deliberately clears LNAM.
    ///
    /// Keyed by the OMOD's own FormID with one entry per parsed record, so it
    /// is a record category like any other and is counted by
    /// [`EsmIndex::categories`] under the label `OMOD` (#2990). Nothing else
    /// counts OMOD — `dispatch_items.rs` inserts here and nowhere else.
    pub object_mods: HashMap<u32, super::ObjectModRecord>,
    /// Fallout 4 / 76 `CMPO` FormID → the component: the loose item it is held as (`MNAM` Scrap Item, 0 when the
    /// record names none) and its own value. A recipe's `FVPA` component rows resolve through it (crafting-support
    /// PRD CRFT-TXN-005, and §6.1 for the value). Read the scrap item through [`Self::component_scrap_item`].
    pub component_records: HashMap<u32, super::ComponentRecord>,
    pub containers: HashMap<u32, ContainerRecord>,
    pub leveled_items: HashMap<u32, LeveledList>,
    pub leveled_npcs: HashMap<u32, LeveledList>,
    /// Leveled creature lists (CREA spawn tables). Byte-compatible with
    /// LVLI / LVLN so the same `parse_leveled_list` handles them. FO3
    /// uses LVLC for most enemy encounters; FNV migrated the bulk to
    /// LVLN but still ships some legacy LVLC entries. See #448.
    pub leveled_creatures: HashMap<u32, LeveledList>,
    /// Leveled spell lists (NPC_/CREA `SPLO` targets). Byte-identical
    /// LVLD/LVLF/LVLO layout to LVLI/LVLN/LVLC, so the same
    /// `parse_leveled_list` handles this too (#3617). `RecordType::LVSP`
    /// existed with no dispatch arm at all — 306 `Oblivion.esm` records
    /// silently produced nothing. NPC_ / CREA `SPLO` entries are decoded
    /// into actor spell lists, and `equip::resolve_actor_spells` and
    /// `equip::resolve_racial_spells` expand their leveled entries through
    /// this map at the actor's level (#4415).
    pub leveled_spells: HashMap<u32, LeveledList>,
    pub npcs: HashMap<u32, NpcRecord>,
    /// Creature base records (FO3 bestiary: super mutants, deathclaws,
    /// radroaches, robots, brahmin, etc.). CREA shares EDID / FULL /
    /// MODL / RNAM / CNAM / SNAM / CNTO / PKID / ACBS with NPC_ so the
    /// same `parse_npc` populates `NpcRecord`; the only divergence is
    /// ACBS flags semantics, which the current reader ignores.
    /// FNV migrated most combat to NPC_ but vanilla still keeps ~70
    /// CREA entries for legacy content. See #442.
    pub creatures: HashMap<u32, NpcRecord>,
    pub races: HashMap<u32, RaceRecord>,
    pub classes: HashMap<u32, ClassRecord>,
    pub factions: HashMap<u32, FactionRecord>,
    pub globals: HashMap<u32, GlobalRecord>,
    pub game_settings: HashMap<u32, GameSetting>,
    /// M65 (SNK-STN-005) — `MOVT` movement types by FormID (Skyrim, FO4, Starfield).
    pub movement_types: HashMap<u32, MovementType>,
    /// #6350 — GMST resolution side-table: lower-cased EditorID → the
    /// FormID of the **last plugin in load order** that defines that
    /// EditorID. `game_settings` alone is keyed by FormID, which is only
    /// correct for proper overrides (a mod re-shipping the master's GMST
    /// under the master's remapped FormID — the common case, honored by
    /// `merge_from`'s last-write-wins fold). A mod that ships a *new*
    /// GMST record under its own FormID with a duplicate EditorID
    /// defeats that key: the old `game_setting_float` linear scan then
    /// resolved whichever duplicate HashMap iteration happened to yield
    /// first. This table is maintained by [`Self::insert_game_setting`]
    /// (parse path) and the `game_settings` category merge closure
    /// (load-order fold, later plugin overwrites per EditorID), and is
    /// read first by [`Self::game_setting_float`].
    pub game_settings_by_edid: HashMap<String, u32>,
    pub weathers: HashMap<u32, WeatherRecord>,
    pub climates: HashMap<u32, ClimateRecord>,
    /// #5364 — Starfield's `WTHS` weather-settings records: the
    /// `EDID` + BGS-reflection-blob replacement for WTHR. 18 root
    /// templates carry the full `REFL` schema; the other 163 vanilla
    /// records diff against an `RFDP` parent through `RDIF`. A
    /// climate's WSLT rows resolve here.
    ///
    /// Typed but unconsumed: nothing outside `records/` reads this map at runtime yet (#6805).
    pub weather_settings: HashMap<u32, WeatherSettingsRecord>,
    /// FO3 / FNV / Oblivion pre-Papyrus SCPT bytecode records (#443).
    /// Every `SCRI` FormID on NPC_ / CONT / item / ACTI records resolves
    /// here instead of dangling. The bytecode itself (`compiled`) is
    /// stored opaquely — an ECS-native runtime lands separately.
    pub scripts: HashMap<u32, ScriptRecord>,
    // ── Supplementary records (stubs, #458) ──────────────────────────
    //
    // Nine record types the catch-all skip would otherwise drop. Each map stores a minimal extraction (EDID + a handful of
    // form refs + scalar fields) — enough for dangling references
    // into these records to resolve at lookup time. Full per-record
    // decoding lands with the consuming subsystem.
    /// `WATR` water type records — referenced by `CELL.XCWT`.
    pub waters: HashMap<u32, WatrRecord>,
    /// `NAVI` navigation mesh master.
    pub navi_info: HashMap<u32, NaviRecord>,
    /// `NAVM` per-cell navigation meshes.
    pub navmeshes: HashMap<u32, NavmRecord>,
    /// `REGN` worldspace regions.
    pub regions: HashMap<u32, RegnRecord>,
    /// `ECZN` encounter-zone descriptors.
    pub encounter_zones: HashMap<u32, EcznRecord>,
    /// `CNDF` Starfield condition forms (`ConditionForm.IsTrue`).
    pub condition_forms: HashMap<u32, CndfRecord>,
    /// `KYWD` keywords (editor id only).
    pub keywords: HashMap<u32, KywdRecord>,
    /// `EQUP` equip slots (Skyrim and later; Hand Equipment PRD, HND-SLOT-001).
    pub equip_slots: HashMap<u32, EqupRecord>,
    /// `LGTM` lighting templates — ties to #379 (per-field inheritance
    /// fallback on cells without XCLL).
    pub lighting_templates: HashMap<u32, LgtmRecord>,
    /// `VOLI` Skyrim SE volumetric-lighting profiles, referenced by `WTHR` `HNAM` (VLM-HF-010).
    /// Decoded and censused, consumed by nothing (§10 Q8).
    pub volumetric_lighting: HashMap<u32, VoliRecord>,
    /// `GDRY` FO4 god-ray profiles, referenced by `WTHR` / `LGTM` / `LIGH` `WGDR` and `CELL`
    /// `XGDR` (VLM-HF-011). Decoded and censused, consumed by nothing (§10 Q8).
    pub god_rays: HashMap<u32, GdryRecord>,
    /// `IMGS` image-space records — Skyrim per-cell HDR / cinematic
    /// tone-map LUTs referenced by `CELL.XCIM`. Pre-#624 the entire
    /// top-level group fell through to the catch-all skip and every
    /// XCIM cross-reference dangled. The current parse captures
    /// `EDID` + raw `DNAM` payload so a future per-cell HDR-LUT
    /// consumer (M48) can decode the tone-map fields lazily.
    pub image_spaces: HashMap<u32, ImgsRecord>,
    /// `HDPT` head-part records (FaceGen).
    pub head_parts: HashMap<u32, HdptRecord>,
    /// `EYES` eye definitions (FO3/FNV NPC_ face variation).
    pub eyes: HashMap<u32, EyesRecord>,
    /// `HAIR` hair definitions (FO3/FNV NPC_ face variation).
    pub hair: HashMap<u32, HairRecord>,
    // ── AI / dialogue / effect stubs (#446, #447) ───────────────────
    /// `PACK` AI packages — 30-procedure scheduling system referenced
    /// by `NpcRecord.ai_packages`.
    pub packages: HashMap<u32, PackRecord>,
    /// `QUST` quests — Story Manager / Radiant Story entry points.
    pub quests: HashMap<u32, QustRecord>,
    /// Skyrim+ Story Manager nodes (`SMBN` / `SMEN` / `SMQN`), keyed by
    /// the node's own FormID. Empty on Oblivion / FO3 / FNV (those games
    /// author no SM records — quest autostart is script-side). The tree
    /// is encoded by pointers (`PNAM` parent + `SNAM` next-sibling);
    /// the runtime fold into a dispatchable tree lives in
    /// `byroredux_scripting::story_manager`. See #5366 and
    /// `docs/engine/story-manager.md`.
    pub story_manager_nodes: HashMap<u32, SmNodeRecord>,
    /// Skyrim+ `SCEN` records — condition-gated phase timelines containing
    /// dialogue, package, and timer actions plus Papyrus event fragments.
    pub scenes: HashMap<u32, ScenRecord>,
    /// `DIAL` dialogue topics — owned by quests via QSTI refs. INFO
    /// children land on `DialRecord.infos` via the dedicated
    /// `extract_dial_with_info` walker (group_type == 7 Topic
    /// Children sub-GRUPs). See #631.
    pub dialogues: HashMap<u32, DialRecord>,
    /// #5426 — the load order's generic activation-greeting topic
    /// (`GREETING` on FO3/FNV, `DialogueGenericHello` on Skyrim),
    /// resolved ONCE at the end of [`Self::merge_from`] instead of a
    /// linear scan of `dialogues` (18,215 entries on FNV) per
    /// conversation open. `None` until a merge runs and on hand-built
    /// test indexes that insert into `dialogues` directly — consumers
    /// fall back to the scan there.
    pub generic_greeting_form: Option<u32>,
    /// The `DOBJ` `CMPX` entry — the "Complex Scene Object" default object (Skyrim and later: the
    /// `ComplexSceneMARKER` static). A placed reference to it makes the engine's complex-scene count
    /// non-zero, which holds back random NPC conversations (CK *Scenes*, *SetSceneIsComplex*). `None`
    /// before a merge and on games without a `DOBJ`; a later plugin's entry replaces an earlier one's.
    pub complex_scene_object: Option<u32>,
    /// The `DOBJ` music slots. Fallout 3 / New Vegas use positional entries and Skyrim / Fallout 4
    /// use named entries. A later plugin's music table replaces the earlier one.
    pub default_music: Option<DefaultMusic>,
    /// Fallout 3 / New Vegas `DOBJ` default object 24: the Meltdown explosion (`MinePlasmaExplosion` in
    /// `FalloutNV.esm`), used when the player's *Has Meltdown* hook (46) kills with an energy weapon.
    pub default_meltdown_explosion: Option<u32>,
    /// Skyrim+ `DLBR` dialogue branches, keyed by form id — the
    /// Top-Level / Blocking structure `DialRecord::branch` points into
    /// (#5037). Empty on Oblivion / FO3 / FNV.
    pub dialogue_branches: HashMap<u32, DlbrRecord>,
    /// `MESG` quest messages / tutorial popups.
    pub messages: HashMap<u32, MesgRecord>,
    /// `PERK` perks + traits — condition-gated entry-point producers.
    pub perks: HashMap<u32, PerkRecord>,
    /// `SPEL` spells / abilities / auto-cast effects.
    pub spells: HashMap<u32, SpelRecord>,
    /// `ENCH` enchantment records — `WEAP/AMMO/ARMO.eitm` cross-refs
    /// resolve here. Pre-#629 the entire top-level group fell through
    /// to the catch-all skip and every weapon enchantment dangled
    /// (Pulse Gun, This Machine, Holorifle on FNV; the full Skyrim
    /// weapon-enchant table). See FNV-D2-01.
    ///
    /// **Parsed and retained, no runtime consumer yet** (#6180): nothing outside this module reads the map. Weapon enchantments
    /// are not resolved at runtime.
    pub enchantments: HashMap<u32, EnchRecord>,
    /// `MGEF` magic effects — universal bridge for Actor Value mods.
    ///
    /// Read by the scripting crate's magic runtime (#4415:
    /// `SpellCatalog`) and the consumables restoration planners,
    /// through [`resolve_magic_effect`](EsmIndex::resolve_magic_effect)
    /// — the accessor that routes Oblivion's 4-char EFID codes through
    /// the side index below.
    pub magic_effects: HashMap<u32, MgefRecord>,
    /// Oblivion-only secondary index: 4-char effect code → MGEF FormID.
    /// On Oblivion, SPEL/ENCH/ALCH/INGR cross-reference effects via
    /// `EFID` whose raw bytes ARE the 4-char effect code (e.g., `b"FIDG"`
    /// for Feather, `b"DGFA"` for Damage Fatigue), NOT a u32 FormID.
    /// A FormID-keyed lookup on Oblivion EFID values resolves to
    /// garbage; this secondary map lets a consumer
    /// `magic_effects_by_code[code]` → MGEF FormID → `magic_effects[fid]`.
    /// [`resolve_magic_effect`](EsmIndex::resolve_magic_effect) is that
    /// consumer (#5084). Populated only when `game == GameKind::Oblivion`
    /// and the EDID is exactly 4 ASCII bytes (the fixed-format Oblivion
    /// shape). FO3/FNV/Skyrim+ leave this map empty and use the
    /// FormID-keyed `magic_effects` map directly.
    /// See #969 / OBL-D3-NEW-05.
    pub magic_effects_by_code: HashMap<[u8; 4], u32>,
    /// `AVIF` actor-value definitions — SPECIAL attributes, governed
    /// skills, resistances, resources. Cross-referenced by NPC
    /// `skill_bonuses`, BOOK skill-book teach forms, perk entry-point
    /// math, VATS attack costs, and ~300 condition predicates. Pre-fix
    /// the whole top-level group fell through to the catch-all skip.
    /// See #519.
    pub actor_values: HashMap<u32, AvifRecord>,
    /// Slot of the engine's synthetic Oblivion AVIFs, installed after plugin merging.
    pub oblivion_actor_value_slot: Option<crate::esm::reader::GlobalSlot>,
    // ── Activators / terminals (#521) ───────────────────────────────
    /// `ACTI` activator records — wall switches, vending machines,
    /// lever-activated doors, anything "use"-able that isn't a
    /// container/door/NPC. SCRI cross-references resolve here instead
    /// of dangling.
    pub activators: HashMap<u32, ActiRecord>,
    /// `TERM` terminal records — vault/military consoles. Menu items,
    /// password, and body text captured so a future terminal-interaction
    /// system doesn't have to re-parse them.
    pub terminals: HashMap<u32, TermRecord>,
    /// `FLST` FormID list records — flat arrays of form IDs referenced
    /// by `IsInList` perk-entry-point conditions, COBJ recipe
    /// ingredient lists, the FNV CCRD/CDCK Caravan deck, and quest
    /// objective filters. Pre-#630 the entire top-level group fell
    /// through to the catch-all skip and every `IsInList <flst>`
    /// returned "not in list" because the lookup map was empty —
    /// silently disabling ~50 vanilla FNV PERKs and the Caravan
    /// mini-game. See audit `FNV-D2-02` / #630.
    pub form_lists: HashMap<u32, FlstRecord>,
    // ── #808 / FNV-D2-NEW-01 — gameplay-critical record stubs ──────
    //
    // Five record types that gate FNV gameplay subsystems: weapon
    // firing (PROJ), visual effects (EFSH), weapon mods (IMOD),
    // race-specific armor (ARMA), and dismemberment (BPTD). Pre-fix
    // each of these top-level groups fell through to the catch-all
    // skip — every WEAP→PROJ link, every IMOD attachment, every
    // EFSH visual reference, every ARMO→ARMA chain, every NPC
    // dismemberment route dangled.
    /// `PROJ` projectile records — every WEAP references a PROJ for
    /// muzzle velocity, gravity, AoE, lifetime, impact behavior.
    pub projectiles: HashMap<u32, ProjRecord>,
    /// `EFSH` effect-shader records — visual effects for spells,
    /// grenades, muzzle flashes, blood splatter. Referenced from
    /// MGEF / SPEL / EXPL.
    pub effect_shaders: HashMap<u32, EfshRecord>,
    /// `IMOD` item-mod records (FNV-CORE) — weapon attachments
    /// (sights, suppressors, extended mags, scopes).
    pub item_mods: HashMap<u32, ImodRecord>,
    /// `ARMA` armor-addon records — race-specific biped slot
    /// variants for ARMO. Drives ARMO → ARMA → race-specific MODL
    /// rendering chain on non-default-race NPCs.
    pub armor_addons: HashMap<u32, ArmaRecord>,
    /// `OTFT` outfit records (Skyrim+) — flat lists of armor or
    /// leveled-item FormIDs that compose an NPC's default-equipped
    /// set. Referenced via `NPC_.DOFT` / `NPC_.SOFT`. Empty on
    /// pre-Skyrim games (those equip from inventory directly).
    /// See #896.
    pub outfits: HashMap<u32, OtftRecord>,
    /// `BPTD` body-part-data records — the per-actor limb table (head,
    /// torso, limbs): VATS targets, damage routing, dismemberment metadata.
    ///
    /// Read by `byroredux/src/systems/vats.rs` (`resolve_limb_table`, #6350);
    /// the dismemberment half (the gore tail of `BPND`, `NAM1`/`NAM4`/`NAM5`,
    /// `RAGA`) is still unconsumed.
    pub body_parts: HashMap<u32, BptdRecord>,
    /// `TREE` tree base records — Oblivion / FO3 / FNV reference an
    /// external SpeedTree binary (`.spt`) here; Skyrim+ points at a
    /// regular NIF rooted at `BSTreeNode`. Pre-fix this group fell
    /// through the generic MODL-only path alongside STAT / FLOR / etc.,
    /// dropping ICON / SNAM / CNAM / BNAM / PFIG silently. The
    /// SpeedTree compatibility plan's Phase 1 consumes this map for
    /// leaf-texture / wind-parameter / canopy-param routing.
    pub trees: HashMap<u32, TreeRecord>,
    // ── #809 / FNV-D2-NEW-02 — supporting record stubs ──────────────
    //
    // Seven records that gate FNV NPC AI / crafting / impact-effect
    // / faction-reputation subsystems. Pre-fix each of these top-level
    // groups fell through to the catch-all skip.
    /// `REPU` reputation records (FNV-CORE) — NCR / Legion / Powder
    /// Gangers / Boomers / Brotherhood / Followers. Intended to feed
    /// the faction-reputation system and quest gating.
    ///
    /// **Parsed and retained, no runtime consumer yet** (#6180): nothing outside this module reads the map.
    pub reputations: HashMap<u32, RepuRecord>,
    /// `EXPL` explosion records — frag grenades, mines, explosive
    /// ammo blast effects. Linked from PROJ via PROJ→EXPL→EFSH.
    ///
    /// Read by the mine system (`systems/mines.rs`) for a mine's blast.
    pub explosions: HashMap<u32, ExplRecord>,
    /// `CSTY` combat-style records — per-NPC AI behavior profile
    /// (aggression, stealth preference, ranged vs melee).
    ///
    /// **Parsed and retained, no runtime consumer yet** (#6180): nothing outside this module reads the map.
    pub combat_styles: HashMap<u32, CstyRecord>,
    /// `IDLE` idle-animation records — NPC behavior tree refs
    /// ("lean against wall", "smoke", "drink", etc.).
    pub idle_animations: HashMap<u32, IdleRecord>,
    /// `IPCT` impact records — per-material bullet-impact visual
    /// effects (puff of dust on stone, splinters on wood, etc.).
    ///
    /// **Parsed and retained, no runtime consumer yet** (#6180): nothing outside this module reads the map.
    pub impacts: HashMap<u32, IpctRecord>,
    /// `IPDS` impact data sets — 12-entry table mapping per-material
    /// surface kinds to their respective IPCT records.
    ///
    /// **Parsed and retained, no runtime consumer yet** (#6180): nothing outside this module reads the map.
    pub impact_data_sets: HashMap<u32, IpdsRecord>,
    /// `COBJ` constructible-object records — the FO4+ crafting-recipe
    /// format. **Empty on FNV/FO3** (#3040): `FalloutNV.esm` authors exactly
    /// one `COBJ` occurrence and it's a zero-record `GRUP` header. FNV's
    /// live recipe data is `RCPE` ([`recipe_records`](Self::recipe_records)
    /// below), routed to the `MinimalEsmRecord` stub bucket since nothing
    /// consumes it yet.
    ///
    /// Read by the crafting book (`CraftingBook::from_index`, `crafting.rs`).
    pub recipes: HashMap<u32, CobjRecord>,
    /// Starfield research projects (RSPJ records). 82 projects in Starfield.esm; gate equipment recipes
    /// via `IsResearchComplete` conditions (CRFT-DATA-009).
    pub research_projects: HashMap<u32, crate::esm::records::misc::RspjRecord>,
    /// M43 — the `KWDA` keywords of activator, flora, furniture and container bases: what makes a placed object
    /// an *attraction object* (Fallout 4, [`Self::attraction_rules`]) and a furniture a crafting bench
    /// ([`Self::furniture_keywords`]). Every such base has an entry, empty when it authors no keyword, so an
    /// override that drops a base's keywords replaces them in the load-order fold.
    pub placed_object_keywords: HashMap<u32, Vec<u32>>,
    /// M43 — Skyrim `FURN` `WBDT` by base form: the crafting menu the furniture opens and the skill it uses
    /// (CRFT-DATA-009). Every Skyrim furniture has an entry; the other games decode none.
    pub workbenches: HashMap<u32, super::misc::WorkbenchData>,
    /// AIP-SEAT-007 — Fallout 4 / Starfield `FURN` `SNAM` marker parameters and the `MNAM` sleep flag by base
    /// form: where the furniture's actors sit, lie and lean ([`Self::authored_furniture`] resolves them). Every
    /// Fallout 4 and Starfield furniture has an entry, empty when it authors no marker, so an override that
    /// drops them replaces them; the other games decode none (their positions are in the mesh).
    pub furniture_markers: HashMap<u32, super::misc::FurnitureMarkers>,
    /// M43 — Fallout 4 `AORU` attraction rules: a keyword's `DATA` names one, and an object and an actor
    /// that share that keyword react to each other inside its radius (CK *AttractionRule*).
    pub attraction_rules: HashMap<u32, super::misc::AttractionRuleRecord>,
    // ── #810 / FNV-D2-NEW-03 — long-tail catch-all stubs ────────────
    //
    // 31 record types in the FNV catch-all-skip long tail. None has
    // a concrete consumer driving a per-record parser; bulk-dispatched
    // here so the catch-all skip approaches parity with FalloutNV.esm's
    // authored content set. Each field stores [`MinimalEsmRecord`]
    // (EDID + optional FULL); records that gain a real consumer later
    // can grow per-record fields via the established #808 / #809
    // pattern.
    //
    // Audio metadata (11):
    /// `ALOC` media location controller (FNV): the media sets an audio marker's area plays
    /// (Game Music MUS-SRC-005, #6882).
    pub media_locations: HashMap<u32, MediaLocationRecord>,
    /// `ANIO` animation object.
    pub animation_objects: HashMap<u32, MinimalEsmRecord>,
    /// `ASPC` acoustic space.
    pub acoustic_spaces: HashMap<u32, MinimalEsmRecord>,
    /// `SECH` sound echo (`BGSSoundEcho`, Starfield-era).
    ///
    /// #2636 — captured for the same reason as its `ASPC`/`ALOC` siblings:
    /// neither `SECH` nor `AOPF` carries a mesh, so nothing visible was
    /// lost, but both fell to the bare catch-all skip with no counter and
    /// no `skipped_unconsumed_groups` entry, leaving 190 `SECH` + 30 `AOPF`
    /// REFRs in `CityCydoniaMainLevel` alone invisible to coverage tooling.
    pub sound_echoes: HashMap<u32, MinimalEsmRecord>,
    /// `AOPF` audio occlusion primitive (`BGSAudioOcclusionPrimitive`,
    /// Starfield-era). See [`EsmIndex::sound_echoes`] (#2636).
    pub audio_occlusion_primitives: HashMap<u32, MinimalEsmRecord>,
    /// `CAMS` camera shot.
    pub camera_shots: HashMap<u32, CameraShotRecord>,
    /// `CPTH` camera path.
    pub camera_paths: HashMap<u32, CameraPathRecord>,
    /// `DOBJ` default object.
    pub default_objects: HashMap<u32, MinimalEsmRecord>,
    /// `MICN` menu icon.
    pub menu_icons: HashMap<u32, MinimalEsmRecord>,
    /// `MSET` media set (FNV) — what REGN `RDSI`/`RDSB` point at; the music
    /// controller reads it (`byroredux/src/music/translate.rs`, #3816).
    pub media_sets: HashMap<u32, MediaSetRecord>,
    /// `MUSC` music type.
    pub music_types: HashMap<u32, MuscRecord>,
    /// `MUST` music track (Skyrim, FO4, FO76; #6790) — what a `MUSC.TNAM` lists. Typed but
    /// unconsumed: the xWMA half of #3816 (`docs/engine/esm-records.md`).
    pub music_tracks: HashMap<u32, MustRecord>,
    /// `SOUN` sound. Upgraded from the `MinimalEsmRecord` long-tail stub
    /// (#810) to a real decode of `FNAM` (file path) — EX-16 item 1's
    /// stated prerequisite for resolving a REGN `RegionDataKind::Sound`
    /// FormID to an archive audio file (#2372).
    pub sounds: HashMap<u32, SounRecord>,
    /// `VTYP` voice type.
    pub voice_types: HashMap<u32, MinimalEsmRecord>,
    // Visual / world (8):
    /// `AMEF` ammunition effect.
    pub ammo_effects: HashMap<u32, MinimalEsmRecord>,
    /// `DEBR` debris.
    pub debris: HashMap<u32, MinimalEsmRecord>,
    /// `GRAS` ground cover. Decoded in full since #3807 (EXAL ground-cover
    /// Phase 5) — the *dimension* fields feed the canonical species
    /// palette; the density/slope/water placement fields are decoded but
    /// deliberately unused, see [`super::gras`]'s module doc.
    pub grasses: HashMap<u32, GrasRecord>,
    /// `IMAD` image-space modifier — timed lens/color curves applied by
    /// Papyrus cinematics and CELL.XCIM transitions.
    pub imagespace_modifiers: HashMap<u32, ImadRecord>,
    /// `LCTN` location (Skyrim+) — hierarchy, keywords and the references
    /// whose editor location it is. Read by the scripting location runtime.
    pub locations: HashMap<u32, LctnRecord>,
    /// `LCRT` location ref types (`Boss`, `MapMarker`, …) — editor IDs only;
    /// the location runtime finds the `Boss` type by name (M47.2).
    pub location_ref_types: HashMap<u32, MinimalEsmRecord>,
    /// M47.2 — `RELA` relationships (Skyrim+): the authored rank between two
    /// NPCs that `GetRelationshipRank` reads.
    pub relationships: HashMap<u32, super::RelaRecord>,
    /// `LSCR` load screen.
    pub load_screens: HashMap<u32, LoadScreenRecord>,
    /// `TRNS` load-screen stage transform — the record an LSCR's TNAM
    /// points at (FO4+; Skyrim authors its pose inline via SNAM/RNAM/XNAM
    /// instead). See [`super::load_screen::LoadScreenTransform`].
    pub load_screen_transforms: HashMap<u32, LoadScreenTransform>,
    /// `LSCT` load screen type.
    pub load_screen_types: HashMap<u32, MinimalEsmRecord>,
    /// `PWAT` placeable water.
    pub placeable_waters: HashMap<u32, MinimalEsmRecord>,
    /// `RGDL` ragdoll.
    pub ragdolls: HashMap<u32, MinimalEsmRecord>,
    // FNV Hardcore mode (4):
    /// `DEHY` dehydration stages (FNV hardcore).
    pub dehydration_stages: HashMap<u32, MinimalEsmRecord>,
    /// `HUNG` hunger stages (FNV hardcore).
    pub hunger_stages: HashMap<u32, MinimalEsmRecord>,
    /// `RADS` radiation stages.
    pub radiation_stages: HashMap<u32, RadiationStageRecord>,
    /// `SLPD` sleep deprivation stages (FNV hardcore).
    pub sleep_deprivation_stages: HashMap<u32, MinimalEsmRecord>,
    // FNV Caravan + Casino (6):
    /// `CCRD` caravan card.
    pub caravan_cards: HashMap<u32, MinimalEsmRecord>,
    /// `CDCK` caravan deck.
    pub caravan_decks: HashMap<u32, MinimalEsmRecord>,
    /// `CHAL` challenge.
    pub challenges: HashMap<u32, ChalRecord>,
    /// `CHIP` poker chip.
    pub poker_chips: HashMap<u32, MinimalEsmRecord>,
    /// `CMNY` caravan money.
    pub caravan_money: HashMap<u32, MinimalEsmRecord>,
    /// `CSNO` casino.
    pub casinos: HashMap<u32, MinimalEsmRecord>,
    // Recipe residuals (2):
    /// `RCCT` recipe category — groups [`recipe_records`](Self::recipe_records)
    /// entries. FNV's live crafting-recipe format (#3040); COBJ (the FO4+
    /// successor named in #809) is empty on FNV, not the other way round.
    pub recipe_categories: HashMap<u32, RcctRecord>,
    /// `RCPE` recipe — FNV's live recipe format (#3040), NOT superseded by
    /// COBJ on this game: `FalloutNV.esm` authors 106 `RCPE` records and an
    /// empty `COBJ` group. COBJ supersedes RCPE only from FO4 onward.
    pub recipe_records: HashMap<u32, RcpeRecord>,
    // ── #966 / OBL-D3-NEW-02 — Oblivion-unique base records ────────────
    //
    // Five record types that Oblivion (TES4) authors as distinct
    // categories; FO3 onwards folded most into ARMO / MISC / ALCH.
    // Pre-fix all five fell through the catch-all skip — birthsign
    // starting bonuses dangled, gear-tier displays for clothing
    // reported `unknown record`, and ENCH cross-refs to SLGM dangled.
    /// `BSGN` birthsign — Oblivion class-pick screen. ~13 vanilla
    /// records. References SPEL list for the auto-applied abilities
    /// (The Mage → Atronach absorb, The Atronach → Stunted Magicka).
    pub birthsigns: HashMap<u32, MinimalEsmRecord>,
    /// `CLOT` clothing — Oblivion-only. Same biped-slot shape as ARMO
    /// but no armour rating; folded into ARMO from FO3 onward.
    /// 604 vanilla records (robes, hoods, shirts, pants, shoes).
    /// Enters inventory as `ItemKind::Armor` (armour fields zeroed)
    /// via `parse_clot`.
    pub clothing: HashMap<u32, MinimalEsmRecord>,
    /// `APPA` alchemical apparatus — Oblivion-only. The four crafting
    /// tools (mortar & pestle, alembic, calcinator, retort) that gate
    /// alchemy quality. Folded into MISC from FO3 onward.
    pub apparatuses: HashMap<u32, MinimalEsmRecord>,
    /// `SGST` sigil stone — Oblivion-only. Daedric-quality enchantment
    /// sources from Oblivion Gates; carries embedded EFID/EFIT effect
    /// list. Vanilla Oblivion ships 150 SGSTs across the quality tiers.
    pub sigil_stones: HashMap<u32, MinimalEsmRecord>,
    /// `SLGM` soul gem — Oblivion / Skyrim soul-magic carrier.
    /// Referenced by `ENCH` for the enchantment charge model.
    /// `SlgmRecord.soul_capacity` (SLCP byte 0) is the gem's max
    /// soul magnitude; `current_soul` (SOUL byte 0) is the pre-loaded
    /// soul. FO3 / FNV drop the record (no soul magic in the
    /// Wasteland) so the map is empty there. See #966.
    pub soul_gems: HashMap<u32, SlgmRecord>,
    // ── Skip telemetry (#1568 / SF-D4-02) ───────────────────────────
    /// Top-level GRUP labels the walker consciously skipped because no
    /// consumer exists for them yet — recorded once per label per parse
    /// (warned-once, no per-record spam). Unlike the anonymous catch-all
    /// (`_ => skip_group`), these are *named* here so the skip is visible
    /// to telemetry / tests instead of silently inflating the unresolved
    /// bucket. Currently only `PDCL` (Starfield `BGSProjectedDecal`):
    /// decals are projected onto surrounding geometry and have no MODL,
    /// so they can't ride the `statics` path even if dispatched — a real
    /// decal-projection system is needed before they have a consumer.
    /// Not a record category (carries no count), so it stays out of
    /// [`categories`](EsmIndex::categories) / [`total`](EsmIndex::total).
    pub skipped_unconsumed_groups: Vec<[u8; 4]>,
}

impl EsmIndex {
    /// What the walks over every cell read from placed references
    /// (MRS-IDX-009), built on first use.
    pub fn placement_facts(&self) -> &crate::esm::cell::PlacementFacts {
        self.cells.placement_facts.get_or_init(|| {
            crate::esm::cell::PlacementFacts::collect(
                &self.cells,
                |base| self.npcs.contains_key(&base) || self.creatures.contains_key(&base),
                |base| self.containers.get(&base).is_some_and(|container| container.contents.is_empty()),
            )
        })
    }

    /// Let go of every cell's references but the ones it keeps (MRS-IDX-006),
    /// reading the placement facts first. Call it on a complete index, with
    /// every plugin merged. A cell's loader then reads them back through
    /// [`EsmCellIndex::references_of`](crate::esm::cell::EsmCellIndex::references_of).
    /// Returns how many references were released.
    pub fn release_unloaded_references(&mut self) -> usize {
        let _ = self.placement_facts();
        self.cells.release_all_references()
    }

    /// The record a play of the sound `form` uses: a Skyrim+ `SOUN`'s `SDSC` descriptor when it resolves (its files
    /// and loop setting are the sound, #7804), otherwise the `SOUN` or `SNDR` record itself. `None` for a form that is
    /// no sound record.
    pub fn played_sound(&self, form: u32) -> Option<&SounRecord> {
        let record = self.sounds.get(&form)?;
        Some(record.descriptor.and_then(|descriptor| self.sounds.get(&descriptor)).unwrap_or(record))
    }

    /// The navmesh tiles of one cell, in FormID order. The parser moves every
    /// cell's NAVMs into [`Self::navmeshes`] (#1272), so a cell's own
    /// `navmeshes` list is empty by the time a loader reads it; each record
    /// names its parent instead: the typed (FO3 / FNV) form its `CELL`
    /// (`cell_form`), the packed (Skyrim+) form its worldspace and grid for an
    /// exterior tile. `worldspace_form` is the WRLD of an exterior `cell`,
    /// `None` for an interior.
    pub fn navmeshes_of_cell(
        &self,
        cell: &super::super::cell::CellData,
        worldspace_form: Option<u32>,
    ) -> Vec<&NavmRecord> {
        let mut tiles: Vec<&NavmRecord> = self
            .navmeshes
            .values()
            .filter(|navm| {
                navm.cell_form == Some(cell.form_id)
                    || (navm.grid.is_some()
                        && navm.grid == cell.grid
                        && navm
                            .worldspace_form
                            .is_some_and(|world| world != 0 && Some(world) == worldspace_form))
            })
            .collect();
        tiles.sort_unstable_by_key(|navm| navm.form_id);
        tiles
    }

    /// XCT-ROUTE-003 — the door references this load order's navmesh data
    /// links to a navmesh: `NAVI` `NVCI` door links (FO3 / FNV) and `NAVM` door
    /// triangles (`NVDP` on the typed form, the packed form's door list on
    /// Skyrim and Starfield). Empty when the game authors neither (Oblivion)
    /// or its navmeshes are undecoded (Fallout 4); the router then treats
    /// every load door as walkable ([`crate::esm::cell::SpaceGraph::build`]).
    pub fn navmesh_door_links(&self) -> std::collections::HashSet<u32> {
        self.navi_info
            .values()
            .flat_map(|navi| navi.door_links.iter().copied())
            .chain(self.navmeshes.values().flat_map(|navm| navm.door_triangles.iter().map(|t| t.door_form_id)))
            .filter(|door| *door != 0)
            .collect()
    }

    /// Resolve a Creation-era LSCR's NNAM model reference (Skyrim/FO4)
    /// against this index: the target's cached NIF path via
    /// `cells.statics` (STAT directly, SCOL through its baked `CM*.NIF`),
    /// plus the TNAM → TRNS stage transform when authored.
    ///
    /// Returns `None` when the model cannot be shown faithfully — no NNAM,
    /// an NNAM whose base record carries no model path, or a non-zero TNAM
    /// whose TRNS is missing or malformed. A broken transform reference
    /// makes the whole screen ineligible rather than silently posing the
    /// model at a guess (same conservatism as the record-level
    /// `malformed_fields` contract).
    pub fn resolve_load_screen_model(
        &self,
        screen: &LoadScreenRecord,
    ) -> Option<ResolvedLoadScreenModel> {
        if screen.model == 0 {
            return None;
        }
        let model_path = self
            .cells
            .statics
            .get(&screen.model)?
            .model_path
            .clone();
        if model_path.is_empty() {
            return None;
        }
        let transform = if screen.transform == 0 {
            None
        } else {
            let trns = self
                .load_screen_transforms
                .get(&screen.transform)
                .filter(|trns| trns.malformed_fields.is_empty())?;
            Some(trns.clone())
        };
        Some(ResolvedLoadScreenModel {
            model_path,
            transform,
        })
    }

    /// Reconcile Fallout inventory categories after a complete parse or
    /// load-order merge. OMOD groups can appear after MISC, and later plugins
    /// may override either side of the relationship, so this cannot safely be
    /// done in the individual record parser.
    pub(crate) fn classify_fallout_inventory_kinds(&mut self) {
        if !matches!(self.game, GameKind::Fallout4 | GameKind::Fallout76) {
            return;
        }

        // #2991 — reset each currently-`Mod` item back to the classification
        // its own record carried before promotion (`was_junk`), not
        // unconditionally to `Misc`. A previous merge pass may have already
        // promoted this item; discarding its CVPA-Junk provenance here would
        // make it unrecoverable once the loop below no longer re-promotes it
        // (e.g. a later plugin's OMOD override drops the `LNAM` reference).
        for item in self.items.values_mut() {
            if let super::ItemKind::Mod { .. } = item.kind {
                item.kind = item.kind.authored().into_owned();
            }
        }
        for loose_item in self.object_mods.values().map(|omod| omod.loose_item) {
            if loose_item == 0 {
                continue;
            }
            if let Some(item) = self.items.get_mut(&loose_item) {
                let was_junk = matches!(item.kind, super::ItemKind::Junk);
                if matches!(item.kind, super::ItemKind::Misc | super::ItemKind::Junk) {
                    item.kind = super::ItemKind::Mod { was_junk };
                }
            }
        }
    }

    /// `FURN` base form → its `KWDA` keywords: the furniture entries of [`Self::placed_object_keywords`]. A
    /// crafting bench is a furniture carrying the keyword a `COBJ`'s `BNAM` names.
    pub fn furniture_keywords(&self) -> impl Iterator<Item = (u32, &Vec<u32>)> {
        self.placed_object_keywords
            .iter()
            .filter(|(form_id, _)| self.record_types.get(form_id) == Some(b"FURN"))
            .map(|(form_id, keywords)| (*form_id, keywords))
    }

    /// AIP-SEAT-007 — the `Furniture` component a Fallout 4 / Starfield `FURN` base's `SNAM` markers resolve to:
    /// one entry position per marker, kinded from the `MNAM` sleep flag and the editor ids of the furniture's
    /// keywords (`furniture_marker_kind`). `None` for a base that authors no marker, is no seat, bed or lean, or
    /// is not a furniture of a game that authors its positions on the record; the caller then keeps whatever the
    /// mesh carries.
    pub fn authored_furniture(&self, base: u32) -> Option<byroredux_core::ecs::components::Furniture> {
        let markers = self.furniture_markers.get(&base)?;
        markers.furniture(self.furniture_keyword_editor_ids(base))
    }

    /// The mattress a Fallout 4 / Starfield bed's keywords name (`sleep_surface`): which lying-down animation
    /// set its sleepers play. `None` for a base that authors no marker, is not flagged a bed, or names neither
    /// the raised-bed nor the floor-mattress keyword.
    pub fn authored_sleep_surface(&self, base: u32) -> Option<byroredux_core::ecs::components::SleepSurface> {
        let markers = self.furniture_markers.get(&base)?;
        markers.sleep_surface(self.furniture_keyword_editor_ids(base))
    }

    /// The editor ids of `base`'s `KWDA` keywords that resolve to a `KYWD` record.
    fn furniture_keyword_editor_ids(&self, base: u32) -> impl Iterator<Item = &str> {
        self.placed_object_keywords
            .get(&base)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|keyword| self.keywords.get(keyword))
            .map(|record| record.editor_id.as_str())
    }

    /// The base actor record a placed actor REFR points at — `NPC_` first,
    /// then `CREA`.
    ///
    /// #2567 (OBL-D3-01) — `NPC_` and `CREA` parse into two disjoint maps of
    /// the same `NpcRecord` type, and every "is this REFR an actor?" test in
    /// the cell loader consulted **only** `npcs`. `creatures` had zero readers
    /// anywhere under `byroredux/src/`, so a placed `ACRE` (Oblivion/FO3/FNV)
    /// or `ACHR`→`CREA` fell through to the generic static-mesh path: it
    /// rendered its MODL — which for a creature is the *skeleton* — and never
    /// animated. Route both through this one accessor so the two maps cannot
    /// drift apart again at a call site.
    pub fn actor(&self, form_id: u32) -> Option<&NpcRecord> {
        self.npcs
            .get(&form_id)
            .or_else(|| self.creatures.get(&form_id))
    }

    /// Whether `form_id` names a placeable actor base record (`NPC_` or
    /// `CREA`) — the cheap predicate half of [`Self::actor`].
    pub fn is_actor(&self, form_id: u32) -> bool {
        self.npcs.contains_key(&form_id) || self.creatures.contains_key(&form_id)
    }

    /// Single source of truth for the per-category breakdown.
    ///
    /// Each row is `(label, count_fn)`. [`total`] sums these counts;
    /// [`category_breakdown`] formats them. Adding a new top-level
    /// record category is a single-edit operation, so the `total()` math and
    /// the end-of-parse `log::info!` line cannot drift apart (#634).
    ///
    /// **Semantic**: `cells.statics` is populated by `parse_modl_group`
    /// over every record-type that carries a `MODL` sub-record (STAT,
    /// MSTT, FURN, DOOR, ACTI, CONT, LIGH, MISC, ARMO, WEAP, …). That
    /// overlaps with the typed maps (`items`, `containers`, `activators`,
    /// `terminals`, …) — `total()` counts both, so the value is a "sum
    /// of bucket fills" rather than a unique-record count. Callers that
    /// need uniqueness should walk the typed maps directly. The
    /// integration-test floors in `tests/parse_real_esm.rs` were
    /// authored against the overlapping sum, so the semantic is locked
    /// in until those baselines are re-cut.
    ///
    /// [`total`]: Self::total
    /// [`category_breakdown`]: Self::category_breakdown
    pub fn categories() -> &'static [CategoryEntry] {
        // The closures below capture nothing and coerce to function pointers:
        // no boxing and no runtime overhead versus hand-written count/merge code.
        &[
            cell_category!("cells", cells),
            cell_category!("statics", statics),
            map_category!("items", items),
            map_category!("containers", containers),
            map_category!("LVLI", leveled_items),
            map_category!("LVLN", leveled_npcs),
            map_category!("LVLC", leveled_creatures),
            map_category!("LVSP", leveled_spells),
            map_category!("NPCs", npcs),
            map_category!("creatures", creatures),
            map_category!("races", races),
            map_category!("classes", classes),
            map_category!("factions", factions),
            map_category!("globals", globals),
            map_category!("MOVT", movement_types),
            // #6350 — game_settings is the one category whose merge needs a
            // second index kept coherent (see `game_settings_by_edid`): the
            // FormID map stays last-write-wins for proper overrides, and the
            // EditorID table folds the source's entries over the target's so
            // a later plugin's *new-FormID* GMST with a duplicate EditorID
            // also wins — the load-order rule the original engine applies.
            (
                "game_settings",
                |index: &EsmIndex| index.game_settings.len(),
                |target: &mut EsmIndex, source: &mut EsmIndex| {
                    target.game_settings.extend(std::mem::take(&mut source.game_settings));
                    for (editor_id, form_id) in std::mem::take(&mut source.game_settings_by_edid)
                    {
                        target.game_settings_by_edid.insert(editor_id, form_id);
                    }
                },
                |index: &mut EsmIndex, deleted: &HashSet<u32>| {
                    index.game_settings.retain(|form_id, _| !deleted.contains(form_id));
                    // A tombstoned winner must not keep resolving: drop the
                    // EditorID pointers into pruned FormIDs. A later plugin
                    // re-defining the setting re-points the entry when it
                    // merges in (the per-plugin parse pruned `other`'s own
                    // maps before this cross-plugin prune runs).
                    index
                        .game_settings_by_edid
                        .retain(|_, form_id| !deleted.contains(form_id));
                },
            ),
            map_category!("weathers", weathers),
            map_category!("climates", climates),
            map_category!("weather_settings", weather_settings),
            map_category!("scripts", scripts),
            map_category!("waters", waters),
            map_category!("navi", navi_info),
            map_category!("navmeshes", navmeshes),
            map_category!("regions", regions),
            map_category!("encounter_zones", encounter_zones),
            map_category!("condition_forms", condition_forms),
            map_category!("keywords", keywords),
            map_category!("equip_slots", equip_slots),
            map_category!("lighting_templates", lighting_templates),
            map_category!("volumetric_lighting", volumetric_lighting),
            map_category!("god_rays", god_rays),
            map_category!("image_spaces", image_spaces),
            map_category!("head_parts", head_parts),
            map_category!("eyes", eyes),
            map_category!("hair", hair),
            map_category!("packages", packages),
            map_category!("quests", quests),
            map_category!("story_manager_nodes", story_manager_nodes),
            map_category!("scenes", scenes),
            // #5375 — DIAL is the one top-level category whose authored
            // payload lives in CHILD records (INFO, in the Topic Children
            // sub-GRUP), and a later plugin's override copy of a topic
            // carries only ITS OWN new/changed INFOs — the engine composes
            // the topic's line set across the load order by INFO FormID.
            // `extend`'s last-write-wins on the whole `DialRecord`
            // dropped every earlier plugin's INFO list: each FNV story
            // DLC erased 8.5-9.9k FalloutNV.esm INFOs and shrank
            // `GREETING` from 5,300 lines to 11-129; Skyrim's Update.esm
            // emptied whole Skyrim.esm topics the same way. The override's
            // header fields still replace the master's; its INFOs fold
            // into the master's list via [`fold_infos_into_topic`], and
            // the prune arm removes Deleted-INFO tombstones from every
            // topic (a DIAL tombstone still removes the topic itself).
            (
                "dialogues",
                |index: &EsmIndex| index.dialogues.len(),
                |target: &mut EsmIndex, source: &mut EsmIndex| {
                    let source_dialogues = std::mem::take(&mut source.dialogues);
                    for (form_id, mut override_dial) in source_dialogues {
                        match target.dialogues.get_mut(&form_id) {
                            None => {
                                target.dialogues.insert(form_id, override_dial);
                            }
                            Some(master) => {
                                // #5494 — one contribution cursor per
                                // override, so its PNAM-less head run
                                // composes in file order.
                                fold_infos_into_topic(
                                    &mut master.infos,
                                    std::mem::take(&mut override_dial.infos),
                                );
                                master.editor_id = override_dial.editor_id;
                                master.full_name = override_dial.full_name;
                                master.quest_refs = override_dial.quest_refs;
                                master.category = override_dial.category;
                                master.data_flags = override_dial.data_flags;
                                master.branch = override_dial.branch;
                            }
                        }
                    }
                },
                |index: &mut EsmIndex, deleted: &HashSet<u32>| {
                    index.dialogues.retain(|form_id, _| !deleted.contains(form_id));
                    for dial in index.dialogues.values_mut() {
                        dial.infos.retain(|info| !deleted.contains(&info.form_id));
                    }
                },
            ),
            map_category!("dialogue_branches", dialogue_branches),
            map_category!("messages", messages),
            map_category!("perks", perks),
            map_category!("spells", spells),
            map_category!("enchantments", enchantments),
            map_category!("magic_effects", magic_effects),
            // #969 / OBL-D3-NEW-05 — Oblivion-only 4-char-code → MGEF
            // FormID secondary map. Empty on non-Oblivion games.
            map_category_keyed_by_value!("magic_effects_by_code", magic_effects_by_code),
            map_category!("actor_values", actor_values),
            map_category!("activators", activators),
            map_category!("terminals", terminals),
            map_category!("form_lists", form_lists),
            // #808 / FNV-D2-NEW-01 stubs.
            map_category!("projectiles", projectiles),
            map_category!("effect_shaders", effect_shaders),
            map_category!("item_mods", item_mods),
            // #2990 / ESM-2026-08-16-D4-01 — one entry per parsed OMOD
            // record (the value is the optional `LNAM` loose MISC, the KEY is
            // the OMOD's own FormID), so `.len()` is an OMOD record count like
            // every other row here; it is counted and merged by this table's
            // own closure, like every other map (2,409 OMODs on Fallout4.esm;
            // same rule as #1773's `trees` and #2907).
            map_category!("OMOD", object_mods),
            map_category!("CMPO", component_records),
            map_category!("armor_addons", armor_addons),
            map_category!("outfits", outfits),
            map_category!("body_parts", body_parts),
            // #809 / FNV-D2-NEW-02 stubs.
            map_category!("reputations", reputations),
            map_category!("explosions", explosions),
            map_category!("combat_styles", combat_styles),
            map_category!("idle_animations", idle_animations),
            map_category!("impacts", impacts),
            map_category!("impact_data_sets", impact_data_sets),
            map_category!("recipes", recipes),
            map_category!("research_projects", research_projects),
            map_category!("placed_object_keywords", placed_object_keywords),
            map_category!("workbenches", workbenches),
            map_category!("furniture_markers", furniture_markers),
            map_category!("attraction_rules", attraction_rules),
            // #810 / FNV-D2-NEW-03 — long-tail minimal stubs.
            map_category!("media_locations", media_locations),
            map_category!("animation_objects", animation_objects),
            map_category!("acoustic_spaces", acoustic_spaces),
            map_category!("sound_echoes", sound_echoes),
            map_category!("audio_occlusion_primitives", audio_occlusion_primitives),
            map_category!("camera_shots", camera_shots),
            map_category!("camera_paths", camera_paths),
            map_category!("default_objects", default_objects),
            map_category!("menu_icons", menu_icons),
            map_category!("media_sets", media_sets),
            map_category!("music_types", music_types),
            map_category!("music_tracks", music_tracks),
            map_category!("sounds", sounds),
            map_category!("voice_types", voice_types),
            map_category!("ammo_effects", ammo_effects),
            map_category!("debris", debris),
            map_category!("grasses", grasses),
            // #1773 / FNV-D4-NEW-01 — TREE is dispatched into `index.trees`
            // (mod.rs `parse_tree`) but was the lone populated typed map
            // missing from this table, so it never counted toward `total()`
            // and a TREE category-wipe passed the parse-rate CI floor silently.
            // FNV ships 3; FO3/Oblivion ship many more (SpeedTree content).
            map_category!("trees", trees),
            map_category!("imagespace_modifiers", imagespace_modifiers),
            map_category!("locations", locations),
            map_category!("location_ref_types", location_ref_types),
            map_category!("relationships", relationships),
            map_category!("load_screens", load_screens),
            map_category!("load_screen_transforms", load_screen_transforms),
            map_category!("load_screen_types", load_screen_types),
            map_category!("placeable_waters", placeable_waters),
            map_category!("ragdolls", ragdolls),
            map_category!("dehydration_stages", dehydration_stages),
            map_category!("hunger_stages", hunger_stages),
            map_category!("radiation_stages", radiation_stages),
            map_category!("sleep_deprivation_stages", sleep_deprivation_stages),
            map_category!("caravan_cards", caravan_cards),
            map_category!("caravan_decks", caravan_decks),
            map_category!("challenges", challenges),
            map_category!("poker_chips", poker_chips),
            map_category!("caravan_money", caravan_money),
            map_category!("casinos", casinos),
            map_category!("recipe_categories", recipe_categories),
            map_category!("recipe_records", recipe_records),
            // #966 / OBL-D3-NEW-02 — Oblivion-unique base records.
            map_category!("birthsigns", birthsigns),
            map_category!("clothing", clothing),
            map_category!("apparatuses", apparatuses),
            map_category!("sigil_stones", sigil_stones),
            map_category!("soul_gems", soul_gems),
            // FO4-architecture maps (live on `EsmCellIndex`, not the top
            // level — same pattern as the `cells` and `statics` rows).
            // Without these rows a regression that empties any of the
            // five maps passes CI silently. See #817.
            cell_category!("texture_sets", texture_sets),
            cell_category!("scols", scols),
            cell_category!("packins", packins),
            cell_category!("movables", movables),
            cell_category!("material_swaps", material_swaps),
            cell_category!("layered_material_swaps", layered_material_swaps),
            cell_category!("material_path_forms", material_path_forms),
        ]
    }

    /// Total number of parsed records across every category. Useful for
    /// at-a-glance reporting in tests and the cell loader. See
    /// [`categories`] for the semantic note on the cells.statics
    /// overlap.
    ///
    /// [`categories`]: Self::categories
    pub fn total(&self) -> usize {
        Self::categories()
            .iter()
            .map(|(_, count, _, _)| count(self))
            .sum()
    }

    /// Resolve an actor value's global FormID by its canonical EditorID
    /// (case-insensitive), or `None` when no such `AVIF` was parsed.
    ///
    /// FO3/FNV/Skyrim author every AVIF EditorID with an `AV` prefix
    /// (`AVStrength`); FO4+ use the bare canonical spelling (`Strength`).
    /// That wire-format spelling difference is normalized here so the
    /// shared CHARAL rosters remain game-independent. The returned FormID is
    /// non-null and in the index's load-order space, the same space a remapped
    /// CTDA `param_1` (and therefore `GetActorValue`) compares against.
    /// Linear over `actor_values` (~100 records) — cheap enough to call
    /// per-stat at spawn.
    pub fn actor_value_form_id(&self, editor_id: &str) -> Option<u32> {
        if self.game == GameKind::Oblivion && self.oblivion_actor_value_slot.is_some()
            && super::oblivion_actor_values::OBLIVION_ACTOR_VALUES.iter().any(|name| name.eq_ignore_ascii_case(editor_id))
        {
            return self.oblivion_actor_value_by_name(editor_id, false);
        }
        let usable = |avif: &AvifRecord| avif.form_id != 0 && avif.form_id != u32::MAX;
        self.actor_values
            .values()
            .find(|avif| usable(avif) && avif.editor_id.eq_ignore_ascii_case(editor_id))
            .or_else(|| {
                self.actor_values.values().find(|avif| {
                    usable(avif)
                        && avif
                            .editor_id
                            .get(..2)
                            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("AV"))
                        && avif
                            .editor_id
                            .get(2..)
                            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(editor_id))
                })
            })
            .map(|avif| avif.form_id)
    }

    /// #5084 — resolve a SPEL / ENCH / ALCH / INGR effect reference
    /// (`MagicEffectItem::effect_form_id`) to its `MGEF` record.
    ///
    /// On Oblivion the `EFID` is not a FormID: its four raw bytes are the
    /// 4-char effect code (`b"FOAT"` Fortify Attribute, `b"FIDG"` Feather),
    /// which the effect-list parsers store as the little-endian u32 of
    /// those bytes. A FormID-keyed lookup on such a value misses every
    /// Oblivion effect — #969 predicted this for the magic runtime and
    /// built the side index; the runtime then landed without using it.
    /// This accessor routes Oblivion through
    /// `magic_effects_by_code` (code → MGEF FormID → record); every other
    /// game queries `magic_effects` by FormID directly.
    ///
    /// The two representations cannot collide: a 4-char ASCII code's top
    /// byte (the 4th character) keeps the u32 above `0x2000_0000`, past
    /// every load-order slot a real FormID can occupy.
    pub fn resolve_magic_effect(&self, effect_id: u32) -> Option<&MgefRecord> {
        use crate::esm::reader::GameKind;
        if self.game == GameKind::Oblivion {
            let code = u32::to_le_bytes(effect_id);
            let form_id = *self.magic_effects_by_code.get(&code)?;
            self.magic_effects.get(&form_id)
        } else {
            self.magic_effects.get(&effect_id)
        }
    }

    /// The value selected by an effect item, in the source game's vocabulary.
    /// TES4 skill/attribute targets live on EFIT; other effects use MGEF.
    pub fn effect_actor_value(&self, effect: &MgefRecord, item: &super::MagicEffectItem) -> Option<super::ActorValueRef> {
        use super::misc::{OBLIVION_MGEF_USE_ATTRIBUTE, OBLIVION_MGEF_USE_SKILL};
        if self.game == GameKind::Oblivion && effect.effect_flags & (OBLIVION_MGEF_USE_SKILL | OBLIVION_MGEF_USE_ATTRIBUTE) != 0 {
            item.actor_value
        } else {
            effect.primary_actor_value
        }
    }

    /// #4415 — resolve a magic effect's actor value to the AVIF FormID that
    /// keys `ActorValues`. FO4+ effects already name the AVIF; FO3/FNV and
    /// Skyrim name a game-local actor-value *index*, mapped here through
    /// the vanilla master's AVIF FormID layout rather than by name.
    ///
    /// Name matching is wrong for these games: the AVIF EditorIDs keep
    /// older names for re-purposed indices (Skyrim index 21 Illusion is
    /// `AVMysticism` at `0x45B`; FNV index 51 Turbo is `AVDetectLifeRange`
    /// at `0x5E1`). The masters instead lay the AVIFs out in contiguous
    /// blocks in index order, measured on Fallout3.esm, FalloutNV.esm and
    /// Skyrim.esm and pinned at every block's ends by
    /// `installed_masters_actor_value_indices_resolve_by_layout`:
    ///
    /// | Indices | FO3 / FNV | Skyrim |
    /// |---|---|---|
    /// | AI block | 0..=4 @ `0x514` | 0..=5 @ `0x4B0` |
    /// | SPECIAL / skills | 5..=11 @ `0x3E8` | skills 6..=23 @ `0x44C` |
    /// | derived | 12..=31 @ `0x44C` | 24..=38 @ `0x3E8` |
    /// | skills | 32..=45 @ `0x4B0` | — |
    /// | rest | 46..=76 @ `0x5DC` | 39..=163 @ `0x5CE` |
    ///
    /// An index whose slot has no AVIF record (several engine-only values)
    /// resolves to `None`. Oblivion's indices name its engine-supplied records.
    pub fn resolve_actor_value(&self, reference: super::ActorValueRef) -> Option<u32> {
        use crate::esm::reader::GameKind;
        let form_id = match reference {
            super::ActorValueRef::Form(form_id) => form_id,
            super::ActorValueRef::Index(index) => {
                if self.game == GameKind::Oblivion {
                    return self.oblivion_actor_value(index, false);
                }
                let (first, base) = match (self.game, index) {
                    (GameKind::Fallout3NV, 0..=4) => (0, 0x514),
                    (GameKind::Fallout3NV, 5..=11) => (5, 0x3E8),
                    (GameKind::Fallout3NV, 12..=31) => (12, 0x44C),
                    (GameKind::Fallout3NV, 32..=45) => (32, 0x4B0),
                    (GameKind::Fallout3NV, 46..=76) => (46, 0x5DC),
                    (GameKind::Skyrim, 0..=5) => (0, 0x4B0),
                    (GameKind::Skyrim, 6..=23) => (6, 0x44C),
                    (GameKind::Skyrim, 24..=38) => (24, 0x3E8),
                    (GameKind::Skyrim, 39..=163) => (39, 0x5CE),
                    _ => return None,
                };
                base + (index - first)
            }
        };
        self.actor_values.contains_key(&form_id).then_some(form_id)
    }

    /// Resolve Health in the same global AVIF FormID space as every other
    /// actor value and CTDA `GetActorValue` operand.
    pub fn health_actor_value_key(&self) -> Option<u32> {
        self.actor_value_form_id("Health")
    }

    /// Resolve a numeric GMST by EditorID for CHARAL's authored leveling
    /// constants. GMST records are keyed by FormID on the wire, so consumers
    /// must use this normalized EditorID lookup rather than guessing IDs.
    ///
    /// #6350 — resolution goes through [`Self::game_settings_by_edid`]
    /// first, so a load order where two plugins define the same EditorID
    /// under different FormIDs resolves to the **later** plugin's value
    /// (the original engine's rule), deterministically. The linear-scan
    /// fallback below only serves indexes populated by direct
    /// `game_settings` insertion (test fixtures); every parse-path insert
    /// goes through [`Self::insert_game_setting`], which maintains the
    /// table.
    pub fn game_setting_float(&self, editor_id: &str) -> Option<f32> {
        self.game_setting(editor_id).and_then(|value| match *value {
            super::SettingValue::Float(value) => Some(value),
            super::SettingValue::Int(value) => Some(value as f32),
            super::SettingValue::Short(value) => Some(f32::from(value)),
            super::SettingValue::String(_) => None,
        })
    }

    /// The loose item the `CMPO` `component` is held as: `Some(0)` for a component that names none, `None` for a
    /// form that is not a component (a recipe row that names an item directly).
    pub fn component_scrap_item(&self, component: u32) -> Option<u32> {
        self.component_records.get(&component).map(|record| record.scrap_item)
    }

    /// M65 (SNK-HUD-002) — a string GMST by EditorID (the indicator's
    /// `sSneak*` labels), resolved like [`Self::game_setting_float`]. A
    /// localized id no string table resolves reads as unauthored.
    pub fn game_setting_string(&self, editor_id: &str) -> Option<&str> {
        match self.game_setting(editor_id)? {
            super::SettingValue::String(value) if !super::common::is_unresolved_lstring(value) => Some(value),
            _ => None,
        }
    }

    /// The winning GMST's value by EditorID (the two lookups above).
    fn game_setting(&self, editor_id: &str) -> Option<&super::SettingValue> {
        self.game_settings_by_edid
            .get(&editor_id.to_ascii_lowercase())
            .and_then(|form_id| self.game_settings.get(form_id))
            .or_else(|| {
                self.game_settings
                    .values()
                    .find(|setting| setting.editor_id.eq_ignore_ascii_case(editor_id))
            })
            .map(|setting| &setting.value)
    }

    /// M65 (SNK-STN-005) — a movement type's `SPED` floats by EditorID
    /// (case-insensitive). A later plugin's override replaces the record under
    /// its FormID, so the winning record is the one found.
    pub fn movement_type_speeds(&self, editor_id: &str) -> Option<Vec<f32>> {
        self.movement_types
            .values()
            .find(|movement| movement.editor_id.eq_ignore_ascii_case(editor_id))
            .map(|movement| movement.speeds.clone())
    }

    /// Insert a GMST, maintaining the load-order EditorID side-table
    /// (#6350). This is the only parse-path insert: a later record with
    /// the same EditorID — same FormID (override) or its own — takes the
    /// table entry, matching the engine's last-definition-wins rule.
    pub fn insert_game_setting(&mut self, setting: GameSetting) {
        self.game_settings_by_edid
            .insert(setting.editor_id.to_ascii_lowercase(), setting.form_id);
        self.game_settings.insert(setting.form_id, setting);
    }

    /// Format the per-category breakdown as a single line — used by the
    /// `parse_esm_with_load_order` end-of-parse log. Drives off
    /// [`categories`] so the line stays in lockstep with [`total`]. See
    /// #634 / FNV-D2-06.
    ///
    /// M47.0 Phase 3 — look up the SCPT `form_id` attached to a base
    /// record by walking every record map that captures
    /// `script_form_id` in its parser today: activators (ACTI),
    /// containers (CONT), terminals (TERM), items (WEAP / ARMO /
    /// AMMO / MISC / KEYM / ALCH / INGR / BOOK / NOTE — anything that
    /// routes through `CommonItemFields`). Returns `None` when
    /// `base_form_id` isn't found OR the matched record has
    /// `script_form_id == 0` (the "no script attached" sentinel).
    ///
    /// DOOR / FURN / LIGH / TACT / FLOR are covered through
    /// `StaticObject::script_form_id` and the `cells.statics` arm below
    /// (#3941): 560 scripted base records across the three ObScript games
    /// (174 FNV, 202 FO3, 184 Oblivion).
    ///
    /// **Coverage gaps to close later:**
    /// - Skyrim+ VMAD-attached scripts — the per-instance script
    ///   override mechanism. Decoded by M47.2, not by this lookup.
    ///
    /// **Stable contract**: the returned form_id is always either
    /// a valid SCPT key in `EsmIndex.scripts` OR `None`. Callers can
    /// chain `.and_then(|fid| index.scripts.get(&fid))` safely.
    pub fn base_record_script(&self, base_form_id: u32) -> Option<u32> {
        // Helper to nil-out the "0 = no script" sentinel.
        fn nonzero(form_id: u32) -> Option<u32> {
            if form_id == 0 {
                None
            } else {
                Some(form_id)
            }
        }
        if let Some(r) = self.activators.get(&base_form_id) {
            return nonzero(r.script_form_id);
        }
        if let Some(r) = self.containers.get(&base_form_id) {
            return nonzero(r.script_form_id);
        }
        if let Some(r) = self.terminals.get(&base_form_id) {
            return nonzero(r.script_form_id);
        }
        if let Some(r) = self.items.get(&base_form_id) {
            return nonzero(r.common.script_form_id);
        }
        // #1273 — NPC_ and CREA share `parse_npc` and `NpcRecord`, so
        // a single SCRI arm in the parser covers both. The two maps
        // are disjoint by form_id (vanilla content), so the order
        // here doesn't matter; we walk NPCs first because they're
        // the larger group on every shipped master.
        if let Some(r) = self.npcs.get(&base_form_id) {
            return nonzero(r.script_form_id);
        }
        if let Some(r) = self.creatures.get(&base_form_id) {
            return nonzero(r.script_form_id);
        }
        // #3941 — the statics arm, deliberately LAST. `cells.statics` is the
        // bulk MODL catch-all: every label above also populates it for visual
        // placement (see `build_static_object_from_subs`'s doc), so a record
        // in a typed map is *also* in here. Walking it first would shadow the
        // typed maps with a duplicate whose `script_form_id` the typed parser
        // may have resolved differently. Same ordering rationale as #2663's
        // VMAD sibling.
        if let Some(r) = self.cells.statics.get(&base_form_id) {
            return nonzero(r.script_form_id);
        }
        None
    }

    /// The decoded `VMAD` script attachments for a base record, if it
    /// carries any (Skyrim+ inline Papyrus). The sibling of
    /// [`base_record_script`](Self::base_record_script): that one returns
    /// the FO3/FNV/Oblivion `SCRI` → SCPT form id (Obscript), this one
    /// returns the Skyrim+ per-instance script bindings the M47.2
    /// translation layer decompiles to canonical ECS behavior.
    ///
    /// Covers the same base-record families `base_record_script` walks —
    /// activators, containers, NPCs/creatures, items — plus (#2663) the
    /// MODL-only world-placement family (STAT/MSTT/FURN/DOOR/LIGH/FLOR/
    /// IDLM/BNDS/ADDN/TACT, via `cells.statics`) and terminals, in that
    /// priority order. Returns `None` when the record is absent or
    /// carries no `VMAD`.
    pub fn base_record_script_instance(
        &self,
        base_form_id: u32,
    ) -> Option<&super::script_instance::ScriptInstanceData> {
        if let Some(r) = self.activators.get(&base_form_id) {
            return r.script_instance.as_ref();
        }
        if let Some(r) = self.containers.get(&base_form_id) {
            return r.script_instance.as_ref();
        }
        if let Some(r) = self.npcs.get(&base_form_id) {
            return r.script_instance.as_ref();
        }
        if let Some(r) = self.creatures.get(&base_form_id) {
            return r.script_instance.as_ref();
        }
        // #2189 — the item family (WEAP/ARMO/AMMO/MISC/KEYM/ALCH/INGR/
        // BOOK/NOTE). Absent until `CommonItemFields` gained a decoded
        // `script_instance`; before that this arm had nothing to return,
        // so every scripted item silently declined to attach.
        if let Some(r) = self.items.get(&base_form_id) {
            return r.common.script_instance.as_ref();
        }
        // #2663 (SCR-D7-NEW11-02) — the MODL-only world-placement family
        // (STAT/MSTT/FURN/DOOR/LIGH/FLOR/IDLM/BNDS/ADDN/TACT), the exact
        // sibling gap to #2189: `build_static_object_from_subs` decoded
        // `VMAD` as a presence-only flag with the payload dropped, and
        // `self.cells.statics` had nowhere to keep it even if it hadn't.
        // Placed LAST — deliberately lower priority than every typed map
        // above, so a form that also has a typed entry (e.g. an ACTI also
        // reachable via `self.activators`) resolves through the more
        // specific map first.
        if let Some(r) = self.cells.statics.get(&base_form_id) {
            return r.script_instance.as_ref();
        }
        // #2663 — TERM is parsed through `CommonNamedFields` (full VMAD
        // decode) but `parse_term` discarded `script_instance`; FO4 ships
        // 207 VMAD-bearing TERM records, so the "TERM is FO3/FNV-only"
        // premise that justified skipping this arm was wrong.
        if let Some(r) = self.terminals.get(&base_form_id) {
            return r.script_instance.as_ref();
        }
        None
    }

    /// [`categories`]: Self::categories
    /// [`total`]: Self::total
    pub fn category_breakdown(&self) -> String {
        let mut out = String::with_capacity(512);
        out.push_str("ESM parsed:");
        for (i, (label, count, _, _)) in Self::categories().iter().enumerate() {
            out.push_str(if i == 0 { " " } else { ", " });
            out.push_str(&format!("{} {}", count(self), label));
        }
        out
    }

    /// Drop every indexed record whose header carried the Deleted
    /// tombstone (`0x20`), across all category maps (#3543).
    ///
    /// The generic header reader records base-record tombstones into
    /// [`Self::deleted_record_metadata`]; without this prune, a **base**
    /// record a later plugin marks Deleted would win plain last-write-wins
    /// and replace the master's live record with the tombstoned copy
    /// (placements are pruned separately, in the `cell/walkers.rs` walk,
    /// #1660). Shipped Skyrim SE has nine such records across `Update.esm` /
    /// `Dawnguard.esm` / `Dragonborn.esm` (STAT, NPC_, IDLE, SMQN, SPEL,
    /// INFO, EXPL), each with a non-empty 20-307 byte payload, so none are
    /// stubs the merge would harmlessly absorb.
    ///
    /// Vanilla scope is small; the mechanism is general, and a mod load
    /// order with real conflict resolution hits it at far higher volume.
    pub fn prune_deleted_records(&mut self) {
        if self.deleted_record_metadata.is_empty() {
            return;
        }
        let deleted = std::mem::take(&mut self.deleted_record_metadata);
        for (_, _, _, prune) in Self::categories() {
            prune(self, &deleted);
        }
        self.deleted_record_metadata = deleted;
    }

    /// Synthesize a [`WeatherRecord`] for every WTHS whose `RFDP` chain
    /// resolves (#5627), inserting it into [`Self::weathers`] under the
    /// WTHS's own (load-order remapped) FormID — remapped FormIDs are
    /// unique across the load order, so the synthesized entries can
    /// never collide with a real WTHR. Runs on the MERGED index, after
    /// every plugin is folded in: children in a plugin diff templates
    /// in their masters (`resolve_wths_chain` needs the whole map).
    ///
    /// A record whose chain dangles or whose root instance decode
    /// declined keeps no synthesized weather; climate resolution then
    /// falls back to the authored `DefaultWeather` record (#5363, a
    /// fallback since #5627; see `resolve_default_weather`).
    pub fn synthesize_wths_weathers(&mut self) {
        if self.weather_settings.is_empty() {
            return;
        }
        let started = std::time::Instant::now();
        let mut synthesized = 0usize;
        for (id, record) in &self.weather_settings {
            if let Some(wthr) =
                super::weather_settings::synthesize_weather_record(record, &self.weather_settings)
            {
                self.weathers.insert(*id, wthr);
                synthesized += 1;
            }
        }
        if synthesized > 0 {
            log::info!(
                "Synthesized {} of {} WTHS weathers into the weather map in {:.2} s (#5627)",
                synthesized,
                self.weather_settings.len(),
                started.elapsed().as_secs_f64()
            );
        }
    }

    /// Merge `other` into `self` with **later-plugin-wins** semantics
    /// — the canonical Bethesda load-order rule. A DLC ESM that
    /// redefines a base-game form's STAT, item, NPC, or cell record
    /// overrides the master's entry; cells / statics defined only in
    /// the master pass through.
    ///
    /// Callers parse plugins in load order (masters first, main ESM
    /// last) and call `merge_from` on each successive parse so the
    /// final `EsmIndex` resolves cross-plugin REFRs and applies
    /// override layers in the right order.
    ///
    /// HashMap::extend already implements last-write-wins on key
    /// collisions, which exactly matches the load-order semantics; we
    /// just need to thread it through every map. The exterior-cells
    /// nested map merges per-worldspace so a DLC adding a new
    /// worldspace doesn't stomp the base game's entry. See M46.0 / #561.
    pub fn merge_from(&mut self, mut other: EsmIndex) {
        if other.complex_scene_object.is_some() {
            self.complex_scene_object = other.complex_scene_object;
        }
        if other.default_music.is_some() {
            self.default_music = other.default_music;
        }
        if other.default_meltdown_explosion.is_some() {
            self.default_meltdown_explosion = other.default_meltdown_explosion;
        }
        // M41.0 Phase 1b — preserve the latest plugin's game variant on the
        // merged index. Multi-plugin loads always share a single game in
        // practice (master + DLC of the same game), so last-write-wins is
        // correct; the field stays at its `GameKind::default()` (Fallout3NV)
        // until the first plugin's parse populates it.
        //
        // NOTE: this field is deliberately *not* given the `character_rules`
        // guard below. Callers construct an index and set `game` without ever
        // setting `character_rules` (the FO4 inventory-classification path
        // does exactly that), so gating the two together would silently drop
        // the game.
        //
        // #3403 (ESM-2026-08-27-D7-01) — `game` has the same empty-index
        // hazard and its own guard rather than `character_rules`'s:
        // `parse_record_indexes_in_load_order`
        // (`byroredux/src/cell_loader/load_order.rs`) merges
        // `EsmIndex::default()` when a plugin's parse fails, and
        // `EsmIndex::default().game` is `GameKind::default()` =
        // `Fallout3NV`. Unguarded, a failure in the *last* plugin of a
        // Skyrim/FO4/Starfield load order would re-label the whole merged
        // index as Fallout3NV, and `game` is a broad dispatch key
        // (skeleton/animation paths, terrain-LOD layout, player base form,
        // Havok gating), not a cosmetic label. `other.total() == 0` is the
        // same "a failed parse contributes nothing" signal the `warn!`
        // already implies: skip the merge, matching the suggested fix's
        // own accepted tradeoff — a genuinely empty-but-successfully-
        // parsed plugin's own correct `game` detection is also skipped,
        // which is strictly safer than the alternative it replaces.
        if other.total() > 0 {
            self.game = other.game;
        }
        // AIP-SCHED-004: the calendar's weekday origin is a fact of the base master (its HEDR edition and the start
        // date it authors); a DLC that authors neither resolves `None` and must not erase it, so the first
        // established origin wins.
        if self.weekday_origin.is_none() {
            self.weekday_origin = other.weekday_origin;
        }

        // #3384 — `character_rules` decides, for every actor in the load
        // order, which skill roster is used, which Health curve seeds
        // auto-calc NPCs, and which `CharacterRuleset` builder runs. It used
        // to be an unconditional last-write-wins, and the load-order driver
        // merges `EsmIndex::default()` when a plugin fails to parse. A parse
        // failure in the *last* plugin therefore adopted
        // `CharacterRulesProfile::NONE`, whose `npc_stat_model()` is `None`:
        // `derive_npc_actor_values` returns empty for every actor in every
        // cell and no `CharacterRuleset` resource is built. The whole
        // character layer switched off behind a `log::warn!` about an
        // unrelated subject.
        //
        // First-non-`NONE` wins rather than last, so the base master decides:
        // the FO3-vs-FNV split is a bare `HEDR < 1.0` test, and a third-party
        // plugin authored with a low HEDR would otherwise re-point an entire
        // FNV load order at `SkillSet::FALLOUT3` and the FO3 Health curve. A
        // later plugin that would have chosen differently is reported rather
        // than obeyed.
        if other.character_rules != byroredux_core::character::CharacterRulesProfile::NONE {
            if self.character_rules == byroredux_core::character::CharacterRulesProfile::NONE {
                self.character_rules = other.character_rules;
            } else if self.character_rules != other.character_rules {
                log::warn!(
                    "Load order disagrees on character rules: keeping '{}' from the \
                     first plugin that selected one; a later plugin selected '{}' \
                     (#3384). Skill roster and NPC Health curve follow the base \
                     master, not load order.",
                    self.character_rules.name(),
                    other.character_rules.name(),
                );
            }
        }

        // #7275 — inherit omitted headers before the normal cell and INFO
        // child-record merge. See xEdit Core/wbConflict.pas, vnfIsPartialForm.
        let partial_forms = &mut other.partial_form_payloads;
        other.cells.inherit_partial_forms(&mut self.cells, partial_forms);
        for (&form_id, carried) in &partial_forms.fields {
            if let (Some(partial), Some(previous)) =
                (other.dialogues.get_mut(&form_id), self.dialogues.get(&form_id))
            {
                if !carried.contains(b"EDID") {
                    partial.editor_id.clone_from(&previous.editor_id);
                }
                if !carried.contains(b"FULL") {
                    partial.full_name.clone_from(&previous.full_name);
                }
                if !carried.iter().any(|tag| matches!(tag, b"QNAM" | b"QSTI")) {
                    partial.quest_refs.clone_from(&previous.quest_refs);
                }
                if !carried.contains(b"DATA") {
                    partial.category = previous.category;
                    partial.data_flags = previous.data_flags;
                }
                if !carried.contains(b"BNAM") {
                    partial.branch = previous.branch;
                }
            }
        }

        // Nested cell index — needs per-worldspace handling.
        self.cells.merge_from(std::mem::take(&mut other.cells));

        // LIGH remains a world record when an override clears Can Be
        // Carried. Absence from that plugin's item map must remove an
        // earlier master's inventory metadata, not leave a phantom torch.
        for (&form_id, record_type) in &other.record_types {
            if record_type == b"LIGH" && !other.items.contains_key(&form_id) {
                self.items.remove(&form_id);
            }
        }

        let deleted_record_metadata = std::mem::take(&mut other.deleted_record_metadata);
        for form_id in &deleted_record_metadata {
            self.record_types.remove(form_id);
        }
        // #3543 — the tombstone has to reach the record maps too, not just
        // the type metadata. `other`'s own maps were already pruned when it
        // was parsed; this removes what an EARLIER master contributed for
        // the same FormID, so a DLC-deleted base record leaves the merged
        // index rather than surviving with the master's payload.
        if !deleted_record_metadata.is_empty() {
            for (_, _, _, prune) in Self::categories() {
                prune(self, &deleted_record_metadata);
            }
        }
        for form_id in other.record_types.keys() {
            self.deleted_record_metadata.remove(form_id);
        }
        self.record_types
            .extend(std::mem::take(&mut other.record_types));
        self.deleted_record_metadata.extend(deleted_record_metadata);

        // #7275 — a partial form carries only the sub-records it changes; overlay it on the record it overrides so the
        // members it left out are inherited. Quests (xEdit's "Partial Form" flag, `misc/quest.rs`) and
        // locations (inferred, `misc/location.rs`) capture their own grouped members during decode.
        for form_id in std::mem::take(&mut other.partial_records) {
            if let (Some(partial), Some(previous)) = (other.locations.get(&form_id), self.locations.get(&form_id)) {
                let overlaid = partial.overlaid_on(previous);
                other.locations.insert(form_id, overlaid);
            }
            if let (Some(partial), Some(previous)) = (other.quests.get(&form_id), self.quests.get(&form_id)) {
                let overlaid = partial.overlaid_on(previous);
                other.quests.insert(form_id, overlaid);
            }
        }

        // Every top-level record category is merged by the same table that
        // drives `total()` and `category_breakdown()`, so a new category
        // cannot be left out of load-order folding (#2907).
        for (_, _, merge, _) in Self::categories() {
            merge(self, &mut other);
        }
        self.classify_fallout_inventory_kinds();

        // #1568 — skip telemetry accumulates across the plugin stack so a
        // master + DLC that both ship PDCL each surface their skip.
        self.skipped_unconsumed_groups
            .extend(other.skipped_unconsumed_groups);

        // #5426 — resolve the generic greeting once per merged load
        // order; a per-open linear scan of the whole dialogues map was
        // 18,215 probes on FNV (5,300 of them on the GREETING record's
        // own map bucket walk) every time a conversation opened.
        self.generic_greeting_form = self
            .dialogues
            .values()
            .find(|record| {
                matches!(
                    record.editor_id.as_str(),
                    "GREETING" | "DialogueGenericHello"
                )
            })
            .map(|record| record.form_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::{ActiRecord, ScenePhase, SettingValue};

    fn form_record(tag: &[u8; 4], id: u32, flags: u32, subs: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let size: usize = subs.iter().map(|(_, bytes)| 6 + bytes.len()).sum();
        let mut record = tag.to_vec();
        record.extend_from_slice(&(size as u32).to_le_bytes());
        record.extend_from_slice(&flags.to_le_bytes());
        record.extend_from_slice(&id.to_le_bytes());
        record.extend_from_slice(&[0; 8]);
        for (tag, bytes) in subs {
            record.extend_from_slice(*tag);
            record.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            record.extend_from_slice(bytes);
        }
        record
    }

    fn form_group(kind: u32, label: [u8; 4], records: &[Vec<u8>]) -> Vec<u8> {
        let size = 24 + records.iter().map(Vec::len).sum::<usize>();
        let mut group = b"GRUP".to_vec();
        group.extend_from_slice(&(size as u32).to_le_bytes());
        group.extend_from_slice(&label);
        group.extend_from_slice(&kind.to_le_bytes());
        group.extend_from_slice(&[0; 8]);
        for record in records {
            group.extend_from_slice(record);
        }
        group
    }

    fn parse_partial_fixture(groups: &[Vec<u8>], game: GameKind) -> EsmIndex {
        let hedr = [1.0f32.to_le_bytes(), [0; 4], [0; 4]].concat();
        let mut bytes = form_record(b"TES4", 0, 0, &[(b"HEDR", &hedr)]);
        for group in groups {
            bytes.extend_from_slice(group);
        }
        super::super::parse_esm_with_options(
            &bytes,
            None,
            super::super::ParseOptions {
                game: Some(game),
                ..Default::default()
            },
        )
        .expect("parse partial form fixture")
    }

    /// MRS-IDX-001 — a navmesh body no decoder reads (here a header that does
    /// not reconcile) is not kept by a default parse, through either NAVM
    /// path, and is kept when the parse asks.
    #[test]
    fn undecoded_navmesh_bodies_are_kept_only_on_request() {
        let navm = |id| form_record(b"NAVM", id, 0, &[(b"NVNM", &[1, 2, 3, 4])]);
        let cell = form_record(b"CELL", 0x100, 0, &[(b"EDID", b"Room\0")]);
        let children = form_group(6, 0x100u32.to_le_bytes(), &[form_group(9, 0x100u32.to_le_bytes(), &[navm(0x200)])]);
        let groups = [
            form_group(0, *b"CELL", &[form_group(2, [0; 4], &[form_group(3, [0; 4], &[cell, children])])]),
            form_group(0, *b"NAVM", &[navm(0x201)]),
        ];
        let hedr = [1.0f32.to_le_bytes(), [0; 4], [0; 4]].concat();
        let mut bytes = form_record(b"TES4", 0, 0, &[(b"HEDR", &hedr)]);
        groups.iter().for_each(|g| bytes.extend_from_slice(g));
        let parse = |keep_navmesh_bodies| {
            let options = super::super::ParseOptions { game: Some(GameKind::Fallout4), keep_navmesh_bodies, ..Default::default() };
            super::super::parse_esm_with_options(&bytes, None, options).expect("parse")
        };
        for (keep, label) in [(false, "default"), (true, "asked")] {
            let index = parse(keep);
            for id in [0x200, 0x201] {
                let navmesh = index.navmeshes.get(&id).unwrap_or_else(|| panic!("{label}: navmesh {id:X} parsed"));
                assert_eq!(navmesh.packed_geometry.is_some(), keep, "{label}: navmesh {id:X}");
            }
        }
    }

    fn cell_ref(id: u32) -> Vec<u8> {
        form_record(
            b"REFR",
            id,
            0,
            &[(b"NAME", &0x500u32.to_le_bytes()), (b"DATA", &[0; 24])],
        )
    }

    #[test]
    fn partial_cell_overrides_use_authored_members_and_fold_children() {
        use crate::esm::reader::{FLAG_DELETED, FLAG_PARTIAL_FORM};
        const CELL: u32 = 0x100;
        let plugin = |flags, fields: &[(&[u8; 4], &[u8])], children: &[Vec<u8>]| {
            let child_group = form_group(
                6,
                CELL.to_le_bytes(),
                &[form_group(9, CELL.to_le_bytes(), children)],
            );
            let records = [form_record(b"CELL", CELL, flags, fields), child_group];
            parse_partial_fixture(&[form_group(0, *b"CELL", &records)], GameKind::Fallout4)
        };
        let mut master = plugin(
            0,
            &[
                (b"EDID", b"PartialRoom\0"),
                (b"FULL", b"The Room\0"),
                (b"DATA", &[0x81, 0]),
                (b"XCLW", &125.0f32.to_le_bytes()),
                (b"LTMP", &0x250u32.to_le_bytes()),
                (b"XCLR", &0x300u32.to_le_bytes()),
            ],
            &[cell_ref(0x101), cell_ref(0x102)],
        );
        let dlc = plugin(
            FLAG_PARTIAL_FORM,
            &[(b"XCLR", &[]), (b"LTMP", &0u32.to_le_bytes())],
            &[
                form_record(b"REFR", 0x101, FLAG_DELETED, &[]),
                cell_ref(0x103),
            ],
        );
        assert!(dlc.partial_records.contains(&CELL));
        master.merge_from(dlc);
        master.merge_from(plugin(FLAG_PARTIAL_FORM, &[], &[]));
        let cell = &master.cells.cells["partialroom"];
        assert!(cell.is_interior);
        assert_eq!(cell.show_sky, Some(true));
        assert_eq!(cell.display_name.as_deref(), Some("The Room"));
        assert_eq!(cell.lighting_template_form, Some(0));
        assert!(cell.regions.is_empty());
        assert_eq!(cell.water_height, Some(125.0));
        assert_eq!(
            cell.references
                .iter()
                .map(|refr| refr.form_id)
                .collect::<Vec<_>>(),
            [0x102, 0x103]
        );

        master.merge_from(plugin(0, &[(b"EDID", b"PartialRoom\0")], &[]));
        let cell = &master.cells.cells["partialroom"];
        assert_eq!(cell.display_name, None);
        assert_eq!(cell.lighting_template_form, None);
        assert_eq!(cell.references.len(), 2);
    }

    #[test]
    fn partial_world_and_gridless_exterior_cell_keep_their_children() {
        use crate::esm::reader::FLAG_PARTIAL_FORM;
        use byroredux_core::lighting::BETHESDA_UNITS_PER_METER as UNITS;
        const WORLD: u32 = 0x200;
        const CELL: u32 = 0x201;
        let make_plugin =
            |flags, world_fields: &[(&[u8; 4], &[u8])], cell_fields: &[(&[u8; 4], &[u8])], refr| {
                let world = form_record(b"WRLD", WORLD, flags, world_fields);
                let cell = form_record(b"CELL", CELL, flags, cell_fields);
                let children = form_group(
                    6,
                    CELL.to_le_bytes(),
                    &[form_group(9, CELL.to_le_bytes(), &[cell_ref(refr)])],
                );
                let block = form_group(4, [0; 4], &[form_group(5, [0; 4], &[cell, children])]);
                let group = form_group(
                    0,
                    *b"WRLD",
                    &[world, form_group(1, WORLD.to_le_bytes(), &[block])],
                );
                parse_partial_fixture(&[group], GameKind::Starfield)
            };
        let grid = [(-2i32).to_le_bytes(), 5i32.to_le_bytes()].concat();
        let mut master = make_plugin(
            0,
            &[
                (b"EDID", b"TestWorld\0"),
                (b"CNAM", &0x600u32.to_le_bytes()),
                (b"NAM2", &0x400u32.to_le_bytes()),
            ],
            &[(b"XCLC", &grid), (b"XCLW", &50.0f32.to_le_bytes())],
            0x211,
        );
        master.merge_from(make_plugin(
            FLAG_PARTIAL_FORM,
            &[(b"NAM9", &[0, 0, 128, 63, 0, 0, 0, 64])],
            &[(b"LTMP", &0x300u32.to_le_bytes())],
            0x212,
        ));
        assert_eq!(
            master.cells.worldspaces["testworld"].usable_max,
            (UNITS, 2.0 * UNITS)
        );
        assert_eq!(master.cells.worldspace_climates["testworld"], 0x600);
        let cell = master.cells.cell_by_form_id(CELL).unwrap();
        assert_eq!(cell.references.len(), 2);
        assert_eq!(cell.water_height, Some(50.0 * UNITS));

        master.merge_from(make_plugin(
            FLAG_PARTIAL_FORM,
            &[
                (b"EDID", b"RenamedWorld\0"),
                (b"CNAM", &0u32.to_le_bytes()),
                (b"NAM9", &0u32.to_le_bytes()),
            ],
            &[(b"XCLW", &75.0f32.to_le_bytes())],
            0x213,
        ));
        let world = &master.cells.worldspaces["renamedworld"];
        assert_eq!(world.water_form, Some(0x400));
        assert_eq!(world.usable_max, (UNITS, 2.0 * UNITS));
        assert!(master.cells.worldspace_climates.is_empty());
        assert!(!master.cells.exterior_cells.contains_key("testworld"));
        let cell = &master.cells.exterior_cells["renamedworld"][&(-2, 5)];
        assert_eq!(cell.grid, Some((-2, 5)));
        assert_eq!(cell.water_height, Some(75.0 * UNITS));
        assert_eq!(cell.lighting_template_form, Some(0x300));
        assert_eq!(cell.references.len(), 3);
    }

    #[test]
    fn partial_dialogue_inherits_omitted_topic_fields_and_merges_info() {
        use crate::esm::reader::FLAG_PARTIAL_FORM;
        const DIAL: u32 = 0x300;
        let plugin = |flags, fields: &[(&[u8; 4], &[u8])], info_id| {
            let group = form_group(
                0,
                *b"DIAL",
                &[
                    form_record(b"DIAL", DIAL, flags, fields),
                    form_group(
                        7,
                        DIAL.to_le_bytes(),
                        &[form_record(b"INFO", info_id, 0, &[])],
                    ),
                ],
            );
            parse_partial_fixture(&[group], GameKind::Fallout4)
        };
        let mut master = plugin(
            0,
            &[
                (b"EDID", b"DialogueGenericHello\0"),
                (b"FULL", b"Dialogue title\0"),
                (b"DATA", &[0, 3, 0, 0]),
                (b"QNAM", &0x700u32.to_le_bytes()),
                (b"BNAM", &0x701u32.to_le_bytes()),
            ],
            0x301,
        );
        master.merge_from(plugin(FLAG_PARTIAL_FORM, &[(b"FULL", b"\0")], 0x302));
        let topic = &master.dialogues[&DIAL];
        assert_eq!(topic.full_name, "");
        assert_eq!(topic.category, super::super::DialogueCategory::Combat);
        assert_eq!(topic.quest_refs, [0x700]);
        assert_eq!(topic.branch, Some(0x701));
        assert_eq!(master.generic_greeting_form, Some(DIAL));
        assert_eq!(topic.infos.len(), 2);
    }

    /// A cell's navmesh tiles come from the global map by their own parent: a
    /// typed (FO3 / FNV) NAVM by its `CELL`, a packed (Skyrim+) exterior one by
    /// worldspace and grid. Another cell's, another worldspace's, or an
    /// interior's packed tile is never handed to the wrong cell.
    #[test]
    fn a_cells_navmesh_tiles_are_found_by_their_parent() {
        use crate::esm::cell::CellData;
        let navm = |form_id: u32, cell_form: Option<u32>, worldspace_form: Option<u32>, grid: Option<(i32, i32)>| NavmRecord {
            form_id,
            cell_form,
            worldspace_form,
            grid,
            ..Default::default()
        };
        let mut index = EsmIndex::default();
        for record in [
            navm(0x30, Some(0xDAEB9), None, None),
            navm(0x31, Some(0xDAEB9), None, None),
            navm(0x32, Some(0xDAEB8), None, None),
            navm(0x40, None, Some(0x3C), Some((-17, 0))),
            navm(0x41, None, Some(0x99), Some((-17, 0))),
            navm(0x42, Some(0x777), Some(0), None),
        ] {
            index.navmeshes.insert(record.form_id, record);
        }
        let typed = CellData { form_id: 0xDAEB9, grid: Some((-17, 0)), ..Default::default() };
        let forms = |tiles: Vec<&NavmRecord>| tiles.iter().map(|navm| navm.form_id).collect::<Vec<_>>();
        assert_eq!(forms(index.navmeshes_of_cell(&typed, None)), vec![0x30, 0x31]);
        assert_eq!(
            forms(index.navmeshes_of_cell(&typed, Some(0x3C))),
            vec![0x30, 0x31, 0x40],
            "a packed tile of the same worldspace and grid joins it"
        );
        let interior = CellData { form_id: 0x777, ..Default::default() };
        assert_eq!(forms(index.navmeshes_of_cell(&interior, None)), vec![0x42]);
        let empty = CellData { form_id: 0x1234, ..Default::default() };
        assert!(index.navmeshes_of_cell(&empty, None).is_empty());
    }

    fn info(form_id: u32, previous_info: u32, text: &str) -> InfoRecord {
        InfoRecord {
            form_id,
            previous_info,
            response_text: text.to_string(),
            ..Default::default()
        }
    }

    /// AIP-SCHED-004 — the weekday origin is the base master's: a DLC that resolves none must not erase it, and a
    /// later plugin that resolves another must not replace it.
    #[test]
    fn the_first_established_weekday_origin_survives_a_merge() {
        let with = |origin| EsmIndex { weekday_origin: origin, ..Default::default() };
        let mut merged = with(Some(3));
        merged.merge_from(with(None));
        assert_eq!(merged.weekday_origin, Some(3), "a DLC with no origin does not erase the master's");
        merged.merge_from(with(Some(5)));
        assert_eq!(merged.weekday_origin, Some(3), "the base master decides");
        let mut empty = with(None);
        empty.merge_from(with(Some(2)));
        assert_eq!(empty.weekday_origin, Some(2), "a master that established none takes the first that does");
    }

    /// #5644 — the batched fold composes exactly what folding the INFOs one
    /// at a time did: replacements in place, PNAM followers directly after
    /// their predecessor (newest nearest), `PNAM == 0` head runs in file
    /// order, dangling predecessors appended — over seeded random master
    /// lists and contributions, including repeated and interleaved ids.
    #[test]
    fn batched_info_fold_matches_the_one_at_a_time_fold() {
        let mut seed = 0xD1B5_4A32_D192_ED03u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..4000 {
            let master_len = (next() % 12) as u32;
            let master: Vec<InfoRecord> = (0..master_len)
                .map(|i| info(0x100 + i, 0, "master"))
                .collect();
            // Ids drawn from a pool overlapping the master and each other,
            // so replacements, chained followers and danglers all occur.
            let incoming: Vec<InfoRecord> = (0..(next() % 16))
                .map(|k| {
                    let form_id = 0x100 + (next() % 24) as u32;
                    let previous = match next() % 3 {
                        0 => 0,
                        _ => 0x100 + (next() % 28) as u32,
                    };
                    info(form_id, previous, &format!("override {k}"))
                })
                .collect();

            let mut expected = master.clone();
            let mut last_from_plugin = None;
            for record in incoming.clone() {
                fold_info_into_topic_reference(&mut expected, record, &mut last_from_plugin);
            }
            let mut actual = master;
            fold_infos_into_topic(&mut actual, incoming);

            let key = |infos: &[InfoRecord]| {
                infos
                    .iter()
                    .map(|i| (i.form_id, i.previous_info, i.response_text.clone()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(key(&actual), key(&expected), "round {round}");
        }
    }

    /// #5644 — a 30,000-INFO override folded into a 30,000-INFO master (the
    /// per-INFO fold scanned the list twice per contribution: ~10⁹ compares).
    #[test]
    fn a_large_override_folds_into_a_large_topic() {
        const COUNT: u32 = 30_000;
        let mut master: Vec<InfoRecord> =
            (0..COUNT).map(|i| info(0x10_0000 + i, 0, "master")).collect();
        let incoming: Vec<InfoRecord> = (0..COUNT)
            .map(|i| {
                // Even: re-author a master INFO. Odd: a new INFO following it.
                if i % 2 == 0 {
                    info(0x10_0000 + i, 0, "override")
                } else {
                    info(0x20_0000 + i, 0x10_0000 + i - 1, "new")
                }
            })
            .collect();
        fold_infos_into_topic(&mut master, incoming);
        assert_eq!(master.len() as u32, COUNT + COUNT / 2);
        assert_eq!(master[0].response_text, "override");
        assert_eq!(master[1].form_id, 0x20_0001, "the follower sits right after its PNAM");
        assert_eq!(master[2].response_text, "master");
    }

    #[test]
    fn merge_from_preserves_scene_timelines() {
        let mut plugin = EsmIndex::default();
        plugin.scenes.insert(
            0x000B_ECD4,
            ScenRecord {
                form_id: 0x000B_ECD4,
                editor_id: "MQ101Scene1".into(),
                phases: vec![ScenePhase {
                    name: "Cart ride".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        );

        let mut merged = EsmIndex::default();
        merged.merge_from(plugin);

        assert_eq!(merged.scenes[&0x000B_ECD4].phases[0].name, "Cart ride");
    }

    /// #3403 (ESM-2026-08-27-D7-01) — a failed plugin parse merges
    /// `EsmIndex::default()` (`game: GameKind::default() = Fallout3NV`,
    /// `total() == 0`). Pre-fix, this unconditionally overwrote an
    /// already-correctly-detected `game` from an earlier plugin in the
    /// same load order — a Skyrim load order whose last plugin failed to
    /// parse silently re-labelled the whole merged index as Fallout3NV.
    #[test]
    fn merge_from_skips_game_when_other_is_observably_empty() {
        let failed_parse = EsmIndex::default();
        assert_eq!(
            failed_parse.total(),
            0,
            "fixture precondition: a bare default index must be observably empty"
        );
        assert_eq!(
            failed_parse.game,
            GameKind::Fallout3NV,
            "fixture precondition: GameKind::default() must still be Fallout3NV"
        );

        let mut merged = EsmIndex {
            game: GameKind::Skyrim,
            ..Default::default()
        };

        merged.merge_from(failed_parse);
        assert_eq!(
            merged.game,
            GameKind::Skyrim,
            "an empty (failed-parse) index must not overwrite an \
             already-detected game"
        );
    }

    /// Companion: the guard must only exclude the observably-empty case,
    /// not every non-first plugin — a real DLC/patch plugin's own `game`
    /// still merges normally.
    #[test]
    fn merge_from_still_applies_game_when_other_has_content() {
        let mut merged = EsmIndex {
            game: GameKind::Fallout3NV,
            ..Default::default()
        };

        let mut dlc = EsmIndex {
            game: GameKind::Skyrim,
            ..Default::default()
        };
        dlc.scenes.insert(0x0000_0002, ScenRecord::default());
        assert!(
            dlc.total() > 0,
            "fixture precondition: dlc must be non-empty"
        );

        merged.merge_from(dlc);
        assert_eq!(
            merged.game,
            GameKind::Skyrim,
            "a real plugin's game must still merge normally"
        );
    }

    #[test]
    fn merge_from_preserves_and_overrides_imagespace_modifiers() {
        let mut merged = EsmIndex::default();
        merged.imagespace_modifiers.insert(
            0x10,
            ImadRecord {
                form_id: 0x10,
                duration_seconds: 1.0,
                ..Default::default()
            },
        );
        let mut plugin = EsmIndex::default();
        plugin.imagespace_modifiers.insert(
            0x10,
            ImadRecord {
                form_id: 0x10,
                duration_seconds: 7.0,
                ..Default::default()
            },
        );

        merged.merge_from(plugin);

        assert_eq!(merged.imagespace_modifiers[&0x10].duration_seconds, 7.0);
    }

    #[test]
    fn merge_from_preserves_skyrim_plus_equipment_graph() {
        use crate::esm::records::{ArmaRecord, OtftRecord};

        let mut plugin = EsmIndex::default();
        plugin.outfits.insert(
            0x000D_96D6,
            OtftRecord {
                form_id: 0x000D_96D6,
                editor_id: "DesdemonaOutfit".into(),
                items: vec![0x0011_53D9],
            },
        );
        plugin.armor_addons.insert(
            0x0011_53D8,
            ArmaRecord {
                form_id: 0x0011_53D8,
                female_biped_model: r"actors\character\characterassets\desdemona.nif".into(),
                ..Default::default()
            },
        );

        let mut merged = EsmIndex::default();
        merged.merge_from(plugin);

        assert_eq!(merged.outfits[&0x000D_96D6].items, vec![0x0011_53D9]);
        assert_eq!(
            merged.armor_addons[&0x0011_53D8].female_biped_model,
            r"actors\character\characterassets\desdemona.nif"
        );
    }

    /// #2991 — a two-plugin load order where the base plugin's `CVPA`
    /// classifies a MISC record `Junk`, an OMOD promotes it to `Mod`, and a
    /// later override plugin clears that OMOD's `LNAM` (demoting the item
    /// back out of `Mod`). The item must fall back to its authored `Junk`
    /// classification, not collapse to plain `Misc` — single-plugin loads
    /// cannot reproduce this because the reset/promote pass only runs
    /// across a `merge_from` boundary.
    #[test]
    fn classify_fallout_inventory_kinds_restores_junk_after_omod_override_drops_it() {
        use crate::esm::records::common::CommonItemFields;
        use crate::esm::records::items::{ItemKind, ItemRecord};

        const JUNK_ITEM: u32 = 0x100;
        const OMOD: u32 = 0x200;

        // Base plugin: a CVPA-classified Junk MISC, promoted to Mod by an
        // OMOD referencing it via LNAM.
        let mut base = EsmIndex {
            game: GameKind::Fallout4,
            ..Default::default()
        };
        base.items.insert(
            JUNK_ITEM,
            ItemRecord {
                form_id: JUNK_ITEM,
                common: CommonItemFields::default(),
                kind: ItemKind::Junk,
            },
        );
        base.object_mods.insert(OMOD, crate::esm::records::ObjectModRecord { loose_item: JUNK_ITEM, ..Default::default() });

        let mut merged = EsmIndex::default();
        merged.merge_from(base);
        assert!(
            matches!(
                merged.items[&JUNK_ITEM].kind,
                ItemKind::Mod { was_junk: true }
            ),
            "OMOD promotion must record that the underlying record was Junk"
        );

        // Override plugin: same OMOD form ID, no LNAM (loose item 0) — the
        // override clears the reference without re-shipping the MISC record.
        let mut over_ride = EsmIndex {
            game: GameKind::Fallout4,
            ..Default::default()
        };
        over_ride.object_mods.insert(OMOD, crate::esm::records::ObjectModRecord::default());

        merged.merge_from(over_ride);

        assert!(
            matches!(merged.items[&JUNK_ITEM].kind, ItemKind::Junk),
            "losing the OMOD reference must restore the authored Junk \
             classification, not collapse it to Misc: got {:?}",
            merged.items[&JUNK_ITEM].kind
        );
    }

    /// #2907 — categories introduced after the original hand-written merge
    /// list must survive even a one-plugin load-order fold.
    #[test]
    fn merge_from_covers_every_category_table_entry() {
        let mut plugin = EsmIndex::default();
        plugin.idle_animations.insert(
            0x0001_2345,
            IdleRecord {
                form_id: 0x0001_2345,
                editor_id: "IdleSmoke".into(),
                ..Default::default()
            },
        );

        let mut merged = EsmIndex::default();
        merged.merge_from(plugin);

        assert_eq!(merged.idle_animations[&0x0001_2345].editor_id, "IdleSmoke");
    }

    #[test]
    fn base_record_script_returns_none_for_unknown_id() {
        let idx = EsmIndex::default();
        assert!(idx.base_record_script(0x0000_1234).is_none());
    }

    #[test]
    fn base_record_script_finds_activator_script() {
        let mut idx = EsmIndex::default();
        idx.activators.insert(
            0xAAAA_0001,
            ActiRecord {
                form_id: 0xAAAA_0001,
                script_form_id: 0xBBBB_0001,
                ..Default::default()
            },
        );
        assert_eq!(idx.base_record_script(0xAAAA_0001), Some(0xBBBB_0001));
    }

    /// #1273 — NPC_ and CREA SCRI script-attachment lookups.
    /// Inserts via the typed map (which is what `parse_esm` does) and
    /// asserts `base_record_script` walks both bins. Uses `parse_npc`
    /// to construct the fixtures so the test doubles as integration
    /// coverage for the new SCRI arm.
    #[test]
    fn base_record_script_finds_npc_and_creature_scripts() {
        use crate::esm::records::{parse_npc, GameKind};
        let sub = |t: &[u8; 4], data: &[u8]| crate::esm::reader::SubRecord {
            sub_type: *t,
            data: data.to_vec(),
        };

        let mut idx = EsmIndex::default();
        // Insert a script-bearing NPC and a script-bearing creature.
        let npc = parse_npc(
            0x000A_0001,
            &[
                sub(b"EDID", b"ScriptedNpc\0"),
                sub(b"SCRI", &0xBBBB_0001u32.to_le_bytes()),
            ],
            GameKind::Fallout3NV,
            &None,
        );
        idx.npcs.insert(0x000A_0001, npc);

        let crea = parse_npc(
            0x000B_0002,
            &[
                sub(b"EDID", b"ScriptedCreature\0"),
                sub(b"SCRI", &0xBBBB_0002u32.to_le_bytes()),
            ],
            GameKind::Fallout3NV,
            &None,
        );
        idx.creatures.insert(0x000B_0002, crea);

        assert_eq!(idx.base_record_script(0x000A_0001), Some(0xBBBB_0001));
        assert_eq!(idx.base_record_script(0x000B_0002), Some(0xBBBB_0002));

        // NPC without SCRI must resolve to None (the zero-sentinel
        // gate applies to NPCs / creatures too).
        let unscripted = parse_npc(
            0x000A_0009,
            &[sub(b"EDID", b"UnscriptedNpc\0")],
            GameKind::Fallout3NV,
            &None,
        );
        idx.npcs.insert(0x000A_0009, unscripted);
        assert!(idx.base_record_script(0x000A_0009).is_none());
    }

    /// #1773 / FNV-D4-NEW-01 — the `trees` typed map must be counted by
    /// `categories()` (→ `total()` / `category_breakdown()`). It was the lone
    /// populated typed map missing from the table, so a TREE category-wipe
    /// passed the parse-rate CI floor silently (the #817 failure mode).
    #[test]
    fn trees_are_counted_in_total_and_breakdown() {
        use crate::esm::records::parse_tree;
        let mut idx = EsmIndex::default();
        let before = idx.total();
        idx.trees
            .insert(0x000C_0001, parse_tree(0x000C_0001, &[], &None));
        assert_eq!(
            idx.total(),
            before + 1,
            "an inserted TREE must increment total()",
        );
        assert!(
            idx.category_breakdown().contains("trees"),
            "category_breakdown() must list the trees category",
        );
    }

    /// #2990 / ESM-2026-08-16-D4-01 — the OMOD map was merged by hand and
    /// left out of `categories()`, so `total()` and the end-of-parse census
    /// under-reported by one entry per OMOD record (2,409 on Fallout4.esm).
    /// Same shape as #1773's `trees` above.
    #[test]
    fn object_mods_are_counted_in_total_and_breakdown() {
        let mut idx = EsmIndex::default();
        let before = idx.total();
        idx.object_mods.insert(0x0010_0001, crate::esm::records::ObjectModRecord { loose_item: 0x0010_0002, ..Default::default() });
        assert_eq!(
            idx.total(),
            before + 1,
            "an inserted OMOD must increment total()",
        );
        assert!(
            idx.category_breakdown().contains("OMOD"),
            "category_breakdown() must list the OMOD category",
        );

        // And it must fold across a load order through the same table, not a
        // hand-written line that can drift from it (#2907's failure mode).
        let mut base = EsmIndex::default();
        base.merge_from(idx);
        assert_eq!(base.object_mods.len(), 1);
        assert_eq!(base.total(), 1);
    }

    /// #2990 PARITY-GUARD — every countable `EsmIndex` map is either a
    /// `categories()` row or an explicitly reasoned exclusion.
    ///
    /// The defect this pins is not the omission itself but the *ambiguity*: a
    /// map absent from the table reads identically whether it was a decision
    /// or an oversight, which is how #2907 (41 maps missing from `merge_from`)
    /// and #1773 (`trees`) both survived. Adding a `HashMap` field to
    /// `EsmIndex` now forces the author to either count it or say here why it
    /// is not a record category.
    ///
    /// Source-text, because the struct's fields and the table's rows are only
    /// relatable through the `map_category!` invocation that names both.
    #[test]
    fn every_index_map_is_a_category_or_a_recorded_exclusion() {
        /// Maps that are deliberately NOT record counts, each with the reason
        /// a reader would otherwise have to reconstruct.
        const EXCLUSIONS: &[(&str, &str)] = &[
            (
                "partial_records",
                "#7275 — a plugin's partial-form records, read by the load-order fold from the plugin it folds in (a \
                 partial LCTN overlays the record it overrides; the provenance marks the override) and never carried \
                 into the merged index; no records",
            ),
            (
                "weekday_origin",
                "AIP-SCHED-004 — one scalar (`Option<u8>`), the weekday the game clock starts on, resolved from \
                 the master's HEDR and authored start date; first-established wins in `merge_from`; no records",
            ),
            (
                "plugin_files",
                "#6227 — the load order's file names, set by the load-order driver after the fold; no records",
            ),
            (
                "record_types",
                "generic metadata duplicates typed record maps and must not inflate record totals",
            ),
            (
                "opaque_subrecords",
                "LMC-REC-010 — a plugin's undecoded sub-records, handed to the load-order fold's OpaqueStore per plugin \
                 and never merged; they duplicate records the typed maps already count",
            ),
            // #5426 — a derived cache, not an independent record map: the
            // generic greeting's FormID, recomputed from `dialogues` at the
            // end of every merge_from. Counting it beside `dialogues` would
            // double-report one record.
            (
                "generic_greeting_form",
                "derived cache of `dialogues` (the greeting topic's FormID, resolved at merge end)",
            ),
            // M43 — one `DOBJ` default-object entry (`CMPX`), a scalar the record walk reads out of the
            // `default_objects` record's `DNAM` pairs; not an independent record map.
            (
                "complex_scene_object",
                "scalar read from the DOBJ `CMPX` entry; the DOBJ record itself is counted in `default_objects`",
            ),
            // The music slots of the same `DOBJ`, another scalar read out of one record.
            (
                "default_music",
                "scalar read from positional or named DOBJ music slots; the DOBJ record itself is counted in `default_objects`",
            ),
            // The Meltdown explosion slot of the same `DOBJ`, another scalar read out of one record (#8141).
            (
                "default_meltdown_explosion",
                "scalar read from DOBJ data slot 24; the DOBJ record itself is counted in `default_objects`",
            ),
            (
                "oblivion_actor_value_slot",
                "scalar installation metadata set after plugin merging; the records are counted in actor_values",
            ),
            // #6350 — a resolution side-table, not an independent record
            // map: lower-cased EditorID → winning FormID, maintained by
            // `insert_game_setting` and the `game_settings` category row's
            // bespoke merge/prune closures. Counting it beside
            // `game_settings` would double-report one record per GMST.
            (
                "game_settings_by_edid",
                "derived side-table of `game_settings` (EditorID → winning FormID, load-order rule #6350)",
            ),
        ];

        // #4084 (ESM-2026-09-09-D7-09) — collections merged by hand in
        // `merge_from` (`EsmIndex::merge_from`, below) rather than through
        // `categories()`'s generic per-record-type row. Both of these are
        // NOT `HashMap`s, so before this fix the field scan below (which
        // only matched `: HashMap<`) never saw them at all: they passed
        // this guard by being invisible to it, not by being accounted for.
        // Naming how `merge_from` handles each one (by function, not by line
        // number, which drifted, #7106) is what makes that a checked claim
        // instead of a comment nobody re-verifies.
        const MANUALLY_MERGED: &[(&str, &str)] = &[
            (
                "deleted_record_metadata",
                "merge_from — union of tombstoned FormIDs, pruning any record they \
                 name out of every already-merged category table",
            ),
            (
                "skipped_unconsumed_groups",
                "merge_from — plain concatenation of unconsumed GRUP type tags \
                 across plugins",
            ),
        ];

        const INDEX_RS: &str = include_str!("index.rs");
        let struct_start = INDEX_RS
            .find("pub struct EsmIndex {")
            .expect("index.rs lost its EsmIndex declaration");
        let struct_end = struct_start
            + INDEX_RS[struct_start..]
                .find("\n}\n")
                .expect("EsmIndex declaration is unterminated");
        let declaration = &INDEX_RS[struct_start..struct_end];

        // Any field whose type carries a generic parameter — `HashMap<…>`,
        // `HashSet<…>`, `BTreeMap<…>`, `Vec<…>`, or a newtype wrapping one —
        // not just `HashMap` specifically. #4084's own evidence is that
        // `EsmIndex` already has two non-`HashMap` collections
        // (`deleted_record_metadata: HashSet<u32>`,
        // `skipped_unconsumed_groups: Vec<[u8; 4]>`) that a `HashMap`-only
        // scan is structurally blind to; a plain scalar field (`game:
        // GameKind`, `cells: EsmCellIndex`) has no `<` and is correctly not
        // a "collection that could silently lose entries" in the first
        // place.
        let fields: Vec<&str> = declaration
            .lines()
            .map(str::trim)
            .filter_map(|line| line.strip_prefix("pub "))
            .filter_map(|rest| rest.split_once(": "))
            .filter(|(_, ty)| ty.contains('<'))
            .map(|(field, _)| field)
            .collect();
        assert!(
            fields.len() > 80,
            "the field scan found only {} maps — the extraction broke, and a \
             guard that matches nothing passes for the wrong reason",
            fields.len()
        );

        // The fields `categories()` actually counts, read off its own
        // `map_category!` rows — the only place a struct field and a table row
        // are named together. `cell_category!` rows are skipped: they count
        // through `cells`, which is not a `HashMap` field of `EsmIndex`.
        let table_start = INDEX_RS
            .find("pub fn categories() -> &'static [CategoryEntry] {")
            .expect("index.rs lost categories()");
        let table_end = table_start
            + INDEX_RS[table_start..]
                .find("\n    }\n")
                .expect("categories() is unterminated");
        // Both map-backed macros count, not just `map_category!` — #3543
        // added `map_category_keyed_by_value!` for the one table keyed by
        // something other than the record's own FormID. Missing it here
        // made this guard report `magic_effects_by_code` as uncounted.
        // #5375 — a row can also be hand-written (a category needing
        // bespoke merge semantics, like `dialogues`' INFO folding); those
        // name the field in a concrete count closure instead, so both row
        // shapes are recognized.
        let counted: Vec<&str> = INDEX_RS[table_start..table_end]
            .lines()
            .map(str::trim)
            .filter_map(|line| {
                if let Some(rest) = line
                    .strip_prefix("map_category!(")
                    .or_else(|| line.strip_prefix("map_category_keyed_by_value!("))
                {
                    return rest.split_once(", ").map(|(_, field)| {
                        field.trim_end_matches("),").trim()
                    });
                }
                line.strip_prefix("|index: &EsmIndex| index.")
                    .and_then(|rest| rest.strip_suffix(".len(),"))
                    .map(str::trim)
            })
            .collect();
        assert!(
            counted.len() >= 90,
            "the table scan found only {} rows — the extraction broke",
            counted.len()
        );

        for field in fields {
            if let Some((_, reason)) = EXCLUSIONS.iter().find(|(name, _)| *name == field) {
                assert!(
                    !reason.is_empty(),
                    "`{field}` is excluded from categories() with an empty reason"
                );
                assert!(
                    !counted.contains(&field),
                    "`{field}` is listed as a categories() exclusion but the \
                     table counts it anyway — one of the two is stale"
                );
                continue;
            }
            if let Some((_, reason)) = MANUALLY_MERGED.iter().find(|(name, _)| *name == field) {
                assert!(
                    !reason.is_empty(),
                    "`{field}` is listed as manually merged with an empty reason"
                );
                assert!(
                    !counted.contains(&field),
                    "`{field}` is listed as manually merged but the categories() \
                     table also counts it — one of the two is stale"
                );
                assert!(
                    INDEX_RS.contains(&format!("self.{field}")),
                    "`{field}` is listed as manually merged, but `merge_from` no \
                     longer references `self.{field}` anywhere — the hand-written \
                     merge this field depends on may have been removed (#4084)"
                );
                continue;
            }
            assert!(
                counted.contains(&field),
                "`EsmIndex::{field}` is a map but has no `categories()` row, no \
                 recorded exclusion, and no MANUALLY_MERGED entry — `total()` and \
                 the end-of-parse census under-report by its size, and the next \
                 reader cannot tell that from a deliberate choice (#2990, \
                 following #1773 / #2907, widened by #4084 to non-HashMap \
                 collections)"
            );
        }
    }

    #[test]
    fn record_metadata_merge_honors_delete_then_readd() {
        let mut merged = EsmIndex::default();
        merged.record_types.insert(0x1234, *b"WEAP");

        let mut deletion = EsmIndex::default();
        deletion.deleted_record_metadata.insert(0x1234);
        merged.merge_from(deletion);
        assert!(!merged.record_types.contains_key(&0x1234));
        assert!(merged.deleted_record_metadata.contains(&0x1234));

        let mut readd = EsmIndex::default();
        readd.record_types.insert(0x1234, *b"ARMO");
        merged.merge_from(readd);
        assert_eq!(merged.record_types.get(&0x1234), Some(b"ARMO"));
        assert!(!merged.deleted_record_metadata.contains(&0x1234));
    }

    /// #3543 (SK-D4-01) — a DLC that marks a BASE record Deleted (header
    /// flag 0x20) must remove the master's live record from the merged
    /// index, not replace it with the DLC's tombstoned copy.
    ///
    /// Before this fix `RECORD_FLAG_DELETED` reached exactly one site — the
    /// REFR/ACHR/ACRE placement walk (#1660). The generic header reader DID
    /// record base-record tombstones into `deleted_record_metadata`, but
    /// only `record_types` consumed them, so the payload survived under
    /// plain last-write-wins. FormIDs here are two of the nine measured on
    /// the shipped Skyrim SE DLC set: `Dawnguard.esm`'s deleted
    /// `NPC_ 0007932F` (still spawnable, still resolvable by the equip
    /// chain) and `Dragonborn.esm`'s deleted `SPEL 0010E38C`. Both carry
    /// non-empty payloads (220 and 307 bytes), so neither is a zeroed stub
    /// the merge would harmlessly absorb.
    #[test]
    fn a_dlc_deleted_base_record_is_dropped_from_the_merged_index() {
        const DELETED_NPC: u32 = 0x0007_932F; // Dawnguard.esm
        const DELETED_SPELL: u32 = 0x0010_E38C; // Dragonborn.esm
        const SURVIVOR: u32 = 0x0007_9330; // an untouched neighbour

        // Skyrim.esm — both records live.
        let mut master = EsmIndex::default();
        master.npcs.insert(DELETED_NPC, NpcRecord::default());
        master.npcs.insert(SURVIVOR, NpcRecord::default());
        master.spells.insert(DELETED_SPELL, SpelRecord::default());
        master.record_types.insert(DELETED_NPC, *b"NPC_");
        master.record_types.insert(DELETED_SPELL, *b"SPEL");

        // The DLC overrides both and tombstones them. `prune_deleted_records`
        // runs at the end of the DLC's own parse, so by the time it reaches
        // `merge_from` its maps no longer carry the tombstoned payload —
        // this fixture reproduces that post-parse state.
        let mut dlc = EsmIndex::default();
        dlc.npcs.insert(DELETED_NPC, NpcRecord::default());
        dlc.spells.insert(DELETED_SPELL, SpelRecord::default());
        dlc.deleted_record_metadata.insert(DELETED_NPC);
        dlc.deleted_record_metadata.insert(DELETED_SPELL);
        dlc.prune_deleted_records();
        assert!(
            !dlc.npcs.contains_key(&DELETED_NPC) && !dlc.spells.contains_key(&DELETED_SPELL),
            "a plugin's own parse must not leave its tombstoned records indexed"
        );

        master.merge_from(dlc);

        assert!(
            !master.npcs.contains_key(&DELETED_NPC),
            "Dawnguard's deleted NPC_ 0007932F must leave the merged index — keeping it \
             leaves a spawnable, equip-resolvable actor the DLC removed (#3543)"
        );
        assert!(
            !master.spells.contains_key(&DELETED_SPELL),
            "Dragonborn's deleted SPEL 0010E38C must leave the merged index"
        );
        assert!(
            master.npcs.contains_key(&SURVIVOR),
            "the tombstone must remove only its own FormID"
        );
        assert!(!master.record_types.contains_key(&DELETED_NPC));
    }

    /// LMC-REC-004 — the categories the cell index holds prune too. Their prune was a no-op, so a deleted base record
    /// with a model survived in `cells.statics` (Skyrim SE: Update.esm's `SwordFernCluster03snow` 0006CD7C, Dawnguard's
    /// `DA13VineCeiling01NoCol` 000BD6A5), a deleted PKIN in `cells.packins` and a deleted CELL in the cell maps
    /// (Fallout 4: DLCCoast.esm's interior 001DFB07, whose 29 references it deletes too, and its PKIN 001DFB9F).
    #[test]
    fn a_deleted_static_pack_in_or_cell_leaves_the_cell_index() {
        use crate::esm::cell::{CellData, StaticObject};
        const STAT: u32 = 0x0006_CD7C;
        const KEPT_STAT: u32 = 0x0006_CD7D;
        const PATH_FORM: u32 = 0x001D_FB9F;
        const INTERIOR: u32 = 0x001D_FB07;
        const EXTERIOR: u32 = 0x0000_3C01;
        const PERSISTENT: u32 = 0x0000_3C02;
        let stat = |form_id| StaticObject {
            form_id,
            editor_id: String::new(),
            model_path: "clutter\\fern.nif".into(),
            record_type: crate::record::RecordType::STAT,
            light_data: None,
            addon_data: None,
            has_script: false,
            script_instance: None,
            script_form_id: 0,
            visible_when_distant: false,
            destruction: None,
            door: None,
            alternate_textures: Vec::new(),
        };
        let cell = |form_id, is_interior| CellData { form_id, is_interior, ..Default::default() };

        let mut master = EsmIndex::default();
        master.cells.statics.insert(STAT, stat(STAT));
        master.cells.statics.insert(KEPT_STAT, stat(KEPT_STAT));
        master.cells.material_path_forms.insert(PATH_FORM, "materials\\a.bgsm".into());
        master.cells.cells.insert("cell_001dfb07".into(), cell(INTERIOR, true));
        master.cells.exterior_cells.entry("tamriel".into()).or_default().insert((1, 2), cell(EXTERIOR, false));
        master.cells.worldspace_persistent_cells.insert("tamriel".into(), cell(PERSISTENT, false));

        let mut dlc = EsmIndex::default();
        dlc.deleted_record_metadata.extend([STAT, PATH_FORM, INTERIOR, EXTERIOR, PERSISTENT]);
        master.merge_from(dlc);

        assert!(!master.cells.statics.contains_key(&STAT), "a deleted static leaves `cells.statics`");
        assert!(master.cells.statics.contains_key(&KEPT_STAT), "and only it");
        assert!(!master.cells.material_path_forms.contains_key(&PATH_FORM), "every form-keyed cell-index map prunes");
        assert!(master.cells.cells.is_empty(), "a deleted interior cell leaves the index");
        assert!(master.cells.exterior_cells["tamriel"].is_empty(), "so does a deleted exterior cell");
        assert!(master.cells.worldspace_persistent_cells.is_empty(), "and a deleted persistent cell");
    }

    /// The other direction, mirroring `record_metadata_merge_honors_delete_
    /// then_readd`: a later plugin that RE-ADDS a previously tombstoned
    /// record must resurrect it in the record maps too, not just in
    /// `record_types`.
    #[test]
    fn a_later_plugin_can_readd_a_record_an_earlier_one_deleted() {
        const FID: u32 = 0x0007_932F;

        let mut merged = EsmIndex::default();
        merged.npcs.insert(FID, NpcRecord::default());

        let mut deletion = EsmIndex::default();
        deletion.deleted_record_metadata.insert(FID);
        merged.merge_from(deletion);
        assert!(!merged.npcs.contains_key(&FID));

        let mut readd = EsmIndex::default();
        readd.npcs.insert(FID, NpcRecord::default());
        readd.record_types.insert(FID, *b"NPC_");
        merged.merge_from(readd);
        assert!(
            merged.npcs.contains_key(&FID),
            "a re-added record must come back — the tombstone is not permanent"
        );
        assert!(!merged.deleted_record_metadata.contains(&FID));
    }

    #[test]
    fn base_record_script_treats_zero_script_form_id_as_no_script() {
        // ACTI with script_form_id == 0 (the "no script attached"
        // sentinel) must resolve to None, NOT Some(0). Without this
        // gate the caller would chain into `index.scripts.get(&0)`
        // which would always miss and the caller couldn't distinguish
        // "this base record has no script" from "this base record has
        // a dangling script reference."
        let mut idx = EsmIndex::default();
        idx.activators.insert(
            0xAAAA_0002,
            ActiRecord {
                form_id: 0xAAAA_0002,
                script_form_id: 0,
                ..Default::default()
            },
        );
        assert!(idx.base_record_script(0xAAAA_0002).is_none());
    }

    /// M47.2 — the Skyrim+ sibling: a base record carrying a `VMAD`
    /// resolves through `base_record_script_instance` to its decoded
    /// attached-script name(s), which the attach path decompiles to ECS
    /// behavior. Build the ACTI through `parse_acti` so the test doubles
    /// as coverage for the new VMAD arm.
    #[test]
    fn base_record_script_instance_resolves_vmad_script_name() {
        use crate::esm::records::parse_acti;
        let sub = |t: &[u8; 4], data: &[u8]| crate::esm::reader::SubRecord {
            sub_type: *t,
            data: data.to_vec(),
        };

        // Minimal Skyrim-shape VMAD: version 5, objectFormat 2, one
        // script "MyActivatorScript", zero properties.
        let name = b"MyActivatorScript";
        let mut vmad = Vec::new();
        vmad.extend_from_slice(&5i16.to_le_bytes()); // version
        vmad.extend_from_slice(&2i16.to_le_bytes()); // objectFormat
        vmad.extend_from_slice(&1u16.to_le_bytes()); // scriptCount
        vmad.extend_from_slice(&(name.len() as u16).to_le_bytes());
        vmad.extend_from_slice(name);
        vmad.push(0); // script status
        vmad.extend_from_slice(&0u16.to_le_bytes()); // propCount = 0

        let acti = parse_acti(
            0xAAAA_0003,
            &[sub(b"EDID", b"VmadActi\0"), sub(b"VMAD", &vmad)],
            &None,
        );

        let mut idx = EsmIndex::default();
        idx.activators.insert(0xAAAA_0003, acti);

        let si = idx
            .base_record_script_instance(0xAAAA_0003)
            .expect("ACTI VMAD decoded into script_instance");
        assert_eq!(si.scripts.len(), 1);
        assert_eq!(si.scripts[0].name, "MyActivatorScript");

        // A record with no VMAD resolves to None (not an empty struct).
        let plain = parse_acti(0xAAAA_0004, &[sub(b"EDID", b"PlainActi\0")], &None);
        idx.activators.insert(0xAAAA_0004, plain);
        assert!(idx.base_record_script_instance(0xAAAA_0004).is_none());
        // And an unknown id is None.
        assert!(idx.base_record_script_instance(0x0000_9999).is_none());
    }

    /// Build a minimal Skyrim-shape VMAD payload naming a single script
    /// with zero properties (the shared fixture for the retention tests).
    fn synthetic_vmad(script_name: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&5i16.to_le_bytes()); // version
        v.extend_from_slice(&2i16.to_le_bytes()); // objectFormat
        v.extend_from_slice(&1u16.to_le_bytes()); // scriptCount
        v.extend_from_slice(&(script_name.len() as u16).to_le_bytes());
        v.extend_from_slice(script_name);
        v.push(0); // script status
        v.extend_from_slice(&0u16.to_le_bytes()); // propCount = 0
        v
    }

    /// The Container and NPC paths of `base_record_script_instance`: both
    /// retain the VMAD their shared `CommonNamedFields` decodes, so a
    /// scripted chest / NPC resolves its attached-script name through the
    /// accessor. (ACTI is covered above; this pins the other two families
    /// `base_record_script_instance` walks.)
    #[test]
    fn base_record_script_instance_resolves_container_and_npc_vmad() {
        use crate::esm::records::{parse_cont, parse_npc, GameKind};
        let sub = |t: &[u8; 4], data: &[u8]| crate::esm::reader::SubRecord {
            sub_type: *t,
            data: data.to_vec(),
        };

        let mut idx = EsmIndex::default();

        // Scripted container (CONT).
        let cont = parse_cont(
            0xC0_0001,
            &[
                sub(b"EDID", b"ScriptedChest\0"),
                sub(b"VMAD", &synthetic_vmad(b"TreasureChestScript")),
            ],
            &None,
        );
        idx.containers.insert(0xC0_0001, cont);
        let si = idx
            .base_record_script_instance(0xC0_0001)
            .expect("CONT VMAD retained");
        assert_eq!(si.scripts[0].name, "TreasureChestScript");

        // Scripted NPC (NPC_).
        let npc = parse_npc(
            0x0A_0001,
            &[
                sub(b"EDID", b"ScriptedNpc\0"),
                sub(b"VMAD", &synthetic_vmad(b"QuestGiverScript")),
            ],
            GameKind::Skyrim,
            &None,
        );
        idx.npcs.insert(0x0A_0001, npc);
        let si = idx
            .base_record_script_instance(0x0A_0001)
            .expect("NPC_ VMAD retained");
        assert_eq!(si.scripts[0].name, "QuestGiverScript");

        // A container with no VMAD still resolves to None on this path.
        let plain = parse_cont(0xC0_0002, &[sub(b"EDID", b"PlainChest\0")], &None);
        idx.containers.insert(0xC0_0002, plain);
        assert!(idx.base_record_script_instance(0xC0_0002).is_none());
    }

    /// #2189 — `base_record_script_instance` must resolve a VMAD-attached
    /// script off an `items` entry, not just activators/containers/actors.
    ///
    /// This is the accessor the M47.2 attach path calls
    /// (`cell_loader::references::attach`), so a miss here is the whole
    /// mechanism by which a scripted weapon/potion/book silently loses its
    /// script. Before the fix this arm could not exist: `ItemRecord.common`
    /// had no decoded `script_instance` to return.
    #[test]
    fn base_record_script_instance_resolves_an_item_records_vmad() {
        use crate::esm::records::items::{ItemKind, ItemRecord};
        use crate::esm::records::script_instance::{ScriptInstance, ScriptInstanceData};

        const SWORD: u32 = 0x0001_3989;

        let mut idx = EsmIndex::default();
        idx.items.insert(
            SWORD,
            ItemRecord {
                form_id: SWORD,
                common: crate::esm::records::common::CommonItemFields {
                    editor_id: "ScriptedSword".to_string(),
                    has_script: true,
                    script_instance: Some(ScriptInstanceData {
                        version: 5,
                        object_format: 2,
                        scripts: vec![ScriptInstance {
                            name: "WeaponEnchantScript".to_string(),
                            status: 0,
                            properties: Vec::new(),
                        }],
                    }),
                    ..Default::default()
                },
                kind: ItemKind::Misc,
            },
        );

        let inst = idx
            .base_record_script_instance(SWORD)
            .expect("an item record's VMAD must be reachable from the attach path (#2189)");
        assert_eq!(inst.scripts.len(), 1);
        assert_eq!(inst.scripts[0].name, "WeaponEnchantScript");
    }

    /// An item with no VMAD still declines — the new arm must not
    /// manufacture an attachment.
    #[test]
    fn base_record_script_instance_declines_an_item_without_vmad() {
        use crate::esm::records::items::{ItemKind, ItemRecord};

        const PLAIN: u32 = 0x0001_398A;

        let mut idx = EsmIndex::default();
        idx.items.insert(
            PLAIN,
            ItemRecord {
                form_id: PLAIN,
                common: Default::default(),
                kind: ItemKind::Misc,
            },
        );
        assert!(idx.base_record_script_instance(PLAIN).is_none());
    }

    /// Regression for #2663 (SCR-D7-NEW11-02) — the MODL-only
    /// world-placement family (STAT/MSTT/FURN/DOOR/LIGH/FLOR/IDLM/BNDS/
    /// ADDN/TACT), reached via `cells.statics` since none of those types
    /// gets its own typed map. Mirrors
    /// `base_record_script_instance_resolves_an_item_records_vmad`.
    #[test]
    fn base_record_script_instance_resolves_a_statics_familys_vmad() {
        use crate::esm::cell::StaticObject;
        use crate::esm::records::script_instance::{ScriptInstance, ScriptInstanceData};

        const FURNITURE: u32 = 0x0002_4001;

        let mut idx = EsmIndex::default();
        idx.cells.statics.insert(
            FURNITURE,
            StaticObject {
                form_id: FURNITURE,
                editor_id: "GenPullChainAnim01NoPlayer".to_string(),
                model_path: "furniture\\leverpull01.nif".to_string(),
                record_type: crate::record::RecordType::FURN,
                light_data: None,
                addon_data: None,
                has_script: true,
                script_instance: Some(ScriptInstanceData {
                    version: 5,
                    object_format: 2,
                    scripts: vec![ScriptInstance {
                        name: "LeverPullScript".to_string(),
                        status: 0,
                        properties: Vec::new(),
                    }],
                }),
                // #3941 — VMAD (Skyrim+) and SCRI (pre-Skyrim) are exclusive;
                // this fixture exercises the VMAD lane.
                script_form_id: 0,
                visible_when_distant: false,
                destruction: None,
                door: None,
                alternate_textures: Vec::new(),
            },
        );

        let inst = idx
            .base_record_script_instance(FURNITURE)
            .expect("a world-placement base record's VMAD must be reachable (#2663)");
        assert_eq!(inst.scripts.len(), 1);
        assert_eq!(inst.scripts[0].name, "LeverPullScript");
    }

    /// A `cells.statics` entry with no VMAD still declines.
    #[test]
    fn base_record_script_instance_declines_a_static_without_vmad() {
        use crate::esm::cell::StaticObject;

        const PLAIN: u32 = 0x0002_4002;

        let mut idx = EsmIndex::default();
        idx.cells.statics.insert(
            PLAIN,
            StaticObject {
                form_id: PLAIN,
                editor_id: "PlainStatic".to_string(),
                model_path: "clutter\\plain01.nif".to_string(),
                record_type: crate::record::RecordType::STAT,
                light_data: None,
                addon_data: None,
                has_script: false,
                script_instance: None,
                script_form_id: 0,
                visible_when_distant: false,
                destruction: None,
                door: None,
                alternate_textures: Vec::new(),
            },
        );
        assert!(idx.base_record_script_instance(PLAIN).is_none());
    }

    /// #3941 — a `cells.statics` entry carrying the legacy `SCRI` form id
    /// must reach `base_record_script`, the sibling of the VMAD case above.
    ///
    /// Before this arm existed, DOOR / FURN / LIGH / TACT / FLOR base
    /// records — the whole MODL-only world-placement family on Oblivion,
    /// FO3 and FNV — landed in `cells.statics`, which carried no
    /// `script_form_id` at all. `base_record_script` returned `None` for
    /// every one of them, so `attach_scpt_script`'s two real consumers
    /// (`record_compatibility_report` and `attach_legacy_obscript_program`)
    /// were silently skipped with no log at any level. Raw sub-record
    /// census of the installed masters: 174 unreachable on FalloutNV.esm,
    /// 202 on Fallout3.esm, 184 on Oblivion.esm.
    #[test]
    fn base_record_script_finds_a_statics_family_scri_script() {
        use crate::esm::cell::StaticObject;

        const DOOR: u32 = 0x0002_4010;
        const SCPT: u32 = 0x0002_4011;

        let mut idx = EsmIndex::default();
        idx.cells.statics.insert(
            DOOR,
            StaticObject {
                form_id: DOOR,
                editor_id: "NVDoorScripted01".to_string(),
                model_path: "architecture\\door01.nif".to_string(),
                record_type: crate::record::RecordType::DOOR,
                light_data: None,
                addon_data: None,
                has_script: true,
                script_instance: None,
                script_form_id: SCPT,
                visible_when_distant: false,
                destruction: None,
                door: None,
                alternate_textures: Vec::new(),
            },
        );

        assert_eq!(
            idx.base_record_script(DOOR),
            Some(SCPT),
            "a scripted DOOR/FURN/LIGH/TACT/FLOR base record must reach the \
             legacy ObScript lane (#3941)"
        );
    }

    /// #3941 companion — the `0` sentinel still means "no script" on the
    /// statics arm, exactly as it does on every arm above it. Without this
    /// the new arm would hand `attach_scpt_script` a form id of 0 and turn
    /// an unscripted static into a failed SCPT lookup.
    #[test]
    fn base_record_script_declines_a_static_with_zero_scri() {
        use crate::esm::cell::StaticObject;

        const PLAIN_DOOR: u32 = 0x0002_4012;

        let mut idx = EsmIndex::default();
        idx.cells.statics.insert(
            PLAIN_DOOR,
            StaticObject {
                form_id: PLAIN_DOOR,
                editor_id: "NVDoorPlain01".to_string(),
                model_path: "architecture\\door02.nif".to_string(),
                record_type: crate::record::RecordType::DOOR,
                light_data: None,
                addon_data: None,
                has_script: false,
                script_instance: None,
                script_form_id: 0,
                visible_when_distant: false,
                destruction: None,
                door: None,
                alternate_textures: Vec::new(),
            },
        );

        assert!(
            idx.base_record_script(PLAIN_DOOR).is_none(),
            "script_form_id == 0 is the no-script sentinel, not a SCPT key (#3941)"
        );
    }

    /// Regression for #2663 (SCR-D7-NEW11-02) — TERM is parsed through
    /// `CommonNamedFields` (full VMAD decode) but `parse_term` used to
    /// discard `script_instance`, and this arm didn't exist. FO4 ships
    /// 207 VMAD-bearing TERM records; the "TERM is FO3/FNV-only" premise
    /// that justified skipping this was factually wrong.
    #[test]
    fn base_record_script_instance_resolves_a_terminals_vmad() {
        use crate::esm::records::script_instance::{ScriptInstance, ScriptInstanceData};
        use crate::esm::records::TermRecord;

        const TERMINAL: u32 = 0x0002_5001;

        let mut idx = EsmIndex::default();
        idx.terminals.insert(
            TERMINAL,
            TermRecord {
                form_id: TERMINAL,
                editor_id: "VRWorkshopShared_VRTerminalMusicSubMenu".to_string(),
                script_instance: Some(ScriptInstanceData {
                    version: 5,
                    object_format: 2,
                    scripts: vec![ScriptInstance {
                        name: "TerminalMenuScript".to_string(),
                        status: 0,
                        properties: Vec::new(),
                    }],
                }),
                ..Default::default()
            },
        );

        let inst = idx
            .base_record_script_instance(TERMINAL)
            .expect("an FO4 TERM record's VMAD must be reachable (#2663)");
        assert_eq!(inst.scripts.len(), 1);
        assert_eq!(inst.scripts[0].name, "TerminalMenuScript");
    }

    /// A terminal with no VMAD (the FO3/FNV common case) still declines.
    #[test]
    fn base_record_script_instance_declines_a_terminal_without_vmad() {
        use crate::esm::records::TermRecord;

        const TERMINAL: u32 = 0x0002_5002;

        let mut idx = EsmIndex::default();
        idx.terminals.insert(
            TERMINAL,
            TermRecord {
                form_id: TERMINAL,
                editor_id: "MainframeTerminal".to_string(),
                ..Default::default()
            },
        );
        assert!(idx.base_record_script_instance(TERMINAL).is_none());
    }

    #[test]
    fn game_setting_float_resolves_editor_id_and_numeric_variants() {
        let mut idx = EsmIndex::default();
        idx.game_settings.insert(
            0x100,
            GameSetting {
                form_id: 0x100,
                editor_id: "fXPLevelUpBase".to_string(),
                value: SettingValue::Float(80.0),
            },
        );
        idx.game_settings.insert(
            0x101,
            GameSetting {
                form_id: 0x101,
                editor_id: "iXPBase".to_string(),
                value: SettingValue::Int(150),
            },
        );
        assert_eq!(idx.game_setting_float("fxplevelupbase"), Some(80.0));
        assert_eq!(idx.game_setting_float("iXPBase"), Some(150.0));
        assert_eq!(idx.game_setting_float("missing"), None);
    }

    /// #6350 — the mod-compat core: a later plugin that ships a *new*
    /// GMST record (its own FormID) with a duplicate EditorID must win
    /// over an earlier plugin's same-named setting. The FormID-keyed map
    /// alone cannot express this — the old linear scan resolved whichever
    /// duplicate HashMap iteration yielded first.
    #[test]
    fn game_setting_duplicate_editor_id_across_distinct_form_ids_resolves_last_loaded() {
        fn plugin(fid: u32, value: f32) -> EsmIndex {
            let mut idx = EsmIndex::default();
            idx.insert_game_setting(GameSetting {
                form_id: fid,
                editor_id: "fVATSHitChanceMult".to_string(),
                value: SettingValue::Float(value),
            });
            idx
        }
        let master = plugin(0x000123, 1.0);
        let modded = plugin(0x010123, 0.5);
        let mut merged = EsmIndex::default();
        merged.merge_from(master);
        merged.merge_from(modded);
        assert_eq!(merged.game_setting_float("fVATSHitChanceMult"), Some(0.5));

        // Load order is the only variable: fold the other way and the
        // master's value must resolve just as deterministically.
        let master = plugin(0x000123, 1.0);
        let modded = plugin(0x010123, 0.5);
        let mut merged = EsmIndex::default();
        merged.merge_from(modded);
        merged.merge_from(master);
        assert_eq!(merged.game_setting_float("fVATSHitChanceMult"), Some(1.0));
    }

    /// #6350 — the classic override path stays pinned: a later plugin
    /// re-shipping the master's GMST under the same (remapped) FormID
    /// wins through the FormID map itself.
    #[test]
    fn game_setting_same_form_id_override_still_wins() {
        let mut master = EsmIndex::default();
        master.insert_game_setting(GameSetting {
            form_id: 0x000456,
            editor_id: "fVATSMaxChance".to_string(),
            value: SettingValue::Float(95.0),
        });
        let mut dlc = EsmIndex::default();
        dlc.insert_game_setting(GameSetting {
            form_id: 0x000456,
            editor_id: "fVATSMaxChance".to_string(),
            value: SettingValue::Float(90.0),
        });
        let mut merged = EsmIndex::default();
        merged.merge_from(master);
        merged.merge_from(dlc);
        assert_eq!(merged.game_setting_float("fVATSMaxChance"), Some(90.0));
        // And the table points at the surviving FormID, not a stale one.
        assert_eq!(
            merged.game_settings_by_edid.get("fvatsmaxchance"),
            Some(&0x000456)
        );
    }

    /// #6350 — a tombstoned winner stops resolving instead of keeping the
    /// EditorID table pinned to a pruned FormID.
    #[test]
    fn game_setting_deleted_winner_drops_from_editor_id_table() {
        let mut master = EsmIndex::default();
        master.insert_game_setting(GameSetting {
            form_id: 0x000789,
            editor_id: "fVATSSkillFactor".to_string(),
            value: SettingValue::Float(1.0),
        });
        let mut modded = EsmIndex::default();
        modded.insert_game_setting(GameSetting {
            form_id: 0x010789,
            editor_id: "fVATSSkillFactor".to_string(),
            value: SettingValue::Float(2.0),
        });
        modded.deleted_record_metadata.insert(0x000789);
        let mut merged = EsmIndex::default();
        merged.merge_from(master);
        merged.merge_from(modded);
        // The mod both deleted the master's record and re-defined the
        // setting under its own FormID: the re-definition wins.
        assert_eq!(merged.game_setting_float("fVATSSkillFactor"), Some(2.0));

        // Delete without a re-definition: the setting resolves to nothing
        // (engine built-in defaults take over downstream), not to the
        // master's tombstoned value.
        let mut master = EsmIndex::default();
        master.insert_game_setting(GameSetting {
            form_id: 0x000789,
            editor_id: "fVATSSkillFactor".to_string(),
            value: SettingValue::Float(1.0),
        });
        let mut modded = EsmIndex::default();
        modded.deleted_record_metadata.insert(0x000789);
        let mut merged = EsmIndex::default();
        merged.merge_from(master);
        merged.merge_from(modded);
        assert_eq!(merged.game_setting_float("fVATSSkillFactor"), None);
    }

    /// #5375 — an override DIAL replaces the master's TOPIC header but
    /// folds its INFO children into the master's list by FormID instead
    /// of replacing the whole record: an override's Topic Children group
    /// holds only its own new/changed INFOs, so last-write-wins dropped
    /// 8.5-9.9k master INFOs per FNV story DLC and emptied topics an
    /// override touched without adding lines.
    #[test]
    fn dialogue_override_folds_infos_into_the_master_topic() {
        use super::{DialRecord, InfoRecord};

        const TOPIC: u32 = 0x0000_00C8; // FNV's GREETING form id
        let info = |form_id: u32, previous: u32, text: &str| InfoRecord {
            form_id,
            previous_info: previous,
            response_text: text.to_string(),
            ..Default::default()
        };

        // Master: chain A -> B -> C.
        let mut master = EsmIndex::default();
        master.dialogues.insert(
            TOPIC,
            DialRecord {
                form_id: TOPIC,
                editor_id: "GREETING".to_string(),
                quest_refs: vec![0x0000_14D0],
                infos: vec![info(0xA, 0, "a"), info(0xB, 0xA, "b"), info(0xC, 0xB, "c")],
                ..Default::default()
            },
        );

        // DLC override: replaces B's text, adds D after B, deletes C,
        // and re-authors the header (new quest owner).
        let mut dlc = EsmIndex::default();
        dlc.dialogues.insert(
            TOPIC,
            DialRecord {
                form_id: TOPIC,
                editor_id: "GREETING".to_string(),
                quest_refs: vec![0x0100_0F71],
                infos: vec![info(0xB, 0xA, "b-override"), info(0xD, 0xB, "d-new")],
                ..Default::default()
            },
        );
        dlc.deleted_record_metadata.insert(0xC);

        master.merge_from(dlc);

        let merged = &master.dialogues[&TOPIC];
        assert_eq!(
            merged.quest_refs,
            vec![0x0100_0F71],
            "the override's header fields replace the master's"
        );
        let ids: Vec<(u32, String)> = merged
            .infos
            .iter()
            .map(|i| (i.form_id, i.response_text.clone()))
            .collect();
        assert_eq!(
            ids,
            vec![
                (0xA, "a".to_string()),
                (0xB, "b-override".to_string()),
                (0xD, "d-new".to_string()),
            ],
            "B is replaced in place, D lands after its PNAM predecessor B, \
             and the Deleted tombstone removes C"
        );
    }

    /// #5494 — an override's run of `PNAM == 0` heads composes in the
    /// plugin's own file order, ahead of the master's infos. Pre-fix every
    /// head inserted at index 0, composing the run in REVERSE — which put
    /// a plugin's authored-last catch-all fallback FIRST, where
    /// `select_info`'s file-order rule takes it for every speaker (The
    /// Pitt GREETING: the unconditional "Go away." goodbye shadowed 92
    /// conditioned Downtown greetings).
    #[test]
    fn dialogue_override_head_run_composes_in_file_order() {
        use super::{DialRecord, InfoRecord};

        const TOPIC: u32 = 0x0000_00C8; // FNV's GREETING form id
        let info = |form_id: u32, previous: u32, text: &str| InfoRecord {
            form_id,
            previous_info: previous,
            response_text: text.to_string(),
            ..Default::default()
        };

        // Master: one chain A -> B.
        let mut master = EsmIndex::default();
        master.dialogues.insert(
            TOPIC,
            DialRecord {
                form_id: TOPIC,
                editor_id: "GREETING".to_string(),
                infos: vec![info(0xA, 0, "a"), info(0xB, 0xA, "b")],
                ..Default::default()
            },
        );

        // DLC override in authored file order: two parallel head chains
        // (H1 with follower f1, then H2 with f2) — the shape Anchorage
        // and The Pitt author at scale (866/866 Anchorage INFOs carry no
        // PNAM at all, so file order is the only order they have).
        let mut dlc = EsmIndex::default();
        dlc.dialogues.insert(
            TOPIC,
            DialRecord {
                form_id: TOPIC,
                editor_id: "GREETING".to_string(),
                infos: vec![
                    info(0x101, 0, "h1"),
                    info(0x111, 0x101, "f1"),
                    info(0x102, 0, "h2"),
                    info(0x112, 0x102, "f2"),
                ],
                ..Default::default()
            },
        );

        master.merge_from(dlc);

        let ids: Vec<u32> = master.dialogues[&TOPIC]
            .infos
            .iter()
            .map(|i| i.form_id)
            .collect();
        assert_eq!(
            ids,
            vec![0x101, 0x111, 0x102, 0x112, 0xA, 0xB],
            "the override's head run composes in its own file order \
             (pre-fix: [0x102, 0x112, 0x101, 0x111, 0xA, 0xB])"
        );
    }

    /// #5426 — the merge resolves the generic greeting FormID once, so
    /// conversation opens stop scanning the whole `dialogues` map
    /// (18,215 entries on FNV) per open. The Skyrim
    /// `DialogueGenericHello` spelling is covered too.
    #[test]
    fn merge_resolves_the_generic_greeting_form_once() {
        use super::{DialRecord, InfoRecord};

        let mut master = EsmIndex::default();
        master.dialogues.insert(
            0x0000_00C8,
            DialRecord {
                form_id: 0x0000_00C8,
                editor_id: "GREETING".to_string(),
                infos: vec![InfoRecord::default()],
                ..Default::default()
            },
        );
        master.dialogues.insert(
            0x01,
            DialRecord {
                form_id: 0x01,
                editor_id: "SomeQuestTopic".to_string(),
                ..Default::default()
            },
        );
        assert_eq!(master.generic_greeting_form, None, "no merge ran yet");

        let dlc = EsmIndex::default();
        master.merge_from(dlc);
        assert_eq!(
            master.generic_greeting_form,
            Some(0x0000_00C8),
            "the merged load order resolves GREETING once"
        );

        // The Skyrim spelling resolves too.
        let mut skyrim = EsmIndex::default();
        skyrim.dialogues.insert(
            0x000B_0A1A,
            DialRecord {
                form_id: 0x000B_0A1A,
                editor_id: "DialogueGenericHello".to_string(),
                ..Default::default()
            },
        );
        skyrim.merge_from(EsmIndex::default());
        assert_eq!(skyrim.generic_greeting_form, Some(0x000B_0A1A));
    }

    /// #5375 — an override that ships a DIAL copy with NO Topic Children
    /// leaves the master's lines intact (pre-fix it emptied the topic),
    /// and a topic only the override carries inserts whole.
    #[test]
    fn dialogue_override_without_children_keeps_master_infos() {
        use super::{DialRecord, InfoRecord};

        let mut master = EsmIndex::default();
        master.dialogues.insert(
            0x01,
            DialRecord {
                form_id: 0x01,
                editor_id: "RadioHello".to_string(),
                infos: vec![
                    InfoRecord {
                        form_id: 0x10,
                        ..Default::default()
                    },
                    InfoRecord {
                        form_id: 0x11,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        );

        let mut patch = EsmIndex::default();
        patch.dialogues.insert(
            0x01,
            DialRecord {
                form_id: 0x01,
                editor_id: "RadioHello".to_string(),
                infos: Vec::new(), // override copy, no children group
                ..Default::default()
            },
        );
        // A topic the master does not have arrives whole.
        patch.dialogues.insert(
            0x02,
            DialRecord {
                form_id: 0x02,
                editor_id: "NewTopic".to_string(),
                infos: vec![InfoRecord {
                    form_id: 0x20,
                    ..Default::default()
                }],
                ..Default::default()
            },
        );

        master.merge_from(patch);
        assert_eq!(
            master.dialogues[&0x01].infos.len(),
            2,
            "a childless override copy must not empty the master's topic"
        );
        assert_eq!(
            master.dialogues[&0x02].infos.len(),
            1,
            "an override-only topic arrives whole"
        );
    }
}
