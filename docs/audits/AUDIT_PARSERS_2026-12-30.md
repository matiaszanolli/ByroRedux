# Parser Discipline Audit — 2026-12-30

**HEAD**: 61b973bb2 · **Baseline**: [AUDIT_PARSERS_2026-12-07.md](AUDIT_PARSERS_2026-12-07.md) (325a9f05f) · **Audited**: all six dimensions, scoped to changes · **Unchanged since baseline (skimmed)**: HKX decoder sources, Steam VDF/ACF readers, Bink decoders, xWMA RIFF reader

## Executive summary

| Severity | New |
|---|---:|
| CRITICAL | 0 |
| HIGH | 0 |
| MEDIUM | 3 |
| LOW | 2 |

MenuXml drops GMST tokens before resolution, and a rejected lip sidecar
can hide a usable fallback. Three corpus gates have problems with archive
counts, sampling order or data-path overrides.

The default parser run recorded **561 passed, 1 failed and 85 ignored**.
The failure is the existing stale Starfield merge path described below.
The asset-provider run recorded 293 passed and 26 ignored. The strict
lane recorded **80 passed and 1 failed**. The only strict failure was the
Fallout 4 census pin. Every Fallout 4 entry extracted successfully. The
strict runs included the TRI census for Oblivion, Fallout 3, New Vegas and
Skyrim SE, and streamed the installed Starfield CDB.

## Findings

### PAR-D5-2026-12-30-01: MenuXml consumes GMST entities before the resolver can use them

- **Severity**: MEDIUM
- **Dimension**: Decode-Consumer Wiring
- **Location**: `crates/menuxml/src/parse.rs:226-270`, `crates/menuxml/src/parse.rs:448-471`, `crates/menuxml/src/eval.rs:219-223`, `crates/menuxml/src/eval.rs:481-511`
- **Status**: NEW
- **Trigger Input**: A normal FO3 or New Vegas menu trait with a GMST string entity such as `&-sCancel;`. The New Vegas inventory menu uses this spelling in the checked-in [census](../data/game-ui/menu-string-refs-fnv.tsv).
- **Description**: The scanner expands `&-sCancel;` into bare `-sCancel` under the menu-class rule. The evaluator only recognizes the original delimited spelling. If the token does reach the evaluator intact, removing `-s` also strips the `s` from the setting's editor ID.
- **Evidence**: A standalone probe built against the current crate parsed a one-label menu and supplied a resolver. A control resolver keyed to `Cancel` resolved the intact token directly, while both the parsed and evaluated trait were `Str("-sCancel")`. A resolver keyed to the correct `sCancel` returned `0` even on the intact token. `LoadedCellIndex::game_setting_string` calls the exact EditorID lookup, with case folding, in `crates/plugin/src/esm/records/index.rs:1457-1474`.
- **Impact**: Shipped and modded menu documents cannot resolve these references through the new hook. A hard-coded label or driver override can hide the defect on an individual page.
- **Related**: GUI-FONT-005, #6665, 002e5c475.
- **Suggested Fix**: Preserve GMST entities through parsing, retain the editor ID's leading `s`, and run a document-to-evaluated-value test with an authored setting. Verify authored text arguments as well as the simple trait path.

### PAR-D2-2026-12-30-01: A rejected lip sidecar hides a lower-priority usable copy

