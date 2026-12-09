//! Low-level binary reader for the TES4 record format.
//!
//! ESM/ESP files are sequences of records and groups. Each record has a
//! 4-char type code, data size, flags, and form ID. Records contain
//! sub-records (type + size + data). Groups contain other records/groups.
//!
//! **Per-game header layout.** Oblivion (TES4) uses a 20-byte record
//! header and 20-byte group header, ending after `vc_info`. Every later
//! game (Fallout 3, New Vegas, Skyrim, FO4, etc.) extends both to 24
//! bytes with a trailing version + unknown field. The first 16 bytes are
//! identical in either layout, so we only need to branch on the
//! additional skip at the end.

use super::opaque::{OpaqueCollector, OpaqueRecord};
use super::plugin_file::PluginFile;
use anyhow::{ensure, Result};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Record flag: data is zlib-compressed. A storage detail of how the saving tool wrote the record, not one of its
/// values: `pub(crate)` so the conflict report's field diff can leave it out (#7248).
pub(crate) const FLAG_COMPRESSED: u32 = 0x00040000;
/// Record flag: this override deletes the inherited authored record.
///
/// `pub(crate)` because two independent
/// consumers test this bit and used to declare it twice under two names —
/// here, and as `RECORD_FLAG_DELETED` in `cell/walkers.rs`. #3543's own
/// evidence was mis-stated because of exactly that: a
/// `grep RECORD_FLAG_DELETED` found only the placement walk and concluded
/// the flag was consulted nowhere else, when this site had been recording
/// base-record tombstones into `EsmIndex::deleted_record_metadata` all
/// along. One name, one bit.
pub(crate) const FLAG_DELETED: u32 = 0x0000_0020;

/// Record flag `0x4000`, xEdit's "Partial Form" (`wbDefinitionsFO4.pas`, `wbDefinitionsSF1.pas`): an override that
/// carries only the sub-records it changes (#7275). The fold overlays such a record on the one it overrides where the
/// record type allows it (`LctnRecord::overlaid_on`); [`RecordTypeTrace::partial_records`] keeps the flag for the
/// conflict report.
pub(crate) const FLAG_PARTIAL_FORM: u32 = 0x0000_4000;

/// Largest inflation multiple a compressed record may claim over its own
/// compressed byte count (#3399, recalibrated #4640).
///
/// Census (2026-09-22, header-only scan over all seven installed
/// masters, worst real ratio per file):
///
/// | master | compressed records | worst ratio |
/// |---|---:|---:|
/// | `Oblivion.esm` | 41 789 | 100.8:1 |
/// | `Fallout3.esm` | 41 903 | 74.6:1 |
/// | `FalloutNV.esm` | 33 179 | 102.1:1 |
/// | `Skyrim.esm` (SE) | 44 153 | 94.5:1 |
/// | `Fallout4.esm` | 56 399 | 75.6:1 |
/// | `SeventySix.esm` | 74 834 | 18.9:1 |
/// | `Starfield.esm` | 91 149 | **785.9:1** |
///
/// The Starfield outlier is `SFTR` record `0x00167A07` (834 bytes
/// inflating to 655 482 — near-uniform tables DEFLATE loves); 82 vanilla
/// SFTRs exceeded the old 512:1 bound and were rejected as "corrupt or
/// hostile", silently dropping the whole plugin through the load-order
/// builder's `EsmIndex::default()` fallback.
///
/// 785.9:1 already sits within 76% of DEFLATE's ~1032:1 theoretical
/// ceiling, so the original "5× worst observed" margin is unattainable —
/// any bound clearing vanilla with headroom is within a small factor of
/// the compressor's best case. 2048:1 is 2.6× the worst observed shape;
/// the *real* bomb guards are the absolute cap
/// ([`MAX_RECORD_INFLATED_BYTES`]) and the exact-length `take(declared +
/// 1)` decode limit below, which bound what a small payload can claim
/// regardless of this ratio.
const MAX_RECORD_INFLATION_RATIO: usize = 2048;

/// Floor under [`MAX_RECORD_INFLATION_RATIO`], so a tiny compressed
/// payload is not held to a tiny ceiling (#3399). At the 2048:1 ratio
/// above this binds only for compressed payloads under 32 bytes; the
/// census's worst real ratio comes from an 834-byte Starfield `SFTR`
/// (#4640), whose ratio product (~1.6 MB) clears this floor outright —
/// the floor exists for the payloads smaller still.
const MIN_RECORD_INFLATED_CEILING: usize = 64 * 1024;

/// Absolute ceiling on one record's inflated size, whatever its
/// compressed length (#3399). The ratio bound alone scales with the
/// attacker's input — a 100 MB compressed record could still claim
/// 51 GB under it — so the two are combined. The largest real inflated
/// record in the seven-master census above is 655 482 bytes (Starfield
/// `SFTR` `0x00167A07`), which this clears by ~100×. Sibling of
/// `byroredux_bsa::safety`'s `MAX_CHUNK_BYTES`, set lower because one
/// ESM *record* has far tighter realistic bounds than one archive
/// chunk.
const MAX_RECORD_INFLATED_BYTES: usize = 64 * 1024 * 1024;

/// The inflated-size ceiling for a record whose compressed payload is
/// `compressed_len` bytes. See the three constants above.
fn record_inflation_ceiling(compressed_len: usize) -> usize {
    MAX_RECORD_INFLATED_BYTES.min(
        MIN_RECORD_INFLATED_CEILING.max(compressed_len.saturating_mul(MAX_RECORD_INFLATION_RATIO)),
    )
}

/// Record flag: "Visible When Distant" / "Has Distant LOD" (#1731 /
/// LC-D7-02). Not to be confused with the deleted-REFR tombstone flag
/// `0x20` (SKY-D4-01 / #1660) — a different bit on the same `flags` field.
/// `pub` (not `pub(crate)` like [`FLAG_COMPRESSED`]) so downstream LOD-spawn consumers
/// (`docs/engine/exal.md` §5.4, LC-D7-01) can reference it by name instead
/// of a magic number.
pub const FLAG_VISIBLE_WHEN_DISTANT: u32 = 0x00010000;

/// Placed-reference flag: "Initially Disabled" (#4813). The reference loads
/// disabled until a script `Enable()`s it — quest-gated items, doors and
/// actors. xEdit flag bit 11 (`wbDefinitionsTES5.pas:3112`), the same bit on
/// every game this engine reads. Decoded onto `PlacedRef::initially_disabled`.
pub(crate) const FLAG_INITIALLY_DISABLED: u32 = 0x0000_0800;

/// `ACHR` flag: "Starts Dead" (#4814). xEdit's TES5 ACHR flag list gives
/// `9, 'Starts Dead'` (`wbDefinitionsTES5.pas:3110`); Skyrim and FO4 set it on
/// every placed corpse. Only meaningful on `ACHR` — the same bit is a
/// different flag on other record types — and decoded only for the 24-byte
/// header family; see `PlacedRef::starts_dead`.
pub(crate) const FLAG_STARTS_DEAD: u32 = 0x0000_0200;

/// `ACHR` flag: "Starts Unconscious" (#5017). xEdit gives `13, 'Starts
/// Unconscious'` in the FO4 ACHR flag list (`wbDefinitionsFO4.pas`, beside
/// 9 Starts Dead / 11 Initially Disabled / 29 Don't Havok Settle), and FO76
/// and Starfield carry the same bit; TES5's list does not define it. Vanilla
/// sets it on dormant machines (79 ACHRs in `Fallout4.esm`, 193 in
/// `Starfield.esm`, 0 in `Skyrim.esm`). Decoded onto
/// `PlacedRef::starts_unconscious` for `GameKind::Fallout4`+ only.
pub(crate) const FLAG_STARTS_UNCONSCIOUS: u32 = 0x0000_2000;

/// TES4 base-actor flag: "Starts Dead" (#5013). xEdit's TES4 flag lists give
/// `19, 'Starts Dead'` on both `CREA` (`wbDefinitionsTES4.pas:1942`) and
/// `NPC_` (`:2783`) — i.e. record-header bit `0x80000`. The Construction Set
/// encodes the same fact from the tool side: a base actor authored with 0
/// Health spawns dead. This is an Oblivion-only semantic — the same bit means
/// something else on other games' base actors — so decode is gated on
/// `GameKind::Oblivion`; see `NpcRecord::starts_dead`.
pub(crate) const FLAG_TES4_STARTS_DEAD: u32 = 0x0008_0000;

/// Maximum number of nested GRUP bodies any recursive ESM walker may enter.
/// Vanilla files stay below five levels; 64 leaves generous headroom while
/// preventing adversarial plugins from exhausting the native stack (#3237).
pub const MAX_GRUP_NESTING_DEPTH: u32 = 64;

/// ESM format variant — determines record / group header size.
///
/// The two surviving layouts across the Bethesda lineage:
/// - [`Oblivion`](Self::Oblivion) — 20-byte headers (TES4, Oblivion.esm)
/// - [`Tes5Plus`](Self::Tes5Plus) — 24-byte headers (FO3 / FNV / Skyrim /
///   FO4 / FO76 / Starfield)
///
/// Morrowind's TES3 format is entirely different and not supported here;
/// it would need its own reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EsmVariant {
    /// Oblivion — 20-byte record and group headers.
    Oblivion,
    /// FO3 / FNV / Skyrim LE+SE / FO4 / FO76 / Starfield — 24-byte headers.
    Tes5Plus,
}

impl EsmVariant {
    /// Auto-detect the ESM variant from a file buffer.
    ///
    /// The heuristic looks at byte offset 20 in the file. Every Bethesda
    /// ESM begins with a `TES4` record, and the first sub-record inside
    /// its data area is always `HEDR`. In Oblivion, the record header is
    /// 20 bytes, so bytes 20-23 spell out `"HEDR"`. In every later game
    /// the header is 24 bytes, so bytes 20-23 are the version u16 +
    /// unknown u16 (small integers, never ASCII). Test the four ASCII
    /// bytes and you have a deterministic, one-shot detector.
    pub fn detect(data: &[u8]) -> Self {
        if data.len() >= 24 && &data[20..24] == b"HEDR" {
            Self::Oblivion
        } else {
            Self::Tes5Plus
        }
    }

    /// Record header size in bytes (`type + data_size + flags + form_id`
    /// plus trailing metadata).
    pub fn record_header_size(self) -> usize {
        match self {
            Self::Oblivion => 20,
            Self::Tes5Plus => 24,
        }
    }

    /// Group header size in bytes (`GRUP + size + label + group_type`
    /// plus trailing metadata).
    pub fn group_header_size(self) -> usize {
        match self {
            Self::Oblivion => 20,
            Self::Tes5Plus => 24,
        }
    }
}

/// Fine-grained game identity for sub-record layout dispatch.
///
/// [`EsmVariant`] only splits "Oblivion (20-byte headers)" from "everything
/// else (24-byte headers)" because that's what the low-level walker needs.
/// Per-record layouts diverge within the Tes5Plus family: FO3/FNV share one
/// schema for ARMO/WEAP/AMMO DATA, Skyrim uses a different one (no health
/// field, BOD2 instead of BMDT, DNAM as packed armor rating), and FO4 adds
/// its own variants again. Callers that parse body data need this finer
/// distinction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GameKind {
    /// Oblivion (TES4, HEDR 1.0).
    Oblivion,
    /// Fallout 3 (HEDR 0.94 on the GOTY master, 0.85 pre-GOTY — the
    /// discriminating table in `from_hedr` below has this right; this line
    /// used to name only the pre-GOTY value, #3756) and Fallout: New Vegas
    /// (HEDR 1.34). These two
    /// share their DATA/DNAM layouts everywhere the current parser cares
    /// about, so they collapse to one game kind.
    #[default]
    Fallout3NV,
    /// Skyrim LE + SE (HEDR 0.94 / record version 40 on the 2011 master,
    /// 1.71 / 44 on SE). New ARMO/WEAP/AMMO sub-record schemas.
    Skyrim,
    /// Fallout 4 (HEDR 1.0 on `Fallout4.esm`; 0.95 on five of the seven
    /// DLC masters and CK-saved plugins, told apart from FO3 by TES4
    /// record version 131). SCOL/PKIN/TXST and yet another item schema.
    Fallout4,
    /// Fallout 76 (HEDR is a **live-service value that drifts with game
    /// patches** — 68.0 → 266.0 → 279.0 → 280.0 over this project's history; see
    /// the sampled-values table in [`GameKind::from_header`]). The band
    /// floor, not the sampled value, is what classifies it.
    Fallout76,
    /// Starfield (HEDR 0.96).
    Starfield,
}

impl GameKind {
    /// Derive the game kind from the ESM variant, HEDR `Version` f32, and
    /// TES4 record-header version word. The latter disambiguates FO4 DLCs
    /// whose HEDR 0.95 overlaps FO3's band. Callers without either value may
    /// pass zero, which falls back to [`GameKind::Fallout3NV`].
    pub fn from_header(variant: EsmVariant, hedr_version: f32, record_version: u16) -> Self {
        match variant {
            EsmVariant::Oblivion => Self::Oblivion,
            EsmVariant::Tes5Plus => {
                // HEDR versions sampled from real vanilla masters at
                // 2026-04-19, FO76 re-read from disk twice (#3405,
                // #4643):
                //   FO3 (GOTY) = 0.94    (bytes d7 a3 70 3f)
                //   FO4        = 1.0     (bytes 00 00 80 3f)
                //   Starfield  = 0.96    (bytes 8f c2 75 3f)
                //   FNV        = 1.34    (bytes 1f 85 ab 3f)
                //   Skyrim LE  = 0.94    (bytes d7 a3 70 3f, record version 40;
                //                         the 2011 release, read 2026-09-13)
                //   Skyrim SE  = 1.71    (bytes 48 e1 da 3f)
                //   FO76       = 266.0   (bytes 00 00 85 43) on 2026-08-28;
                //             = 279.0   (bytes 00 80 8b 43) on 2026-09-20;
                //             = 280.0   (TES4 record version 210) on 2026-11-08 —
                //                         a live-service value that moves with
                //                         game patches (68.0 → 266.0 → 279.0 →
                //                         280.0 over the project's history).
                //                         Never pin it as a constant.
                // Exact float equality is unsafe — match on small bands
                // that leave clear gaps between the known values.
                //
                // #3405 — this table read `FO76 = 68.0` until 2026-08-28.
                // #4643 — it read `FO76 = 266.0` ("the real value") until
                // 2026-09-22, when the installed masters (both
                // `SeventySix.esm` and `NW.esm`, TES4 record version 209,
                // mtime 2026-09-20) were re-read at 279.0. Both installed
                // FO76 masters always agree with each other. The band
                // below is unaffected either way — `>= 60.0` is a
                // deliberately low floor, not a tight fit around any
                // sampled value — but this table is the evidence every
                // band gap is reasoned from, so a wrong entry here is what
                // misplaces the *next* band.
                //
                // Pre-fix the FO3 band (0.94..=0.955) routed every FO3
                // master to Fallout4 — and FO4's real 1.0 fell through
                // to Fallout3NV — so the FO3↔FO4 classification was
                // inverted. A mis-band today is no longer latent — three
                // dedicated FO4 arms in items.rs now depend on it: `ARMO
                // DATA` (items.rs, swaps the value/weight/health field
                // order vs FO3NV/Oblivion at the same 12-byte length),
                // `WEAP DATA` (empty FO4 arm — FO4 ships none), and `BOOK`
                // (its own 8-byte FO4 arm). A FO3↔FO4 mis-band would
                // silently swap armor weight and health and zero every
                // weapon's value/weight/damage. See #439 / audit FO3-3-01.
                if hedr_version >= 60.0 {
                    // Floor deliberately far below every sampled FO76 value
                    // (68.0 → 266.0 → 279.0 → 280.0; #3405/#4643/#6779): nothing else in
                    // the lineage exceeds 1.71, so the whole decade above 60
                    // is free for FO76's outlier scheme.
                    Self::Fallout76
                } else if (1.6..=1.8).contains(&hedr_version) {
                    Self::Skyrim
                } else if (0.98..=1.04).contains(&hedr_version) {
                    Self::Fallout4
                } else if (0.945..=0.955).contains(&hedr_version) && record_version >= 100 {
                    // FO4's CK and five of the seven shipped DLC masters
                    // stamp HEDR 0.95, which overlaps the old FO3 band.
                    // Their TES4 record version is 131 (FO3/FNV use 2),
                    // giving us an independent on-disk discriminator.
                    Self::Fallout4
                } else if (0.955..=0.97).contains(&hedr_version) {
                    Self::Starfield
                } else if (0.93..=0.95).contains(&hedr_version)
                    && (40..100).contains(&record_version)
                {
                    // The original 2011 Skyrim stamps the very same HEDR
                    // 0.94 as FO3 GOTY; only the TES4 record version tells
                    // them apart (Skyrim LE master 40, SE 44, FO3/FNV 2,
                    // FO4 131). Upper bound stays clear of FO4's band.
                    Self::Skyrim
                } else if (0.93..=0.95).contains(&hedr_version) {
                    // FO3 GOTY (0.94). Pre-GOTY FO3 shipped 0.85 which
                    // falls through to the Fallout3NV tail branch — same
                    // parsing family, so the distinction is purely
                    // cosmetic.
                    Self::Fallout3NV
                } else {
                    // FNV (1.34), pre-GOTY FO3 (0.85), or unknown →
                    // treat as the legacy "Fallout" family.
                    Self::Fallout3NV
                }
            }
        }
    }

