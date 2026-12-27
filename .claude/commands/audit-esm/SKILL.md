---
description: "Deep audit of the ESM/ESP plugin parser — GRUP walk, sub-record byte accounting, per-record schemas, FormID remap, CELL/WRLD walkers, ESM→ECS handoff"
argument-hint: "--focus <dimensions> --game <name> --depth shallow|deep"
---

# ESM / Plugin Parser Audit

Audit `crates/plugin/` (~102k LOC in `src/`) as a parser: GRUP walker, sub-record byte
accounting, per-record schema dispatch, FormID load-order remap, CELL/WRLD walkers, and
the `EsmIndex` → ECS handoff. Per-game audits (`/audit-fnv`, `/audit-skyrim`, …) each
sample one game's slice; this skill owns the parser itself.

**Architecture**: Orchestrator. Each dimension runs as a Task agent (max 3 concurrent).

Read `.claude/commands/_audit-common.md` and `.claude/commands/_audit-severity.md` for
shared protocol (dedup, methodology, finding format). Do not duplicate them here.

## Scope

**Crate**: `crates/plugin/src/` — `esm/reader.rs` (`EsmReader`, `EsmVariant`, `GameKind`,
`FormIdRemap`, `GlobalSlot`, zlib decompression), `esm/sub_reader.rs` (`SubReader`),
`esm/records/` (`parse.rs` = the top-level GRUP walker `parse_esm[_with_load_order]`;
`mod.rs` is a re-export barrel; `index.rs` `EsmIndex`; eight `dispatch_*.rs` routers;
`grup_walker.rs`; per-type decoders incl. `actor/`, `items.rs`, `items/consumable.rs`,
`container.rs`, `condition.rs`, `weather.rs`, `weather_settings.rs` + `weather_settings_instance.rs`
(Starfield `WTHS` schema + values), `load_screen.rs`, `pkin.rs`, `vats_camera.rs` (`CAMS`/`CPTH`), `misc/*.rs` incl. `recipe.rs` (FNV `RCPE`/`RCCT`), `story_manager.rs`,
`location.rs` (`LCTN`), `relationship.rs` (`RELA`), `challenge.rs` (FNV `CHAL`), `music.rs` (`MUSC`; Skyrim `MUST` since `03f9d2158`, #3816 piece 1), `media_location.rs` (FNV `ALOC` media location controller, `782e23d0a`/`18d7dd331`, #6882/#6906), `movt.rs` (`MOVT` movement types, M65),
`lmsw.rs` (Starfield `LMSW`/`MTPT` reflection blobs), `reflection.rs` (the BGS reflection container decoder shared by `WTHS`/`LMSW`/`MTPT`, moved out of `weather_settings.rs` by `ce5796431`, #6272; public paths unchanged via re-exports)),
`esm/cell/` (walkers `walkers.rs`, `support.rs`, `wrld.rs`, `helpers.rs`; `spaces.rs` = the load-door `SpaceGraph` cross-cell travel routes over, `7af55a0df`; `mod.rs` is a re-export hub over the
data tier `base_objects`/`cell_data`/`index`/`landscape`/`lighting`/`placed_ref`/`worldspace.rs`, `d7c47d741`),
`esm/strings_table.rs`, `esm/heap_bytes.rs` (record-index sizing for the `mem:` report), `esm/record_digest.rs` (the placed-ref / terrain / navmesh parity digest a record-layout change is held to, `ab9fcff28`, MRS-IDX-005; `esm_dim8_bench --digest` prints it), `equip.rs`, the Legacy Mod Compat load-order tier (#6670 Phase 1: `activation.rs` profile activation, `archive_pairing.rs`, `esm/raw_record.rs` single-record reader + field diff, `esm/records/provenance.rs` fold provenance, `esm/records/list_merge.rs` list-record merge; `esm/opaque.rs` undecoded sub-records kept per plugin (LMC-REC-010) with `esm/decode_probe.rs` + `esm/structural_digest.rs` + `data/decoded_subrecords.toml` measuring what the parsers decode; `mod_catalog.rs` the mechanism catalog the `--preflight` classifier reads; `load_order_import.rs` imports a `plugins.txt` / MO2 profile / Vortex deployment into a profile, LMC-ID-006; the identity key `plugin_key` lives in `crates/core/src/form_id.rs`), `esm/records/oblivion_actor_values.rs` + `oblivion_population.rs` (Oblivion's executable-defined actor-value roster and record→canonical values; the CHARAL feed), and the Redux-native tier
(`datastore`/`manifest`/`record`/`resolver`).

**Not in scope**: how a mod profile is assembled and checked before the fold (activation, plugin identity, paired archives, load-order import, the `--preflight` classifier and its catalog: `/audit-mods`; record bytes and the fold stay here); cell-loader consumption of `CellData` (`/audit-<game>` Dim 1); VMAD
translation (`/audit-scripting`); NIF (`/audit-nif`); BSA/BA2/CSG incl. the FO4 previs
header → cell-grid recovery (`/audit-parsers`); `src/extension.rs` + `crates/sdk` extension
manifests (`/audit-tooling`); WTHR/CLMT/WATR/LTEX/GRAS *translation* and HNAM sun
consumption (`/audit-exterior` — byte-level decode of those records stays here);
consumption semantics of `src/consumables.rs` / `expand_leveled_loot` (`equip.rs`) —
timed restoratives, container loot, LSCR selection (`/audit-gameplay`; the decode contract
stays here, Dim 4); CHARAL formulas (`/audit-character`).

**Ground truth**: `docs/engine/plugin-loading.md` (its first section, *The live legacy load order*, is the Phase 1 spec; PRD `docs/prd/legacy-mod-compatibility.md`), `docs/engine/esm-records.md`,
`docs/engine/pipeline-overview.md`. Every non-obvious decode should cite a
`wbDefinitions{TES4,FNV,TES5,FO4,FO76,SF1}.pas:line` range (crate docstring in
`crates/plugin/src/lib.rs`); a decode with no citation and no test is a guess
(*feedback_no_guessing*) — flag it.

## Parameters (from $ARGUMENTS)

- `--focus <dimensions>`: comma-separated dimension numbers. Default: all 8.
- `--game <name>`: restrict Dim 8 real-data validation to one game. Default: every game
  with on-disk data (`_audit-common.md` § Game Data).
- `--depth shallow|deep`: `shallow` = schema/contract check; `deep` = byte-level trace
  against real masters. Default `deep`.

## Extra Per-Finding Fields

- **Dimension**: Header & GRUP Walk | Sub-Record Byte Accounting | FormID & Load Order |
  Record Schema Dispatch | CELL / WRLD Walkers | Localized Strings | ESM→ECS Handoff |
  Real-Data Validation
- **Record / Sub-record**: 4-char code(s) (e.g. `NPC_` / `ACBS`), or `—`.

## Phase 1: Setup

1. Parse `$ARGUMENTS`. `mkdir -p /tmp/audit/esm`.
2. `gh issue list --repo matiaszanolli/ByroRedux --limit 200 --json number,title,state,labels > /tmp/audit/esm/issues.json`.
3. Read the latest `docs/audits/AUDIT_ESM_*.md` plus the ESM dimensions of the latest
   `AUDIT_{FNV,SKYRIM,FO4,STARFIELD}_*` reports — this crate's findings historically live
   there, so **that is where your duplicates are**.
4. `cargo test -p byroredux-plugin`; record the pass count (a pre-existing failure is
   context, not a finding). **Never run `--ignored` / `--include-ignored` on this crate**
   — the real-data tests parse whole masters (Starfield ≈ 4 GB parsed) and have
   OOM-killed sessions past 20 GB; use Dim 8's single-file probes instead.

**Suggested emphasis**: the 2026-08 → 09-11 reports yielded mostly Localized Strings,
ESM→ECS Handoff, CELL/WRLD and FormID remap; the 2026-09-21 report's MEDIUMs were Byte
Accounting (Oblivion `LVLO`/`LVLD`, FO4 `TERM`, `LTEX.GNAM`) and Header/GRUP (inflation
ceiling, skip-arm clamp), all found by Dim 8's real-data census — run it, don't skip it.
The 2026-09-29 report's MEDIUM/LOWs were again Byte Accounting + FormID: non-FormID `u32`s
fed to the remap (FO4 `TRDA` `FFFF` sentinel, Oblivion `EFID` char4 codes), fixed in
`9b099b31f` (#5075/#5076) — see Dim 3 shape (4). The 2026-10-08/10-09 MEDIUMs were decodes that
contradict their own `wbDefinitions*.pas` entry (SM `SNAM`/`RNAM`, REGN `WNAM`, PKIN `VNAM`,
SCOL/PKIN `FLTR`, `PKDD` Dialogue Type offset — all since fixed, #5493 `136048a95` / #5492 `dae08000d`) — open the xEdit definition for every decoder
touched since the last report rather than trusting its doc comment.

## Phase 2: Dimensions

### Dimension 1: Header Detection & GRUP Walk (highest blast radius)
Paths: `crates/plugin/src/esm/reader.rs`, `esm/records/{parse,grup_walker}.rs`
First step: `grep -rn 'group_content_end(' crates/plugin/src | grep -v 'tests/\|///'`
**Why first**: a header-size or GRUP-bounds error desyncs the whole file; everything
downstream decodes structurally valid garbage.
**Guards** (run, confirm live — not `#[ignore]`d, not vacuous):
`reader::tests::game_kind_from_header_maps_real_master_hedr_values`,
`grup_walker::tests::every_recursive_grup_walker_honours_the_shared_depth_cap` (table of
walkers nested past `MAX_GRUP_NESTING_DEPTH`; a walker missing from the table is invisible
to it — `EsmReader::for_each_record`, the bounded walk the census/probe examples share since
`0b3ae0d13` (#5819), is not in it and is pinned only by
`reader::tests::for_each_record_filters_recurses_and_skips_unwanted`; its header-only twin
`for_each_record_header` shares the private `walk_records`. The opaque collector under
`skip_group` is not in the table either: `grup_walker::tests::the_opaque_collector_honours_the_shared_depth_cap`
pins it, `8068352f6`, #7404. Nor are `esm/raw_record.rs`'s two on-demand walkers, `find_in` (`find_raw_record`) and
`note_types` (`find_record_types`, `00e5411b3`): both call the bounded accessor and no test pins their cap), `reader::tests::bounded_group_content_end_clamps_to_parent_end`, and the
`compressed_record_*` / `inflation_ceiling_clears_every_observed_vanilla_shape` tests.
**Checklist** (what the guards cannot see):
- `EsmVariant::detect` (`data[20..24] == b"HEDR"` ⇒ 20-byte Oblivion headers) has its
  length guard before the slice; no caller hardcodes a variant outside tests /
  `with_variant`.
- `GameKind::from_header(variant, hedr_version, record_version)` uses **banded** float
  compares plus the TES4 record version as a second key (Skyrim LE and FO3 GOTY both stamp
  HEDR 0.94 → record version 40 vs 2; FO4 DLC 0.95 → 131). Vanilla HEDR: FO3 0.94, FO4 1.0,
  Starfield 0.96, FNV 1.34, Skyrim SE 1.71, **FO76 — a live-service value that drifts with patches** (68.0 → 266.0 → 279.0 → 280.0 / record version 210 as of 2026-11-08, #6779; floor 60.0). A mis-band is not
  latent: FO4-only arms in `items.rs` (`ARMO DATA` swaps value/weight/health order at the
  same 12-byte length, `WEAP DATA` empty, `BOOK` 8-byte) would silently swap armor stats
  and zero every weapon. Any new per-game schema split widens this blast radius — check.
- **In a load order the base master decides the dialect** (LMC-REC-009, `7964265bb`): the fold takes a
  `ProfileGame` from the first plugin, passes its `GameKind` to every walk (`ParseOptions::game`, as
  `--preflight` does) and warns when a plugin's own header bands as another game. `ParseOptions::default()`
  reads a file as its own header says, for a single-file parse. Regression = a per-plugin `from_header`
  result reaching a fold's walk, slot or remap (`every_plugin_is_read_as_the_profiles_game`, `load_order.rs`).
- `RecordHeader::form_version` is the `u16` at offset 20 of any 24-byte header: only Oblivion yields 0, FO3/FNV hold a small value (13–15) nothing keys on — a `form_version == 0` "pre-Skyrim" test is the regression (`74c68fb2f`, #6849, pinned by `form_version_is_read_from_every_24_byte_header_and_is_zero_on_oblivion`).
- TES4 `MAST` names decode through `strings_table::decode_entry` (UTF-8, else Windows-1252), the same
  decoder the load-order importer uses; a `from_utf8_lossy` back in `read_file_header` is the regression
  (fixed in `b55c310e0`, #7594; `master_names_decode_as_utf8_else_windows_1252`).
- Missing/short HEDR falls back to `GameKind::Fallout3NV` (`Default`): confirm each call
  site is deliberate and no branch treats "defaulted" as "detected FO3". `character_rules_profile`
  reads `hedr_version == 0.0` as defaulted, so only a real 0.85/0.94 header picks the FO3 profile (`dc771cf59`, #6780); `calendar.rs::weekday_origin` likewise yields `None` for a defaulted `Fallout3NV` header, so a failed HEDR establishes no Sunday origin for the first-wins merge (`578cf909b`, #7102).
- **Universal GRUP bound** (#3503/#3721/#4076/#4644): every self-recursive walker takes
  `bounded_group_content_end(header, depth, parent_end, name)` and threads `depth + 1`
  into its `_inner`; **skip arms** too seek to the parent-clamped end via `seek_to` (the
  depth-cap arm inside `bounded_group_content_end` included). The raw `group_content_end`
  may appear only in the non-recursive top-level loop (`records/parse.rs`, the only
  `skip_group` caller), `cell/wrld.rs::parse_wrld_group` and `grup_walker.rs::walk_info_records`'
  nested-group skip (both `.min(end)` themselves). Regression = a new recursive walker on
  the raw accessor, a dropped `depth`, or a recurse/skip site that loses the `parent_end`
  clamp (guards `overrunning_child_grup_in_a_skip_arm_seeks_to_parent_end`,
  `bounded_group_content_end_depth_cap_skip_is_parent_clamped` pin fixtures, not every site).
- `FLAG_COMPRESSED`: `data_size >= 4` checked before the subtraction; declared size is
  bounded by `record_inflation_ceiling` (`min(64 MiB, max(64 KiB, compressed×2048))`, from a
  seven-master census — worst real ratio 785.9:1, a Starfield `SFTR`, #4640; 512:1 rejected
  82 vanilla records and dropped the whole plugin) and the decoder is held to
  `take(declared + 1)` by calling the archives' own `byroredux_bsa::inflate_bounded_zlib` — there is no plugin-local
  copy since `970d6bb3f` (#7100; `flate2` is a plugin dev-dependency only), and `record_inflation_ceiling` stays in the plugin.
  The inflate-and-split is the one `split_record_payload`, shared by `read_sub_records` and the later on-demand `LAND` decode (`0c7eeea0b`, #7719). Regression = the ceiling removed or a hand-rolled inflate beside it.
**Output**: `/tmp/audit/esm/dim_1.md`

### Dimension 2: Sub-Record Byte Accounting (densest bug class)
Paths: `crates/plugin/src/esm/sub_reader.rs`, `esm/records/**/*.rs`, `esm/cell/support.rs`
First step: `git log --since=<last report> --name-only --format= -- crates/plugin/src/esm/records | sort -u` (decoders touched since the last report), then re-derive their widths from the cited xEdit range.
ESM analogue of `/audit-nif` Dim 1: a wrong field width shifts every later field and the
record still "parses" with wrong numbers.
**Guard**: `records::test_support::tests::no_module_redeclares_a_local_subrecord_builder`
(fixture hygiene only — nothing here guards decode widths; since #5454, `29f8fa2ef`, it flags
any fn returning `SubRecord` built from a parameter 4-CC, not only fixed names).
**Checklist**:
- Decoders read through `SubReader`; flag direct raw-slice indexing and any private
  cursor type. `take` / `wstring` / `counted` (a failed compound read leaves the reader where it
  started) carry the VMAD (`script_instance.rs`), `weather_settings_instance.rs` and NVNM
  (`misc/world/`) shapes since `e04caa7e8` (#6367) — the three per-decoder cursors and the
  `from_le_bytes(..try_into().unwrap())` sites in `reflection.rs` are gone (a width that disagrees
  with its type now declines instead of panicking); the Oblivion `NPC_`/`CREA` `DATA`, `AIDT`, `ACBS`, `ENIT`, `EFIT`/`SCIT`, WTHR `SNAM`,
  DOBJ music and DOOR `FNAM` reads joined them with named lengths and no slice unwraps (`2a311b378`, #7104; Oblivion `AIDT` needs its
  12 bytes, an `EFIT` under 24 B declines the whole chain rather than defaulting its range to Self, #7105); a new `Option`-returning cursor or
  `unwrap` on a slice-to-array in a decoder is the regression. FormID arrays read through
  `SubReader::u32_array`, which declines a ragged body with the cursor unmoved (`f93b3463b`, #6782 — MUSC `TNAM`,
  MUST `SNAM`, WTHR `HNAM`/`WGDR`, and OTFT `INAM`, CELL `XCLR`, `KWDA` since `2a311b378`, #7107); a hand-rolled `chunks_exact(4)` / `as_chunks::<4>()` that drops a tail is the regression (clippy 1.99 turned the former into the latter, `3c9949ec9` — behaviour-preserving). `SubReader::u64` / `u64_or_default` exist for Starfield `BO64` (`9405138e9`, #6778).
- The `*_or_default` family swallows short reads: fine for optional tails, a finding
  mid-fixed-layout (silent zeros). Classify every call site.
- Fixed-size sub-records check the declared length against the schema; version-gated tails
  are gated on `GameKind` or remaining length with an xEdit citation. Length gates and field
  offsets are named constants (`PROJ_DATA_*` / `PROJ_DNAM_*`, `EXPL_*`, `PKDT_*`, `AOR2_LEN`,
  `COBJ_NAM1_LEN`, `SKYRIM_GLARE_TABLE_LEN`; `004a03fc3`, #6586), and a decoder seeks to a layout
  offset with the forward-only `SubReader::skip_to_or_eof` rather than hand-summed `skip_or_eof` gaps — a
  new bare numeric gate or gap chain is the regression.
- Repeating rows (`CTDA`, `CNTO`, `NVTR`/`NVEX` → `decode_nvtr_row`/`decode_nvex_row`,
  `LVLO`): `len / stride` with an explicit remainder check; a non-zero remainder is a
  decode bug.
- `rgb_color` (3 B) vs `rgba_color` (4 B): swapped pairs shift every later byte. Colours
  are raw monitor-space floats — never flag a missing sRGB conversion (*feedback_color_space*).
- Known offset maps — verify against the code, not older reports: TES4/FO3/FNV `RACE` `DATA` opens with
  **7** skill-boost pairs + 2 unused bytes under one constant (`0becb6ced`, #7103 — FO3/FNV read the unused word as an 8th pair, a phantom
  `(0, 0)` boost on all 22 races); `parse_race` TES5
  `DATA` starting pools at 36/40/44 (new fields land at ≥48; TES4/FO3NV and FO4/FO76 arms
  differ); the four pre-FO4 WATR decoders share one head, `decode_legacy_head` driven by a
  per-game `HeadLayout` table (`626be5d12`, #5796; parity test
  `legacy_head_decodes_every_layout_through_one_pipeline`) — a per-decoder head fix is the
  regression; WATR `SNAM` is a remapped sound FormID (`sound_form`, `1dd217412`, #6045);
  WATR `decode_data_fo3nv` shared 0..28 prefix (wind speed/direction/amplitude/
  frequency at 0/4/8/12, direction degrees-on-the-wire converted once), pinned by
  `parse_watr_186_byte_record_reads_colors_at_40_44_48` and
  `wind_direction_converts_shipped_degrees_on_the_fo3nv_dnam_arm` (this field moved twice).
- WTHR (`records/weather.rs`) sizes are per game *and* form version: `PNAM` cloud colours step
  `cloud_color_slots(game, len)` TOD slots per layer (FO3/FNV 6 at ≥96 B, Creation-era 8 at
  1,024 B, else 4; `7f4c25e3e`, #6037); Skyrim `NAM0` is accepted only at the version-prefix
  sizes `skyrim_nam0_groups` maps (10/13/14/17 groups) and `DALC` also at 24 B (`67433ee3a`,
  #6038); cloud-layer FourCCs `00TX`..`O0TX` index `byte - '0'` via `skyrim_cloud_layer_index`
  for Skyrim **and** FO4/FO76/Starfield (`f16741886` #6040, `3ab1b5557` #6039 — FO3/FNV ignore
  them, `parse_wthr_00tx_fourccs_are_inert`); Oblivion `CNAM` is the lower layer 0 and `DATA`
  bytes 1-2 the layer speeds (#6041), and its cloud tints are `NAM0` group 2 (Clouds-Lower →
  `cloud_layer_colors[0]`) and group 9 (Clouds-Upper → `[1]`) — read as FO3/FNV's Unused until
  `7ed4c7dca` (#6258; `SKY_GROUP_2`/`SKY_GROUP_9`); FO3/FNV 24-byte `FNAM` carries fog power (#6042); `DATA` byte 10 (thunder/lightning frequency) is **inverted** on the wire (255 = low, 15 = high) and is stored raw — the decode happens once at the sky boundary — while `WeatherRecord::thunder_sound_authored` is set when `SNAM` lists a Thunder-type (3) sound in both decoders (Starfield `WSLD` has no type field, stays false; `d47fe1bbd`, pinned by `parse_wthr_snam_thunder_sound_sets_the_lightning_signal`). The two decoders (`parse_wthr` for Oblivion/FO3/FNV, `parse_wthr_creation` for Skyrim/FO4/FO76/Starfield) share the RGBA unpack
  `sky_color_at`, the noon/midnight synthesis `synthesize_noon_midnight` and the fog head
  `read_fog_head` / `read_fog_power` (`ac9fa19a8`, #6223); FO4/FO76/Starfield now run the Skyrim-lineage decoder with a per-game NAM0 shape table (`nam0_layout`) and FNAM reader (`read_creation_fnam`), and Skyrim-only reads (DALC, NAM2/NAM3, MNAM/NNAM, the 272-byte side table, the wind flag) are gated on `game`; the wind-direction tail is read for Skyrim **and** FO4 (FO76/Starfield keep the fallback heading), stored as the wire byte and scaled over the whole circle once at the sky boundary (`52211ce66`, #7808; `parse_wthr_reads_the_fallout4_wind_direction`). Starfield's 608-byte NAM0 still takes the FO3-stride read (`Nam0Layout::Fo3Stride`) — no xEdit SF1 layout was on hand to move it; check before touching. A WTHR fix applied to one copy of the shared pieces is the regression. `cargo run --release -p byroredux-plugin --example plugin_inspect -- wthr-dump <game> <ESM>` before/after diffs every real master byte-for-byte.
- QUST `VMAD` fragment rows keep the `i32` after the stage as `QuestScriptFragment::log_entry` (xEdit *Log Entry*,
  the stage's `QSDT` item) in both `parse_quest_fragments` and the quest tail (fixed in `c1253300e`, #7714;
  `keeps_the_log_entry_each_fragment_binds_to`); gating on it is `/audit-scripting`, and VMAD v6 (FO4/Starfield)
  bindings stay ungated until their index is checked.
- Strings: terminator consumed exactly once; a missing terminator cannot read past the
  sub-record.
- `CONT` `DATA` is a `u8` flags byte (`CONT_FLAG_RESPAWNS` `0x02`) then the `f32` weight, 5 B on every game; shorter is not read (`8d56e3311`, #7886 — the old weight-first read gave denormal weights and the float's top byte as flags; `cont_data_reads_flags_then_weight`). `INGR` value and weight are per game (`parse_ingr`, `3ee2011f0`, #7841): Oblivion/FO3/FNV `DATA` is the weight alone and the value is `ENIT`'s leading `s32`; Skyrim and later `DATA` is value `s32` then weight `f32`; a negative value clamps to 0 (`ingr_value_and_weight_follow_the_per_game_layout`).
- Leveled lists (`parse_leveled_list_for_game`): FO76 split `LVLO` (4 B ref) + float
  `LVLV`/`LVIV`/`LVCV` companions only under `GameKind::Fallout76`; the legacy row accepts
  ≥8 bytes (Oblivion omits Count → default 1) and `LVLD` bit `0x80` becomes `LVLF 0x01`, not
  chance-none 128 (#4638). A sub-8-byte legacy `LVLO` must never become a valid reference. Oblivion `LVLC` `TNAM` is the list's creature template (`LeveledList::creature_template`, remapped, Oblivion-only; `ab5cc882b`, #7935; `leveled_creature_template_decodes_on_oblivion_only`) and a list-merge field. `LVLG` is the chance-none global that replaces `LVLD` (`LeveledList::chance_none_global`, remapped, merged; `152513b7f`, #7830), and Oblivion `LVLC` `SCRI` is the marker script (`marker_script`, remapped, merged; `c2870b6f5`, #7937).
**Output**: `/tmp/audit/esm/dim_2.md`

### Dimension 3: FormID Remap, Load Order & ESL Space
Paths: `crates/plugin/src/esm/reader.rs` (`FormIdRemap`, `GlobalSlot`), `esm/records/tests.rs`, `esm/records/common.rs`, `crates/core/src/form_id.rs`, `byroredux/src/cell_loader/load_order.rs`
First step: `cargo test -p byroredux-plugin -- every_record_parser_takes_a_remap parsers_that_take_a_remap no_parser_with_a_remap remap_fid_has_exactly_one`
**Guards**: `records::tests::all_record_parsers` walks `records/` at test time and requires
every `pub fn parse_*` to take a `remap` parameter or sit in `EXEMPT_NO_U32_READS`
(mechanically re-verified) / `EXEMPT_JUSTIFIED` (written non-FormID reason);
`parsers_that_take_a_remap_actually_use_it`; `remap_fid_has_exactly_one_definition`;
`no_parser_with_a_remap_in_scope_passes_an_identity_remap`. The `cell/` tier is guarded
structurally (remap is a required parameter of `read_form_id`). Review **new exemption
entries** in the diff — each is a human decision, not a proof.
**What the guards cannot see — the class keeps recurring in three shapes**:
(1) an unremapped field inside a *shared* decoder several parsers call
(`CommonNamedFields::from_subs_with_remap`, #4067); (2) a GRUP **label** that encodes a
FormID (DIAL topic-children label vs remapped DIAL id, #4079 — check every label-dispatch
site like a sub-record field); (3) a `HashMap<u32, _>` in `EsmIndex` keyed by, or compared
against, a raw plugin-local id. **Inverse shape (4)** — a non-FormID word routed *into*
`remap_fid`: only `0` and all-ones survive, any other top byte past the masters is silently rewritten to the
plugin's own slot (no warn since #7329, `8f915442d`; only the Starfield scheme logs, at debug, `STARFIELD_UNLISTED_MASTER`, for an ordinal past the plugin's own index, `f40c460f4`, #7913), so nothing at load time shows it on the positional games. xEdit `wbFormIDCk([…, FFFF])`
fields go through `remap_fid_or_sentinel`, Starfield `PKIN` skips its `BFCB…BFCE` component blocks, whose `CNAM`
can be a string (`parse_pkin_skips_component_block_sub_records`), and Oblivion `EFID` (a `wbChar4` effect code resolved via
`magic_effects_by_code`) through the game-gated `remap_efid` (`records/common.rs`;
`9b099b31f`, #5075/#5076); PKIN `VNAM` is xEdit's integer *Version*, stored raw as
`PkinRecord.version` (`0d436e642`, #5422, pinned by `pkin_vnam_version_stays_raw_under_remap`).
Oblivion `MGEF` `DATA` @8 is a FormID only under the Summon flags (xEdit `wbMGEFFAssocItemDecider`; otherwise an actor-value index, stays raw, `2a311b378`, #7108), and an Oblivion `ALCH` script effect's `SCIT` is remapped through the owning plugin's remap (`oblivion_effect_chain(.., remap)`, `f0a119f4f`, #7097). A new char4 code, plain integer, float or string reaching `remap_fid` is the
regression. SCOL/PKIN `FLTR` is a `wbString` filter path: both parsers store `filter: String`
via `read_zstring` with no `remap_fid` (fixed in `136048a95`, #5493; pinned by
`pkin_fltr_filter_path_stays_raw_under_remap` + `parse_scol_fltr_decodes_the_filter_path`).
CTDA `param_1` is remapped only for functions whose first parameter is a FormID:
`condition.rs::param1_is_form_id` mirrors the scripting catalog by raw function index (rows
for fn 56/71/74 were missing until `722c06a76`, #5637; M47.2 added the location/keyword/
relationship/quest-variable rows); fn 32/372/382 (GetInSameCell / IsInList / GetHasNote, FO3/FNV) joined in `102e4f5cd`, #6460; GetActorValue (fn 14) `param_1` is an AV index, not a FormID, on Oblivion/FO3/FNV/Skyrim — `remap_condition_form_ids` skips it under the per-walk `PluginGameGuard` (`actor_value_param_is_an_index`, #7109), and the all-ones sentinels `0xFFFF_FFFE`/`0xFFFF_FFFF` (Starfield `GetDistance`) skip the remap in both params (`is_param_sentinel`, `55c232f57`, #7120); `parse_condition_list` takes a remap (#7110); the FO3/FNV VATS area/visibility functions 518-521 and 525-527 take a reference (528 left out: *IsInCriticalStage* on Skyrim/FO4; `359e65b1c`, #7725), and `GetVATSValue` (fn 408, `Fallout3NV` or no walk guard) remaps `param_2` only for the queries that name a form (`vats_value_param_is_form_id`: 0-3, 9, 10; `84b551a75`, `get_vats_value_remaps_param_2_only_for_the_form_queries`); `param2_is_form_id` is the second-parameter twin (fn 605/181/
576/606/608 — everywhere else `param_2` is a literal); the drift guard lives in the scripting
crate (`param1_form_id_table_matches_the_condition_catalog`) — a new catalogued
FormID-param function needs its row.
**Checklist**:
- `GlobalSlot::Regular` keeps 24 bits and regular allocation stops at `0xFB` — `0xFC` is the
  Papyrus VM's synthetic alias-owner byte (`0edc61bbf`, #5988; a regular `0xFC` slot is the
  regression); `GlobalSlot::Light` (`0xFE` space) packs a 12-bit
  sub-index and keeps only the low **12** object-id bits (`0x0FFF` masks on both sides);
  `GlobalSlot::Medium` (`0xFD`, Starfield) packs an 8-bit sub-index + 16-bit object id.
  The TES4 master bits are per game (#4639, `ProfileGame::is_light` / `is_medium`): Starfield small `0x100` /
  medium `0x400`, Skyrim SE + FO4 light `0x200`, every other game none — a `0x200` test on
  Starfield (*Update*) or a pre-ESL game is the regression. `FileHeader.light_master` /
  `medium_master` read the bits as the file's own header game would; the fold re-reads
  `record_flags` as the profile's game (LMC-REC-009, `7964265bb`), so a fold allocating from
  those two booleans is the regression. `allocate_global_slot`
  (`load_order.rs`) must keep the three spaces disjoint. A light or medium plugin's own record
  past its object space is still masked into it; the fold only counts and warns (LMC-ID-008,
  `FormIdRemap::is_outside_own_object_space`; `own_records_past_the_object_space_are_flagged`,
  `a_light_plugins_records_past_its_object_space_are_counted`).
- `FormIdRemap::remap` arms (`FormIdScheme::Positional`, every game but Starfield): raw `0` → `0`
  (null sentinel, must not become a live ESL id);
  all-ones "none" kept as authored; in-range master; any index at or past the master count =
  the plugin itself (xEdit `FileFileIDtoLoadOrderFileID`, #7329 — passing it through made it
  another plugin's form; `form_id_past_the_master_list_is_the_plugins_own`). So a non-FormID field routed through
  `remap` is a bug: it is rewritten (the CREA `WNAM` float, `FMRI` index — now `NpcFaceMorph::index` — and FO3/FNV
  `XATO` string once were; `npc_non_formid_fields_are_not_remapped`). REFR `XATO` / `XTXR` are not read at all since `49df86404` (#7944): no game writes them as texture overrides (FNV's `XATO` is the activation prompt), pinned by `parse_refr_extracts_fo4_override_subrecords_and_skips_xato_xtxr`; `XTNM` is the teleport-message `MESG` (`PlacedRef::teleport_message_ref`, remapped; `e3d798871`, #7876), never a land texture-set override.
  Plugins in a Starfield profile get `FormIdScheme::Starfield` (chosen
  from the profile's game in `load_order.rs`; `0a2955d33`, #6118): `0xFE` + 12-bit ordinal
  among the file's **small** masters, `0xFD` + 8-bit ordinal among its **medium** masters, any
  other top byte an ordinal among its **regular** masters only, ordinal == that kind's count
  = self, and so is any ordinal past it (`remap_starfield`; positional
  decode had two small masters claiming 61k shared ids). Pinned by the `starfield_*` tests in
  `reader.rs`; a fixture or new caller building `FormIdRemap` for Starfield with the default
  scheme is the regression.
- Master list read in file order; a missing master fails diagnosably, not as a silently
  shifted slot table. Which plugins activate, and in what order (identity, paired archives and load-order import included) → `/audit-mods` Dim 1; the walk here reads the activated order.
- The fold resolves masters through one name → position map and a bitset closure
  (`transitive_masters` → `MasterClosure`, `e4a03118b`, LMC-PERF-002; `the_master_closure_matches_a_walk_of_the_graph`,
  with the timing cases in `load_order_scale_tests.rs` in the ignored lane).
- Multi-plugin is live (`--master` repeatable → `parse_esm_with_load_order`); `parse_esm`
  passes `None`. Verify every embedded FormID in a newly-touched parser goes through
  `remap_fid`. The guard walk sees only `pub`/`pub(crate)`/`pub(super) fn parse_*` in
  `records/` (files named `tests.rs` and `#[cfg(test)]` modules excised) — `decode_*` /
  `from_subs*` helpers and `cell/` are outside it.
- Parallel walk (#3813, `parse_record_indexes_in_load_order_with_archive`): walks run on
  the rayon pool, but slot allocation, remap construction, `.STRINGS` loads, the provenance/list-merge/opaque notes and the
  `merge_from` fold stay on the calling thread in load order — fold order, never completion
  order. Guard: `load_order_parallel_tests::parallel_walk_matches_the_inline_walk_on_a_localized_master_chain`.
**Output**: `/tmp/audit/esm/dim_3.md`

### Dimension 4: Record Schema Dispatch & Coverage
Paths: `crates/plugin/src/esm/records/{parse,index,items,container,actor_value_derive,load_screen}.rs`, `records/dispatch_*.rs`, `records/misc/*.rs`, `crates/plugin/src/equip.rs`
First step: `cargo test -p byroredux-plugin -- dispatch_handled_fourccs every_index_map_is_a_category`
**Guards**: `records::tests::dispatch_handled_fourccs_matches_the_live_dispatch_arms`
(`DISPATCH_HANDLED_FOURCCS` ↔ the live match in `parse.rs`; era-gated arms count as
handled, `PDCL` is deliberately absent; `LCTN`/`LCRT`/`RELA` are routed through `dispatch_misc_stub` into typed maps since M47.2, and `LCTN` is in the list — the stale "LCTN has no arm" prose was corrected in `cacdbb955`, #6451; `AORU` is a `dispatch_misc_gameplay_a` arm);
`index::tests::every_index_map_is_a_category_or_a_recorded_exclusion` (every `EsmIndex`
map is a `categories()` row — `map_category!` or a hand-written row recognized by its count
closure, like `dialogues` and `game_settings` — or a reasoned exclusion: `record_types`, `partial_records`, the derived
`generic_greeting_form` cache, the derived `game_settings_by_edid` side-table, `opaque_subrecords` (LMC-REC-010 — taken out per plugin by the fold, never merged); the non-`HashMap` `deleted_record_metadata` /
`skipped_unconsumed_groups` sit in its `MANUALLY_MERGED` table); `cell::plugin_loading_doc_pin_tests::the_documented_esm_cell_index_lists_every_field` and
`…::the_audio_record_split_matches_the_dispatcher` (docs ↔ code).
**Checklist**:
- Build the live matrix per record type: typed decode / minimal stub
  (`parse_minimal_esm_record`, EDID+FULL — `dispatch_misc_stub.rs` also hosts typed
  decoders: `LSCR`, `CLOT`/`CCRD`/`CMNY` → `items`, FNV `RCPE`/`RCCT` → `misc/recipe.rs` (`e9e97856e`),
  `CAMS`/`CPTH` → `vats_camera.rs` (`db042e899`)) / skipped. Report the delta against
  *record_type_catalog* as coverage, not bugs. A stub must advance the reader correctly;
  the unknown-record path skips by declared size and never `warn`s per record on a vanilla
  master.
- Per-game schema splits within one record (`ARMO/WEAP/AMMO DATA`, `BOD2` vs `BMDT` vs
  Skyrim's pre-BOD2 `BODT` — 8 or 12 B, same leading biped mask, read in both `ARMO` and
  `ARMA` since `479414ffe` (#5358; every Skyrim.esm ARMA authors it, so BOD2-only decoding
  zeroed all 766 masks), `SCOL/PKIN/TXST`, FO76 `LVLO`) switch on `GameKind`. Oblivion's 4-byte
  `ARMO BMDT` is a u16 Biped Flags + General Flags byte — the mask is the u16 only
  (`a8e37e5fd`, #5696; a u32 read put General Flags in bits 16-23 on 661 of 996 armors);
  FO3/FNV keep the u32. Starfield has no `BOD2`: `ARMO`/`ARMA` read `BO64`, one u64 over Starfield's own biped table (bits 0–31 clothing layer, 32–63 spacesuit layer; `ItemKind::Armor`/`ArmaRecord` `biped_flags` is a `u64` for every game, widening losslessly; `9405138e9`, #6778, real-data pin `starfield_armor_reads_its_64_bit_bo64_masks`, ignored lane). Starfield `RACE` also authors `BO64` and stays undecoded. **`ACRE` is not Oblivion-only**
  (FO3 ships 3,349 `ACRE` vs 2,154 `ACHR`) — flag any new per-game gate on it.
- **Consumables / items decode contract** (decode only; consumption is `/audit-gameplay`):
  `ALCH` effect chains via `parse_alch_for_game`; `MgefRecord.instant_restoration_av` via
  `parse_mgef_for_game`; Oblivion `parse_clot` → `ItemRecord`; `IMOD`/`CCRD`/`CMNY`
  carried as items; `LVLI` multi-pick (flag `0x04`) vs single-pick highest-eligible,
  pinned on the shipped FNV master. `expand_leveled_loot` retains unknown terminal ids and
  saturates counts — check it agrees with the decoder's `LeveledEntry` semantics. A placed `LVLC`/`LVLN` reference's actor comes from the rolling `pick_leveled_actor` (returns the base and a count, capped at `MAX_LEVELED_ACTORS`; Chance None per list through `LeveledList::rolls_nothing`, so an `LVLG` global replaces the authored `LVLD` like the loot walker's, `#7978`; top level, all-levels window; `97de2b987`, #7811), with `leveled_actor_template` giving the outermost list's `TNAM` template (`ab5cc882b`, #7935); an FO3/FNV templated shell rolls its list at the placement's level scaled by `PlacedRef`'s `level_modifier` (`XLCM`; `a0fac06c2`, #8108); the engine-side use (spawn, saved pick) is `/audit-gameplay`.
- **Oblivion magic / ranged-weapon fields** (decode only; the cast and bow rules are `/audit-gameplay` / `/audit-character`;
  `c44ed44f3` #7055, `9feaee8c5` #7079, `fba412ebb`): `SPIT` is `decode_spit` → `(type, cost, flags, level)` — Oblivion's
  cost is meaningful only with the Manual Spell Cost flag (bit 0), its `level` is the Novice..Master byte at @8, FO3/FNV
  and Skyrim+ keep `level = 0`; `EFIT` @16 range and `SCIT` @4 school land on `MagicEffectItem::range` /
  `script_school` (`None` off Oblivion; the former parallel `ranges` vec is gone — `oblivion_effect_chain` reads
  `item.range`); `AMMO DATA` keeps speed (Oblivion, FO3/FNV) and the Oblivion flags dword on `ItemKind::Ammo`
  (`speed`/`flags`, 0 where the layout carries none — Skyrim's speed is its `PROJ`'s); Skyrim `WEAP DNAM` @4 is the
  speed; Oblivion `WEAP` `ignores_normal_resistance` is `DATA` flag bit 0 **or** any `ENAM`. Guards:
  `oblivion_weapon_ignores_resistance_by_flag_or_enchantment`, `skyrim_weapon_dnam_keeps_the_speed`,
  `oblivion_ammo_keeps_the_speed_and_the_resistance_flag` (`items.rs`); real data `crates/plugin/tests/bow_real_data.rs`
  (ignored lane) and the `spell_cast_census` example.
- **Fallout item data** (`648b5935e`; all gated to FO3/FNV; decode only — barter, loot and condition use are
  `/audit-gameplay`): the `COED` that follows a `CNTO` or `LVLO` row → `condition` (f32 @8, kept only in 0..=1) on
  `InventoryEntry`, `NpcInventoryEntry` and `LeveledEntry`, part of each list-merge entry's data;
  `equip::expand_conditioned_loot` carries it through leveled expansion (the deepest entry that authors one wins). `CONT` dispatches
  through `parse_cont_for_game` (`parse_cont` assumes Skyrim and drops `COED`, so a production caller of it is the
  regression). `CommonItemFields::quest_item` is record-header bit 10 (read on Oblivion too, for every item arm including `CLOT`/`SGST`/`SLGM`/`IMOD`/`CCRD`/`CMNY`: `d0936aaf0` #7842, `65d8a2398` #8047; Oblivion `SGST` is an item since `e4a80b2dc`, #7840), `non_playable` is `ARMO BMDT` general flags `0x40`,
  `fallout_equip_type` is `ETYP`; `ClassRecord` / `NpcRecord::fallout_services` come from `CLAS DATA` / `AIDT`;
  `PlacedRef::merchant_container` is an `ACHR` `XMRC` (remapped); an `ALCH` with value 0, a full `ENIT` and the
  no-auto-calc bit clear takes its effect count as value. All item labels except `OMOD` and `CMPO` dispatch through one
  `extract_records_with_modl_and_flags` walk (`dispatch_items.rs`).
- **Crafting decode** (M43, #7656/#7658; benches, recipes and modification are `/audit-gameplay`): `COBJ` ingredients are
  Skyrim's `CNTO` or FO4's 8-byte `FVPA` rows, the yield `NAM1` or `INTV`'s first u16 (`parse_cobj`, neither arm
  game-gated). `FURN` `WBDT` → `EsmIndex::workbenches` (Skyrim and FO4 only; FO4 authors the bench-type byte alone; every
  such base gets an entry, so an override that drops `WBDT` replaces it). `OMOD` → `ObjectModRecord` on `object_mods`
  (`parse_omod(subs, game, remap)`; Starfield's `DATA` has no form-type signature at offset 10 but a length-prefixed instance-data class name, so only its class and the attach point after it are read and slots and property rows stay empty, `1b0f09606`, #7873, `starfield_omod_data_reads_the_class_name_and_the_attach_point_after_it`): the FO4 `DATA` tail (attach parent slots, keyword add/remove rows, `SummedEdit` for weapon Attack Damage
  and armor Weight) is read only when its four counts add up to the length, and only a float MUL+ADD row with Value 2 = 0
  is modelled — anything else on that property is `Unmodeled`, never a guess. `CMPO` `MNAM` → `component_scrap_items`;
  item `APPR` / `CVPA` → `CommonItemFields::attach_parent_slots` / `components`. Guards
  `omod_data_reads_the_slots_it_opens_and_the_keywords_it_adds_and_removes`,
  `omod_summed_properties_take_modelled_rows_and_decline_the_rest`,
  `parse_cobj_reads_the_fallout_4_component_array_and_yield`, `parse_workbench_reads_the_bench_type_and_the_skill`.
- **`LSCR`** (`parse_lscr`, header flags via `extract_records_with_flags`): `LNAM` stores
  grid **Y before X**; malformed known fields land in `malformed_fields` rather than
  producing an unrestricted screen; truncated fixed fields are safe and visible.
- **Skyrim hand-equipment fields** (decode only; slot rules and dual wield are `/audit-gameplay`; `50e8e7712`,
  `d3460fa73`, `9f9efec2f`): `EQUP` → `EsmIndex::equip_slots` (`parse_equp`, remapped `PNAM` parents; `slot_hands`
  derives the hands from the leaf slots' editor IDs); remapped `ETYP` on `WEAP` (`weap_etyp_equip_type_is_remapped`),
  on `ARMO` (`ItemKind::Armor::equip_type`, Skyrim and later) and on `SPEL` (`SpelRecord::equip_type`, Skyrim only);
  Skyrim `CSTY` 4-byte `DATA` bit 2 → `CstyRecord::allows_dual_wield` (`parse_csty(.., game)`; `CSTD` stays the
  FO3/FNV flags); `RACE` flag bit 30 → `RaceRecord::skyrim_can_dual_wield`; Skyrim `NPC_` `ZNAM` →
  `combat_style_form_id` (Use AI Data template category). `MGEF` also keeps remapped `KWDA` (`MgefRecord::keywords`).
  Guards `the_skyrim_hand_slots_take_the_hands_the_ck_describes`, `load_order_hand_catalog_tests.rs`
  (`skyrim_spell_override_resolves_its_authored_equip_slot`; the official-load-order pin is ignored lane, `ff1c12d8c`, #7407).
- **`TPLT` "Use Script"** (`TEMPLATE_FLAG_USE_SCRIPT` `0x0200`, `equip::scripts_terminal`; `e24a6cc28`, Refs #4137):
  Skyrim only, the template chain's `VMAD` scripts attach **beside** the actor's own (measured from SE saves against
  the CK page's wording; attach is `/audit-scripting`). FO3/FNV and FO4 are unmeasured and keep the actor's own.
- **`TPLT` "Use Def Pack List"** (`0x0400`, `TEMPLATE_FLAG_USE_DEF_PACK_LIST`): `NPC_` `DPLT` →
  `NpcRecord::default_package_list` (remapped, a list-merge field) resolves into `ResolvedNpc::default_packages`, and
  `ResolvedNpc::package_candidates` is the one place the ambient list is built (`PKID` first, then the `FLST` entries,
  null slots and repeats dropped; the global Default Pack List object is not modelled). Fixed in `6805b264b`, #4137;
  pinned by `parse_npc_reads_the_dplt_default_package_list` and, in the bin,
  `dplt_default_package_list_supplies_the_ambient_packages`. A spawn or revive path reading `ai_packages` alone is
  the regression.
- **`TPLT` "Use Stats"** resolves each absent stat *down the chain* to the deepest record
  that authors it (`resolve_inherited_field`, #4086; `TPLT_MAX_DEPTH` 6) — the terminal
  outranks a shallower record and a one-hop chain is unchanged. Check new stat fields join
  the per-field walk instead of comparing only the chain ends. "Use Model/Animation"
  (`TEMPLATE_FLAG_USE_MODEL_ANIMATION`, `ResolvedNpc::model`) resolves model-less templated
  `CREA` shells through their `LVLC` pick (`011ad0c07`, #6075; 63% of FNV fauna placements). A terminal `level` of 0 (30/3,816 FalloutNV.esm `NPC_`) backfills from the authored entry level of the deepest `LVLN` the walk picked through (`last_pick_level`, `ResolvedNpc::level()`), so its owned leveled lists are not expanded at level 0; an authored level or a list-less chain is unchanged (`4fbff2c6c`, #4232 — `effective_actor_level` itself stays unfloored, #3081). `ResolvedNpc::level()` is **Oblivion-aware**: ACBS bit 7 is *PC Level Offset* there (FO3/FNV's *PC Level Mult* stand-in `calc_min.max(1)` is not a level), so a record carrying `oblivion_pools` resolves at `actor_level_at_spawn` and an NPC's (not a creature's) is held to `min(own, player)`; the spawn boundary supplies the player's level via `ResolvedNpc::with_player_level`, and a caller without one reads as before (`cc907aa92`, #7193, pinned by `oblivion_leveled_lists_resolve_at_the_actor_level_held_to_the_players`). The lineage-wide Player base `NPC_` (FormID 7) has one home, `PLAYER_NPC_FORM_ID` / `player_npc_form_id(game)` in `records/actor/mod.rs`; the binary's inventory re-exports it (`3fd30c4f1`, #7211) — a new bare `7` for the Player base in the plugin/scripting crates is the regression. The player *reference*
  `0x14` is `PLAYER_REFERENCE` in the same module (fixed in `881482a13`, #7527); a re-declared local copy is too.
- **The fold's provenance and the levelled-list merge** (#6670, LMC-REC-002/-003/-004/-005/-006/-007/-010; the fold lives in
  `parse_record_indexes_in_load_order_with_policy`, `byroredux/src/cell_loader/load_order.rs`). Per plugin, in load
  order and on the calling thread, **before** `merge_from`: `FoldProvenance::note_plugin` (`provenance.rs`) notes every
  form the plugin carries that an earlier one did (an override, or a `DELE` deletion is a carrier) and every form it
  defines in an ID space it does not own (an injected record), storing only those; then `ListMerge::note_plugin`; after
  `merge_from`, `lists.apply`. `LoadOrder::record_winner` (provenance's winner) replaced the SCPT-only *script_winners*
  table (#5428) — an override keeps the master's FormID, so the FormID's slot byte names the *definer*, never the
  winner. The slot owner is resolved lazily from a once-built `GlobalSlot` → position map, only when it decides
  something (`459e07b16`, #7250, pinned by `the_slot_owner_is_asked_only_when_it_decides_something` — a per-record
  `slots.iter().position` scan is the regression, the fold has no plugin ceiling); an injected form a later plugin
  overrides leaves the injected list, as `note_writer` already did (`944c0005a`, #7247, `an_injected_form_names_its_injector_and_a_later_override_follows_it`).
  **Under the default `--merge-policy merge`, list-carrying records are no longer last-write-wins** (`list_merge.rs`, generic over
  the record type: a `ListRecord` names its lists, scalar fields and `EsmIndex` map, implemented by the `list_record!` macro, which
  destructures the record whole so a new field does not compile until it is named): `LVLI`/`LVLN`/`LVLC`/`LVSP`, `FLST`, `OTFT`,
  `CONT`, `NPC_`/`CREA` (inventory, factions, spells, perks, keywords, actor values), `RACE` (spells, keywords, race relations),
  every carried item type (keywords, attach points) and the activator/flora/furniture/container keyword lists in `placed_object_keywords`
  (`ListKind`; `4870178b3`, `547668280`, `40089b42e`). Independent overrides (neither declares the other as a master, directly or
  transitively) are diffed against their base — the latest earlier carrier among the plugin's own masters — per entry form as a
  multiset of the rest of the entry, an add/remove/change applied to the merged list, the later plugin winning a form or field
  (editor ID, chance none, flags, name, level) and the earlier operation kept as overruled; a plugin that masters every contributor
  wins whole; `legacy` keeps last-wins for everything. LMC-REC-006 ownership (`84e0cc3a7`): an override equal to the record it
  would replace is a no-op (no wholesale win, no contributor), an independent override equal to its own base changes nothing, and a
  record counts as merged only when more than one plugin's changes are in it or it differs from what `legacy` keeps. A re-level must
  be one change (a form left twice in the list is the regression); a form list's `0xFFFFFFFF` slots hold their place and are never an
  operation, and additions append so index-keyed consumers keep their indices; AI packages and a consumable's effects are one field
  (order is meaning), and so are an item's `CVPA` components; an item's kind compares as authored (`ItemKind::authored`, so the fold's `OMOD` loose-mod promotion is not a
  change). `LCTN` merges its keywords per form, with its reference tables as one field (`802ee3336`); `QUST` merges by
  member (stages, aliases, scripts and so on each won whole, never combined; `c42da90b9`). FO4/Starfield write overrides of both as
  partial forms (record flag `0x4000`, `FLAG_PARTIAL_FORM` → `EsmIndex::partial_records`), and under either policy
  `merge_from` overlays a partial one on the record it overrides (`LctnRecord::overlaid_on` / `QustRecord::overlaid_on`;
  `2831d317a`, Refs #7275). Each inherits by its `carried` bits (QUST follows xEdit's member order; stages, objectives
  and aliases are carried or inherited whole), so a newly decoded top-level member needs a bit *and* an `overlaid_on`
  arm or a partial override's value is dropped. The code marks the `LCTN` reading as inferred. Partial `CELL`, `DIAL` and
  `WRLD` overrides inherit too (#7275 closed, `83a4eb7cf`; xEdit `Core/wbConflict.pas`, `vnfIsPartialForm`) by a second
  route: for FO4 and Starfield only (`carries_partial_fields`) `read_sub_records` records which sub-record tags the record
  carried (`PartialFormPayloads`, `EsmIndex::partial_form_payloads`), and `merge_from` copies each omitted member from the
  earlier record before the child-record fold (`inherit_partial_cell` / `inherit_partial_worldspace` in `cell/index.rs`, the
  `DIAL` header block in `records/index.rs`). Those are hand-written tag → field lists, so a newly decoded `CELL`, `WRLD`
  or `DIAL` header member with no row is cleared by a partial override. A grid-less partial exterior `CELL` is deferred
  (`unkeyed_cells`) and resolved to its earlier tile by FormID, else dropped with a warning; any new post-walk pass over
  cells must chain that map, as the navmesh drain and `spatial_units::normalize` do. A partial `WRLD` without `EDID` walks
  under a private NUL-prefixed key until the fold takes the earlier key, and a renamed one moves its cell, persistent-cell
  and climate buckets together. `plugins.conflicts` marks partial overrides `[partial]` (`FoldProvenance::is_partial`). Guards `a_partial_location_inherits_what_it_leaves_out`,
  `a_partial_quest_inherits_what_it_leaves_out`, `a_partial_location_override_inherits_and_is_marked`,
  `partial_cell_overrides_use_authored_members_and_fold_children`, `partial_world_and_gridless_exterior_cell_keep_their_children`,
  `partial_dialogue_inherits_omitted_topic_fields_and_merges_info`. `LCTN`'s Master
  (`LC*`), Added (`AC*`) and Removed (`RC*`) tables decode apart (`LctnRefTables`; the effective tables are Master plus
  Added less Removed); how several plugins' tables combine is unsourced (#7276, open) and the winner's are kept.
  Every record with neither a list nor a quest's members follows `legacy`.
  Guards `list_merge_tests.rs` (per-kind cases, the no-op/unchanged ownership pair)
  and `independent_mods_merge_a_levelled_list_that_legacy_overwrites` (`commands/plugins.rs`). The conflict report
  (`plugins.conflicts [formid [fields]]`, `--plugin-report`, `byroredux/src/commands/plugins.rs`) names the record's **owner** — the last contributor under the merge policy (`ListMergeRecord::owner`), not a later override that is a no-op, marked `[no-op]` / `[changes nothing]` in the chain (`0b4152b92`, LMC-REC-007) — and reads each carrier's
  record back through `raw_record.rs` (`find_raw_record`, loading only the top-level groups the type can sit in) and
  judges each override against the record it replaced — changed, identical (an ITM) or a revert to the definer's; a
  repeated sub-record compares as a multiset, and `FLAG_COMPRESSED` is masked out of the flag comparison since it is
  how the saving tool wrote the record (`34e1a9f50`, #7248; `single_fields_compare_by_bytes_and_lists_as_multisets`,
  `each_override_is_judged_against_the_record_it_replaced`). A form-ID field that differs in bytes only because two
  files index a shared master differently is reported as such (`same_form_id_encoding`), not as a value change.
- **Deletions leave the cell-index maps too** (LMC-REC-004, `422e2bd6f`): the `cell_category!` rows (cells, statics, pack-ins, static collections,
  movables, texture sets, material maps) once had a no-op prune, so a deleted base record survived in `cells.statics` / `cells.packins` / the cell maps
  (Skyrim SE `0006CD7C`, FO4 DLCCoast interior `001DFB07`). The form-keyed rows now `retain` live forms and the `cells` row is `prune_deleted_cells`
  (interior, exterior grid and worldspace-persistent maps; a held reference no deletion covers is logged, what the engine does with one is an
  undocumented Phase 0 item, not a finding). Guard `load_order_deletion_tests.rs` (`fnv_/skyrim_/fo4_deletions_leave_the_merged_index`, ignored lane, against
  an independent raw walk); a new `cell_category!` row with a `|..| {}` prune is the regression. Placements keep their own tombstones (#1660, #2370).
- **Undecoded sub-records are kept, not dropped** (LMC-REC-010, `55f4f8bee`; `esm/opaque.rs`): `parse_esm_with_options(.., ParseOptions { collect_opaque })`
  makes the reader (`enable_opaque_collection`, hooked in `read_sub_records` / `skip_record` / `skip_group`) note, per remapped FormID, every sub-record
  `data/decoded_subrecords.toml` does not list as decoded for the record type, and every record or group no parser reads, whole; Deleted records are not
  noted. The fold asks for it for every plugin **after the first** (`idx > 0` — the game's own master stands in for the official/user boundary until
  LMC-REC-008), stamps each with its plugin in `LoadOrder::opaque()` (`OpaqueStore`, every carrier of a form kept) and takes it out of the index
  (`opaque_subrecords`), so it never reaches `merge_from`; `plugins.conflicts <form>` and the summary report it. The table is *measured*, not hand-written:
  `decode_probe.rs` re-parses a rebuilt plugin with one tag removed at a time and compares `structural_digest` (moved here from the load-order tests), and
  `inspect decoded-subrecords` regenerates the file byte for byte. Hazards: a table entry for a tag no parser decodes drops that tag's bytes (the
  ignored `decoded_table_real_data.rs` lane fails first on it); a parser that gains or loses a decoded sub-record needs the table regenerated; a
  game or record type with no entry keeps everything (errs toward keeping). The table gate had gone stale unrun, listing
  `TREE` tags no parser decodes after `348201597`; `02ff9cc16` (#7533) regenerated it and added
  `decoded_table_real_data` as its own step of the manual-only `parsers` job in `real-data-gates.yml` (no registered
  runner; the workflow measured a 1.6 GB peak over six games). It went stale unrun again within days, five of six
  sections both ways (tags the #7329 gates stopped reading were still listed, so a mod's bytes were dropped;
  regenerated in `f176503ef`, #7733). Compare `git log` of the table with the parser commits
  after it: only that lane compares the two. The measurement can also be fooled by index data that records tags nobody
  decodes: `83a4eb7cf`'s partial-form carried-tag list made every sub-record of a sampled partial form look decoded
  (17 Starfield `WRLD` tags), so `index_digest` clears it (fixed in `75d04ab9e`, #7547;
  `a_partial_forms_carried_tag_list_does_not_mark_a_sub_record_decoded`). Any new raw-tag bookkeeping on `EsmIndex`
  must be left out of that digest. Guards in `opaque.rs` (`a_read_record_keeps_only_the_undecoded_sub_records`,
  `a_skipped_record_is_kept_whole`, `the_store_keeps_each_carrier_of_a_form`) and `the_fold_holds_a_mods_undecoded_sub_records_and_not_the_masters`.
- **Fold conformance gate** (`90a6770bd`): `docs/smoke-tests/lmc-fold-conformance.sh` runs the ignored `fold_conformance_tests.rs` dump of each installed
  game's official load order (plus `BYRO_FOLD_PROFILES`) and diffs it against `scripts/lmc-fold-oracle.py`, a raw read applying the last-carrier rule:
  presence and record type per form, tombstones in every category, placed references, navmeshes and the provenance winner. The record types the parser
  leaves unindexed are pinned per game (`UNINDEXED` in the oracle; any other missing type or requested winner fails, as does a run that checks nothing;
  `23c5f03a7`, #7630; CI runs its `--self-test`); a FormID whose mod index points past the master list is checked as the plugin's own (#7329). A fold change with no run of it is unmeasured.
- `EsmIndex::merge_from`: last-write-wins matches Bethesda override semantics (levelled lists excepted under `merge`, above); `game` is
  only adopted when `other.total() > 0` (a failed-parse `EsmIndex::default()` must not
  relabel the load order as FO3/FNV, #3403); `character_rules` is first-non-`NONE` wins.
  **Exception — `dialogues`** (`168b81322`, #5375): an override DIAL replaces only the
  header fields and folds its INFOs into the master's list by FormID (same id in place, new
  id after its `PNAM` predecessor), and the prune arm drops Deleted-INFO tombstones from every
  topic; whole-record `extend` erased 8.5–9.9k FNV INFOs per DLC. An override's `PNAM == 0`
  run keeps authored file order through one per-override contribution cursor
  (`fold_infos_into_topic`, `5356c8780`, #5494 — the first contribution goes to the front, later
  ones follow the previous; the run's position relative to the master's heads is an unsourced
  engine choice). Since `0c2bd4d6d` (#5644) the fold is one pass over a FormID → node map;
  `fold_info_into_topic_reference` is the test-only one-at-a-time twin and
  `batched_info_fold_matches_the_one_at_a_time_fold` pins that the two agree.
  `game_settings` is also a hand-written category row: GMST resolves by EditorID in load order, not FormID
  luck — `insert_game_setting` (the only parse-path insert) keeps `game_settings_by_edid`
  (lower-cased EditorID → winning FormID) coherent, `game_setting_float` reads it first, and the
  prune arm drops pointers into tombstoned FormIDs (`824bb58c6`, #6350; pinned by
  `game_setting_duplicate_editor_id_across_distinct_form_ids_resolves_last_loaded`). A parse path
  inserting into `game_settings` directly leaves the linear-scan fallback (test fixtures only) serving.
  Top-level maps merge through `categories()`; `EsmCellIndex::merge_from` destructures
  exhaustively (#4904 — a `..` there is the regression that dropped `landscape_grasses`).
  A non-partial CELL override's record fields come from the override **as parsed** — an omitted
  sub-record is omitted on purpose (Update.esm drops `XCWT`, a DLC drops `XCRI`; FO4/Starfield
  partial forms are the exception above); only child
  records (placements, landscape, navmeshes, pathgrids) and a missing EDID inherit from the
  base (`merge_cell_override`, exhaustive `CellData` destructure; `2fa227d72`, #6086, pinned by
  `cell_record_fields_come_from_the_winning_override` / `child_records_still_inherit_from_the_base`).
  A REFR an override re-authors under another CELL is swept from every other held cell
  (`765e387a0`, #6084, `a_refr_moved_into_another_cell_leaves_one_copy`).
- M47.2 added typed maps: `locations` (`LCTN`, `misc/location.rs`), `location_ref_types` (`LCRT`),
  `relationships` (`RELA`, `misc/relationship.rs`), `condition_forms` (Starfield `CNDF`),
  `keywords` (`KYWD` EDID only), `SNDR` into the `sounds` map via `parse_sndr` (`soun.rs`),
  RACE FO4/FO76/Starfield `SRAC`/`SADD`/`SAKD`/`SGNM`/`SAPT`/`STKD`/`SRAF` subgraph data (`SubgraphRole::from_raw(raw, game)`: value 3 is *Linking Only* on FO76/Starfield and *Idle* on FO4, Starfield 5–7 are Mt/Weapon/FurnitureGeneration; `SADD` stays one-per-race, not per entry — a raw scan of all 55 Starfield masters finds 17 races authoring it once, ahead of the first entry; `40cebd21d`, #6621), `KWDA` on
  `CommonNamedFields`, PERK entry bodies (`PerkEntry`/`PerkEntryBody`, EPFT/EPFD per the
  xEdit layout), and a "Use Base Data" template chain terminal (`ResolvedNpc::base_data`). The
  `EsmIndex::categories()` count is pinned in `records::tests` (122 at HEAD; the crafting additions are `workbenches`, #7656, and `component_scrap_items`, #7658) — read the live
  number there; each new map must be a category row or a recorded exclusion. M43 added FO4 `AORU`
  attraction rules (`attraction_rules`, `parse_aoru` in `misc/world/keyword.rs`) and the `KWDA` side table
  `placed_object_keywords` (FURN, FLOR, ACTI, CONT; `kwda_keywords` in `common.rs`) — a category row; every such base has an entry, empty when it
  authors none, so an override that drops its keywords replaces them in the fold (`547668280`), and `EsmIndex::furniture_keywords()` is now a method
  deriving the FURN entries by record type, never a second map (read by `byroredux/src/crafting.rs`); `complex_scene_object` (the `DOBJ` `CMPX` pair, read
  by `complex_scene_object` in `dispatch_misc_stub.rs`; later plugin wins in `merge_from`) is a scalar
  and a recorded exclusion. Music sources (#6870/#6882, `782e23d0a`; `0ee86586a`): `EsmIndex::default_music` (last plugin wins in `merge_from`) holds DOBJ's five FO3/FNV positional `DATA` slots, or Skyrim/FO4's named `DNAM` keys (`DFMS`/`BTMS`/`DTMS`, `parse_named_default_music`); Skyrim/FO4 also decode `WRLD` `XLCN` (`WorldspaceRecord::location_form`) and `LCTN` `NAM1` (`LctnRecord::music`); Oblivion `WRLD` `SNAM` raw on `WorldspaceRecord::music_category`, `ALOC` → `MediaLocationRecord` on `media_locations` (a category row; `NAM1` flags byte = Faction Not Found / Looping / Use Defaults, `18d7dd331`, #6906), and the REFR audio-marker block `MMRK`/`CNAM`/`BNAM`/`MNAM`/`NNAM` on `PlacedRef::audio_marker`. FO3/FNV `NAVI` `NVCI` door links (`NaviRecord::door_links`, remapped, rows that do not reconcile skipped) plus `NAVM` door triangles feed `EsmIndex::navmesh_door_links` (cross-cell travel router, `7af55a0df`); FO3/FNV `INFO` `TCFU` follow-ups are `InfoRecord::follow_ups` (INFO FormIDs, not topics); a `CTDA`/`CIS1`/`CIS2` after a `SPEL`/`ENCH` effect's `EFIT` is that effect's `MagicEffectItem::conditions`; FO3/FNV `WEAP` `DNAM` offset 36 is `projectile_form`. FNV `MSET` is typed (`parse_mset` → `MediaSetRecord`, `misc/media_set.rs`;
  `media_sets` was a `MinimalEsmRecord` stub, `9ee802d57`). Skyrim `MUSC` (remapped `TNAM`, `parse_musc`, which takes the remap — no remap-free entry point, #6788) and `MUST` (`parse_must` → `music_tracks`, a category row; `MUST` decodes for Skyrim, FO4 and FO76 (one shared layout, #6790); only Starfield lays it out differently) decode in `misc/music.rs`, `MUST` `FNAM` cue points decode (`cue_points`), and a palette's `SNAM` keeps its null FormIDs as layer separators (`5aec22811`, `25d12ae76`; filtering the zeros is the regression, pinned by `a_palette_remaps_files_and_preserves_null_layer_separators`). `first_playable_track` is a record-inspection helper only; Skyrim and FO4 authored music, loops and finales included, play from `music_tracks` over the xWMA stream path (`byroredux/src/music/translate.rs`, `crates/xwma`; playback is `/audit-audio`). #3816 is still open on the tracker.
- `actor_value_derive.rs` is the CHARAL feed — formulas belong to `/audit-character`. Oblivion decodes the executable-defined stat model the feed needs: `NPC_` `DATA` (33 B: 21 skills, Health `u16`, 8 attributes → `OblivionNpcStats`), `CREA` `DATA` (20 B → `OblivionCreatureStats`), the `ACBS` pools/`calc_max` (`OblivionActorPools`), and `AIDT`'s four raw actor-value bytes (`oblivion_ai_values`, #6995); Oblivion has no AVIF records, so `EsmIndex::install_oblivion_actor_values` synthesizes the 72-row roster (`OBLIVION_ACTOR_VALUES`; indices 38/39 excluded from vanilla lookups) into a free regular slot chosen at the end of the merge in `load_order.rs` (`278886579`). A parser that treated that slot as plugin-owned, or a roster row that disagrees with xEdit's TES4 `wbActorValueEnum`, is the regression. `oblivion_population.rs` is the record → canonical translation over it (level at spawn, auto-calc, creature pools). The real-master `ROSTER_CASES` test (`tests/parse_real_esm.rs`, `charal_rosters_and_derived_keys_resolve_on_every_shipped_master`, ignored lane) installs the engine roster for Oblivion and asserts the six derived rows like every other game, and records each master's `unauthored_settings` (leveling GMSTs the master never authors) as an exact set — the list can go stale either way (`6aae19a63`, #7202; the no-data half is `oblivion_ruleset_resolves_against_the_installed_engine_roster`).
- Starfield stride facts behind the 2026-11 pass-through-warn cleanup (#7096, one `Starfield.esm` load had logged 62,576 of them): `NPC_` `PRPS` entries are **12 B** on FO76/Starfield (a Curve Table FormID from form version 152, not stored) and 8 B on FO4 (`7b0cef4d5`, #7119); `LCTN` `ACPR`/`LCPR` (16 B) and `ACSR`/`LCSR` (20 B) carry a trailing unknown word on Starfield, FO4/FO76 keep 12/16 (`parse_lctn(.., game)`, `17c21457f`, #7118); #7329 removed the warn, which left the ignored real-data `crates/plugin/tests/starfield_remap_passthrough.rs` (`2adc1c210`) counting a message nothing emitted; `f40c460f4` (#7913) has the remap log `STARFIELD_UNLISTED_MASTER` at debug for an ordinal past the plugin's own index, the test counts that line and first feeds it one such id to prove the counter sees it, so it is a guard again (ignored lane; the positional games still log nothing). A wrong stride on a regular-range top byte below that is still silent: re-derive it from xEdit and the record lengths.
- Newer decodes: a Skyrim+ `SOUN` `SDSC` names its `SNDR` descriptor and `EsmIndex::played_sound` follows it (`cfc00afae`, #7804); FO4/Starfield `FURN` `SNAM` markers decode by form version (`parse_furniture_markers`, `74bd961c3`); Starfield `RSPJ` research projects (`parse_rspj`, `76b9e0563`); FO4 `NPC_` faction `SNAM` is 5 bytes unpadded (`f485c8654`); a `FULL` after `OBTE` (object-template combination) or `EFID` never renames the record (`198d857ef`, `05c83883c`).
- Settled decodes — verify they hold, do not re-derive: `INAM` is one FormID array (#3356);
  `CREA CNAM` is not a class (#3383); `FACT` rank ladder (#3338); `ARMO` contributes every
  race-matching `ARMA` (#3357), `MOD3` is the female mesh (#3414); a `REFR` tombstone
  removes the placement wherever it lives (#3362); FO76 `HEDR` is patch-dependent — 279.0 on the 2026-09-20 patch, never pin it (#3405, #4643);
  DIAL quest ownership reads `QSTI` **or** `QNAM` (Skyrim authors `QNAM`; `parse_dial`); FO3/FNV/Oblivion INFOs also carry their **own** owning quest in `InfoRecord.quest` (`QSTI`, remapped, 23,247/23,247 FNV INFOs; `dbc07e8f0`, #5271 — Skyrim+/FO4 author none, `0` = use the topic's ownership); INFO `DATA` is typed `InfoDataHeader` (info_type / next_speaker / flags1 / flags2; Goodbye = Flags 1 bit 0) and Skyrim's 8-byte `DATA` lands raw in `skyrim_data` (`25b678106`, #5295); `SMBN`/`SMEN`/`SMQN` decode into `story_manager_nodes` (`misc/story_manager.rs`, #5366 closed — the SM dispatches live): `SNAM` is the **previous** sibling (xEdit *Previous Node*; `846e4a6dd`, #5385 — the same-parent census holds in both directions and cannot settle it), `SMQN` `RNAM` is stored hours × 24 and decoded ÷ 24 (xEdit scale `1/24`; `a621d5352`, #5386 — node `HNAM` stays raw), and `XNAM`/`MNAM`/`HNAM`/`QNAM`/`FNAM`/`UNAM` + `DNAM` `0x2`/`0x40000` are named from xEdit (`5489cbe65`, #5420; per-quest `FNAM`/`UNAM` live on `SmQuestLink` beside the `NNAM`/`RNAM` they follow — a node-level field let each later quest overwrite the last, `0edd1dede`, #5515). `FNAM` is xEdit's current `wbUnknown` (the "24 Hours Till Reset" reading is withdrawn); its bit 2 is consumed as an **inferred** per-link shares-event (`SM_LINK_FNAM_SHARES_EVENT`, `SmQuestLink::keeps_event`, `af51f6730`) — flag it only if a source contradicts. `DNAM & 0x40000` (`SM_DNAM_NUM_QUESTS_TO_RUN`) gates `MNAM` via `SmNodeRecord::num_quests_to_run`, `XNAM` is `max_concurrent_quests`, and node `HNAM` is the hours-until-reset window (`reset_hours`) — all three are runtime-gated now; INFO Flags 1 bit 5 = Random End (`random_end`, `0436bea5c`, #5397); REGN `WNAM` is the owning **worldspace** (`worldspace_form`, remapped), never a weather, and REGN `CNAM` is xEdit-undefined with zero vanilla occurrences (`bd052048a`, #5421); `NPC_.WNAM` is the per-NPC skin ARMO (`worn_skin`, remapped, no game gate — pre-Skyrim ships none; `edb5fbdfe`, #5359); Oblivion `RACE`'s body-section `ICON` run (INDX restarts at 0 past `NAM1`) lands in `body_part_textures` (`1b45763fa`, #5487); Starfield `WTHS` decodes the REFL/RDIF reflection schema (`weather_settings.rs`, reflection container in `reflection.rs`, #5364; the DIFF walk is depth-capped at `MAX_NESTING_DEPTH` 64, `02187c7f9`, #5687, pinned by `hostile_self_referential_diffs_decline_at_the_depth_cap`) and, since `2c203278f` (#5627), the instance values (`weather_settings_instance.rs`: root `OBJT` value tree + `DIFF` overrides with `LIST`/`MAPC`/`USER`/`USRD` side chunks; grammar grounded from `Starfield.esm` itself — any walk/schema disagreement declines the whole instance to the census-only state, never guesses); `EsmIndex::synthesize_wths_weathers` runs on the merged index after the load-order fold (`load_order.rs`) and lifts only the grounded fields (day/night imagespace, `Colors.Sun`/`Sunlight`/`FogNear`) into a `WeatherRecord` under the WTHS FormID in `weathers` — fog distances, wind and transition floats stay unlifted (real-data 181/181 census in `parse_real_esm.rs`, ignored lane); `DIFF` is (u16 field index, inline value) pairs to the `0xFFFF` terminator and `USRD`/`MAPC` join the instance census (`f0f8dceef`, #5514; real-data pins 163 in-range indices / 47 `USRD`); the CDB builtin ids live in one table (`1f56d5742`, #5615); FO76 `LSCR` decodes on the modern (FO4-shape) arm incl. `BNAM` → icon (`47f927cbf`, #5345); FO3/FNV `PKDD` Dialogue Type is the u32 at offset 16, and Oblivion `PKDT` (4 B) / `PTDT` (12 B) legacy shapes are accepted (`dae08000d`, #5492/#5504); FO3/FNV non-auto-calc NPCs keep their authored `DATA` SPECIAL in `NpcRecord::data_attributes` (`4957536ba`, #5338); FO4 `NPC_` template flags resolve per flag through `template_actors` (`TPTA`, 13 entries in xEdit `wbTemplateFlags` order, `0` = use `TPLT`; `99c22a8db`, #5498); `MSWP` `CNAM` is the Color Remapping Index palette row (`color_remap_index`, `0b2ffed89`, #5497); `MGEF` `DATA` offsets/flags are named constants in `misc/magic.rs`'s `mgef_data` (`abe8d7e96`, #5614); Starfield `NPC_` `ACBS` is 16 B (the FO4 layout minus the trailing words) and shares the FO4 arm under a `>= 16` gate (`78facba89`, #6120 — no arm matched, every Starfield NPC was male with no template flags); ACBS Essential/Protected decode in `parse_npc` (`NpcRecord.essential`/`.protected`; bit 11 is Protected from Skyrim on, No Blood Spray on FO3/FNV; `3162b21b8`, #5921); the ACBS arm is `Fallout4 | Fallout76` at `>= 20` B (FO76 ships the FO4 layout: all 6,551 `SeventySix.esm` NPC_ ACBS are 20 B, `c4884977a`, #6240); the `RACE` `ANAM` skeleton run is read for Skyrim/FO4/FO76/Starfield (`e8e00326d`, #6122; FO76 `4a7963156`, #6297 — 307 runs over 157 RACEs); Oblivion `RACE` body-section tail `MODL` lands in `RaceRecord::tail_models` (male, female; only Argonian/Khajiit author one, `a6ab3625e`, #5753); Starfield bleedout decodes into `RaceRecord::bleedout` (`DAT2` +160) and `NpcRecord::bleedout_override` (`ONA2` flag 5) — decoded in `a1b72625f`; the only consumer is the engine's own recovery time, the Time Min/Max midpoint, an engine choice with no source for the rest (`ActorProtection::from_record`, `5155bcede`, #6259 closed); `PACK` `PSDT` Day-of-Week decodes into `PackDays` (−1 any, 0–6, 7 weekdays, 8 weekends, 9 MWF, 10 TT; `3ce1e1e3a`, #6079 — consumed for FO3/FNV, and Oblivion since `5d7f08e56`, #6257, which also decodes PSDT byte 2 into `PackSchedule::date`); the 12-byte Skyrim+ PSDT duration is **minutes** (`duration_minutes` + `start_minute`; the 8-byte FO3/FNV/Oblivion hours are ×60 at decode, `7e2f21482`, #6210 — an hours reading made 1,536 of 1,545 timed Skyrim windows always-on); `PKW3`/`PTD2` (FO3/FNV Use Weapon data and second target, `PackUseWeapon`, `10f8cbb91`; PTD2 is authored by all 82 FNV but only 46 of 56 FO3 Use Weapon packages, the rest declined, #6462); Skyrim+ `PKDT` Interrupt Flags (u16 @ 8, gated on the type byte 18/19; `PackRecord::interrupt_flags`, `allows_random_conversations`); Skyrim/FO4 `FACT` Crime tab (`parse_fact_crime` → `FactionRecord::crime`, `4cfcee4b9`) and `CLAS` `DATA` flags on Oblivion/FO3/FNV (`ClassRecord::class_flags`, Guard bit 1, `1a67c9f30`); `CHAL` decodes only under `Fallout3NV` — Starfield's 8 `CHAL` have no `DATA`/`SNAM` (`f90aea105`, #6298); `MSWP` `FNAM` is the CK *Tree Folder* (`tree_folder`, tooling only), never a path filter (`f81e6e722`, #5756); FO3/FNV `WEAP` `DNAM` offset 28 is Sight FOV (f32, not stored), Base VATS To-Hit is the **u8** at offset 40 (`vats_base_to_hit`) and the regular AP cost is the f32 at offset 68 (`ap_cost`), and the weapon's skill is the `i32` at offset 104 (`ItemKind::Weapon::skill_actor_value`, an actor-value code — 34 Energy, 38 Melee, 41 Guns, 45 Unarmed; `a290c755f`, part of #6657), while the VATS sub-record's offset-12 float is the melee *special attack's* AP, kept as `WeaponVats::special_attack_ap` (`e97707b14`, #6449/#6450; the earlier offset-28 to-hit and *ap_override* readings were mislabels, and the #3324 reading of the VATS float as *the* AP cost before them); the same `DNAM` fills `ItemKind::Weapon::attack` (`WeaponAttack`: animation multiplier @4, Automatic = flags-1 bit `0x02` @12, attack animation u8 @41 with 255 as the short-record default, Long Burst = flags-2 bit `0x800` @56, attack multiplier @60, shots/sec @88; `None` off FO3/FNV; `527cf1c77`, `fallout_dnam_decodes_the_attack_animation_and_fire_mode`); `BPTD` decodes the full part run (`BPTN`/`BPNN`/`BPNT`/`BPNI` strings + the 84-byte `BPND`, `BptdRecord::parts`, at xEdit's offsets: flags @4, part type @5, health percent @6, to-hit @8, u16 debris @10; `3bec306a0`, #6448) with short payloads defaulting, and the production walk calls `parse_bptd_for_game`: FO4's 101-byte `BPND` has its own xEdit arm (damage mult @0, debris @4, explosion @8, flags/part type/health @64-66, an AVIF FormID @67 → `BptdPart::actor_value_form` with `actor_value` = 255, to-hit @71; `db042e899`, `fo4_race_and_part_link_to_remapped_body_data_and_actor_value`), while on every other game a payload longer than 84 B keeps the name run and leaves the numeric fields undecoded — the legacy layout over a longer body must never reach `remap_fid` (#6465); `parse_bptd` assumes FO3/FNV, so a production caller of it is the regression. FO4 `RACE` links its record by `GNAM` (`RaceRecord::body_part_form`), FO3/FNV `CREA` through a standalone `PNAM` (`NpcRecord::body_part_form`; their RACE carries none) and humanoids resolve the reserved `PLAYER_BODY_PART_DATA` `0x1C` / `DEFAULT_BODY_PART_DATA` `0x1D` slots (`aebcc99a1`, part of #6350); FO3/FNV `RACE` authors the same body-section `ICON` run under `NAM1` with a three-slot vocabulary (0 upper body, 1/2 hands) — `body_part_textures` is no longer Oblivion-only (`9d1a262ed`, #6090; Skyrim+ authors none); `SOUN` `SNDD`/`SNDX` bytes 0/1 carry min/max attenuation (`SounRecord::attenuation_units`; min ×5, max ×100 game units) plus the Menu Sound / 2D bits (`41b53ab41`, #6281); the CRVA, PACK (`PACK_LOCATION_LEN`), ACBS and Oblivion-CTDA length gates are named constants (`64f26db8c`, #6393); FACT `CRVA` decodes at its real 12/16/20-byte cut points (`CRVA_MIN_LEN` 12, `CRVA_STEAL_LEN` 16 for the steal multiplier, `CRVA_TAIL_LEN` 20 for escape/werewolf; `3da35c683`, #6516); FACT `XNAM` modifier stays a full `i32` (vanilla Oblivion authors -200; the -100..100 clamp was in the SDK faction catalog, `407730df3`, #6504 — a clamp at the parser is the regression); NPC template flag `0x1000` Use Keywords (Skyrim; FO4's 13th `TPTA` slot) is a `ResolvedNpc::keywords` terminal read by `KeywordTable` (`TEMPLATE_FLAG_USE_KEYWORDS`, `keywords_terminal`, `26850aa5f`, #6515) while Skyrim's `0x0800` Use Attack Data is deliberately unparsed (no `ATKD` reader); `PROJ` alt-trigger proximity/timer (`DATA` 28/32 on FO3/FNV/Skyrim; the 93-byte `DNAM` 24/28 on FO4 **and FO76**, `6d70c560c` #6563) and `parse_expl(.., game)` feed `ProjRecord::is_proximity_mine`. `EXPL` `DATA` is picked by game *and length* (`expl_data_layout`, `misc/effects.rs`; the record walker keeps no form version and `DATA` only grows with it, so the length gives the same answer on every shipped master): force-first damage @4 / radius @8 on FO3/FNV (`0af42d53d`, #6541 — read from 8 until then, storing the radius as damage and the LIGH FormID as a denormal radius) and on Skyrim below 48 B (six oldest `Skyrim.esm` forms); forms-first damage @28 on Skyrim ≥48 B and FO4/FO76, with `Inner Radius` only from 64 B (`6e49cee6f`, #6562); FO76 ≥88 B adds the Damage Curve Table form id at 24 (damage @32; `6d70c560c`). Oblivion has no `EXPL` `DATA` layout and decodes nothing — the old catch-all FO3-offset arm is the regression; Starfield moved the struct to a 164-byte `ENAM` (damage @104, then inner and outer radius; `parse_expl`, `4b28775fd`, #6679) and `PROJ` to `PROD` (flags, alt-trigger proximity/timer, explosion, impact force, collision radius, lifetime, and a type byte behind a u32-prefixed string, `decode_starfield_prod`; the sequential type enum is mapped onto the documented bit values and flag bits above 15 ride `ProjRecord::extended_flags`); item `EITM` lands in `CommonItemFields::enchantment`.
- `equip.rs::main_body_mask` (u64; was *main_body_bit*): Oblivion/FO3NV/Skyrim bit 2, FO4 **and FO76** bit 3 (`wbDefinitionsFO76.pas:4214`), Starfield bit 3 *or* bit 35 (clothing BODY / SS BODY). The `PROVISIONAL (#4074)` markers and their test *fo76_and_starfield_arms_are_marked_provisional* were retired by `9405138e9` once both arms cited xEdit — a new arm without a citation is the regression. Pins `fo4_and_fo76_body_bit_is_3`, `starfield_body_is_bit_3_or_the_spacesuits_bit_35`.
**Output**: `/tmp/audit/esm/dim_4.md`

### Dimension 5: CELL / WRLD Walkers & Placement Data
Paths: `crates/plugin/src/esm/cell/**/*.rs`, `esm/records/misc/world/`, `esm/records/spatial_units.rs`
First step: `git log --since=<last report> --format='%h %cs %s' -- crates/plugin/src/esm/cell crates/plugin/src/esm/records/misc/world`
**Checklist**:
- **Interior identity** (LMC-REC-011, `d3b8acb4a`, `ea92b885d`): a CELL in the top-level CELL group (group types 2/3) *is* an interior by where
  it sits — the `DATA` interior bit is not read, because a partial override (flag `0x4000`, #7275) can carry a zeroed `DATA` and gating on it dropped the
  cell and every reference it adds (`a_partial_override_with_a_zeroed_data_is_still_an_interior`). A CELL's identity is its FormID, not its editor ID:
  `interior_cell_key` (`cell/index.rs`, used by both the walker and `EsmCellIndex::merge_from`) keeps the case-folded editor ID for the first holder and
  gives a later, different CELL sharing it its form-ID key, so both stay loaded (`cells_sharing_an_editor_id_in_one_plugin_both_survive_the_walk`,
  `a_later_cell_sharing_an_editor_id_does_not_replace_the_earlier_cell`); keying by name alone erased Automatron's cells under Far Harbor/Nuka-World's
  (619 placements). `merge_from` walks the incoming cells in a fixed order, never the map's: the cell the incoming index already keys by its own name goes first (it keeps the walker's holder), the rest follow by FormID, so two same-named interiors in one plugin resolve the same cell every launch (`41c048cba`, #7875; `the_walkers_name_holder_keeps_the_name_through_a_merge`). The #1272 navmesh drain runs *before* the #3543 deleted-record prune in `parse_esm_with_load_order`, so a NAVM a plugin deletes does
  not re-enter the index and get folded back over the master's pruned copy (`a_navmesh_a_later_plugin_deletes_leaves_the_merged_index`).
- **Held record shapes** (MRS-IDX-002/-003, #7719): `PlacedRef` is at most 64 bytes inline (identity, transform, flag bits, source location; pinned by `placed_ref_inline_size_is_bounded`, `17a185d12`) and every optional member lives in a boxed `PlacedRefExtra`, allocated only for a reference that carries one — reads keep their spelling through `Deref`, writes go through `extra_mut()` / `set_extra()` (`with_extra` in builders), and `spatial_units::normalize` touches only existing boxes, so a pass that boxes every reference is the regression. `EsmIndex::release_unloaded_references` then drops most non-persistent references once the load order is complete (MRS-IDX-006, `8907c0c02` #8040, `530f587ce` #8035; load doors, markers, pack-in template cells and unbacked ones stay): a cell's loader reads them through `EsmCellIndex::references_of`, a single one through `locate_refr`, and whole-index walks read `EsmIndex::placement_facts`. A new consumer of `CellData::references` outside the parse/fold sees a partial list and is the regression (`every_cell_loader_reads_through_references_of`, `load_order.rs`). `CellData::landscape` is a `StoredLandscape` (`landscape.rs`): the `LAND` record's data section exactly as the plugin stores it (zlib stream and all), decoded on demand by the parse's own decoder through `get()` (a `Cow`; a runtime fixture holds decoded terrain through `StoredLandscape::decoded`), with Starfield's height lift kept as a factor by `scale_heights` and a "Use Land Data" child copying the bytes (`0c7eeea0b`). A consumer must decode once per use and keep the value — a `get()` per vertex or per cell of a block is the regression. A field added to `PlacedRef`/`PlacedRefExtra`/`LandscapeData` must also join `record_digest.rs`'s view (it destructures with no `..`, so the build says so) and `heap_bytes.rs`.
- Cell child groups: type 6 is the `Cell Children` *container*; 8 = Persistent, 9 =
  Temporary, 10 = Visible Distant nest inside it (#4169 — earlier legends said 6/8/9).
  `PlacedRef.group_type` is re-derived at each nested GRUP in `parse_refr_group_inner`
  (only the nested position accepts 10; at CELL/WRLD level 10 is Quest Children). No
  consumer reads it yet — verify it stays populated per-scope, not that a consumer exists.
- Interior and exterior CELL sub-record walkers share one decode, `CellSubrecordFields::absorb` (`cell/helpers.rs`, #5309), and one `CellData` build, `CellSubrecordFields::into_cell` (`d6d216b91`, #5815) — a field added to only one walker, or a hand-built `CellData` literal back in `walkers.rs`/`wrld.rs`, is the regression. All three walkers depth-bounded (see Dim 1): `parse_cell_group`, `parse_wrld_children`,
  `parse_refr_group`.
- Placement header flags (`f87490826`, #4813/#4814): `PlacedRef.initially_disabled` =
  `0x800` on every placement type; `PlacedRef.starts_dead` = `0x200` on `ACHR` gated on
  `EsmVariant::Tes5Plus`; `starts_unconscious` = `0x2000` on `ACHR`, FO4/FO76/Starfield only
  (#5017). The placement bit is **not** the corpse marker on every game, and each other game
  is settled at its own layer: Oblivion = base `NPC_`/`CREA` header `0x80000`
  (`base_actor_starts_dead`, `dispatch_actor.rs`, Oblivion-gated, #5013); FO3/FNV = base
  `DATA` health ≤ 0 (`NpcRecord::starts_dead`, #5005 — `0x80000` is not a marker there,
  and `XRGD` is a ragdoll *pose*, not a death signal) plus the script-killed idiom
  (`717f39a82`, #5223 — a dismember-family trigger's `XLKR` target; FO3/FNV `XLKR` is **4 B**,
  the target FormID alone, vs TES5's 8 B keyword+target — a `len >= 8` gate silently dropped
  every FO3/FNV link). A zero placement `starts_dead` means "no placement-level marker",
  not "alive"; the cell loader ORs both
  (`byroredux/src/cell_loader/references/mod.rs` → `reference_state.rs::apply_starts_dead`). Flag any per-game gate that reads one of these bits on a game
  whose xEdit list does not define it.
- Starfield metric → 70/m lift (`records/spatial_units.rs::normalize`, called once at the
  end of each plugin's walk in `parse.rs`): positions, light radii, XCLL/LGTM fog/fade +
  SF height-fog (#5002; the 20-field lighting tail decodes once in
  `cell::decode_starfield_lighting_tail` and the height-fog lift is the shared
  `starfield_heights`, `9dbd59b8b`, #5346), WTHR fog distances (only when
  `fog_distances_authored` — an FNAM-less weather keeps the unlifted 10 000 default, `ec75b1439`,
  #5301, pinned by `starfield_wthr_without_fnam_keeps_the_unlifted_fog_defaults`) + height-fog tail (#5001/#5134), water heights,
  WATR `DNAM` lengths ×70 and per-metre absorption ÷70 — only for offsets the record
  authored (#5151, `24cb577d2`), LAND heights (`StoredLandscape::scale_heights`), NAVM vertices, XRGD ragdoll-pose offsets (`5f1a862be`, #5299; Euler stays wire-valued), and Starfield EXPL radii, PROJ speed/range/collision radius/alt-trigger proximity and TXST decal sizes (`af26510e9`, #6777; gravity, lifetime, timer and impact force stay wire-valued, pinned by `starfield_expl_proj_and_decal_distances_lift_once`). FO76 is BU-native except the
  shared-decoder WATR absorption lane, its only lift (#5169). Three Starfield WATR `DNAM` lane
  families (noise-UV tiles, displacement simulator, normal falloff) are deliberately **not**
  lifted — unit unsettled, pinned by `starfield_watr_defers_the_unclassified_dnam_lanes`; the
  LGTM + cell-XCLL lift is pinned through `parse_esm` by
  `starfield_index_lifts_lgtm_and_xcll_lighting_distances` (`2dab4ff48`, #5170/#5171,
  `records/spatial_units_tests.rs`). Check new Starfield distance
  fields join it, dimensionless fields (XSCL, Euler) stay out, decoder defaults for an
  unauthored field are never lifted, and no path normalizes an index twice.
- M47.2 placement/base fields, all remapped: REFR `XAPR` (activate parent + delay, `XAPD`
  Parent Activate Only), `XMRK`→`FNAM` map-marker flags, per-reference `XEZN`
  (`PlacedRef.encounter_zone_form`); Oblivion REFR `XLCM` → `PlacedRef::level_offset` (`i32` added to the player's level before a leveled-creature reference picks, `ab5cc882b`, #7935); FO3/FNV `XLCM` is a difficulty enum → `level_modifier` (`a0fac06c2`, #8108); base-object `DEST`/`DSTD` → `DestructionData`. `ECZN DATA`
  is per game (`parse_eczn(.., game, ..)`: FO3/FNV 8 B, Skyrim/FO4/Starfield add the `LCTN` and
  max level; xEdit `wbECZN`). `EsmCellIndex::cell_by_form_id` is a lazily-built O(1) lookup
  (`cell_form_id_lookup`, #5489), and `locate_refr` / `cell_for_refr_form_id` answer from the
  twin `refr_lookup` locator (`56fc348b8`, #6125; first cell holding a FormID wins, in
  interior → exterior → persistent order); `merge_from` resets both — a CELL-map edit after
  the first call leaves them stale. Starfield REFR `XLMS` is a remapped list of `LMSW` FormIDs
  (`PlacedRef.layered_material_swap_refs`); `layered_material_swap_entries` flattens it
  (collection members recursively, then own entries; cycle- and depth-capped) over the
  `layered_material_swaps` / `material_path_forms` maps (`17bd40f4f`, #5757).
- A placed reference draws the base's **world** model: `ARMO`/`CLOT` `MODL`/`MOD3` are the worn biped meshes (and on Skyrim+ `MODL` is an `ARMA` FormID), so `StaticObject.model_path` takes `MOD2` for them in `cell/support.rs` (a record with no `MOD2` keeps its `MODL` before Skyrim, nothing after; the worn mesh stays on the typed item the equip path reads; `846c36bf0`, #6691 — read as `MODL`, placed armor stood in its bind pose with its gore caps on FO3/FNV and was invisible on Skyrim, 1,683 interior references). Pinned by `placed_armor_and_clothing_take_the_world_model_over_the_biped_mesh`.
- `cell/spaces.rs` (`7af55a0df`, cross-cell actor travel): `SpaceKey` (interior by lower-cased EditorID, else the cell-map key — unnamed FO4 interiors stay distinct spaces; or worldspace) and `SpaceGraph::build(cells, navmesh_door_links)` over every placed `XTEL` load door. A non-empty door-link set restricts routes to navmesh-linked doors, empty (Oblivion) treats every load door as walkable; the `inspect cross-space-census` probe and the engine router read the same graph. `PlacedRef::is_persistent` = GRUP type 8 or the runtime `0xFF` marker (`group_type` must stay populated per scope, see above).
- `DOOR` records carry `StaticObject::door` (`DoorData`: the raw `FNAM` flag byte read per game through `DoorData::flags` — Oblivion bits 0-3, FO3/FNV/Skyrim bit 0 unnamed and Automatic/Hidden/Minimal Use/Sliding at 1-4, Skyrim adds Do-Not-Open-in-Combat-Search at 5, FO4/Starfield read as Skyrim's layout until checked — plus remapped `SNAM`/`ANAM`/`BNAM` open/close/loop sounds on every game **except Starfield**, whose `ANAM` is the Facing Axis Override enum and `BNAM` a string in its `BFCB` blocks — the static-object builder skips the sound arm there via the `GameKind` the record walk stamps on the reader (`EsmReader::set_game`/`game`, `a8e930035`, #7098; the flag byte still decodes); door-runtime DRT-REC-001/-002, `50abfd008`) and a placed door's empty `ONAM` is `PlacedRef::open_by_default` (DRT-REC-004). Only a `DOOR` record carries `door`; the loop sound's play condition is unsourced (#7062).
- Lighting-template inheritance is per-field; "absent" and "authored zero" stay distinct.
- CELL `XCCM` is per-game (`3b28dca71`, #5463): TES4/FO3/FNV = Climate (CLMT) →
  `CellData.climate_override`; TES5/FO4/FO76/Starfield = "Sky/Weather from Region" (REGN) → `sky_region`
  (`xccm_targets_region`, `cell/helpers.rs`; FO76 and Starfield joined in #6794 — Starfield 36/36 and FO76 41/41 real cells target a REGN). Guards `parse_cell_oblivion_fo3nv_xccm_populates_climate_override`,
  `parse_cell_tes5_fo4_xccm_is_a_region_not_a_climate`. Regression = a REGN id reaching `climate_override`.
- **XCLL** is size- and game-validated: `xcll_canonical_sizes(game)`; the ≥92-byte
  ambient-cube arm fires only for Skyrim/FO4/FO76 (Starfield has its own ≥108 arm) — a non-canonical 92+ XCLL on
  Oblivion/FO3NV keeps base + per-field reads and warns (guard: the cell test
  `parse_cell_non_canonical_92plus_xcll_on_pre_skyrim_games_stays_out_of_the_ambient_cube`).
  Parsed-but-unconsumed tail fields are parked in `docs/engine/lighting-from-cells.md`.
- **LIGH** `LightData`: `falloff_exponent` `0.0` is a sentinel resolved per layout
  generation at the translation boundary (`canonical_light_falloff_exponent`,
  `byroredux/src/systems/light_anim.rs`) — the parser must store authored values
  verbatim. Starfield light shape is the `DAT2+56` Light Type enum
  (`starfield_light_type`: 0 omni, 1 shadow spot, 2 non-shadow spot); `0x200` is *Focus
  Spotlight Beam*, not a shape bit. `DAT2` is gated on LIGH (an AMMO `DAT2` must not
  synthesize light data).
- A second interior sharing an editor ID is named by its form-ID key in `CellRef` (`525e4299e`, #7829); naming it by editor ID reaches the other cell. An Oblivion interior with Has Water and no `XCLW` is flooded at 0.0, non-explicit (`CellData::has_water`; `385fafc1d`, #7843).
- `XCLW` water height is tri-state: absent **or a "default" placeholder** (`FLT_MAX`, or the
  `0x4F7FFFC9` bits Skyrim.esm also ships) → inherit WRLD default; finite → override; `INT_MIN`
  (and any other non-height) → suppress (`8cd684e10`; `is_default_water_height` leaves both
  fields untouched, then `gated_water_height` + `water_height_is_explicit`,
  `esm/cell/helpers.rs`; `docs/engine/watal.md`). Reading `FLT_MAX` as dry is the regression
  (it removed seas and rivers; `only_the_two_default_bit_patterns_defer_to_the_worldspace`).
  WRLD `DNAM` / `NAM4` have no further default, so `gated_water_height` still returns `None`
  for `FLT_MAX` there.
- Exterior grid `XCLC`, worldspace parenting and selective-inheritance flags (`wrld.rs`):
  a child inherits only the flagged categories. Oblivion authors no `PNAM`, so
  `parse_wrld_group` stamps land/LOD/water/climate inherit bits on every Oblivion child
  (`67afa4b95`, #5374 — pre-FO3 "child ⟹ inherit all"; the flag-less duplicate fallback was
  deleted in `65cadde2f`, #5516, so the stamp is the only copy — pinned by
  `oblivion_child_gets_the_inherit_all_stamp_and_eras_stay_real`); an authored zero `PNAM` on
  FO3+ must stay zero. After the merge, `EsmCellIndex::inherit_parent_landscapes` (gated to Oblivion,
  FO3/FNV, Skyrim and FO4 at its caller; FO76 and Starfield are unmeasured — `apply_exterior_processing` / `needs_exterior_processing` in `byroredux/src/cell_loader/load_order.rs`, moved
  into the shared parse by `588c87bc4`, #6123; FO3's four "Use Land Data" children measured co-located with the Wasteland's LAND, `a9472103b`, #6089 — the real-data census fills 100–120 LAND-less cells; FO4's NukaWorld Market/Amphitheater and Goodneighbor "Use Land Data" children were added, 29 LAND-less content cells, `977936719`, #6464 — pinned by `use_land_data_children_inherit_on_the_measured_games_only`; Skyrim joined with #6594, 308 LAND-less cells over its seven Tamriel children, pinned by the ignored real-data `skyrim_use_land_data_children_inherit_tamriels_landscape`) fills a child's LAND-less cells from the nearest
  ancestor's LAND (`75b921cf4`, #5505). `XCLC` byte 8 is kept raw as `CellData.land_flags`
  (Hide Quad bits 0-3, FO4+ No Collision bits 4-7; `79477b4a3`, #6043) — like `grid`, a CELL
  record field, so a non-partial override's value wins as parsed (#6086, Dim 4). An EDID-less `WRLD` clears the current-worldspace binding so its children are not
  filed under the previous worldspace (`6f803356d`, #6047; an FO4/Starfield partial form is instead kept, Dim 4).
- Oblivion `XCLC`-less exterior cells (`ff7af190c`, #7452): only a `CELL` under exterior block and sub-block (0, 0)
  (`WorldCellScope::OriginSubBlock`) is indexed at tile (0, 0), with `CellData.grid` left `None` and only into a vacant
  slot; every other grid-less, non-partial exterior cell is still skipped. In `merge_from` the inferred cell cannot displace a
  different `CELL` with an authored grid, an authored one replaces it without inheriting its children, and a same-form
  override keeps the base's grid and land flags. Guards `oblivion_authored_origin_wins_over_a_different_inferred_cell`,
  `nested_xclc_less_cell_does_not_replace_worldspace_persistent_cell`; real data in `parse_rate_oblivion_esm` (ignored lane).
- `parse_land_record`: quadrant/layer counts and splat rows are fixed-stride. An `ATXT`
  with no following `VTXT` must flush with `alpha: None` (`pending_atxt`, #4078;
  measured 14× on `Oblivion.esm`). `LTEX.GNAM` is an **array** of grasses, kept in
  authored order into `landscape_grasses` by `parse_ltex_group` (#4642; last-wins was the bug).
  The `LTEX.TNAM` → `TXST` join is re-run against the merged load order
  (`landscape_texture_txsts` + `resolve_landscape_texture_sets`, `65add6a2e`, #6036) — a
  per-plugin-only join loses every DLC LTEX naming a master TXST. LTEX Havok data lands in
  `landscape_texture_havok` (`LandscapeTextureHavok`; the walk's out-maps are one
  `cell/support.rs::LtexTables` sink): Oblivion/FO3/FNV `HNAM` = u8 material + friction +
  restitution, Skyrim/FO4 `MNAM` = remapped `MATT` FormID with `HNAM` friction + restitution
  only (`c53d87679`, part of #6048; friction/restitution stored as authored, unapplied). The `MATT` arm in
  `records/parse.rs` (`matt_havok_material`, `cell/support.rs`) feeds `EsmCellIndex::material_type_havok`
  (MATT → Havok material id, merged across the load order): the id is the BSCRC32 of the lowercased `MNAM`
  string (nif.xml `SkyrimHavokMaterial`; 63 of 78 vanilla MATTs land on a listed id and all 68 vanilla LTEXs
  name one of them), computed on Skyrim and, since `216260424` (Refs #6048), FO4 — measured on the data: 22,686 of 23,763 *Fallout4 - Meshes.ba2* Havok blobs hold the hash of one of the 147 `Fallout4.esm` MATT names, and all 105 vanilla FO4 LTEXs resolve — while Starfield `MATT`s are routed but stay empty (unmeasured; `4ce5ddf2a`,
  part of #6048, now closed). Friction/restitution stay decoded-not-applied on purpose: no source gives the u8 scale (`66a069357`,
  `ltex_havok_data_decodes_on_shipped_masters`); placed FO4 shapes still report material 0, outside that issue. `d952c8464` (#7874) regenerated the decode table for FO4 `MATT` `MNAM`, Oblivion `LVLC` `TNAM` and Oblivion `REFR` `XLCM` — each had been decoded and kept as opaque bytes too.
- FO76 `CELL` `XCRI` is its own shape (u64 counts, 8/16 B entries, gated on `Fallout76`; 1,132 of 1,182 `SeventySix.esm` bodies match exactly, the rest are `XXXX`-sized; `2a311b378`, #7121).
- FO4 precombine CELL sub-records (`CellSubrecordFields::absorb`): the `XCRI` tail is
  `ref_count / 2` × (ref FormID, bake hash) pairs → `CellData.absorbed_ref_bakes` (the skip
  set); `XPRI` is the disjoint previs list, validated and **not** stored (`777351ec1`,
  #5484 — the two were inverted, double-drawing every baked STAT/SCOL). Guards
  `parse_cell_xcri_pairs_remap_and_keep_their_bake_hash`,
  `parse_wrld_exterior_cell_captures_precombined_xcri_xpri`.
- Stale precombines (LMC-REC-012; fixed in `248b43b2f`, #7615): `merge_cell_override` sets
  `CellData::precombine_stale` when an override that copies the `XCRI` lists forward changes or deletes an absorbed
  reference (a re-bake ends staleness; a later copy cannot). `merge_from` also marks every cell whose bake absorbed a
  placement the plugin deletes, moves or edits from any cell (#7731 `e2e9b5f8d`, widened in `a1342ae19`,
  `an_edited_persistent_reference_makes_the_absorbing_cells_precombine_stale`). Loaders read the bake only through
  `active_precombined_mesh_hashes` / `active_absorbed_ref_bakes` — a spawn or pre-parse site reading the raw fields to
  draw is the regression. Pinned in `cell/tests/merge.rs`
  (`an_override_of_an_absorbed_reference_makes_the_precombine_stale`, `a_rebake_ends_the_staleness`,
  `merge_from_flags_the_stale_precombine_in_every_cell_kind`).
- Starfield `TXST`: `TX08` metalness, `TX09` roughness and `TX19` opacity decode under a
  Starfield gate (`0703305f4` #7421, `bfc894f89` #7422); an unmodelled slot (`TX17` AO) warns
  once (#4438), not per record.
- Navmesh: classic `NVTR`/`NVEX` and packed `NVNM` (`decode_nvnm`, `NVNM_MAX_DIVISOR`; the version word picks Skyrim 12 or
  FO4 15 — FO4 decoded since `99963a70e`, #7797; Starfield 17 is still retained raw)
  yield the same `NavmRecord` through shared row decoders; the cursor refuses to pass the
  blob end; retained-raw-on-failure is diagnosable, not a silent success. `parse_navm` always keeps the
  undecoded body in `packed_geometry`, but the index drops it unless `ParseOptions::keep_navmesh_bodies`
  (MRS-IDX-001, `0def84e78`; only the `dump_navmesh` example asks), so in the engine's index a failed or Starfield
  decode is not told apart from an empty tile by that field. Both index paths (cell children and the top-level
  group) must go through `parse_navm_for_index`; a bare `parse_navm` insert is the regression
  (`undecoded_navmesh_bodies_are_kept_only_on_request`, `records/index.rs`).
**Output**: `/tmp/audit/esm/dim_5.md`

### Dimension 6: Localized Strings (Skyrim+ `.STRINGS` family)
Paths: `crates/plugin/src/esm/strings_table.rs`, `esm/records/common.rs` (`StringsTableGuard`, lstring readers), `byroredux/src/cell_loader/load_order.rs` (table loading)
First step: `cargo test -p byroredux-plugin strings_table`
**Checklist**:
- The TES4 localized flag (`0x80`) — not "looks like a small integer" — decides literal vs
  `u32` string id. lstring id `0` means "no string" (empty, never the `<lstring 0x…>`
  placeholder, #4072); only a genuinely unresolved id yields the placeholder.
- The three files are separate id namespaces (Dragonborn id 148 is in two). A new localized
  field whose file is not `.STRINGS` reads through `read_lstring_field` with its record and
  sub-record (`StringsFile::for_field`, xEdit's `LocalizedValueDecider`, #6798), not
  `read_lstring_or_zstring`.
- `.STRINGS` has no length prefix; `.DLSTRINGS`/`.ILSTRINGS` do (`has_length_prefix`). A
  flag/data disagreement warns loudly (declared length vs NUL offset, ±1 band, #4178)
  instead of yielding shifted strings.
- Missing string files degrade to "no string" without panic or per-form warn spam; a
  localized plugin that resolves **zero** tables logs a diagnostic (#4073, `load_order.rs`).
- Tables and the localized flag are thread-locals: since the parallel walk (#3813) the
  caller only loads tables (`load_string_tables`) and each walk installs its own
  `StringsTableGuard` on the walking thread. A guard installed on the caller yields
  `<lstring 0x…>` placeholders under the pool.
- The language token is not the file-name segment: Skyrim spells it out
  (`dawnguard_english.strings`), FO4/FO76/Starfield use a short tag
  (`Fallout4_en.STRINGS`). `language_candidates` expands both; check it exists before
  reporting the defect (two audits re-derived it before it was filed, #4168).
- Decode is UTF-8-first with a cp1252 fallback and that order is load-bearing (#4170:
  English tables carry real cp1252 bytes, localized tables are real UTF-8). A flat cp1252
  decode is the regression; the fallback is not a bug.
- Each table resolves across the whole profile (`88d38b19a`, #7618): a mod root's loose `Strings/` file (higher root
  wins) → the file beside the plugin → the session's `--bsa` archives (last listed wins) → string / interface /
  localization archives found in the plugin's directory and in `Data`. The engine passes the loose lookup to
  `StringTableSet::load_with_sources`; `load_with_archive` is the no-loose-roots wrapper. Guards
  `a_localized_plugins_tables_come_from_the_whole_profile` (`load_order.rs`) and
  `a_callers_loose_table_outranks_the_one_beside_the_plugin`.
- Loose files are found case-insensitively before the archive fallback
  (`byroredux_core::paths::find_entry_ci`, #4176) — a case-mismatched mod override must beat the archive; a bare
  `--esm Skyrim.esm` (empty `parent()`) probes `.` through `plugin_directory`, not `read_dir("")`
  (`3b094e77b`, #7112).
**Output**: `/tmp/audit/esm/dim_6.md`

### Dimension 7: `EsmIndex` → ECS Handoff & the Redux-Native Tier
Paths: `crates/plugin/src/{record,datastore,resolver,manifest,equip}.rs`, `esm/records/index.rs`; consumers `byroredux/src/cell_loader/references/`, `byroredux/src/npc_spawn/`
First step: `grep -rn 'resolve_entity_by_global_form_id\|find_by_form_id' byroredux/src | head -20`
**Checklist**:
- `EsmIndex` is a session-long bag of `HashMap<u32, _>`; only placed references of unloaded cells are released (Dim 5). Check growth on
  a large load order against `docs/engine/memory-budget.md` (RAM, not VRAM; § *Memory report*).
  `EsmIndex::heap_bytes_by_owner` (`esm/heap_bytes.rs`, `0def84e78`) sizes navmesh bodies, placed references and
  terrain by capacity for the `mem:` line; its `heap_bytes` bodies list fields by hand, so a new out-of-line
  `PlacedRefExtra` / `LandscapeData` member (or a new boxed one) with no term is under-reported; held terrain is counted at its stored bytes (`StoredLandscape::heap_bytes`), a reference's extra box only when it has one (`17a185d12`, `0c7eeea0b`).
- Sample high-traffic `Option<u32>` FormID fields (`SCRI`, `RNAM`, `CNAM`, `PKID`, `XEZN`,
  teleport `XTEL`): the consumer must resolve via `resolve_entity_by_global_form_id`, not a
  raw `World::find_by_form_id`. That resolver answers from a lazily rebuilt local-id → entity index
  owned by `FormIdPool` (`FormIdPool::entity_with_local`, keyed on the `FormIdComponent` structural
  generation plus pool length; first entity in storage order wins on a duplicate id; `ab3a604bf`,
  #6338) — a per-call scan of every `FormIdComponent` is the regression (per-actor-per-frame Flee/UseWeapon callers).
- `equip.rs` biped-slot constants: BMDT vs BOD2 vs FO4 bit meanings differ; each block cites
  its xEdit definition; slot → `addon_index` (`AddonData::addon_index`) matches
  *equipment_system*. `equip_template_tests.rs` covers template equip resolution. `resolve_armor_mesh_slots` returns
  each mesh with its own addon's biped slots (the ARMO mask on pre-ARMA games) so a race skin drops per addon
  (`8b80f01e4`, `each_resolved_mesh_carries_its_addons_slots`).
- Redux-native tier: audit for **rot** (compiles against the current `Record` shape; docs
  consistent with `docs/engine/plugin-loading.md`) and dead-but-documented API. "Unused" is
  not a bug on its own — `DataStore` + `DependencyResolver` + `PluginManifest` have no
  production consumer and are kept as design surface: #5609 (`490e76397`) put status banners on
  `lib.rs`, `plugin-loading.md` and `architecture.md` and a ROADMAP row. A doc presenting them as
  the live load path again is the regression; the absence of a consumer is not a finding.
  Likewise some typed maps are parsed with no runtime reader and annotated as such in
  `index.rs` + `esm-records.md` (`934385de1`, #6180): `reputations`, `impacts`,
  `impact_data_sets`, `weather_settings`, `volumetric_lighting`, `god_rays`. Grep before
  trusting either annotation: `enchantments` (names only, `form_facts.rs`), `combat_styles`
  (`npc_spawn/equip.rs`), `soul_gems`, `music_tracks`, `explosions` and `recipes` all have
  readers. `body_parts` (BPTD) left that set when the VATS targeting scan began reading it
  (`byroredux/src/systems/vats.rs`, #6350); its `index.rs` doc was corrected in `cacdbb955`
  (#6451) and now says only the dismemberment half is unconsumed.
**Output**: `/tmp/audit/esm/dim_7.md`

### Dimension 8: Real-Data Validation
Paths: `crates/plugin/examples/`, `crates/plugin/tests/parse_real_esm.rs`, `byroredux/src/{list_cells,sf_smoke}.rs`
First step: `cargo run --release -p byroredux-plugin --example esm_dim8_coverage -- <master.esm>` (one master at a time)
**Checklist**:
- Per `--game`: records seen / decoded / stubbed / skipped and *unknown sub-record codes
  per record type* (`esm_dim8_coverage` emits the TSV; `esm_dim8_bench` gives parse time
  + `EsmIndex` totals, and its `--memory` / `--land` modes size the index by category and the stored `LAND`
  payloads for the Memory Residency PRD, while `--digest` prints the placed-ref / terrain / navmesh digest a layout change must leave equal on every master (`record_digest.rs`, control in `docs/engine/memory-budget.md` § Record parity); other probes: `sf_smoke`, `probe_form`, `dump_record_subs`,
  `weather_coverage_census` — `ls crates/plugin/examples`; one-liner probes are `inspect.rs`
  subcommands since `b997ea133`, #5856). Unknown-subrecord share is the
  coverage signal per-game audits never compute across the whole file.
- A decode rate that drops between games is a schema-split suspect — correlate with Dim 4
  `GameKind` arms. Compare Starfield against the `sf_smoke --tsv --recurse` baselines (without `--recurse` only the top rows are emitted and the diff is meaningless) in `.claude/audit-baselines/sf-esm/`
  (regenerated `6cbae341c`, #5758; `sf_esm_baseline_handled_column_tracks_the_dispatch_list` pins
  their handled column to the dispatch list); a drop
  is a regression, not a new finding.
- Report parse **time** and peak RSS per master (ESM parse cost is on every session's
  boot path; door transitions reuse the resident index through `SharedParseCache` in
  `load_order.rs` unless the plugin set or a file's length/mtime changed, `588c87bc4`, #6123;
  NIF parse cost is `/audit-performance`).
- `esm_dim8_coverage`'s own recursive GRUP walk honours the shared depth cap (`4997ea2ec`, #7099).
- Real-data tests resolve installs through `esm/test_paths.rs` (`*_data_dir()` + `require_or_skip`, plus `skyrim_le_data_dir()` / `BYROREDUX_SKYRIMLE_DATA` for Skyrim LE; the ignored lane too, `2a311b378`, #7122); `parse_rate_fnv_esm` joined the `plugin-esm` real-data pins once its stale EXPL floor (89 of 154 at xEdit's offset) was fixed (`3aee69705`, #7832), so a red run is seen;
  `BYROREDUX_REQUIRE_GAME_DATA` turns an absent install into a failure on the strict lane (`3e4bfab51`, #6184) — a
  test that re-inlines a Steam root or returns `ok` on a missing master is the regression.
- Profile activation, paired archives, mod roots, the fold's conflict report, the list merge (levelled lists, form lists, actors, keywords), the profile
  fingerprint and the load-order import have a headless live
  gate, `docs/smoke-tests/lmc-activation.sh` (FNV, `--list-cells` / `--plugin-report`, no Vulkan; Dead Money plus
  generated plugins) — real-data evidence for Dims 3-4's LMC bullets (`docs/smoke-tests/README.md` indexes it); the fold itself is measured by `docs/smoke-tests/lmc-fold-conformance.sh` (Dim 4, *Fold conformance gate*).
- No windowed engine launch (*feedback_no_parallel_engine_launch*); example binaries and
  default `cargo test` only (see Phase 1 step 4 on `--ignored`).
**Output**: `/tmp/audit/esm/dim_8.md`

## Phase 3: Merge

1. Read all `/tmp/audit/esm/dim_*.md`; combine into `docs/audits/AUDIT_ESM_<TODAY>.md`:
   - **Executive Summary** — findings by severity; coverage posture; which games' real
     data was actually parsed.
   - **Record Coverage Matrix** — record type × game × {decoded, stubbed, skipped,
     unknown-subrecords}. The durable artifact; keep it even with no findings.
   - **Findings** — grouped by severity, deduplicated.
   - **Cross-Audit Pointers** — `/audit-<game>` Dim 1, `/audit-scripting` (VMAD),
     `/audit-character` (AVIF/class), `/audit-physics` (collision-relevant placement),
     `/audit-exterior`, `/audit-gameplay`, `/audit-parsers`.
2. Deduplicate against the per-game reports read in Phase 1 — a finding already filed under
   an `/audit-<game>` ESM dimension is `Existing: #NNN`, not new.

## Phase 4: Cleanup

`rm -rf /tmp/audit/esm`; tell the user the report is ready; suggest
`/audit-publish docs/audits/AUDIT_ESM_<TODAY>.md` (domain label `esm-plugin`; plus the
matching `game:*` when specific to one title's records).