- **Severity**: MEDIUM
- **Dimension**: Error Semantics
- **Location**: `byroredux/src/asset_provider/audio.rs:144-185`, `crates/audio/src/cache.rs:516-536`
- **Status**: NEW
- **Trigger Input**: A voice with no usable embedded lip and two matching sidecars in the active archive or loose-file order. The newer sidecar is from an incomplete export and the lower-priority one decodes.
- **Description**: `extract_ranked` keeps looking after a read or size rejection. Lip decoding is checked only after it returns the first readable candidate, so a rejection at that point discards the selected result and ends the sidecar search.
- **Evidence**: `extract_dialogue` runs its decode filter on the returned bytes at lines 153–156. This filter runs after the final ranked lookup, even when `minimum_rank` is zero. The cache uses a bounded embedded payload only when the sidecar result is empty. In the related case of an embedded payload that the provider judged defective, the provider still returns the unchanged FUZE and the cache can retain those bytes. This finding comes from source tracing. The existing `only_a_defective_lip_is_dropped` unit test covers the classification helper alone.
- **Impact**: The dialogue plays without the lip curves that are available in the lower-priority source. The warning identifies the broken file after the selection has ended.
- **Related**: #7889 and LMC-AST-009.
- **Suggested Fix**: Apply the lip acceptance check inside the ranked lookup and retain the minimum-rank policy for usable embedded data. Pass the chosen payload or an explicit refusal through the cache boundary. Test a layered voice with no embedded lip and a valid lower-priority sidecar.

### PAR-D4-2026-12-30-03: The Fallout 4 BA2 gate fails after a clean full extraction

- **Severity**: MEDIUM
- **Dimension**: Corpus Gates
- **Location**: `crates/bsa/tests/ba2_real.rs:747-794`, `fo4_ba2_vanilla_corpus_full_extract_zero_errors`
- **Status**: NEW
- **Trigger Input**: A Fallout 4 data directory whose installed base-game, DLC and Creation Club archives differ from the historical corpus counts.
- **Description**: The test selects every `Fallout4 `, `DLC` and `CC` BA2, extracts each entry, then demands exactly 117 archives and 547,808 entries. The count assertions run before the all-entries-extracted assertion.
- **Evidence**: A strict release run opened 121 archives and extracted all 548,138 entries with zero errors. It failed at the archive-count equality after 568.99 seconds. The directory contains 21 selected base-named archives, 32 DLC-named archives and 68 CC-named archives.
- **Impact**: A healthy installed corpus now produces a standing red result in the strict archive lane on this machine. Catalog changes and extraction regressions can both fail the same run.
- **Related**: #5903, which introduced the pins, and #6482, which corrected the corresponding Fallout 76 gate.
- **Suggested Fix**: Choose and document which Fallout 4 corpus the gate promises. Check every extraction and use a named reference manifest or documented coverage floors for installations with variable DLC or Creation Club content. Report drift separately.

### PAR-D4-2026-12-30-01: The strict FUZE probe ignores a missing configured Skyrim data path

- **Severity**: LOW
- **Dimension**: Corpus Gates
- **Location**: `crates/audio/src/fuz.rs:104-128`
- **Status**: NEW
- **Trigger Input**: An explicit nonempty `BYROREDUX_SKYRIMSE_DATA` pointing to a nonexistent directory, with the developer's fallback Skyrim install present.
- **Description**: The test filters out the configured directory before consulting the reference install. Strict mode reports a missing directory only if both paths fail.
- **Evidence**: `cargo test --release -p byroredux-audio --lib real_voice_line_parses_and_decodes` ran and passed with strict mode enabled and `BYROREDUX_SKYRIMSE_DATA` set to a verified nonexistent scratch path. An explicit valid override passed as well. This test is a default-lane test. A run with `--ignored` selects zero cases.
- **Impact**: A developer can get a green strict result for the wrong install, hiding regressions specific to the requested data set. The separate voice-corpus job uses a binding override.
- **Related**: #3850 and #7890. The missing archive inside a valid directory still fails strictly.
- **Suggested Fix**: Treat a nonempty override as binding, like the FaceGen corpus helper, and fail with its path when it is absent under strict mode.

### PAR-D4-2026-12-30-02: The texture-floor test samples a different corpus on each run