    // ── Semantic predicates ────────────────────────────────────────
    //
    // These are the canonical version-feature gates consumed by NPC
    // spawn code (M41.0) and any future face / animation / tint
    // pipeline. The convention mirrors `NifVariant`'s
    // `has_shader_alpha_refs()` / `has_material_crc()` style: each
    // predicate names a *capability*, not a game; new games extend
    // the match arms in one place instead of bumping a dozen
    // `match game { ... }` blocks scattered through the parsers.

    /// True when the NPC face shape is a runtime-evaluated recipe
    /// (FGGS / FGGA / FGTS slider arrays + `.egm` / `.egt` / `.tri`
    /// sidecar deltas applied at spawn time on top of a race-shared
    /// base head NIF). Oblivion / FO3 / FNV use this model.
    ///
    /// **Mutually exclusive** with [`uses_prebaked_facegen`].
    pub fn has_runtime_facegen_recipe(self) -> bool {
        matches!(self, Self::Oblivion | Self::Fallout3NV)
    }

    /// True when the NPC face shape is a per-NPC pre-baked NIF
    /// shipped under `meshes\actors\character\facegendata\facegeom\
    /// <plugin>\<formid:08x>.nif` with a matching face-tint DDS at
    /// `textures\actors\character\facegendata\facetint\...`.
    /// Skyrim / FO4 / FO76 / Starfield use this model.
    ///
    /// **Mutually exclusive** with [`has_runtime_facegen_recipe`].
    pub fn uses_prebaked_facegen(self) -> bool {
        matches!(
            self,
            Self::Skyrim | Self::Fallout4 | Self::Fallout76 | Self::Starfield,
        )
    }

    /// True when the engine ships `.kf` keyframe animation clips that
    /// the existing [`crates::nif::anim::import_kf`] importer can
    /// decode directly. FNV vanilla ships ~962 idle clips under
    /// `meshes\characters\_male\idleanims\`. Skyrim+ vanilla ships
    /// **zero** `.kf` files (Havok `.hkx` only).
    pub fn has_kf_animations(self) -> bool {
        matches!(self, Self::Oblivion | Self::Fallout3NV)
    }

    /// True when the engine animates actors via Havok Behavior Format
    /// (`.hkx` files + behaviour graphs). Skyrim onwards. The current runtime
    /// decodes Skyrim 64-bit spline-compressed IDLE clips; later games remain
    /// explicit compatibility work.
    pub fn has_havok_animations(self) -> bool {
        matches!(
            self,
            Self::Skyrim | Self::Fallout4 | Self::Fallout76 | Self::Starfield,
        )
    }

    /// True when an actor stores its actor values (SPECIAL + overrides)
    /// as a `PRPS` "Properties" array of `(AVIF FormID, f32)` pairs and
    /// ships baked derived stats (`Calculated Health` / `Calculated
    /// Action Points`) in an 8-byte `DNAM` — the Creation-Engine actor
    /// model introduced in FO4 and carried forward to FO76 / Starfield.
    ///
    /// **Distinct from [`uses_prebaked_facegen`]**, which also matches
    /// Skyrim: Skyrim predates the AVIF-FormID property model and stores
    /// NPC stats differently, so this predicate excludes it. The `PRPS`
    /// `(AVIF, value)` wire format is verified against the xEdit FO4
    /// `NPC_` definition; FO76 / Starfield share the model by lineage
    /// (the leading `Calculated Health`/`AP` u16 prefix of `DNAM` is the
    /// stable head — confirm the tail when those games are exercised).
    pub fn uses_actor_value_properties(self) -> bool {
        matches!(self, Self::Fallout4 | Self::Fallout76 | Self::Starfield)
    }

    /// True when an actor's `NPC_` carries `PRKZ`/`PRKR` perk entries.
    ///
    /// **Deliberately wider than [`uses_actor_value_properties`]** (#3158).
    /// Perks arrived in Skyrim, one release before the AVIF-FormID property
    /// model, so gating the `PRKR` parse on the actor-value predicate made
    /// `Perks` unreachable for every Skyrim NPC — and with it every
    /// `HasPerk` CTDA on the project's reference title.
    ///
    /// Censused against the shipped masters rather than inferred from
    /// lineage (`cargo run -p byroredux-plugin --example probe_npc_perks`):
    ///
    /// | master | `NPC_` | with `PRKR` | entries | `PRKR` size |
    /// |---|---:|---:|---:|---:|
    /// | `Skyrim.esm` | 5118 | 1620 | 7993 | 8 B |
    /// | `Fallout4.esm` | 3015 | 1361 | 2771 | 5 B |
    /// | `FalloutNV.esm` | 3816 | 0 | 0 | — |
    /// | `Fallout3.esm` | 1647 | 0 | 0 | — |
    /// | `Oblivion.esm` | 2482 | 0 | 0 | — |
    ///
    /// FO3/FNV/Oblivion ship none, so their `HasPerk` zero is data-correct
    /// for NPCs. The player's own innate perks (Skyrim's Player `NPC_` authors
    /// 12 `PRKR`) are stamped by `attach_to_player` from the same field (#5920).
    ///
    /// The two payload widths need no separate decode: both start with the
    /// PERK FormID `u32` and carry the rank at byte 4 (Skyrim's extra three
    /// bytes are unused padding), which is exactly what the `PRKR` arm
    /// reads. FO76/Starfield are included by lineage from FO4 — confirm the
    /// width when those games are exercised.
    pub fn uses_npc_perk_entries(self) -> bool {
        matches!(
            self,
            Self::Skyrim | Self::Fallout4 | Self::Fallout76 | Self::Starfield
        )
    }
}

/// Binary reader for ESM/ESP files.
pub struct EsmReader<'a> {
    data: &'a [u8],
    pos: usize,
    variant: EsmVariant,
    /// Per-plugin FormID mod-index remap. `None` = identity (single
    /// plugin with no masters). `Some` = remap record FormID top bytes
    /// according to this plugin's position in the global load order.
    /// See [`FormIdRemap`] for the mapping rules.
    form_id_remap: Option<Arc<FormIdRemap>>,
    record_type_trace: Option<Rc<RefCell<RecordTypeTrace>>>,
    /// The sub-records no parser decodes, gathered as records are read and skipped (LMC-REC-010); `None` unless
    /// [`Self::enable_opaque_collection`] asked for them.
    opaque: Option<OpaqueCollector>,
    /// [`super::records::ParseOptions::keep_navmesh_bodies`].
    keep_navmesh_bodies: bool,
    /// The game the file's header was detected as, once the record walk has read it
    /// ([`EsmReader::set_game`]). `None` before that, and for a reader no walk has stamped
    /// (tests, header-only probes).
    game: Option<GameKind>,
    /// This plugin's index in the load order when a decoder backs it, stamped on every placement it reads as the
    /// [`super::cell::RefSource`] the locator decodes it from again (MRS-IDX-006). `None`: nothing can decode this
    /// plugin's records later, so its placements carry no source and stay held.
    backed_plugin: Option<u16>,
    /// The mapped file this reads and how far its passed pages are released ([`EsmReader::over_file`]); `None` for a
    /// reader over a slice.
    release: Option<ReleaseBehind<'a>>,
}

/// A walk's place in the plugin file it reads, for [`PluginFile::release`] (MRS-IDX-008).
struct ReleaseBehind<'a> {
    file: &'a PluginFile,
    /// Everything before this has been released.
    mark: usize,
    /// The position that triggers the next release.
    next: usize,
}

/// Optional generic record-header trace used to build read-only metadata.
#[derive(Debug, Default)]
pub struct RecordTypeTrace {
    pub record_types: HashMap<u32, [u8; 4]>,
    pub deleted_records: HashSet<u32>,
    /// The records that set [`FLAG_PARTIAL_FORM`] (#7275).
    pub partial_records: HashSet<u32>,
    pub(crate) partial_form_payloads: PartialFormPayloads,
}

/// Sparse CELL, DIAL and WRLD data needed only while folding one parsed plugin.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct PartialFormPayloads {
    pub(crate) fields: HashMap<u32, Vec<[u8; 4]>>,
    pub(crate) unkeyed_cells: HashMap<u32, super::cell::CellData>,
}

impl PartialFormPayloads {
    fn remove(&mut self, form_id: u32) {
        self.fields.remove(&form_id);
        self.unkeyed_cells.remove(&form_id);
    }
}

pub(crate) fn carries_partial_fields(game: GameKind, flags: u32) -> bool {
    matches!(game, GameKind::Fallout4 | GameKind::Starfield)
        && flags & (FLAG_PARTIAL_FORM | FLAG_DELETED) == FLAG_PARTIAL_FORM
}

/// FormID mod-index remap rule for a single plugin in a load order.
///
/// A plugin-local FormID has its top byte pointing into the plugin's
/// MASTERS array (or to itself if the top byte equals the master
/// count). At load time every FormID needs to be rewritten to point
/// into the GLOBAL load order so references and map keys stay
/// collision-free across plugins. See `byroredux_core::form_id::FormIdPair`
/// for the dual-index form.
///
/// Single-plugin load (the default) uses `plugin_index = 0` and an
/// empty `master_indices`, which makes the remap a no-op (a file's
/// own records have top byte 0, and `0 == master_indices.len()` →
/// self-reference → stays 0). Pre-#445 the reader had no remap at
/// all; every record's raw u32 landed directly in `EsmIndex` maps
/// and multi-plugin loads silently collided on the shared
/// base-game-index 0x01 (Anchorage / BrokenSteel / PointLookout /
/// Pitt / Zeta all use 0x01 for their own new forms).
#[derive(Debug, Clone)]
pub struct FormIdRemap {
    /// This plugin's slot in the global load order.
    pub plugin_slot: GlobalSlot,
    /// For each entry in this plugin's MASTERS list, the global slot of
    /// that master. `master_slots[N]` is where a FormID with mod-index
    /// `N` actually lives.
    pub master_slots: Vec<GlobalSlot>,
    /// How this plugin's FormID top bytes address its `MAST` list.
    pub scheme: FormIdScheme,
}

/// How a plugin's raw FormIDs address its own `MAST` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormIdScheme {
    /// Oblivion through Fallout 76: the top byte is a position in the `MAST`
    /// list, and equal to its length means the plugin itself (an ESL's own
    /// forms are stored that way too and only composed into `0xFE` space on
    /// load).
    #[default]
    Positional,
    /// Starfield (#6118): the file stores small and medium masters' forms in
    /// their own spaces, with ordinals counted per kind. `0xFE` + a 12-bit
    /// ordinal among this file's *small* masters + a 12-bit object id;
    /// `0xFD` + an 8-bit ordinal among its *medium* masters + a 16-bit id; any
    /// other top byte is an ordinal among its *regular* masters only. An ordinal
    /// equal to the number of masters of that kind is the plugin itself.
    Starfield,
}

/// A plugin's resolved position in the global load order.
///
/// Regular plugins occupy a full top-byte slot (`0x00`–`0xFD`) with a
/// 24-bit object-id space. ESL / light-master plugins share the `0xFE`
/// top byte and are distinguished by a 12-bit load-order sub-index,
/// leaving only a 12-bit (`0x000`–`0xFFF`) object-id space. Starfield
/// medium masters (TES4 flag `0x400`, #4639) share `0xFD` with an 8-bit
/// sub-index and a 16-bit object id. Modelling the slot as a sum type
/// lets [`FormIdRemap::remap`] decode all kinds — and references *to* an
/// ESL/medium master — uniformly. See the Creation Engine light-master
/// spec / SK-D4-03 / #1554, and #4639 for the per-game flag bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlobalSlot {
    /// Full-byte load-order index (`0x00`–`0xFC`; `0xFD` is reserved for
    /// the medium-master space below).
    Regular(u8),
    /// `0xFE` light-master space; the `u16` is the 12-bit sub-index.
    Light(u16),
    /// #4639 — `0xFD` medium-master space (Starfield TES4 flag `0x400`);
    /// the `u16` is the 8-bit sub-index. Composes as
    /// `0xFD | (sub << 16) | 16-bit object id`.
    Medium(u16),
}

impl GlobalSlot {
    /// Compose this slot with a raw plugin-local FormID into a global
    /// FormID.
    ///
    /// `Regular` keeps the bottom 24 bits as the object id and writes the
    /// byte index into the top byte. `Light` packs the 12-bit sub-index
    /// into the `0xFE` space and keeps only the bottom 12 bits — the ESL
    /// object-id range — because an ESL's object space is 12 bits, not 24.
    /// `Medium` packs the 8-bit sub-index into the `0xFD` space and keeps
    /// the bottom 16 bits (xEdit `wbDefinitionsSF1` / #4639).
    pub fn compose(self, raw: u32) -> u32 {
        match self {
            GlobalSlot::Regular(byte) => ((byte as u32) << 24) | (raw & 0x00FF_FFFF),
            GlobalSlot::Light(sub) => {
                0xFE00_0000 | (((sub as u32) & 0x0FFF) << 12) | (raw & 0x0000_0FFF)
            }
            GlobalSlot::Medium(sub) => {
                0xFD00_0000 | (((sub as u32) & 0x00FF) << 16) | (raw & 0x0000_FFFF)
            }
        }
    }
}

/// The start of the debug line [`FormIdRemap::remap`] logs for a Starfield-scheme FormID whose regular-range top
/// byte is past the plugin's own index: it names no master, so it resolves to the plugin itself. Real data does
/// not author one; a decoder that reads a non-FormID word through the remap does (#7096). The
/// `starfield_remap_passthrough` real-data test counts these lines (#7913).
pub const STARFIELD_UNLISTED_MASTER: &str = "Starfield FormID names a master this plugin does not list";

impl FormIdRemap {
    /// All-regular convenience constructor (no ESL in the load order) —
    /// every slot is a full-byte index. Used by the multi-plugin tests.
    #[cfg(test)]
    pub fn regular(plugin_index: u8, master_indices: Vec<u8>) -> Self {
        Self {
            plugin_slot: GlobalSlot::Regular(plugin_index),
            master_slots: master_indices
                .into_iter()
                .map(GlobalSlot::Regular)
                .collect(),
            scheme: FormIdScheme::Positional,
        }
    }

    /// Apply this remap to a raw plugin-local FormID.
    ///
    /// The object-id bits (bottom 24 for regular, bottom 12 for ESL) are
    /// preserved; the load-order portion is rewritten to the global slot
    /// of whichever plugin owns this form. See [`GlobalSlot::compose`].
    ///
    /// An index past the master list names the plugin itself, like one equal
    /// to its length: xEdit's `TwbFile.FileFileIDtoLoadOrderFileID` falls
    /// through to the file's own load-order id for any index that is not a
    /// master. Passing such an id through unchanged made it another plugin's
    /// form whenever its top byte was an occupied slot (#7329). Only a FormID
    /// may be passed here: a float or string read through this has a top byte
    /// past every master list and would be rewritten.
    pub fn remap(&self, raw: u32) -> u32 {
        // Neither names a form. Zero is the cross-record NULL sentinel (for an
        // ESL the self slot composes into 0xFE... and would otherwise turn an
        // absent optional reference into a live-looking light-space FormID);
        // all-ones is the authored "none" (xEdit `TwbFormID.IsNone`).
        if raw == 0 || raw == u32::MAX {
            return raw;
        }
        if self.scheme == FormIdScheme::Starfield {
            return self.remap_starfield(raw);
        }
        let mod_index = (raw >> 24) as usize;
        self.master_slots.get(mod_index).copied().unwrap_or(self.plugin_slot).compose(raw)
    }

    /// Whether `raw`, a FormID as this plugin wrote it, names one of the plugin's own records with an object id its
    /// light or medium slot cannot hold (above `0xFFF` or `0xFFFF`), so [`GlobalSlot::compose`] masks it and it may
    /// land on another record's id (LMC-ID-008). Always false for a regular plugin, and for an id written in the
    /// `0xFE` / `0xFD` spaces, whose object bits are inside the space by construction.
    pub fn is_outside_own_object_space(&self, raw: u32) -> bool {
        let object_bits = match self.plugin_slot {
            GlobalSlot::Regular(_) => return false,
            GlobalSlot::Light(_) => 0x0000_0FFF,
            GlobalSlot::Medium(_) => 0x0000_FFFF,
        };
        raw >> 24 < 0xFD && raw & 0x00FF_FFFF & !object_bits != 0 && self.remap(raw) == self.plugin_slot.compose(raw)
    }

    /// [`FormIdScheme::Starfield`]: route `raw` by the space its top byte
    /// names, counting masters of that kind only (#6118).
    fn remap_starfield(&self, raw: u32) -> u32 {
        // The master of the kind `is_kind` picks at `ordinal`, or this plugin
        // itself for any ordinal that names none (#7329).
        let resolve = |ordinal: usize, is_kind: fn(&GlobalSlot) -> bool| {
            self.master_slots.iter().copied().filter(&is_kind).nth(ordinal).unwrap_or(self.plugin_slot)
        };
        let slot = match raw >> 24 {
            0xFE => resolve(((raw >> 12) & 0x0FFF) as usize, |slot| matches!(slot, GlobalSlot::Light(_))),
            0xFD => resolve(((raw >> 16) & 0x00FF) as usize, |slot| matches!(slot, GlobalSlot::Medium(_))),
            top => {
                let regular = |slot: &GlobalSlot| matches!(slot, GlobalSlot::Regular(_));
                // An ordinal equal to the regular-master count is the plugin's own index; one past it names no
                // file at all. It still resolves to the plugin, as xEdit does (#7329), but a decoder that read a
                // non-FormID word through the remap lands here, so say so (#7096 / #7913).
                if top as usize > self.master_slots.iter().filter(|slot| regular(slot)).count() {
                    log::debug!("{STARFIELD_UNLISTED_MASTER}: FormID {raw:08x}, top byte {top:02x}");
                }
                resolve(top as usize, regular)
            }
        };
        slot.compose(raw)
    }
}

/// Parsed record header (CELL, REFR, STAT, TES4, etc.).
#[derive(Debug, Clone)]
pub struct RecordHeader {
    pub record_type: [u8; 4],
    pub data_size: u32,
    pub flags: u32,
    pub form_id: u32,
    /// The record's form version: the `u16` at offset 20 of any 24-byte record header (Skyrim and later, and
    /// FO3 / FNV). `0` only on Oblivion, whose 20-byte header carries none. FO3 / FNV
    /// store a small value there (13 to 15 over the first 3 MB of `FalloutNV.esm`) that nothing keys on, so a
    /// `form_version == 0` test does not mean "before Skyrim". Layouts that moved with the version (the
    /// `PSDT` month byte, form version 122) read it from here.
    pub form_version: u16,
}

impl RecordHeader {
    /// "Visible When Distant" / "Has Distant LOD" (#1731 / LC-D7-02).
    /// Signals the base record should cull its full-resolution model once
    /// a distant-LOD stand-in (Skyrim+/FO4 `.bto`, or Oblivion/FO3/FNV
    /// `DistantLOD` placement) is shown for it, and marks it LOD-eligible
    /// in the first place. See `crates/plugin/src/esm/reader.rs::FLAG_VISIBLE_WHEN_DISTANT`
    /// and `docs/engine/exal.md` §5.4.
    pub fn is_visible_when_distant(&self) -> bool {
        self.flags & FLAG_VISIBLE_WHEN_DISTANT != 0
    }
}

/// Parsed group header (GRUP).
#[derive(Debug, Clone)]
pub struct GroupHeader {
    pub label: [u8; 4],
    pub group_type: u32,
    /// Total size including this header.
    pub total_size: u32,
}

/// A sub-record within a record.
#[derive(Debug, Clone)]
pub struct SubRecord {
    pub sub_type: [u8; 4],
    pub data: Vec<u8>,
}

/// File header data from the TES4 record.
#[derive(Debug)]
pub struct FileHeader {
    pub master_files: Vec<String>,
    /// HEDR `Num Records` (sub-record offset 4). **Not a parse-completeness
    /// gate — its meaning differs by game.** Measured against the full file
    /// walked to EOF with zero walker errors (#3730 / ESM-2026-08-30-D8-02):
    ///
    /// - Oblivion / FO3 / FNV / Skyrim: `record_count == records + groups`
    ///   exactly (1,252,095 / 808,699 / 542,016 / 920,181 — all four match
    ///   to the unit).
    /// - Starfield: `record_count == records + 1` (3,829,247 vs 3,829,246)
    ///   — records only, groups excluded.
    /// - FO4 and FO76: neither formula, and both short by exactly 80,196
    ///   (1,741,853 vs 1,661,657; 5,839,497 vs 5,759,301) against
    ///   `records + groups`. The identical delta across two unrelated files
    ///   is unexplained.
    ///
    /// Two independent walkers agree on the true on-disk counts for every
    /// game with zero errors, which rules out "the FO4/FO76 walk drops
    /// ~80k records" — this is `HEDR.count` semantics, not a walk defect.
    /// The only production consumer today is a `log::info!` in
    /// `parse_esm_with_load_order`; do not build a completeness assertion
    /// on this field without accounting for the per-game formula above.
    pub record_count: u32,
    /// HEDR `Version` f32 (sub-record offset 0). 0.0 when absent (synthetic
    /// test fixtures often omit HEDR). Feed into [`GameKind::from_header`].
    pub hedr_version: f32,
    /// TES4 record-header version word (24-byte headers, offsets 20..22).
    /// FO4 masters/plugins use 131 while FO3/FNV use 2, which disambiguates
    /// FO4's common HEDR 0.95 from FO3's nearby 0.94.
    pub record_version: u16,
    /// TES4 record flag bit `0x80` (Localized). When set, Skyrim+
    /// plugins encode FULL / DESC / RNAM / etc. as a 4-byte u32
    /// reference into companion `Strings/*.{STRINGS,DLSTRINGS,ILSTRINGS}`
    /// files rather than inline z-strings. Downstream record parsers
    /// consult the thread-local `CURRENT_PLUGIN_LOCALIZED` flag
    /// (`records/common.rs`) when decoding those sub-records so a
    /// 4-byte payload becomes a `"<lstring 0xNNNNNNNN>"` placeholder
    /// instead of 3-character UTF-8 garbage. See audit S6-03 / #348.
    pub localized: bool,
    /// TES4 record flag for "Light Master" (ESL) — **which bit that is
    /// depends on the game** (#4639, decoded per game in
    /// [`Self::read_file_header`]'s per-game table):
    ///
    /// - Skyrim SE & FO4: `0x0200`. When set, this plugin shares the
    ///   `0xFE` top-byte load-order space with every other ESL: its forms
    ///   are addressed as `0xFE` + a 12-bit load-order sub-index + a
    ///   12-bit object id, rather than a full-byte mod-index + 24-bit
    ///   object id. The load-order builder turns this into a
    ///   [`GlobalSlot::Light`] so [`FormIdRemap`] decodes the plugin's
    ///   forms (and references to ESL masters) correctly.
    /// - Starfield: `0x0100` is the small-master bit (16 official masters
    ///   carry it, e.g. Constellation.esm at 0x181); `0x0200` is *Update*
    ///   and must NOT be read as ESL there.
    /// - Oblivion, FO3/FNV, Skyrim LE, FO76: no light-master support at
    ///   all (xEdit `wbIsLightSupported` = SSE / FO4 / SF1) — the flag is
    ///   never set for them, whatever the bits say.
    ///
    /// The decode path is exercised on stock content: a stock Anniversary
    /// Edition install ships three ESL-flagged plugins, one of them
    /// (`_ResourcePack.esl`, 374 records, 3-entry MAST list) base-game
    /// content rather than third-party or Creation Club (measured
    /// 2026-08-30, SK-D4-02). This is not a mod-only code path.
    /// See SK-D4-03 / #1554.
    pub light_master: bool,
    /// #4639 — TES4 record flag `0x0400` on **Starfield only**: the
    /// medium-master bit (SFBGS003/SFBGS006/kgcdoom/neonvertigo carry it).
    /// A medium master shares the `0xFD` top-byte space with an 8-bit
    /// load-order sub-index + a 16-bit object id ([`GlobalSlot::Medium`]).
    /// On every other game `0x400` is unrelated and this stays false.
    pub medium_master: bool,
    /// The TES4 record's flags as written. `light_master` and `medium_master` read them as the file's own header
    /// game would; a profile reads them as the profile's game instead ([`ProfileGame`], LMC-REC-009).
    pub record_flags: u32,
}

/// The game a plugin profile is loaded as (PRD legacy-mod-compatibility LMC-REC-009): the base master's game, and
/// whether that game has light plugins. Every plugin of the profile is read in this game's dialect, and its TES4
/// light and medium bits are read as this game defines them, whatever game the plugin's own header bands as; xEdit
/// does the same, testing a file's light bit against the game it is loaded as (`TwbMainRecordStructFlags.IsLight`:
/// `gcLightPlugins in aGameDef.Capabilities` and the game's `LightFlag`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileGame {
    pub kind: GameKind,
    /// Skyrim SE, Fallout 4 and Starfield have light plugins (xEdit `wbIsLightSupported` = SSE / FO4 / SF1).
    pub light_plugins: bool,
}

impl ProfileGame {
    /// The profile game a master with this header game and HEDR version names. Skyrim LE and SE are one
    /// [`GameKind`]; only SE has light plugins, and only SE stamps HEDR 1.6 and above (LE stamps 0.94).
    pub fn of_header(kind: GameKind, hedr_version: f32) -> Self {
        let light_plugins = match kind {
            GameKind::Starfield | GameKind::Fallout4 => true,
            GameKind::Skyrim => hedr_version >= 1.6,
            _ => false,
        };
        Self { kind, light_plugins }
    }

    /// Whether TES4 record flags `flags` mark a light (small) plugin in this game: `0x100` on Starfield, where
    /// `0x200` is *Update*, and `0x200` on Skyrim SE and Fallout 4 (#4639).
    pub fn is_light(self, flags: u32) -> bool {
        let bit = if self.kind == GameKind::Starfield { 0x0100 } else { 0x0200 };
        self.light_plugins && flags & bit != 0
    }

    /// Whether TES4 record flags `flags` mark a medium plugin: Starfield's `0x400`, unrelated on every other game.
    pub fn is_medium(self, flags: u32) -> bool {
        self.kind == GameKind::Starfield && flags & 0x0400 != 0
    }
}