- **Severity**: LOW
- **Dimension**: Corpus Gates
- **Location**: `crates/bsa/src/archive/tests.rs:1561-1583`, `crates/bsa/src/archive/mod.rs:54,111-113`
- **Status**: NEW
- **Trigger Input**: An installed New Vegas or Skyrim SE texture archive with more than 2,000 DDS entries.
- **Description**: The test takes the first 2,000 paths in hash-map iteration order. It only asserts that at least one selected file could be sliced.
- **Evidence**: Two strict runs against the same archives and binaries produced 525 and 539 sliced New Vegas DDS files, and 1,200 and 1,202 on Skyrim SE. The floor byte checks passed in both samples.
- **Impact**: A coverage regression limited to specific files can appear only intermittently. Different totals make it harder to compare audit runs.
- **Related**: TXS-SRC-002 and #6631.
- **Suggested Fix**: Use a reproducible sample with stable coverage of raw and compressed records and relevant formats. Report or pin the selected and sliced counts for each installed fixture.

## Gate matrix

Strict checks use `BYROREDUX_REQUIRE_GAME_DATA=1` with
`cargo test --offline --release --no-fail-fast -p <crate> -- --ignored --test-threads=1 --nocapture`.
New Vegas uses the local vanilla archive view. The `parsers` job in
`.github/workflows/real-data-gates.yml` runs the archive, material, HKX,
FaceGen and MenuXml gates on a self-hosted game-data runner when dispatched.
Default CI runs the unit guards.

| Reader | Size policy checked | Error and version policy checked | Corpus and CI |
|---|---|---|---|
| BSA | Shared stored-body reader, positional reads, checked mip geometry and decode limits | v103/104 zlib and v105 LZ4 frame. Unsliceable DDS returns whole. | Strict archive suite. New Vegas and Skyrim SE DDS slices match the complete extraction. The two runs select different files, as recorded above. |
| BA2 and CSG | Existing chunk, record and position limits. Consolidated DXGI block sizes preserve widened pitch arithmetic. | BA2 v1/2/3/7/8 with v3 codec field. Labelled chunk errors and checked CSG envelope. | Strict archive suite. The full Fallout 4 gate fails its archive count after extracting every entry. |
| BGSM/BGEM | Checked string reads and template-chain depth limit | Versioned layouts. Diagnostic parse surfaces future versions and unused bytes. | 3 strict tests on FO4 and FO76 material archives. |
| Starfield CDB | Compact streaming index and bounded loose JSON parent traversal | Header and class gates retained. The installed corpus uses streaming reads. | 5 strict tests. Streamed 97 classes and 1,438,780 values. The default documentation test fails as recorded below. |
| HKX | Section, fixup, sample and graph limits. Decoder sources unchanged. | File version and pointer width drive 2010/2014 layouts. Track-drop diagnostics retained. | 10 strict tests with FO4, Skyrim SE and installed Skyrim LE coverage. |
| FaceGen | Lip payload and decoded-count limits, TRI table bounds and EGM size checks | Typed unsupported and defective outcomes. Sidecar and embedded selection traced to the cache. | 10 strict tests including the shipped speech corpora. |
| MenuXml and DDS | Include and recursion guards and top-mip payload checks. The alpha sampler's whole-image fallback caps RGBA at 64 MiB. | BC alpha paths compared with the full CPU decoder. The GMST parser handoff fails the one-label probe. | 14 strict tests on Oblivion, FO3 and New Vegas. |
| Steam VDF/ACF | Recursive parser depth and manifest policy | Reader fixtures pass. Root-expansion changes are outside the readers. | Default suite. |
| Bink 1/2 and Bink Audio | Existing container and frame guards exercised | Readers unchanged. Checked internal behavioral fixtures within the clean-room rules. | Default suite. Full installed-movie sweep outside this delta. |
| xWMA and FUZE | RIFF packet and duration guards unchanged. Read FUZE through the existing slice bounds. | The FUZE strict probe ignores a missing explicit override. | Default xWMA tests and strict voice checks below. Separate xWMA CLI oracle outside this delta. Known duration discrepancy #7413. |

## Dimension review