impl<'a> EsmReader<'a> {
    /// Create a reader, auto-detecting the game variant from the file
    /// header. Oblivion gets 20-byte record/group headers; everything
    /// else gets 24. See [`EsmVariant::detect`].
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            variant: EsmVariant::detect(data),
            form_id_remap: None,
            record_type_trace: None,
            opaque: None,
            keep_navmesh_bodies: false,
            game: None,
            backed_plugin: None,
            release: None,
        }
    }

    /// A reader over a mapped plugin that releases the pages it has passed as it walks (MRS-IDX-008): a parse holds
    /// about one step of the file, not all of it. It reads the same bytes as [`Self::new`] over the file's slice; a
    /// walker that borrows a passed range again takes a fault, not different data.
    pub fn over_file(file: &'a PluginFile) -> Self {
        let mut reader = Self::new(file.bytes());
        reader.release = Some(ReleaseBehind { file, mark: 0, next: file.release_step() });
        reader
    }

    /// Create a reader with an explicit variant — used by the unit
    /// tests which build synthetic 24-byte records regardless of game.
    pub fn with_variant(data: &'a [u8], variant: EsmVariant) -> Self {
        Self {
            data,
            pos: 0,
            variant,
            form_id_remap: None,
            record_type_trace: None,
            opaque: None,
            keep_navmesh_bodies: false,
            game: None,
            backed_plugin: None,
            release: None,
        }
    }

    /// Release the file pages behind the position once a step of the file has been read past them.
    #[inline]
    fn release_behind(&mut self) {
        if let Some(behind) = &mut self.release
            && self.pos >= behind.next
        {
            behind.mark = behind.file.release(behind.mark, self.pos);
            behind.next = self.pos + behind.file.release_step();
        }
    }

    /// Install a FormID mod-index remap — call once, before walking
    /// records, when this reader is loading a plugin in a multi-plugin
    /// load order. See [`FormIdRemap`] for the rules. See #445.
    pub fn set_form_id_remap(&mut self, remap: FormIdRemap) {
        self.form_id_remap = Some(Arc::new(remap));
    }

    /// Trace remapped record identities as existing parsers consume headers.
    pub fn enable_record_type_trace(&mut self) -> Rc<RefCell<RecordTypeTrace>> {
        let trace = Rc::new(RefCell::new(RecordTypeTrace::default()));
        self.record_type_trace = Some(Rc::clone(&trace));
        trace
    }

    /// Gather the sub-records the parsers do not decode, for `game`, from here on (LMC-REC-010). A record a parser reads
    /// keeps the sub-records `data/decoded_subrecords.toml` does not list for its type; a record or group nobody reads is
    /// kept whole. Costs a table lookup per sub-record, so only a plugin that is not the game's own master asks for it.
    pub fn enable_opaque_collection(&mut self, game: GameKind) {
        self.opaque = Some(OpaqueCollector::new(game));
    }

    /// Whether the index keeps undecoded navmesh bodies (MRS-IDX-001); see
    /// [`super::records::ParseOptions::keep_navmesh_bodies`].
    pub fn set_keep_navmesh_bodies(&mut self, keep: bool) {
        self.keep_navmesh_bodies = keep;
    }

    pub fn keeps_navmesh_bodies(&self) -> bool {
        self.keep_navmesh_bodies
    }

    /// The opaque sub-records gathered so far, by (remapped) form ID; empty when collection was never enabled.
    pub fn take_opaque(&mut self) -> HashMap<u32, OpaqueRecord> {
        self.opaque.take().map(OpaqueCollector::into_records).unwrap_or_default()
    }

    /// Get a clone of the installed FormID remap (if any).
    /// Used by parsers to remap cross-record FormID references.
    pub fn get_form_id_remap(&self) -> Option<FormIdRemap> {
        self.form_id_remap.as_deref().cloned()
    }

    /// The installed FormID remap, shared: a record that keeps its stored bytes to decode
    /// later (a `LAND`, MRS-IDX-003) holds this instead of a copy per record.
    pub fn shared_form_id_remap(&self) -> Option<Arc<FormIdRemap>> {
        self.form_id_remap.clone()
    }

    /// Install a FormID remap another reader already holds, without a copy: the locator decodes each record
    /// it is asked for with the plugin's one remap.
    pub fn set_shared_form_id_remap(&mut self, remap: Option<Arc<FormIdRemap>>) {
        self.form_id_remap = remap;
    }

    /// The record's data section as stored, from the reader's position: what
    /// [`split_record_payload`] reads. `None` when the file ends first. Does not advance.
    pub(crate) fn record_payload(&self, header: &RecordHeader) -> Option<&'a [u8]> {
        self.data.get(self.pos..self.pos.checked_add(header.data_size as usize)?)
    }

    /// Apply the installed FormID remap (if any) to a raw plugin-local
    /// u32. Callsite-agnostic: use this anywhere a sub-record field
    /// carries a cross-record FormID reference (REFR.NAME, XOWN, XLOC,
    /// etc.) so cross-plugin references stay valid. Identity when no
    /// remap is set. See #445.
    pub fn remap_form_id(&self, raw: u32) -> u32 {
        self.form_id_remap
            .as_ref()
            .map_or(raw, |remap| remap.remap(raw))
    }

    pub fn variant(&self) -> EsmVariant {
        self.variant
    }

    /// Record the game the file header was detected as, so a walker that builds
    /// per-game layouts deep in a group (the `DOOR` sound tags, #7098) can read it.
    pub fn set_game(&mut self, game: GameKind) {
        self.game = Some(game);
    }

    /// The game [`EsmReader::set_game`] recorded, or `None` when no walk has stamped one.
    pub fn game(&self) -> Option<GameKind> {
        self.game
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    /// Say that a decoder backs this plugin, at load-order index `index` (see the field).
    pub fn set_backed_plugin(&mut self, index: Option<u16>) {
        self.backed_plugin = index;
    }

    /// Where the record whose header starts at `offset` can be decoded from again;
    /// [`super::cell::RefSource::NONE`] when no decoder backs this plugin.
    pub fn source_at(&self, offset: usize) -> super::cell::RefSource {
        match self.backed_plugin {
            Some(plugin) => super::cell::RefSource::at(plugin, offset),
            None => super::cell::RefSource::NONE,
        }
    }

    /// #5819 — the bounded recursive GRUP walk the census/probe examples
    /// each hand-rolled (22 unbounded copies that stack-overflow a census
    /// run on a corrupt ESM). Calls `f(header, subs)` for every record
    /// whose type matches `want` (`None` = every record), recursing into
    /// nested groups through `bounded_group_content_end` — the same
    /// depth-checked engine `extract_records` uses. Reads to `end`
    /// (typically `reader.remaining()`-relative or the file length);
    /// call at a record/group boundary.
    pub fn for_each_record(
        &mut self,
        end: usize,
        want: Option<&[u8; 4]>,
        mut f: impl FnMut(&RecordHeader, Vec<SubRecord>),
    ) -> Result<()> {
        self.walk_records(end, 0, &mut |reader, header| {
            if want.is_none_or(|want| &header.record_type == want) {
                let subs = reader.read_sub_records(header)?;
                f(header, subs);
            } else {
                reader.skip_record(header);
            }
            Ok(())
        })
    }

    /// [`Self::for_each_record`] for the record headers alone: `f(header)` for every record, its sub-records skipped
    /// unread (LMC-ID-008's object-space count reads only FormIDs).
    pub fn for_each_record_header(&mut self, end: usize, mut f: impl FnMut(&RecordHeader)) -> Result<()> {
        self.walk_records(end, 0, &mut |reader, header| {
            f(header);
            reader.skip_record(header);
            Ok(())
        })
    }

    /// The bounded walk both visits share: every record to `end`, recursing into groups through the depth-checked
    /// `bounded_group_content_end`; `visit` reads or skips each record's body.
    fn walk_records(
        &mut self,
        end: usize,
        depth: u32,
        visit: &mut impl FnMut(&mut EsmReader<'a>, &RecordHeader) -> Result<()>,
    ) -> Result<()> {
        while self.position() < end && self.remaining() > 0 {
            if self.is_group() {
                let sub_group = self.read_group_header()?;
                let Some(sub_end) = self.bounded_group_content_end(&sub_group, depth, end, "for_each_record") else {
                    continue;
                };
                self.walk_records(sub_end, depth + 1, visit)?;
                continue;
            }
            let header = self.read_record_header()?;
            visit(self, &header)?;
        }
        Ok(())
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn skip(&mut self, n: usize) {
        self.pos += n;
    }

    /// Peek at the next 4 bytes without advancing.
    pub fn peek_type(&self) -> Option<[u8; 4]> {
        if self.pos + 4 <= self.data.len() {
            Some([
                self.data[self.pos],
                self.data[self.pos + 1],
                self.data[self.pos + 2],
                self.data[self.pos + 3],
            ])
        } else {
            None
        }
    }

    /// Check if the next record is a GRUP.
    pub fn is_group(&self) -> bool {
        self.peek_type() == Some(*b"GRUP")
    }

    /// Read a record header (20 bytes on Oblivion, 24 on FO3+).
    pub fn read_record_header(&mut self) -> Result<RecordHeader> {
        self.release_behind();
        let header_size = self.variant.record_header_size();
        ensure!(self.remaining() >= header_size, "Truncated record header");
        let record_type = self.read_bytes_4();
        let data_size = self.read_u32();
        let flags = self.read_u32();
        let form_id_raw = self.read_u32();
        // Trailing metadata: Oblivion = 4 bytes (vc_info); FO3+ = 8 bytes
        // (vc_info + unknown + version + unknown). Only the form version of the 8-byte layout is read
        // (offset 20: the u16 after the u32 version-control info); the rest is skipped.
        let form_version = if header_size >= 24 && self.remaining() >= header_size - 16 {
            self.skip(4);
            let version = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
            self.skip(header_size - 16 - 4);
            version
        } else {
            self.skip(header_size - 16);
            0
        };
        // #445 — remap the record's own FormID through the installed
        // load-order so multi-plugin maps stay collision-free. No-op
        // when no remap is set (single-plugin load).
        let form_id = self.remap_form_id(form_id_raw);
        if form_id != 0
            && let Some(trace) = &self.record_type_trace {
                let mut trace = trace.borrow_mut();
                if flags & FLAG_DELETED != 0 {
                    trace.record_types.remove(&form_id);
                    if trace.partial_records.remove(&form_id) {
                        trace.partial_form_payloads.remove(form_id);
                    }
                    trace.deleted_records.insert(form_id);
                } else {
                    trace.deleted_records.remove(&form_id);
                    trace.record_types.insert(form_id, record_type);
                    if flags & FLAG_PARTIAL_FORM != 0 {
                        if !trace.partial_records.insert(form_id) {
                            trace.partial_form_payloads.remove(form_id);
                        }
                    } else if trace.partial_records.remove(&form_id) {
                        trace.partial_form_payloads.remove(form_id);
                    }
                }
            }
        Ok(RecordHeader {
            record_type,
            data_size,
            flags,
            form_id,
            form_version,
        })
    }

    /// Read a group header (20 bytes on Oblivion, 24 on FO3+). Caller
    /// must verify `peek_type() == "GRUP"` first.
    pub fn read_group_header(&mut self) -> Result<GroupHeader> {
        self.release_behind();
        let header_size = self.variant.group_header_size();
        ensure!(self.remaining() >= header_size, "Truncated group header");
        let typ = self.read_bytes_4();
        ensure!(
            &typ == b"GRUP",
            "Expected GRUP, got {:?}",
            std::str::from_utf8(&typ)
        );
        let total_size = self.read_u32();
        let label = self.read_bytes_4();
        let group_type = self.read_u32();
        // Trailing metadata: Oblivion = 4 bytes (stamp); FO3+ = 8 bytes
        // (stamp + unknown + version + unknown).
        self.skip(header_size - 16);
        Ok(GroupHeader {
            label,
            group_type,
            total_size,
        })
    }

    /// Read the sub-records within a record's data section.
    ///
    /// If the record is compressed (FLAG_COMPRESSED), decompresses first. When opaque collection is on, the ones no
    /// parser decodes for this record type are noted (LMC-REC-010).
    pub fn read_sub_records(&mut self, header: &RecordHeader) -> Result<Vec<SubRecord>> {
        let subs = self.decode_sub_records(header)?;
        if header.form_id != 0
            && matches!(&header.record_type, b"CELL" | b"DIAL" | b"WRLD")
            && self.game.is_some_and(|game| carries_partial_fields(game, header.flags))
            && let Some(trace) = &self.record_type_trace
        {
            let carried = subs.iter().filter(|sub| {
                // The WRLD decoder recognizes these members only as pairs
                // of coordinates. Starfield component data also uses a
                // four-byte NAM9 that does not author world bounds.
                !(&header.record_type == b"WRLD"
                    && matches!(&sub.sub_type, b"NAM0" | b"NAM9")
                    && sub.data.len() < 8)
            });
            trace.borrow_mut().partial_form_payloads.fields.insert(
                header.form_id,
                carried.map(|sub| sub.sub_type).collect(),
            );
        }
        if let Some(collector) = self.opaque.as_mut()
            && header.flags & FLAG_DELETED == 0
        {
            collector.note_read(header.record_type, header.form_id, &subs);
        }
        Ok(subs)
    }

    pub(crate) fn defer_partial_exterior_cell(&mut self, cell: super::cell::CellData) {
        if let Some(trace) = &self.record_type_trace {
            trace.borrow_mut().partial_form_payloads.unkeyed_cells.insert(cell.form_id, cell);
        }
    }

    /// [`Self::read_sub_records`] without the opaque bookkeeping.
    fn decode_sub_records(&mut self, header: &RecordHeader) -> Result<Vec<SubRecord>> {
        let compressed = header.flags & FLAG_COMPRESSED != 0;
        let size = header.data_size as usize;
        if compressed {
            ensure!(size >= 4, "Compressed record too small");
        }
        ensure!(
            self.remaining() >= size,
            if compressed { "Truncated compressed data" } else { "Truncated record data" }
        );
        let payload = &self.data[self.pos..self.pos + size];
        // Past the record before anything can fail, so a bad body costs that record and no more.
        self.pos += size;
        split_record_payload(payload, compressed, header.form_id)
    }

    /// Skip a record's data section without parsing. With opaque collection on, nobody decodes what is skipped, so all
    /// of it is noted (LMC-REC-010).
    pub fn skip_record(&mut self, header: &RecordHeader) {
        if self.opaque.is_some() && header.flags & FLAG_DELETED == 0 {
            let start = self.pos;
            if let Ok(subs) = self.decode_sub_records(header)
                && let Some(collector) = self.opaque.as_mut()
            {
                collector.note_skipped(header.record_type, header.form_id, &subs);
            }
            self.pos = start;
        }
        self.pos += header.data_size as usize;
    }

    /// Skip a group's remaining content. `total_size` in the group
    /// header includes the (20- or 24-byte) header that the caller has
    /// already read, so subtract the variant's header size to get the
    /// remaining content length.
    ///
    /// **Unclamped by construction** — it advances by the child's own
    /// declared size with no reference to any parent bound. A walker
    /// that already holds a parent-clamped end for the group (the
    /// `sub_end` every `bounded_group_content_end` caller computes)
    /// must seek there with [`Self::seek_to`] instead, so a crafted
    /// child GRUP declaring more bytes than its parent has left cannot
    /// move the cursor past the parent's boundary. #4644 — the recurse
    /// arms were clamped by #3721/#4076; the skip arms are this issue's.
    pub fn skip_group(&mut self, header: &GroupHeader) {
        let end = self.pos + self.group_content_len(header);
        if self.opaque.is_some() {
            self.note_skipped_content(end, 0);
        }
        self.pos = end;
    }

    /// Note every record under the skipped group content up to `end` as opaque (LMC-REC-010). The records are read
    /// without the record-type trace: nobody consumes them, so they are not forms the fold carried.
    ///
    /// #7404 — the descent honours [`MAX_GRUP_NESTING_DEPTH`] like every other self-recursive GRUP walker (#3237,
    /// #3503): a crafted plugin of nested empty GRUPs otherwise recursed once per 24 bytes and overflowed the stack.
    /// `depth` counts from the skipped group, since `skip_group` is not told its caller's depth; the stack stays
    /// bounded by the caller's cap plus this one. A group past the cap is skipped, its records not noted.
    fn note_skipped_content(&mut self, end: usize, depth: u32) {
        let trace = self.record_type_trace.take();
        while self.pos < end.min(self.data.len()) {
            if self.is_group() {
                let Ok(group) = self.read_group_header() else { break };
                let Some(group_end) = self.bounded_group_content_end(&group, depth, end, "opaque collector") else {
                    continue;
                };
                self.note_skipped_content(group_end, depth + 1);
                self.pos = group_end;
            } else {
                let Ok(header) = self.read_record_header() else { break };
                self.skip_record(&header);
            }
        }
        self.record_type_trace = trace;
    }

    /// Advance to an absolute byte offset, saturating at the buffer end.
    /// The clamp-aware sibling of [`Self::skip_group`] for walkers that
    /// hold a parent-bounded `sub_end` (#4644). Callers pass a
    /// monotonically forward offset (a `pos + content_len` clamped to a
    /// parent end that the caller's own loop condition guarantees is
    /// past `pos`), so this never seeks backward.
    pub fn seek_to(&mut self, pos: usize) {
        self.pos = pos.min(self.data.len());
    }

    /// Remaining content length for a group the caller has just read.
    /// Equivalent to `total_size - group_header_size`, variant-aware.
    pub fn group_content_len(&self, header: &GroupHeader) -> usize {
        (header.total_size as usize).saturating_sub(self.variant.group_header_size())
    }

    /// Absolute byte offset of the end of a group's content. The caller
    /// must have already consumed the group header — `position()` is
    /// expected to sit at the first byte of the content. Replaces the
    /// error-prone `reader.position() + total_size - 24` pattern, which
    /// bakes in a Tes5Plus header size and breaks on Oblivion's 20-byte
    /// group header (#391).
    ///
    /// **A self-recursive walker must not call this** — it has no nesting
    /// bound, so a crafted plugin of nested minimal GRUPs drives the
    /// recursion until the native stack aborts the process (an uncatchable
    /// crash, not a `Result`). Use [`Self::bounded_group_content_end`] and
    /// thread a `depth` parameter, the `_inner(…, depth: u32)` shape every
    /// recursive walker in `esm/` follows. This stays available for the
    /// non-recursive top-level dispatch loops (`records/mod.rs`,
    /// `parse_wrld_group`) and for tests, which enter a group exactly once.
    /// #3237 established the guard; #3503 is what it cost to have eight
    /// walkers keep calling this one.
    ///
    /// **The whitelist covers nesting depth only.** It says a non-recursive
    /// top-level loop enters a group exactly once, which is the *how-deep*
    /// half of the contract. It says nothing about *how far* — a whitelisted
    /// caller that recurses into the group it just measured still owes its
    /// child the `.min(parent_end)` clamp [`Self::bounded_group_content_end`]
    /// applies. `parse_wrld_group` read as exempt on the strength of this
    /// wording while being exactly that case, and spent #3721 unclamped
    /// because of it (#4076); it now clamps at the call site.
    pub fn group_content_end(&self, header: &GroupHeader) -> usize {
        self.pos + self.group_content_len(header)
    }

    /// Return the end offset for a group a recursive walker may enter, or
    /// skip its body when the shared nesting ceiling has been reached.
    ///
    /// `depth` is the caller's current recursive depth; the just-read group
    /// would occupy the next level. Centralising the guard keeps every GRUP
    /// walker on the same boundary and makes future recursive walkers harder
    /// to add without noticing the safety contract.
    ///
    /// `parent_end` is the caller's own content-end bound (the `end` every
    /// walker already loops against) — the returned end is clamped to it, so
    /// a corrupt or hostile child GRUP declaring a `total_size` larger than
    /// its parent's remaining content can never make the recursive call walk
    /// past the parent's own boundary into a sibling group or the next
    /// top-level record. The nesting-depth guard above bounds *how deep* a
    /// walker recurses; this bounds *how far* each level can read. (#3721)
    pub(crate) fn bounded_group_content_end(
        &mut self,
        header: &GroupHeader,
        depth: u32,
        parent_end: usize,
        walker: &str,
    ) -> Option<usize> {
        if depth >= MAX_GRUP_NESTING_DEPTH {
            log::warn!(
                "{walker}: skipping GRUP type {} at nesting depth {} (limit {})",
                header.group_type,
                depth.saturating_add(1),
                MAX_GRUP_NESTING_DEPTH,
            );
            // #4644 — clamp the skip to the parent's own bound, matching
            // the `Some` branch's `.min(parent_end)`: refusing to descend
            // into a child must not let its declared size move the cursor
            // past the parent's boundary either.
            self.seek_to((self.pos + self.group_content_len(header)).min(parent_end));
            None
        } else {
            Some(self.group_content_end(header).min(parent_end))
        }
    }

    /// Parse the TES4 file header record.
    pub fn read_file_header(&mut self) -> Result<FileHeader> {
        let header_start = self.position();
        let header = self.read_record_header()?;
        ensure!(
            &header.record_type == b"TES4",
            "ESM file must start with TES4 record, got {:?}",
            std::str::from_utf8(&header.record_type),
        );

        // Bit 0x80 in the TES4 record flags is the "Localized" flag
        // Skyrim+ sets on plugins whose FULL/DESC/etc. sub-records
        // carry 4-byte lstring-table u32 indices instead of inline
        // z-strings. Capture once so downstream record parsers can
        // route string decoding through the lstring helper. See
        // audit S6-03 / #348.
        let localized = header.flags & 0x80 != 0;
        let record_version = if self.variant == EsmVariant::Tes5Plus {
            u16::from_le_bytes([self.data[header_start + 20], self.data[header_start + 21]])
        } else {
            0
        };

        let subs = self.read_sub_records(&header)?;
        let mut masters = Vec::new();
        let mut record_count = 0;
        let mut hedr_version = 0.0f32;

        for sub in &subs {
            match &sub.sub_type {
                b"HEDR" if sub.data.len() >= 12 => {
                    hedr_version =
                        f32::from_le_bytes([sub.data[0], sub.data[1], sub.data[2], sub.data[3]]);
                    record_count =
                        u32::from_le_bytes([sub.data[4], sub.data[5], sub.data[6], sub.data[7]]);
                }
                b"MAST" => {
                    // Null-terminated string. #7594 — decoded as the load-order importer decodes a plugin name
                    // (UTF-8, else Windows-1252): a lossy decode turns a cp1252 `é` into U+FFFD, a name no file
                    // carries, so the master would never match and its dependents would be disabled as missing it.
                    let name = sub.data.split(|&b| b == 0).next().unwrap_or(&sub.data);
                    masters.push(super::strings_table::decode_entry(name));
                }
                _ => {}
            }
        }

        // #4639 — the light/medium-master bits are per-game, not a
        // lineage-wide `0x0200` (xEdit `wbInterface.pas:20575-20592`:
        // `IsLight` tests $100 on Starfield, $200 otherwise, and
        // `IsUpdate` is $200 on Starfield; `wbIsLightSupported` =
        // SSE / FO4 / SF1 only). The decode therefore runs AFTER the
        // HEDR walk above — `GameKind::from_header` needs the version
        // the sub-records just supplied.
        //
        // Pre-fix, every game tested `0x0200`, which (a) mis-filed every
        // Starfield "Update" plugin into 0xFE light space with its object
        // ids truncated to 12 bits, and (b) left the real Starfield
        // small-master bit (`0x100`, carried by 16 official masters)
        // unread — each took one of the 254 regular slots instead, and
        // `allocate_global_slot` hard-errors past `0xFD`.
        // The file read as its own game; a profile re-reads `record_flags` as the profile's game (LMC-REC-009).
        let own = ProfileGame::of_header(GameKind::from_header(self.variant, hedr_version, record_version), hedr_version);
        let light_master = own.is_light(header.flags);
        let medium_master = own.is_medium(header.flags);

        Ok(FileHeader {
            master_files: masters,
            record_count,
            hedr_version,
            record_version,
            localized,
            light_master,
            medium_master,
            record_flags: header.flags,
        })
    }

    // ── Primitives ──────────────────────────────────────────────────

    fn read_u32(&mut self) -> u32 {
        let v = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        v
    }

    fn read_bytes_4(&mut self) -> [u8; 4] {
        let v = [
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ];
        self.pos += 4;
        v
    }
}

/// The sub-records of a record's data section as it is stored: `payload` is the `data_size`
/// bytes after the header, a 4-byte inflated size and a zlib stream when `compressed`
/// ([`FLAG_COMPRESSED`]). The one decoder for a record read from the file and for one whose
/// stored bytes a parser kept to decode later (`LAND`, MRS-IDX-003), so the two cannot differ.
pub(crate) fn split_record_payload(payload: &[u8], compressed: bool, form_id: u32) -> Result<Vec<SubRecord>> {
    let inflated;
    let raw_data: &[u8] = if compressed {
        // First 4 bytes = uncompressed size, rest is zlib.
        ensure!(payload.len() >= 4, "Compressed record too small");
        let decompressed_size = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
        let compressed = &payload[4..];
        let compressed_len = compressed.len();
        // #3399 — `decompressed_size` is the record's own 4-byte
        // prefix: attacker-controlled over the full u32 range, and
        // previously fed straight to `Vec::with_capacity` (a lone
        // `0xFFFFFFFF` bought a 4 GiB reservation) while
        // `read_to_end` inflated with no output limit at all (a
        // 100 MB record at DEFLATE's ~1000:1 reaches ~100 GB and
        // takes the process down on allocation failure — not an
        // `Err` any caller can handle). Bound both against the one
        // quantity the file cannot inflate for free: its own
        // compressed length.
        let ceiling = record_inflation_ceiling(compressed_len);
        ensure!(
            decompressed_size <= ceiling,
            "Compressed record {:08X} declares {} uncompressed bytes from {} compressed — over the {} ceiling; plugin is corrupt or hostile",
            form_id,
            decompressed_size,
            compressed_len,
            ceiling,
        );
        // The bounded zlib inflate is shared with the archive readers
        // (`byroredux_bsa::inflate_bounded_zlib`, #7100): the decoder is
        // held to `take(declared + 1)` so a prefix that lies downward is
        // rejected, a short decode stays `Ok`, and a well-formed DEFLATE
        // stream behind a corrupt Adler-32 trailer (FalloutNV.esm LAND
        // 0x00150FC0, #3720) is recovered as raw DEFLATE only on an exact
        // length match. One copy, so a change to the bomb bound or the
        // recovery cannot reach the archives and miss the plugins.
        inflated = byroredux_bsa::inflate_bounded_zlib(
            compressed,
            decompressed_size,
            &format!("ESM record {:08X}", form_id),
        )
        .map_err(|e| anyhow::anyhow!("Compressed record {:08X}: {e}", form_id))?;
        &inflated
    } else {
        payload
    };

    // Parse sub-records from the (possibly decompressed) data.
    let mut sub_pos = 0;
    let mut subs = Vec::new();
    while sub_pos + 6 <= raw_data.len() {
        let sub_type = [
            raw_data[sub_pos],
            raw_data[sub_pos + 1],
            raw_data[sub_pos + 2],
            raw_data[sub_pos + 3],
        ];
        let sub_size =
            u16::from_le_bytes([raw_data[sub_pos + 4], raw_data[sub_pos + 5]]) as usize;
        sub_pos += 6;

        // XXXX extended-size override — used when a sub-record's data
        // exceeds 0xFFFF bytes (e.g. WRLD OFST in FalloutNV.esm). The
        // XXXX sub-record itself carries a 4-byte u32 payload whose
        // value is the TRUE data-byte count for the immediately
        // following sub-record; that record's own 2-byte size field is
        // meaningless and ignored.
        if &sub_type == b"XXXX" {
            if sub_size != 4 || sub_pos + 4 > raw_data.len() {
                break; // malformed — XXXX payload must be exactly 4 bytes
            }
            let extended_size = u32::from_le_bytes([
                raw_data[sub_pos],
                raw_data[sub_pos + 1],
                raw_data[sub_pos + 2],
                raw_data[sub_pos + 3],
            ]) as usize;
            sub_pos += 4; // consume the XXXX payload

            // Read the oversized sub-record header (4-byte type + 2-byte
            // size field — the size field is ignored; we use extended_size).
            if sub_pos + 6 > raw_data.len() {
                break;
            }
            let next_type = [
                raw_data[sub_pos],
                raw_data[sub_pos + 1],
                raw_data[sub_pos + 2],
                raw_data[sub_pos + 3],
            ];
            sub_pos += 6; // skip type (4 B) + ignored 2-byte size field

            if sub_pos + extended_size > raw_data.len() {
                break; // truncated oversized sub-record
            }
            let data = raw_data[sub_pos..sub_pos + extended_size].to_vec();
            sub_pos += extended_size;
            subs.push(SubRecord {
                sub_type: next_type,
                data,
            });
            continue;
        }

        if sub_pos + sub_size > raw_data.len() {
            // Tolerate truncated final sub-record.
            break;
        }
        let data = raw_data[sub_pos..sub_pos + sub_size].to_vec();
        sub_pos += sub_size;
        subs.push(SubRecord { sub_type, data });
    }

    Ok(subs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a synthetic Tes5Plus (24-byte header) record.
    fn build_record(typ: &[u8; 4], form_id: u32, sub_records: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        build_record_for(EsmVariant::Tes5Plus, typ, form_id, sub_records)
    }

    /// Build a synthetic record with explicit variant — Oblivion's
    /// 20-byte header has 4 bytes of vc_info padding where the Tes5Plus
    /// layout has 8.
    fn build_record_for(
        variant: EsmVariant,
        typ: &[u8; 4],
        form_id: u32,
        sub_records: &[(&[u8; 4], &[u8])],
    ) -> Vec<u8> {
        // Build sub-record data first.
        let mut sub_data = Vec::new();
        for (sub_type, data) in sub_records {
            sub_data.extend_from_slice(*sub_type);
            sub_data.extend_from_slice(&(data.len() as u16).to_le_bytes());
            sub_data.extend_from_slice(data);
        }

        let mut buf = Vec::new();
        buf.extend_from_slice(typ);
        buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes()); // data_size
        buf.extend_from_slice(&0u32.to_le_bytes()); // flags
        buf.extend_from_slice(&form_id.to_le_bytes());
        // Trailing metadata: 4 bytes for Oblivion, 8 for Tes5Plus.
        buf.resize(buf.len() + (variant.record_header_size() - 16), 0);
        buf.extend_from_slice(&sub_data);
        buf
    }

    /// Build a synthetic Tes5Plus (24-byte header) group.
    fn build_group(label: &[u8; 4], group_type: u32, content: &[u8]) -> Vec<u8> {
        build_group_for(EsmVariant::Tes5Plus, label, group_type, content)
    }

    fn build_group_for(
        variant: EsmVariant,
        label: &[u8; 4],
        group_type: u32,
        content: &[u8],
    ) -> Vec<u8> {
        let total_size = variant.group_header_size() + content.len();
        let mut buf = Vec::new();
        buf.extend_from_slice(b"GRUP");
        buf.extend_from_slice(&(total_size as u32).to_le_bytes());
        buf.extend_from_slice(label);
        buf.extend_from_slice(&group_type.to_le_bytes());
        buf.resize(buf.len() + (variant.group_header_size() - 16), 0);
        buf.extend_from_slice(content);
        buf
    }

    /// Regression: #439 / FO3-3-01. Pin the HEDR → GameKind mapping
    /// against real vanilla master values sampled from disk on
    /// 2026-04-19. Pre-fix FO3's 0.94 routed to Fallout4 and FO4's 1.0
    /// fell through to Fallout3NV, inverting the FO3↔FO4
    /// classification.
    /// Regression: #445 — single-plugin loads (no masters, self-index 0)
    /// must be an exact identity remap so the existing CLI behaviour
    /// and every existing consumer keep seeing the same u32 FormIDs.
    #[test]
    fn form_id_remap_single_plugin_is_identity() {
        let remap = FormIdRemap::regular(0, Vec::new());
        // Self-references (top byte = 0 = master_count) pass through.
        assert_eq!(remap.remap(0x0001_2345), 0x0001_2345);
        assert_eq!(remap.remap(0x00CA_FEBA), 0x00CA_FEBA);
    }

    /// LMC-ID-008 — only a light or medium plugin's own records past its object space are flagged: not its masters'
    /// records, not ids written in the `0xFE` / `0xFD` spaces, and never a regular plugin's.
    #[test]
    fn own_records_past_the_object_space_are_flagged() {
        let light = FormIdRemap { plugin_slot: GlobalSlot::Light(2), master_slots: vec![GlobalSlot::Regular(0)], scheme: Default::default() };
        assert!(light.is_outside_own_object_space(0x0100_1000));
        assert!(!light.is_outside_own_object_space(0x0100_0FFF));
        assert!(!light.is_outside_own_object_space(0x0000_5000), "the master's record");
        assert!(!light.is_outside_own_object_space(0xFE00_1FFF), "written in the light space");
        let medium = FormIdRemap { plugin_slot: GlobalSlot::Medium(1), ..light.clone() };
        assert!(medium.is_outside_own_object_space(0x0101_0000));
        assert!(!medium.is_outside_own_object_space(0x0100_FFFF));
        let regular = FormIdRemap { plugin_slot: GlobalSlot::Regular(1), ..light };
        assert!(!regular.is_outside_own_object_space(0x01FF_FFFF));
    }

    #[test]
    fn form_id_remap_preserves_null_for_light_plugins() {
        let remap = FormIdRemap {
            plugin_slot: GlobalSlot::Light(7),
            master_slots: Vec::new(),
            scheme: Default::default(),
        };
        assert_eq!(remap.remap(0), 0, "NULL must not become 0xFE00_7000");
    }

    /// #7329 — an index past the master list is the plugin's own form, as one
    /// equal to its length is. `GunRunnersArsenal.esm` (one master) authors
    /// `02000800`; passed through, it became HonestHearts' form of that id.
    #[test]
    fn form_id_past_the_master_list_is_the_plugins_own() {
        let gra = FormIdRemap::regular(5, vec![0]);
        assert_eq!(gra.remap(0x0200_0800), gra.remap(0x0100_0800));
        assert_eq!(gra.remap(0x0200_0800), 0x0500_0800);
        assert_eq!(gra.remap(0xFE12_3456), 0x0512_3456);

        // A master-less file: vanilla `Oblivion.esm` prefixes a few of its own
        // forms 0x01.
        let base = FormIdRemap::regular(0, Vec::new());
        assert_eq!(base.remap(0x0100_0ABC), 0x0000_0ABC);

        // A light plugin's slot takes the form the same way.
        let light = FormIdRemap { plugin_slot: GlobalSlot::Light(2), ..gra.clone() };
        assert_eq!(light.remap(0x0200_0800), light.remap(0x0100_0800));

        // The two non-forms stay as authored.
        assert_eq!(gra.remap(0), 0);
        assert_eq!(gra.remap(u32::MAX), u32::MAX);
    }

    /// Two-plugin load: Anchorage.esm depends on Fallout3.esm.
    /// Anchorage's own new forms land in the global slot for Anchorage
    /// (plugin_index=1), and its references to Fallout3 statics pass
    /// through unchanged (mod_index 0 → master_indices[0] = 0).
    #[test]
    fn form_id_remap_dlc_on_base_routes_self_and_master_correctly() {
        // Anchorage.esm loaded at plugin_index=1 with Fallout3.esm as master 0.
        let remap = FormIdRemap::regular(1, vec![0]);
        // Reference to Fallout3 (mod_index=0, master_indices[0]=0) → unchanged.
        assert_eq!(remap.remap(0x0001_2345), 0x0001_2345);
        // Self-reference (mod_index=1 == master count) → plugin_index=1.
        assert_eq!(remap.remap(0x0101_2345), 0x0101_2345);
    }

    /// Three-plugin collision scenario from the issue: Anchorage and
    /// BrokenSteel both ship form 0x01_012345 in-file. Remapping by
    /// load-order prevents the collision in shared HashMaps.
    #[test]
    fn form_id_remap_two_dlcs_resolve_collision() {
        // Anchorage.esm loaded at plugin_index=1, masters=[0 (Fallout3)].
        let anchorage = FormIdRemap::regular(1, vec![0]);
        // BrokenSteel.esm loaded at plugin_index=2, masters=[0 (Fallout3)].
        let broken_steel = FormIdRemap::regular(2, vec![0]);

        // Both files ship their own 0x01_012345 — the audit's canonical
        // example. Under remap they land in distinct global slots.
        let anchorage_form = anchorage.remap(0x0101_2345);
        let broken_steel_form = broken_steel.remap(0x0101_2345);
        assert_eq!(anchorage_form, 0x0101_2345);
        assert_eq!(broken_steel_form, 0x0201_2345);
        assert_ne!(
            anchorage_form, broken_steel_form,
            "DLC self-refs must not collide after remap — this is the #445 regression"
        );

        // Both files' references to Fallout3 base forms remain unchanged.
        assert_eq!(anchorage.remap(0x00CA_FEBA), 0x00CA_FEBA);
        assert_eq!(broken_steel.remap(0x00CA_FEBA), 0x00CA_FEBA);
    }

    /// A plugin loaded at plugin_index=3 that only declares Fallout3
    /// as master (master_indices=[0]) — self-refs use mod_index=1
    /// in-file but must remap to the plugin's actual load-order slot 3.
    /// Catches the case where the file's MAST count is smaller than
    /// the load-order index.
    #[test]
    fn form_id_remap_rewrites_self_ref_to_load_order_index() {
        let remap = FormIdRemap::regular(3, vec![0]);
        // mod_index 1 == num_masters → self → plugin_index=3.
        assert_eq!(remap.remap(0x0112_3456), 0x0312_3456);
    }

    /// #6849 — `RecordHeader::form_version` is the `u16` at offset 20 of every
    /// 24-byte header (so FO3 / FNV return their stored value), and `0` only
    /// where the header is Oblivion's 20 bytes.
    #[test]
    fn form_version_is_read_from_every_24_byte_header_and_is_zero_on_oblivion() {
        let mut data = build_record(b"STAT", 0x0100_0001, &[]);
        data[20..22].copy_from_slice(&14u16.to_le_bytes());
        let header = EsmReader::with_variant(&data, EsmVariant::Tes5Plus)
            .read_record_header()
            .unwrap();
        assert_eq!(header.form_version, 14);

        let data = build_record_for(EsmVariant::Oblivion, b"STAT", 0x0100_0001, &[]);
        let header = EsmReader::with_variant(&data, EsmVariant::Oblivion)
            .read_record_header()
            .unwrap();
        assert_eq!(header.form_version, 0);
    }

    /// Record header read returns the remapped FormID on any installed
    /// remap — the integration point where the fix actually lands.
    #[test]
    fn read_record_header_applies_installed_remap() {
        let data = build_record(b"STAT", 0x0112_3456, &[]);
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        reader.set_form_id_remap(FormIdRemap::regular(2, vec![0]));
        let header = reader.read_record_header().unwrap();
        assert_eq!(
            header.form_id, 0x0212_3456,
            "read_record_header must route the top byte through set_form_id_remap (#445)"
        );
    }

    /// Bottom 24 bits of every FormID must be preserved verbatim — only
    /// the mod-index byte changes.
    #[test]
    fn form_id_remap_preserves_local_24_bits() {
        let remap = FormIdRemap::regular(5, vec![0, 1]);
        let local = 0x00AB_CDEF;
        assert_eq!(remap.remap(local) & 0x00FF_FFFF, local);
        assert_eq!(remap.remap(0x01CD_EF12) & 0x00FF_FFFF, 0x00CD_EF12);
        assert_eq!(remap.remap(0x02CD_EF12) & 0x00FF_FFFF, 0x00CD_EF12);
    }

    /// #1554 — `GlobalSlot::compose` decode. Regular slots keep the
    /// 24-bit object id; Light (ESL) slots pack a 12-bit sub-index into
    /// the 0xFE space and keep only the 12-bit ESL object id.
    #[test]
    fn global_slot_compose_decodes_regular_and_light() {
        // Regular: byte index in the top byte, 24-bit object id preserved.
        assert_eq!(GlobalSlot::Regular(3).compose(0x00AB_CDEF), 0x03AB_CDEF);
        // Light: 0xFE | (sub << 12) | (object & 0xFFF).
        assert_eq!(GlobalSlot::Light(5).compose(0x0000_0ABC), 0xFE00_5ABC);
        // ESL object space is 12 bits — anything above 0xFFF is masked off
        // (the higher bits belong to the 12-bit sub-index window).
        assert_eq!(GlobalSlot::Light(0).compose(0x0000_1FFF), 0xFE00_0FFF);
        // Max sub-index (0xFFF) and max object id (0xFFF) fill the space.
        assert_eq!(GlobalSlot::Light(0xFFF).compose(0x0000_0FFF), 0xFEFF_FFFF);
    }

    /// #1554 / SK-D4-03 — an ESL plugin's OWN forms (self-reference,
    /// mod_index == master count) decode into the 0xFE light space at the
    /// plugin's 12-bit sub-index, NOT a flat top-byte index. References to
    /// the ESL's regular masters are unaffected.
    #[test]
    fn form_id_remap_esl_plugin_own_forms_decode_into_light_space() {
        // An ESL at light sub-index 2 with one regular master (byte 0).
        let remap = FormIdRemap {
            plugin_slot: GlobalSlot::Light(2),
            master_slots: vec![GlobalSlot::Regular(0)],
            scheme: Default::default(),
        };
        // Self-ref (mod_index 1 == master count): raw 0x0100_0800 →
        // 0xFE | sub 2 | object 0x800.
        assert_eq!(remap.remap(0x0100_0800), 0xFE00_2800);
        // Reference to the regular master (mod_index 0) stays a byte-0 form.
        assert_eq!(remap.remap(0x0001_2345), 0x0001_2345);
    }

    /// #1554 / SK-D4-03 — a reference FROM any plugin TO an ESL master
    /// decodes into that master's 0xFE light sub-index. This is the
    /// per-master half the flat-top-byte remap got wrong.
    #[test]
    fn form_id_remap_reference_to_esl_master_decodes_into_light_space() {
        // A regular plugin (byte 1) whose master[0] is an ESL at sub 5.
        let remap = FormIdRemap {
            plugin_slot: GlobalSlot::Regular(1),
            master_slots: vec![GlobalSlot::Light(5)],
            scheme: Default::default(),
        };
        // Reference to the ESL master (mod_index 0) → 0xFE | sub 5 | 0xABC.
        assert_eq!(remap.remap(0x0000_0ABC), 0xFE00_5ABC);
        // Self-ref (mod_index 1 == master count) → regular byte 1.
        assert_eq!(remap.remap(0x0112_3456), 0x0112_3456);
    }

    fn starfield(plugin_slot: GlobalSlot, master_slots: Vec<GlobalSlot>) -> FormIdRemap {
        FormIdRemap { plugin_slot, master_slots, scheme: FormIdScheme::Starfield }
    }

    /// #6118 - a small master's own records are `0xFE` + a file-local ordinal
    /// (the number of small masters in its own `MAST`) + 12 bits, and
    /// references to a small master use that master's ordinal among the SMALL
    /// masters. Shapes from `Constellation.esm`, `SFBGS019.esm` and
    /// `SFBGS047.esm`.
    #[test]
    fn starfield_small_master_forms_decode_by_small_ordinal() {
        // Constellation: small at Light(0), masters [Starfield]. Own sub 0.
        let constellation = starfield(GlobalSlot::Light(0), vec![GlobalSlot::Regular(0)]);
        assert_eq!(constellation.remap(0xFE00_001A), 0xFE00_001A);
        // SFBGS019: small at Light(2), masters [Starfield, SFBGS004 (Light 1)].
        // Its own records carry sub 1 (one small master); a reference to
        // SFBGS004 carries sub 0.
        let sfbgs019 = starfield(GlobalSlot::Light(2), vec![GlobalSlot::Regular(0), GlobalSlot::Light(1)]);
        assert_eq!(sfbgs019.remap(0xFE00_1ABC), 0xFE00_2ABC, "own: Light(2)");
        assert_eq!(sfbgs019.remap(0xFE00_0017), 0xFE00_1017, "SFBGS004's: Light(1)");
        assert_eq!(sfbgs019.remap(0x0000_0ABC), 0x0000_0ABC, "Starfield.esm's, regular ordinal 0");
        // SFBGS047: masters [Starfield, SFBGS004 (small), SFBGS00D (regular 1)].
        // A top byte of 1 is the second REGULAR master (SFBGS00D), not
        // MAST[1], which is the small SFBGS004.
        let sfbgs047 = starfield(
            GlobalSlot::Light(3),
            vec![GlobalSlot::Regular(0), GlobalSlot::Light(1), GlobalSlot::Regular(1)],
        );
        assert_eq!(sfbgs047.remap(0x0100_79E3), 0x0100_79E3, "the WRLD override of SFBGS00D");
        assert_eq!(sfbgs047.remap(0xFE00_02A5), 0xFE00_12A5, "a KYWD in SFBGS004, small ordinal 0");
        assert_eq!(sfbgs047.remap(0xFE00_1123), 0xFE00_3123, "own, sub 1");
    }

    /// #6118 - the measured collision: every small master numbers its own
    /// records from `0xFE000xxx`, so two of them must land in two slots.
    #[test]
    fn starfield_two_small_masters_do_not_share_a_global_id() {
        let first = starfield(GlobalSlot::Light(0), vec![GlobalSlot::Regular(0)]);
        let second = starfield(GlobalSlot::Light(1), vec![GlobalSlot::Regular(0)]);
        assert_ne!(first.remap(0xFE00_0002), second.remap(0xFE00_0002));
        assert_eq!(first.remap(0xFE00_0002), 0xFE00_0002);
        assert_eq!(second.remap(0xFE00_0002), 0xFE00_1002);
    }

    /// #6118 - a medium master's own records are `0xFD` + (its medium-master
    /// count) + a 16-bit id; references to a medium master use its ordinal
    /// among the MEDIUM masters.
    #[test]
    fn starfield_medium_master_forms_decode_by_medium_ordinal() {
        // SFBGS003: medium at Medium(0), masters [Starfield].
        let sfbgs003 = starfield(GlobalSlot::Medium(0), vec![GlobalSlot::Regular(0)]);
        assert_eq!(sfbgs003.remap(0xFD00_0E90), 0xFD00_0E90);
        // A medium plugin after it, with SFBGS003 as its first medium master.
        let outpost = starfield(
            GlobalSlot::Medium(1),
            vec![GlobalSlot::Regular(0), GlobalSlot::Regular(1), GlobalSlot::Medium(0)],
        );
        assert_eq!(outpost.remap(0xFD00_0050), 0xFD00_0050, "ordinal 0 = SFBGS003");
        assert_eq!(outpost.remap(0xFD01_0123), 0xFD01_0123, "own: ordinal 1 = the medium count");
    }

    /// #6118 - a regular plugin's top byte counts REGULAR masters only, so its
    /// own records stay its own even with a small master in its `MAST` (this
    /// was sent to the small master's slot, and truncated to 12 bits).
    #[test]
    fn starfield_regular_plugin_with_a_small_master_keeps_its_own_records() {
        // better_living: masters [Starfield, BlueprintShips, SFBGS004 (small)].
        let better_living = starfield(
            GlobalSlot::Regular(4),
            vec![GlobalSlot::Regular(0), GlobalSlot::Regular(1), GlobalSlot::Light(0)],
        );
        assert_eq!(better_living.remap(0x0200_1234), 0x0400_1234, "own: 2 regular masters");
        assert_eq!(better_living.remap(0x0100_0042), 0x0100_0042, "BlueprintShips");
        assert_eq!(better_living.remap(0xFE00_0099), 0xFE00_0099, "SFBGS004, small ordinal 0");
    }

    /// #6118 - the scheme is Starfield's alone; Skyrim / FO4 plugins keep the
    /// positional `MAST` index, and a Starfield form naming a master the file
    /// does not list is the plugin's own (#7329).
    #[test]
    fn starfield_scheme_is_opt_in_and_unlisted_masters_are_self() {
        let masters = vec![GlobalSlot::Regular(0), GlobalSlot::Light(1)];
        let positional = FormIdRemap {
            plugin_slot: GlobalSlot::Regular(3),
            master_slots: masters.clone(),
            scheme: FormIdScheme::Positional,
        };
        assert_eq!(positional.remap(0x0100_0ABC), 0xFE00_1ABC, "MAST[1] is the ESL, by position");
        let starfield_remap = starfield(GlobalSlot::Regular(3), masters);
        // Sub 5 names a fifth small master this file does not have.
        assert_eq!(starfield_remap.remap(0xFE00_5123), 0x0300_5123);
        assert_eq!(starfield_remap.remap(0xFD05_0123), 0x0305_0123);
        assert_eq!(starfield_remap.remap(0x0700_0ABC), 0x0300_0ABC);
        assert_eq!(starfield_remap.remap(0), 0);
    }

    /// #6118 on the real masters: the small masters installed with Starfield
    /// number their own records from the same `0xFE000xxx` base, and once
    /// each is decoded into its own slot no global id is claimed twice.
    #[test]
    #[ignore = "needs Starfield game data on disk"]
    fn installed_starfield_small_masters_do_not_collide() {
        let data = crate::esm::test_paths::starfield_data_dir();
        let parse = |file: &str, slot: GlobalSlot, masters: Vec<GlobalSlot>| {
            let bytes = std::fs::read(std::path::Path::new(&data).join(file)).ok()?;
            let remap = starfield(slot, masters);
            let index = crate::esm::records::parse_esm_with_load_order(&bytes, Some(remap)).ok()?;
            Some(index.record_types.keys().copied().collect::<std::collections::HashSet<u32>>())
        };
        let (Some(constellation), Some(sfbgs004)) = (
            parse("Constellation.esm", GlobalSlot::Light(0), vec![GlobalSlot::Regular(0)]),
            parse("SFBGS004.esm", GlobalSlot::Light(1), vec![GlobalSlot::Regular(0)]),
        ) else {
            crate::esm::test_paths::require_or_skip("Starfield small masters");
            return;
        };
        eprintln!("Constellation {} ids, SFBGS004 {} ids", constellation.len(), sfbgs004.len());
        assert!(!constellation.is_empty() && !sfbgs004.is_empty());
        let shared: Vec<u32> = constellation.intersection(&sfbgs004).copied().take(5).collect();
        assert!(shared.is_empty(), "two small masters claimed the same global ids: {shared:08x?}");
    }

    /// #1554 — `read_file_header` decodes both the Localized (0x80) and
    /// Light-Master (0x0200) TES4 flags independently.
    #[test]
    fn read_file_header_reads_localized_and_light_master_flags() {
        // Minimal TES4 (Tes5Plus 24-byte header) carrying `flags` + HEDR.
        fn tes4_with_flags(flags: u32) -> Vec<u8> {
            let mut hedr = Vec::new();
            hedr.extend_from_slice(&1.7f32.to_le_bytes()); // version
            hedr.extend_from_slice(&0u32.to_le_bytes()); // record_count
            hedr.extend_from_slice(&0u32.to_le_bytes()); // next_object_id
            let mut subs = Vec::new();
            subs.extend_from_slice(b"HEDR");
            subs.extend_from_slice(&(hedr.len() as u16).to_le_bytes());
            subs.extend_from_slice(&hedr);
            let mut buf = Vec::new();
            buf.extend_from_slice(b"TES4");
            buf.extend_from_slice(&(subs.len() as u32).to_le_bytes());
            buf.extend_from_slice(&flags.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes()); // form_id
            buf.extend_from_slice(&[0u8; 8]); // trailer
            buf.extend_from_slice(&subs);
            buf
        }
        let read = |flags: u32| {
            EsmReader::with_variant(&tes4_with_flags(flags), EsmVariant::Tes5Plus)
                .read_file_header()
                .unwrap()
        };
        let plain = read(0x0000);
        assert!(!plain.localized && !plain.light_master);
        let localized = read(0x0080);
        assert!(localized.localized && !localized.light_master);
        let esl = read(0x0200);
        assert!(!esl.localized && esl.light_master);
        let both = read(0x0280);
        assert!(both.localized && both.light_master);
    }

    /// #4639 — the light/medium-master bits are per-game. Pre-fix, every
    /// game tested `0x0200`, which mis-filed Starfield's *Update* bit as
    /// ESL and left the real Starfield small-master bit (`0x100`, on 16
    /// official masters) and medium bit (`0x400`) unread — while an
    /// Oblivion/FO3/FNV/Skyrim-LE/FO76 plugin carrying `0x0200` (a bit
    /// those games never define as ESL) was wrongly packed into 0xFE
    /// light space with 12-bit object ids.
    #[test]
    fn tes4_master_flags_decode_per_game() {
        fn tes4(hedr: f32, rec_ver: u16, flags: u32) -> FileHeader {
            let mut hedr_data = Vec::new();
            hedr_data.extend_from_slice(&hedr.to_le_bytes());
            hedr_data.extend_from_slice(&0u32.to_le_bytes());
            hedr_data.extend_from_slice(&0u32.to_le_bytes());
            let mut subs = Vec::new();
            subs.extend_from_slice(b"HEDR");
            subs.extend_from_slice(&(hedr_data.len() as u16).to_le_bytes());
            subs.extend_from_slice(&hedr_data);
            let mut buf = Vec::new();
            buf.extend_from_slice(b"TES4");
            buf.extend_from_slice(&(subs.len() as u32).to_le_bytes());
            buf.extend_from_slice(&flags.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes());
            // Tes5Plus trailer: the u16 at offset 20 is the record version.
            buf.extend_from_slice(&[0u8; 4]);
            buf.extend_from_slice(&rec_ver.to_le_bytes());
            buf.extend_from_slice(&[0u8; 2]);
            buf.extend_from_slice(&subs);
            let mut reader = EsmReader::with_variant(&buf, EsmVariant::Tes5Plus);
            reader.read_file_header().unwrap()
        }

        // Starfield: 0x100 = small master (Constellation.esm ships 0x181),
        // 0x200 = Update (ignore), 0x400 = medium (SFBGS003 et al.).
        let sf_small = tes4(0.96, 581, 0x0181);
        assert!(sf_small.light_master && !sf_small.medium_master);
        let sf_update = tes4(0.96, 581, 0x0200);
        assert!(
            !sf_update.light_master && !sf_update.medium_master,
            "Starfield 0x200 is Update, not ESL"
        );
        let sf_medium = tes4(0.96, 581, 0x0400);
        assert!(!sf_medium.light_master && sf_medium.medium_master);
        let sf_both = tes4(0.96, 581, 0x0500);
        assert!(sf_both.light_master && sf_both.medium_master);

        // SSE + FO4 keep the 0x200 meaning.
        assert!(tes4(1.71, 44, 0x0200).light_master);
        assert!(tes4(1.0, 131, 0x0200).light_master);
        // No medium-master bit outside Starfield.
        assert!(!tes4(1.71, 44, 0x0400).medium_master);
        assert!(!tes4(1.0, 131, 0x0400).medium_master);

        // No light-master support at all: FO3, FNV, FO76, Skyrim LE.
        assert!(!tes4(0.94, 2, 0x0200).light_master, "FO3");
        assert!(!tes4(1.34, 2, 0x0200).light_master, "FNV");
        assert!(!tes4(280.0, 210, 0x0200).light_master, "FO76");
        assert!(!tes4(0.94, 40, 0x0200).light_master, "Skyrim LE");
        // LMC-REC-009 — a profile reads the bits as its own game: the same LE-era header is light in an SE profile.
        let se = ProfileGame::of_header(GameKind::Skyrim, 1.71);
        assert!(se.is_light(tes4(0.94, 40, 0x0200).record_flags));
        assert!(!ProfileGame::of_header(GameKind::Skyrim, 0.94).is_light(0x0200), "an LE profile has no light plugins");
        // Oblivion's 20-byte-header variant never enters the Tes5Plus
        // table (variant-dispatched to GameKind::Oblivion).
    }

    /// #4639 — `GlobalSlot::Medium` composes into the 0xFD space:
    /// 8-bit sub-index at bits 16..23, 16-bit object id preserved,
    /// higher object bits masked off exactly like Light's 12-bit window.
    #[test]
    fn global_slot_compose_decodes_medium() {
        assert_eq!(GlobalSlot::Medium(3).compose(0x0001_2345), 0xFD03_2345);
        // Object space is 16 bits — anything above 0xFFFF is masked.
        assert_eq!(GlobalSlot::Medium(0).compose(0x0001_2345), 0xFD00_2345);
        // Max sub-index fills its 8-bit window.
        assert_eq!(
            GlobalSlot::Medium(0xFF).compose(0x0000_00FF),
            0xFDFF_00FF
        );
    }

    #[test]
    fn game_kind_from_header_maps_real_master_hedr_values() {
        // FO3 GOTY — bytes d7 a3 70 3f → f32 0.94.
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 0.94, 2),
            GameKind::Fallout3NV,
            "FO3 GOTY (HEDR=0.94) must classify as Fallout3NV",
        );
        // FNV — bytes 1f 85 ab 3f → f32 ≈ 1.34.
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 1.34, 2),
            GameKind::Fallout3NV,
            "FNV (HEDR=1.34) must classify as Fallout3NV",
        );
        // FO4 — bytes 00 00 80 3f → f32 1.0.
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 1.0, 131),
            GameKind::Fallout4,
            "FO4 (HEDR=1.0) must classify as Fallout4",
        );
        // Skyrim SE — bytes 48 e1 da 3f → f32 ≈ 1.71.
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 1.71, 44),
            GameKind::Skyrim,
            "Skyrim SE (HEDR=1.71) must classify as Skyrim",
        );
        // Skyrim LE (2011) — same HEDR bytes d7 a3 70 3f as FO3 GOTY, TES4
        // record version 40. Before the record-version arm this landed in
        // the FO3 band and got FO3 item layouts and character rules.
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 0.94, 40),
            GameKind::Skyrim,
            "Skyrim LE (HEDR=0.94, rec_ver=40) must not fall into the FO3 band",
        );
        // Starfield — bytes 8f c2 75 3f → f32 ≈ 0.96.
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 0.96, 581),
            GameKind::Starfield,
            "Starfield (HEDR=0.96) must classify as Starfield",
        );
        // FO76 — HEDR is a live-service value that drifts with game
        // patches: 68.0 → 266.0 (read 2026-08-28) → 279.0 (read
        // 2026-09-22 off `SeventySix.esm` / `NW.esm`, TES4 record
        // version 209 both times) → 280.0 (read 2026-11-08, record
        // version 210, #6779). Keep probes at several observed
        // heights so the band floor stays pinned well below whatever
        // the current patch ships (#3405, #4643).
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 279.0, 209),
            GameKind::Fallout76,
            "FO76 (HEDR=279.0 as of 2026-09-20, rec_ver=209) must classify as Fallout76",
        );
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 280.0, 210),
            GameKind::Fallout76,
            "FO76 (HEDR=280.0 as of 2026-11-08, rec_ver=210) must classify as Fallout76",
        );
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 266.0, 209),
            GameKind::Fallout76,
            "FO76 (HEDR=266.0, the 2026-08-28 patch level) must classify as Fallout76",
        );
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 68.0, 155),
            GameKind::Fallout76,
            "the >=60.0 FO76 floor must stay far below every observed value",
        );
        // Oblivion — variant-dispatched regardless of HEDR.
        assert_eq!(
            GameKind::from_header(EsmVariant::Oblivion, 1.0, 0),
            GameKind::Oblivion,
        );
        // DLCCoast.esm ships these exact header discriminators:
        // HEDR bytes 33 33 73 3f (0.95), TES4 version 0x0083 (131).
        assert_eq!(
            GameKind::from_header(EsmVariant::Tes5Plus, 0.95, 131),
            GameKind::Fallout4,
            "FO4 CK/DLC HEDR=0.95 must not fall into the FO3/FNV family",
        );
    }

    #[test]
    fn read_record_header_basic() {
        let data = build_record(b"STAT", 0x12345, &[]);
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        assert_eq!(&header.record_type, b"STAT");
        assert_eq!(header.form_id, 0x12345);
        assert_eq!(header.data_size, 0);
    }

    #[test]
    fn read_sub_records() {
        let data = build_record(
            b"STAT",
            0x100,
            &[(b"EDID", b"TestStatic\0"), (b"MODL", b"meshes\\test.nif\0")],
        );
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        let subs = reader.read_sub_records(&header).unwrap();

        assert_eq!(subs.len(), 2);
        assert_eq!(&subs[0].sub_type, b"EDID");
        assert_eq!(&subs[0].data, b"TestStatic\0");
        assert_eq!(&subs[1].sub_type, b"MODL");
        assert_eq!(&subs[1].data, b"meshes\\test.nif\0");
    }

    /// Regression for #1347 / D2-02 — the XXXX extended-size override must
    /// be handled: when a sub-record's data exceeds 0xFFFF bytes (e.g. the
    /// WRLD OFST in FalloutNV.esm at 177 KB), a preceding `XXXX` sub-record
    /// carries the true u32 size; the following record's 2-byte size field is
    /// ignored. The subsequent sub-records after the oversized one must still
    /// parse correctly (stream position must be exact).
    #[test]
    fn read_sub_records_handles_xxxx_extended_size() {
        // Build the sub-record payload manually so we control the exact bytes.
        let extended_size: u32 = 70_000; // > 0xFFFF, the interesting case
        let mut sub_data: Vec<u8> = Vec::new();

        // 1. Normal EDID sub-record before the XXXX.
        let edid_bytes = b"Test\0";
        sub_data.extend_from_slice(b"EDID");
        sub_data.extend_from_slice(&(edid_bytes.len() as u16).to_le_bytes());
        sub_data.extend_from_slice(edid_bytes);

        // 2. XXXX sub-record: type=XXXX, 2-byte size=4, payload=extended_size.
        sub_data.extend_from_slice(b"XXXX");
        sub_data.extend_from_slice(&4u16.to_le_bytes());
        sub_data.extend_from_slice(&extended_size.to_le_bytes());

        // 3. Oversized OFST sub-record: type=OFST, 2-byte size=ignored,
        //    data=extended_size bytes (zeros).
        sub_data.extend_from_slice(b"OFST");
        sub_data.extend_from_slice(&0u16.to_le_bytes()); // ignored
        sub_data.extend(std::iter::repeat_n(0u8, extended_size as usize));

        // 4. Normal CNAM sub-record after the oversized one — verifies stream
        //    position is correct so this can be read cleanly.
        sub_data.extend_from_slice(b"CNAM");
        sub_data.extend_from_slice(&4u16.to_le_bytes());
        sub_data.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDDu8]);

        // Wrap in a record header (Tes5Plus = 24-byte header).
        let mut record: Vec<u8> = Vec::new();
        record.extend_from_slice(b"WRLD");
        record.extend_from_slice(&(sub_data.len() as u32).to_le_bytes()); // data_size
        record.extend_from_slice(&0u32.to_le_bytes()); // flags
        record.extend_from_slice(&1u32.to_le_bytes()); // form_id
        record.extend(std::iter::repeat_n(0u8, 8)); // 8-byte Tes5Plus trailer
        record.extend_from_slice(&sub_data);

        let mut reader = EsmReader::with_variant(&record, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        let subs = reader.read_sub_records(&header).unwrap();

        assert_eq!(subs.len(), 3, "EDID + OFST (via XXXX) + CNAM");
        assert_eq!(&subs[0].sub_type, b"EDID");
        assert_eq!(subs[0].data, edid_bytes);
        assert_eq!(&subs[1].sub_type, b"OFST");
        assert_eq!(
            subs[1].data.len(),
            extended_size as usize,
            "OFST data must be exactly extended_size bytes"
        );
        assert_eq!(&subs[2].sub_type, b"CNAM");
        assert_eq!(subs[2].data, [0xAA, 0xBB, 0xCC, 0xDD]);
    }

    #[test]
    fn read_group_header_basic() {
        let group = build_group(b"CELL", 0, &[]);
        let mut reader = EsmReader::with_variant(&group, EsmVariant::Tes5Plus);
        let header = reader.read_group_header().unwrap();
        assert_eq!(&header.label, b"CELL");
        assert_eq!(header.group_type, 0);
        assert_eq!(header.total_size, 24);
    }

    #[test]
    fn is_group_detects_grup() {
        let group = build_group(b"CELL", 0, &[]);
        let reader = EsmReader::with_variant(&group, EsmVariant::Tes5Plus);
        assert!(reader.is_group());

        let record = build_record(b"STAT", 0, &[]);
        let reader = EsmReader::with_variant(&record, EsmVariant::Tes5Plus);
        assert!(!reader.is_group());
    }

    #[test]
    fn skip_record_advances_position() {
        let data = build_record(b"STAT", 0, &[(b"EDID", b"Test\0")]);
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        reader.skip_record(&header);
        assert_eq!(reader.remaining(), 0);
    }

    #[test]
    fn file_header_parses_tes4() {
        let tes4 = build_record(
            b"TES4",
            0,
            &[
                // HEDR: version(f32) + record_count(u32) + next_object_id(u32)
                (b"HEDR", &{
                    let mut d = Vec::new();
                    d.extend_from_slice(&1.0f32.to_le_bytes()); // version
                    d.extend_from_slice(&42u32.to_le_bytes()); // record count
                    d.extend_from_slice(&0u32.to_le_bytes()); // next object id
                    d
                }),
                (b"MAST", b"FalloutNV.esm\0"),
                (b"DATA", &0u64.to_le_bytes()),
            ],
        );
        let mut reader = EsmReader::with_variant(&tes4, EsmVariant::Tes5Plus);
        let fh = reader.read_file_header().unwrap();
        assert_eq!(fh.record_count, 42);
        assert_eq!(fh.master_files, vec!["FalloutNV.esm"]);
    }

    /// #7594 — a master named with a Windows-1252 byte decodes to the name the importer and the file system use,
    /// not to U+FFFD, and a UTF-8 name stays as it is.
    #[test]
    fn master_names_decode_as_utf8_else_windows_1252() {
        let header_of = |mast: &[u8]| {
            let tes4 = build_record(b"TES4", 0, &[(b"HEDR", &[0u8; 12][..]), (b"MAST", mast), (b"DATA", &0u64.to_le_bytes())]);
            EsmReader::with_variant(&tes4, EsmVariant::Tes5Plus).read_file_header().unwrap().master_files
        };
        assert_eq!(header_of(b"Caf\xe9.esm\0"), vec!["Café.esm"]);
        assert_eq!(header_of(b"Caf\xc3\xa9.esm\0"), vec!["Café.esm"]);
        assert_eq!(header_of(b"Plain.esm\0"), vec!["Plain.esm"]);
    }

    // ── Oblivion (20-byte header) tests ────────────────────────────────

    #[test]
    fn variant_detect_oblivion() {
        // Build a real Oblivion TES4 record: 20-byte header + HEDR subrecord.
        let tes4 = build_record_for(
            EsmVariant::Oblivion,
            b"TES4",
            0,
            &[(b"HEDR", &{
                let mut d = Vec::new();
                d.extend_from_slice(&1.0f32.to_le_bytes()); // Oblivion version = 1.0
                d.extend_from_slice(&0u32.to_le_bytes()); // record count
                d.extend_from_slice(&0u32.to_le_bytes()); // next object id
                d
            })],
        );
        // At offset 20 we should see "HEDR" — the sub-record type.
        assert_eq!(&tes4[20..24], b"HEDR");
        assert_eq!(EsmVariant::detect(&tes4), EsmVariant::Oblivion);
    }

    #[test]
    fn variant_detect_tes5_plus() {
        // FNV-style TES4 — HEDR lands at offset 24.
        let tes4 = build_record_for(
            EsmVariant::Tes5Plus,
            b"TES4",
            0,
            &[(b"HEDR", b"placeholder\0")],
        );
        assert_eq!(&tes4[24..28], b"HEDR");
        assert_eq!(EsmVariant::detect(&tes4), EsmVariant::Tes5Plus);
    }

    #[test]
    fn read_oblivion_record_header_has_20_byte_layout() {
        let data = build_record_for(EsmVariant::Oblivion, b"STAT", 0xAB, &[]);
        assert_eq!(data.len(), 20); // no sub-records → 20 header bytes total
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Oblivion);
        let header = reader.read_record_header().unwrap();
        assert_eq!(&header.record_type, b"STAT");
        assert_eq!(header.form_id, 0xAB);
        assert_eq!(header.data_size, 0);
        assert_eq!(reader.position(), 20);
    }

    #[test]
    fn read_oblivion_group_header_has_20_byte_layout() {
        let group = build_group_for(EsmVariant::Oblivion, b"CELL", 0, &[]);
        assert_eq!(group.len(), 20);
        let mut reader = EsmReader::with_variant(&group, EsmVariant::Oblivion);
        let header = reader.read_group_header().unwrap();
        assert_eq!(&header.label, b"CELL");
        assert_eq!(header.total_size, 20);
        assert_eq!(reader.position(), 20);
    }

    #[test]
    fn read_oblivion_sub_records() {
        let data = build_record_for(
            EsmVariant::Oblivion,
            b"STAT",
            0x100,
            &[
                (b"EDID", b"TestOblivion\0"),
                (b"MODL", b"meshes\\stat.nif\0"),
            ],
        );
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Oblivion);
        let header = reader.read_record_header().unwrap();
        let subs = reader.read_sub_records(&header).unwrap();
        assert_eq!(subs.len(), 2);
        assert_eq!(&subs[0].sub_type, b"EDID");
        assert_eq!(subs[0].data, b"TestOblivion\0");
        assert_eq!(&subs[1].sub_type, b"MODL");
    }

    #[test]
    fn oblivion_skip_group_uses_20_byte_header() {
        // Group containing one STAT record. skip_group should land exactly
        // at end-of-buffer — off-by-4 bugs show up here.
        let inner = build_record_for(EsmVariant::Oblivion, b"STAT", 1, &[]);
        let group = build_group_for(EsmVariant::Oblivion, b"STAT", 0, &inner);
        let mut reader = EsmReader::with_variant(&group, EsmVariant::Oblivion);
        let header = reader.read_group_header().unwrap();
        reader.skip_group(&header);
        assert_eq!(reader.remaining(), 0);
    }

    #[test]
    fn group_content_end_is_variant_aware() {
        // Regression: #391 — the walker used to hardcode `-24` when
        // deriving a group's content end, which over-read by 4 bytes on
        // Oblivion (20-byte group header). The helper on the reader
        // must produce different absolute positions for the two
        // variants given identical `total_size` payload.
        let inner_tes5 = build_record_for(EsmVariant::Tes5Plus, b"STAT", 1, &[]);
        let group_tes5 = build_group_for(EsmVariant::Tes5Plus, b"STAT", 0, &inner_tes5);
        let mut r5 = EsmReader::with_variant(&group_tes5, EsmVariant::Tes5Plus);
        let gh5 = r5.read_group_header().unwrap();
        assert_eq!(
            r5.group_content_end(&gh5),
            group_tes5.len(),
            "Tes5Plus: end of content must equal buffer length"
        );
        assert_eq!(r5.group_content_len(&gh5), group_tes5.len() - 24);

        let inner_obl = build_record_for(EsmVariant::Oblivion, b"STAT", 1, &[]);
        let group_obl = build_group_for(EsmVariant::Oblivion, b"STAT", 0, &inner_obl);
        let mut ro = EsmReader::with_variant(&group_obl, EsmVariant::Oblivion);
        let gho = ro.read_group_header().unwrap();
        assert_eq!(
            ro.group_content_end(&gho),
            group_obl.len(),
            "Oblivion: end of content must equal buffer length (20-byte header)"
        );
        assert_eq!(ro.group_content_len(&gho), group_obl.len() - 20);

        // Same payload, different header sizes — the variant decides.
        let fake_header = GroupHeader {
            label: *b"STAT",
            group_type: 0,
            total_size: 100,
        };
        let r5 = EsmReader::with_variant(&[], EsmVariant::Tes5Plus);
        let ro = EsmReader::with_variant(&[], EsmVariant::Oblivion);
        assert_eq!(r5.group_content_len(&fake_header), 76); // 100 - 24
        assert_eq!(ro.group_content_len(&fake_header), 80); // 100 - 20
    }

    /// #3721 — a nested group declaring a `total_size` larger than its
    /// parent's remaining content must be clamped to the parent's own end,
    /// not allowed to walk past it into a sibling group or the next
    /// top-level record.
    #[test]
    fn bounded_group_content_end_clamps_to_parent_end() {
        let mut reader = EsmReader::with_variant(&[], EsmVariant::Tes5Plus);
        reader.skip(100); // simulate having just read a nested group header at offset 100

        // Declares far more content than the parent has left: natural end
        // would be 100 + (10000 - 24) = 10076, but the parent only extends
        // to 200.
        let overrunning = GroupHeader {
            label: *b"CELL",
            group_type: 0,
            total_size: 10000,
        };
        let parent_end = 200;
        assert_eq!(
            reader.bounded_group_content_end(&overrunning, 0, parent_end, "test"),
            Some(parent_end),
            "an overrunning child GRUP must be clamped to the parent's own end"
        );

        // A well-formed child that fits comfortably inside its parent must
        // be unaffected by the clamp — its own natural end is returned.
        let well_formed = GroupHeader {
            label: *b"CELL",
            group_type: 0,
            total_size: 50,
        };
        let natural_end = reader.group_content_end(&well_formed);
        assert!(
            natural_end < parent_end,
            "test fixture sanity: well-formed group must not already overrun"
        );
        assert_eq!(
            reader.bounded_group_content_end(&well_formed, 0, parent_end, "test"),
            Some(natural_end),
            "a group that fits inside its parent must not be shrunk by the clamp"
        );
    }

    /// #4644 — the depth-cap arm of `bounded_group_content_end` used to
    /// call the unclamped `skip_group`, so an overrunning child GRUP that
    /// hit the nesting ceiling moved the cursor past the parent's own end
    /// — the same defect #3721 fixed for the recurse arm, living on in
    /// the skip arm. The skip must land on `parent_end`, not on
    /// `pos + declared content`.
    #[test]
    fn bounded_group_content_end_depth_cap_skip_is_parent_clamped() {
        let mut reader = EsmReader::with_variant(&[0u8; 4096], EsmVariant::Tes5Plus);
        reader.skip(100); // simulate having just read a nested group header at offset 100

        // Declares 10 000 bytes of content from offset 100; the parent
        // only extends to 200.
        let overrunning = GroupHeader {
            label: *b"CELL",
            group_type: 0,
            total_size: 10000,
        };
        let parent_end = 200;
        assert_eq!(
            reader.bounded_group_content_end(
                &overrunning,
                MAX_GRUP_NESTING_DEPTH,
                parent_end,
                "test",
            ),
            None,
            "the depth-cap arm signals skip via None"
        );
        assert_eq!(
            reader.position(),
            parent_end,
            "the depth-cap skip must land on the parent's end, not the child's declared size"
        );
    }

    /// #4644 — `seek_to` saturates at the buffer end so a lying top-level
    /// `total_size` cannot push `pos` past the data (the loops key off
    /// `remaining()`, which saturates — but a past-end `pos` would make
    /// any subsequent absolute arithmetic wrong).
    #[test]
    fn seek_to_saturates_at_the_buffer_end() {
        let mut reader = EsmReader::with_variant(&[0u8; 64], EsmVariant::Tes5Plus);
        reader.seek_to(1000);
        assert_eq!(reader.position(), 64);
        assert_eq!(reader.remaining(), 0);
    }

    /// #5819 — `for_each_record` is the bounded walk the census/probe
    /// examples all share. Pins its three contracts on a synthetic file
    /// whose top-level GRUP holds a nested GRUP: `Some(want)` yields
    /// exactly the matching records in file order with their sub-record
    /// payloads, `None` yields every record, and a record of an unwanted
    /// type is skipped by header without its subs decoded — proven by a
    /// lying `data_size` that `read_sub_records` would reject as
    /// truncated but a skip sails past.
    #[test]
    fn for_each_record_filters_recurses_and_skips_unwanted() {
        let qust_outer = build_record(b"QUST", 0x0101, &[(b"EDID", b"Outer\0")]);
        let npc = build_record(b"NPC_", 0x0201, &[(b"EDID", b"Actor\0")]);
        let qust_nested = build_record(b"QUST", 0x0102, &[(b"EDID", b"Nested\0")]);
        // A children-of-CELL group (type 6) nested inside the top-level group.
        let nested = build_group(b"CELL", 6, &qust_nested);
        let top_content = [qust_outer.clone(), npc.clone(), nested].concat();
        let data = build_group(b"QUST", 0, &top_content);

        // `Some(b"QUST")` yields exactly the two QUST records — the outer
        // one first, the nested one second — with their sub-record payloads.
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        type Subs = Vec<([u8; 4], Vec<u8>)>;
        let mut seen: Vec<(u32, Subs)> = Vec::new();
        reader
            .for_each_record(data.len(), Some(b"QUST"), |header, subs| {
                seen.push((
                    header.form_id,
                    subs.into_iter().map(|s| (s.sub_type, s.data)).collect(),
                ));
            })
            .unwrap();
        assert_eq!(
            seen,
            vec![
                (0x0101, vec![(*b"EDID", b"Outer\0".to_vec())]),
                (0x0102, vec![(*b"EDID", b"Nested\0".to_vec())]),
            ],
            "Some(want) must yield only the wanted records, outer-before-nested, with payloads"
        );

        // `None` yields every record, NPC_ included, in file order.
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let mut all: Vec<[u8; 4]> = Vec::new();
        reader
            .for_each_record(data.len(), None, |header, _subs| {
                all.push(header.record_type);
            })
            .unwrap();
        assert_eq!(all, vec![*b"QUST", *b"NPC_", *b"QUST"]);
        assert_eq!(
            reader.position(),
            data.len(),
            "the unfiltered walk consumes the file exactly"
        );

        // An unwanted record whose declared size runs past the buffer:
        // `read_sub_records` would fail it ("Truncated record data"), so a
        // clean walk over `Some(b"QUST")` proves it was skipped by header
        // and never decoded.
        let mut lying = Vec::new();
        lying.extend_from_slice(b"NPC_");
        lying.extend_from_slice(&0xFFFF_u32.to_le_bytes()); // data_size past EOF
        lying.extend_from_slice(&0u32.to_le_bytes()); // flags
        lying.extend_from_slice(&0x0202u32.to_le_bytes()); // form id
        lying.resize(lying.len() + 8, 0); // Tes5Plus trailing metadata
        let data = build_group(b"QUST", 0, &[qust_outer, lying].concat());
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let mut seen: Vec<u32> = Vec::new();
        let walked =
            reader.for_each_record(data.len(), Some(b"QUST"), |header, _subs| {
                seen.push(header.form_id);
            });
        assert!(
            walked.is_ok(),
            "an unwanted record must be skipped, not decoded: {walked:?}"
        );
        assert_eq!(
            seen,
            vec![0x0101],
            "only the QUST before the lying NPC_ is visited"
        );
    }

    #[test]
    fn oblivion_file_header_parses() {
        let tes4 = build_record_for(
            EsmVariant::Oblivion,
            b"TES4",
            0,
            &[
                (b"HEDR", &{
                    let mut d = Vec::new();
                    d.extend_from_slice(&1.0f32.to_le_bytes()); // Oblivion v1.0
                    d.extend_from_slice(&123u32.to_le_bytes()); // record count
                    d.extend_from_slice(&0u32.to_le_bytes());
                    d
                }),
                (b"MAST", b"Oblivion.esm\0"),
            ],
        );
        let mut reader = EsmReader::new(&tes4); // auto-detect
        assert_eq!(reader.variant(), EsmVariant::Oblivion);
        let fh = reader.read_file_header().unwrap();
        assert_eq!(fh.record_count, 123);
        assert_eq!(fh.master_files, vec!["Oblivion.esm"]);
    }

    /// M41.0 Phase 1a — face/animation predicates are exhaustive
    /// across the 6 supported `GameKind` variants and partition them
    /// cleanly: every game uses **either** a runtime FaceGen recipe
    /// **or** a pre-baked NIF (no double-counting); same for `.kf` vs
    /// `.hkx`. A new game variant must extend both `match` arms in
    /// one place to satisfy this test.
    #[test]
    fn game_kind_face_animation_predicates_partition_cleanly() {
        let all = [
            GameKind::Oblivion,
            GameKind::Fallout3NV,
            GameKind::Skyrim,
            GameKind::Fallout4,
            GameKind::Fallout76,
            GameKind::Starfield,
        ];
        for g in all {
            assert!(
                g.has_runtime_facegen_recipe() ^ g.uses_prebaked_facegen(),
                "{g:?}: must satisfy exactly one of runtime / prebaked FaceGen",
            );
            assert!(
                g.has_kf_animations() ^ g.has_havok_animations(),
                "{g:?}: must satisfy exactly one of kf / hkx animation",
            );
        }

        // Spot-check the membership of each set so a future
        // misclassification fails loudly here, not at spawn time.
        assert!(GameKind::Fallout3NV.has_runtime_facegen_recipe());
        assert!(GameKind::Oblivion.has_runtime_facegen_recipe());
        assert!(GameKind::Skyrim.uses_prebaked_facegen());
        assert!(GameKind::Fallout4.uses_prebaked_facegen());
        assert!(GameKind::Starfield.uses_prebaked_facegen());

        assert!(GameKind::Fallout3NV.has_kf_animations());
        assert!(GameKind::Skyrim.has_havok_animations());
        assert!(GameKind::Starfield.has_havok_animations());
    }

    // ── Compressed record tests (#990 / SK-D6-NEW-02) ──────────────────
    //
    // `read_sub_records` had zero unit test coverage for the FLAG_COMPRESSED
    // branch. These tests guard against: backend swaps (flate2 → miniz_oxide),
    // decompressed-size prefix off-by-one, the data_size < 4 panic path, and
    // silent byte-order changes in read_u32.

    /// Build a raw sub-record payload byte-vector (same layout `read_sub_records`
    /// parses) without going through a full record header.
    fn build_sub_record_payload(sub_records: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut payload = Vec::new();
        for (sub_type, data) in sub_records {
            payload.extend_from_slice(*sub_type);
            payload.extend_from_slice(&(data.len() as u16).to_le_bytes());
            payload.extend_from_slice(data);
        }
        payload
    }

    /// Build a compressed record: zlib-encode the sub-record payload, prepend
    /// the 4-byte decompressed-size header, and wrap in a Tes5Plus record with
    /// FLAG_COMPRESSED set.
    fn build_compressed_record(
        typ: &[u8; 4],
        form_id: u32,
        sub_records: &[(&[u8; 4], &[u8])],
    ) -> Vec<u8> {
        use flate2::write::ZlibEncoder;
        use flate2::Compression;
        use std::io::Write;

        let payload = build_sub_record_payload(sub_records);
        let decompressed_size = payload.len() as u32;

        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&payload).expect("zlib encode");
        let compressed = encoder.finish().expect("zlib finish");

        // data_size = 4 (decompressed-size prefix) + compressed_len.
        let data_size = (4 + compressed.len()) as u32;

        let mut buf = Vec::new();
        buf.extend_from_slice(typ); // record type
        buf.extend_from_slice(&data_size.to_le_bytes()); // data_size
        buf.extend_from_slice(&FLAG_COMPRESSED.to_le_bytes()); // flags
        buf.extend_from_slice(&form_id.to_le_bytes()); // form_id
                                                       // Tes5Plus trailing 8 bytes (vc_info + revision + version + unknown).
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(&decompressed_size.to_le_bytes()); // 4-byte prefix
        buf.extend_from_slice(&compressed);
        buf
    }

    /// Happy path: a compressed STAT record with two sub-records round-trips
    /// correctly through `read_sub_records`.
    #[test]
    fn compressed_record_round_trips_sub_records() {
        let data = build_compressed_record(
            b"STAT",
            0x200,
            &[
                (b"EDID", b"TreeLOD\0"),
                (b"MODL", b"meshes\\tree_lod.nif\0"),
            ],
        );
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();

        // FLAG_COMPRESSED must be visible on the header.
        assert_ne!(
            header.flags & FLAG_COMPRESSED,
            0,
            "FLAG_COMPRESSED must be set on the header"
        );

        let subs = reader.read_sub_records(&header).unwrap();

        assert_eq!(subs.len(), 2);
        assert_eq!(&subs[0].sub_type, b"EDID");
        assert_eq!(subs[0].data, b"TreeLOD\0");
        assert_eq!(&subs[1].sub_type, b"MODL");
        assert_eq!(subs[1].data, b"meshes\\tree_lod.nif\0");
    }

    /// Decompressed size embedded in the 4-byte prefix must match the actual
    /// decompressed content length. This test verifies that the capacity hint
    /// (`Vec::with_capacity(decompressed_size)`) is correct — a mismatch here
    /// would panic or silently truncate on strict allocators.
    #[test]
    fn compressed_record_prefix_matches_payload_length() {
        use flate2::write::ZlibEncoder;
        use flate2::Compression;
        use std::io::Write;

        let payload = build_sub_record_payload(&[(b"FULL", b"Hello world\0")]);
        let expected_len = payload.len();
        let decompressed_size = payload.len() as u32;

        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&payload).unwrap();
        let compressed = encoder.finish().unwrap();

        let data_size = (4 + compressed.len()) as u32;
        let mut buf = Vec::new();
        buf.extend_from_slice(b"MISC");
        buf.extend_from_slice(&data_size.to_le_bytes());
        buf.extend_from_slice(&FLAG_COMPRESSED.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes()); // form_id
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(&decompressed_size.to_le_bytes());
        buf.extend_from_slice(&compressed);

        let mut reader = EsmReader::with_variant(&buf, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        let subs = reader.read_sub_records(&header).unwrap();

        assert_eq!(subs.len(), 1);
        assert_eq!(
            subs[0].data.len() + 6,
            expected_len, // +6 for sub-type + length prefix
            "decompressed payload length must match the 4-byte prefix"
        );
    }

    /// #3720 — a well-formed zlib stream whose 4-byte Adler-32 trailer has
    /// been corrupted (the DEFLATE payload itself is untouched) must still
    /// decode: `ZlibDecoder` rejects the checksum, but the raw-DEFLATE
    /// retry recovers the exact declared byte count. Regression fixture
    /// for `FalloutNV.esm` LAND `0x00150FC0` (The Strip, exterior -6,26),
    /// whose real trailer is corrupt in exactly this way.
    #[test]
    fn compressed_record_with_corrupt_adler32_trailer_recovers_via_raw_deflate() {
        let mut data = build_compressed_record(
            b"LAND",
            0x00150FC0,
            &[(b"DATA", &[0u8; 4]), (b"VHGT", &[0u8; 8])],
        );
        // Flip the last 4 bytes of the compressed stream — the zlib
        // Adler-32 trailer sits at the very end, after the DEFLATE data.
        let len = data.len();
        for byte in &mut data[len - 4..] {
            *byte ^= 0xFF;
        }

        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        let subs = reader
            .read_sub_records(&header)
            .expect("a checksum-only failure must still recover via raw DEFLATE");

        assert_eq!(subs.len(), 2);
        assert_eq!(&subs[0].sub_type, b"DATA");
        assert_eq!(subs[0].data, [0u8; 4]);
        assert_eq!(&subs[1].sub_type, b"VHGT");
        assert_eq!(subs[1].data, [0u8; 8]);
    }

    /// #3720 sibling: corrupting the DEFLATE *body* (not just the trailer)
    /// must still be a hard error — the raw-DEFLATE retry only masks a bad
    /// checksum on an otherwise-correct stream, never a genuinely corrupt
    /// one. A body-level corruption changes the decoded length (or fails
    /// outright), so the retry's exact-length check rejects it.
    #[test]
    fn compressed_record_with_corrupt_deflate_body_still_errors() {
        let mut data = build_compressed_record(
            b"LAND",
            0x00150FC1,
            &[(b"DATA", &[0u8; 4]), (b"VHGT", &[0u8; 8])],
        );
        // Corrupt a byte well inside the DEFLATE stream, not the trailing
        // Adler-32 — the compressed payload starts after the 24-byte
        // Tes5Plus header + 4-byte decompressed-size prefix.
        let compressed_start = 24 + 4;
        data[compressed_start + 2] ^= 0xFF;

        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        assert!(
            reader.read_sub_records(&header).is_err(),
            "a genuinely corrupt DEFLATE body must not be silently recovered"
        );
    }

    /// Build a compressed record whose 4-byte prefix is a lie: `declared`
    /// replaces the true payload length, everything else stays well-formed.
    fn build_compressed_record_with_prefix(
        typ: &[u8; 4],
        form_id: u32,
        declared: u32,
        sub_records: &[(&[u8; 4], &[u8])],
    ) -> Vec<u8> {
        use flate2::write::ZlibEncoder;
        use flate2::Compression;
        use std::io::Write;

        let payload = build_sub_record_payload(sub_records);
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&payload).expect("zlib encode");
        let compressed = encoder.finish().expect("zlib finish");

        let mut buf = Vec::new();
        buf.extend_from_slice(typ);
        buf.extend_from_slice(&((4 + compressed.len()) as u32).to_le_bytes());
        buf.extend_from_slice(&FLAG_COMPRESSED.to_le_bytes());
        buf.extend_from_slice(&form_id.to_le_bytes());
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(&declared.to_le_bytes());
        buf.extend_from_slice(&compressed);
        buf
    }

    /// #3399 (a) — a prefix that lies *upward* must be rejected before it
    /// reaches `Vec::with_capacity`.
    ///
    /// The prefix is entirely file-controlled over the full `u32` range and
    /// used to go straight into the reservation, so a lone `0xFFFFFFFF`
    /// bought a 4 GiB allocation off a 24-byte header. The ceiling is
    /// derived from the compressed length, the one quantity the file
    /// cannot inflate for free.
    #[test]
    fn compressed_record_with_oversized_prefix_is_rejected() {
        let data =
            build_compressed_record_with_prefix(b"STAT", 0x300, u32::MAX, &[(b"EDID", b"Bomb\0")]);
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        let err = reader
            .read_sub_records(&header)
            .expect_err("a u32::MAX prefix must not reach Vec::with_capacity");
        let msg = format!("{err:#}");
        assert!(
            msg.contains("ceiling"),
            "error must name the ceiling it tripped: {msg}",
        );
    }

    /// #3399 (b) — `read_to_end` had no output limit *independent* of the
    /// prefix, so a prefix that lies *downward* let the decoder run past
    /// it. A record declaring a handful of bytes while its payload
    /// inflates to megabytes is the decompression-bomb shape; it must be
    /// rejected, not silently truncated.
    #[test]
    fn compressed_record_inflating_past_its_prefix_is_rejected() {
        // ~4 MiB of zeros compresses to a few KiB — well inside the
        // ratio ceiling, so this exercises the *output* bound, not the
        // prefix bound.
        let big = vec![0u8; 4 * 1024 * 1024];
        let data = build_compressed_record_with_prefix(b"STAT", 0x301, 16, &[(b"EDID", &big)]);
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        let err = reader
            .read_sub_records(&header)
            .expect_err("inflating past the declared size must be an error");
        let msg = format!("{err:#}");
        assert!(
            msg.contains("decompression bomb"),
            "error must name the bomb it caught: {msg}",
        );
    }

    /// The ceiling is a function of the compressed length, and must clear
    /// every shape vanilla actually ships. Census over all seven masters
    /// (#4640, table on [`MAX_RECORD_INFLATION_RATIO`]): 383 406
    /// compressed records, worst real ratio 785.9:1 (Starfield `SFTR`
    /// `0x00167A07`, 834 compressed bytes to 655 482 — also the largest
    /// real inflated record), largest outside Starfield 225 433 bytes
    /// (FO4). None is rejected.
    #[test]
    fn inflation_ceiling_clears_every_observed_vanilla_shape() {
        // The pre-#4640 worst observed ratio (a ~75-byte `LAND` shape,
        // ~102:1) at the compressed length it occurred at.
        assert!(record_inflation_ceiling(75) >= 7_658);
        // The Starfield SFTR worst-ratio record — the shape that exceeded
        // the old 512:1 bound (#4640): 834 bytes → 655 482 (785.9:1).
        assert!(
            record_inflation_ceiling(834) >= 655_482,
            "the vanilla Starfield SFTR record 0x00167A07 must clear the ceiling"
        );
        // FO4's largest inflated record — the biggest outside Starfield —
        // even if it had been the worst-ratio record too, which it is not.
        assert!(record_inflation_ceiling(225_433 / 102) >= 225_433);
        // And the bound still bites on the two attack shapes.
        assert!(record_inflation_ceiling(4) < u32::MAX as usize);
        assert_eq!(
            record_inflation_ceiling(usize::MAX),
            MAX_RECORD_INFLATED_BYTES,
            "the absolute cap must survive a saturating multiply",
        );
    }

    /// Error path: data_size < 4 must be rejected with an error, not a panic.
    #[test]
    fn compressed_record_too_small_returns_error() {
        // Build a record with FLAG_COMPRESSED but data_size = 3 (too small for prefix).
        let mut buf = Vec::new();
        buf.extend_from_slice(b"WEAP");
        buf.extend_from_slice(&3u32.to_le_bytes()); // data_size = 3 — too small
        buf.extend_from_slice(&FLAG_COMPRESSED.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // form_id
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(&[0u8; 3]); // 3 bytes of body

        let mut reader = EsmReader::with_variant(&buf, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        let result = reader.read_sub_records(&header);
        assert!(result.is_err(), "data_size < 4 must return Err, got Ok");
    }

    // ── VWD / "Has Distant LOD" flag (#1731 / LC-D7-02) ─────────────────
    //
    // The record-header flag decoder only ever masked FLAG_COMPRESSED; the
    // 0x00010000 "Visible When Distant" bit was stored in `header.flags`
    // (never dropped) but had no named constant or accessor. These tests
    // pin that the flag now surfaces via `RecordHeader::is_visible_when_distant`.

    /// Build a bare synthetic record header (no sub-records) with the given
    /// raw `flags` value — enough to exercise `read_record_header` without
    /// a full record body.
    fn build_record_header_with_flags(typ: &[u8; 4], flags: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(typ);
        buf.extend_from_slice(&0u32.to_le_bytes()); // data_size
        buf.extend_from_slice(&flags.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // form_id
        buf.extend_from_slice(&[0u8; 8]); // Tes5Plus trailing metadata
        buf
    }

    #[test]
    fn vwd_flag_is_surfaced_when_set() {
        let data = build_record_header_with_flags(b"STAT", FLAG_VISIBLE_WHEN_DISTANT);
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        assert!(
            header.is_visible_when_distant(),
            "FLAG_VISIBLE_WHEN_DISTANT (0x00010000) must be surfaced on the header"
        );
    }

    #[test]
    fn vwd_flag_is_false_when_unset() {
        let data = build_record_header_with_flags(b"STAT", 0);
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        assert!(!header.is_visible_when_distant());
    }

    /// The deleted-REFR tombstone bit (`0x20`, SKY-D4-01 / #1660) is a
    /// different bit on the same `flags` field — must not be confused with
    /// VWD (`0x00010000`).
    #[test]
    fn vwd_flag_is_distinct_from_deleted_refr_flag() {
        let data = build_record_header_with_flags(b"REFR", 0x20);
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        assert!(
            !header.is_visible_when_distant(),
            "the deleted-REFR flag (0x20) must not be mistaken for VWD (0x00010000)"
        );
    }

    /// Both flags can be set simultaneously without interfering with each
    /// other — they occupy distinct bits.
    #[test]
    fn vwd_flag_coexists_with_compressed_flag() {
        let data =
            build_record_header_with_flags(b"STAT", FLAG_VISIBLE_WHEN_DISTANT | FLAG_COMPRESSED);
        let mut reader = EsmReader::with_variant(&data, EsmVariant::Tes5Plus);
        let header = reader.read_record_header().unwrap();
        assert!(header.is_visible_when_distant());
        assert_ne!(header.flags & FLAG_COMPRESSED, 0);
    }
}