1. **Size discipline** (9 commits in listed paths). Traced the BSA floor's checked arithmetic and the DDS alpha sampler's payload check before canvas allocation. HKX and CDB reader limits retain their guards. #7846 bounds the loose material ancestry traversal.
2. **Error semantics** (19). Followed typed speech refusals through NPC spawn and the voice provider. BSA floor errors retain path-specific context. #7889 owns the prior missing-diagnostic issue.
3. **Version gating** (4). The speech version gates distinguish unsupported layouts and broken records. Sampled the unchanged archive and HKX version branches. DXGI geometry follows the BA2 format selected by the header.
4. **Corpus gates** (45 including the shared test glob). Compared opt-in tests with the workflow and checked test-binary totals. The speech census runs its assertions. The single-line FUZE probe can silently use a different installed corpus.
5. **Decode-consumer wiring** (14). Checked the split BGSM/BGEM ledger, Starfield layer selection, speech and rig callers, and the new GMST handoff. #6631 tracks connecting the BSA floor API to the binary crate.
6. **I/O and paths** (13). Reviewed shared normalization, numeric siblings, precedence and generation checks. The loose-file count reports the existing indexed tier. Provider tests cover archive ownership of floor and promotion.

## Checks already tracked elsewhere

- The FaceGen speech corpus from #7890 classified 172,950 lip payloads. It found 1,338 empty payloads and 952 other-layout clips, with no defective reads. The TRI census classified 753 files with no defects. The layered selection finding above concerns the consumer policy after a refusal.
- #7955's checked range guard and #7975's shared DXGI table ran in the default lane.
- The red Starfield default guard comes from the stale material merge path in `crates/sfmaterial/src/lib.rs:52`. Its assertion at line 130 names the missing path. [TD3-2026-12-30-01](AUDIT_TECH_DEBT_2026-12-30.md#td3-2026-12-30-01-engine-references-still-direct-readers-to-the-retired-material-merge-file) already records the same source reference. The strict CDB corpus passes.
- Material rendering and ESM alternate-texture decoding remain with the renderer, NIFAL and ESM reports.

The Starfield BA2 sweep opened and checked all 129 installed archives.
Fallout 76's live corpus grew from the older 43-archive record to 47 archives.
All 705,540 entries extracted. The changed Fallout 3 strict census opened the
expected textures archive and checked 12,261 DDS headers with zero invalid
headers. The complete BSA extract checks also passed for Fallout 3
(159,155 entries), New Vegas (182,177), Skyrim SE (172,961), Skyrim LE
(132,755) and Oblivion (147,629). The FUZE voice corpus matched its expected
75,408 Skyrim SE and 116,101 Fallout 4 voice counts, including the
existing short-decode and static-budget allowances.

## Strict test results

| Suite | Passed | Failed |
|---|---:|---:|
| BGSM/BGEM | 3 | 0 |
| Starfield CDB | 5 | 0 |
| HKX | 10 | 0 |
| FaceGen | 10 | 0 |
| MenuXml | 14 | 0 |
| BSA/BA2/CSG (excluding the full Fallout 4 sweep) | 36 | 0 |
| Fallout 4 BA2 full extraction | 0 | 1 |
| Voice corpus | 1 | 0 |
| FUZE single-line probe | 1 | 0 |

The Fallout 4 gate ran by itself for 9 minutes and 29 seconds.

```text
[FO4] opened 121 BA2 archives, 548138 entries, 548138 extracted, 0 errors
```

```sh
BYROREDUX_REQUIRE_GAME_DATA=1 cargo test --offline --release -p byroredux-bsa --test ba2_real \
  fo4_ba2_vanilla_corpus_full_extract_zero_errors -- --ignored --exact --nocapture
```

The first combined archive run ended during full Fallout 4 extraction
without an assertion result. The split runs above supply the results.
The FUZE line is a default test executed with strict data enabled.
The incorrect override and the MenuXml probe were separate diagnostic runs.

Publish with `/audit-publish docs/audits/AUDIT_PARSERS_2026-12-30.md`.
