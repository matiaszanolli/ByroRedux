# Parser Discipline Audit: 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: `AUDIT_PARSERS_2026-11-21b.md` (HEAD 972c023b8) · **Audited**: all six dimensions (each had commits since the baseline) · **Unchanged since baseline (skimmed)**: no dimension; the `hkx` and `bink2` crates and the VDF reader had no commits, and only their guards were run.

Solo run in the frozen worktree. Findings were checked against the code, and where a claim could be measured it was: probes compiled the engine's own readers and ran them over the installed games.

## Executive Summary

| Severity | NEW | Existing (open) |
|---|---|---|
| CRITICAL | 0 | 0 |
| HIGH | 0 | 0 |
| MEDIUM | 2 | 0 |
| LOW | 2 | 0 |

- The new readers since the baseline (xWMA RIFF, the FUZE voice path, `.lip` curves, `.tri` speech morphs) bound every file-controlled size before reserving memory. No panic, out-of-bounds read or uncapped allocation was found in them.
- The loose Starfield `.mat` reader gained a graph walk that is quadratic in the object count. A 240 KB file takes 18.6 s.
- One real-data gate added since the baseline fails on every strict run, with a message saying a present archive is missing.
- Vanilla `.lip` and `.tri` content decodes cleanly, but nothing pins that.

## Findings

### MEDIUM

#### PAR-D1-2026-12-07-01: The loose `.mat` graph walk is quadratic in the file's object count
- **Severity**: MEDIUM
- **Dimension**: Size Discipline
- **Location**: `byroredux/src/asset_provider/material/loose_mat.rs`, `LooseGraph::{roots,chain,references}` and `apply_layer_graph`; reached from the `.mat` arm of `byroredux/src/asset_provider/material/merge.rs`
- **Status**: NEW (introduced with the layer-graph read, 0703305f4 / #7421)
- **Trigger Input**: an `Objects` array with N objects that have no `ID` (each counts as a root) whose `Parent` names one object that names itself, or any long `Parent` chain.
- **Description**: `roots()` returns every object without an `ID`, with no limit. `chain()` is bounded by `take(self.objects.len())`, so a cyclic `Parent` walks N steps. `apply_layer_graph` walks the whole chain of every root several times (alpha settings, `OpacitySourceLayer`, `LayerID` references, root texture sets). The cost is N x N. The cycle bound ends the walk but does not bound the work.
- **Evidence**: a probe compiled the unchanged `loose_mat.rs` and called `parse_loose_mat` (release build):

  | objects | file size | time |
  |---|---|---|
  | 1,000 | 15 KB | 73 ms |
  | 4,000 | 60 KB | 1.18 s |
  | 16,000 | 240 KB | 18.6 s |

- **Impact**: a mod's `.mat` of a few hundred KB stalls cell loading for tens of seconds, and about 1 MB for minutes. The merge runs on the loading path and the loose decode is not memoised, so each merge of a shape naming the file pays again. Vanilla ships no loose `.mat`; only crafted or broken input triggers it.
- **Related**: #6243 (a loose-tree hang, MEDIUM), #5396 (the loose decoder).
- **Suggested Fix**: take one root (the database stores one) or cap the object and root counts, and give `chain()` a small fixed depth such as the compiled path's `MAX_PARENT_DEPTH` 64.

#### PAR-D4-2026-12-07-01: The FO3 texture DDS census fails every strict run and reports a present archive as missing
- **Severity**: MEDIUM
- **Dimension**: Corpus Gates
- **Location**: `crates/bsa/tests/bsa_real.rs`, `fo3_textures_bsa_dds_header_census`
- **Status**: NEW (added by 7fa135c9d, closing #7358)
- **Trigger Input**: `BYROREDUX_REQUIRE_GAME_DATA=1` with FO3 installed.
- **Description**: `require_archive(&path)` is called unconditionally. Every other caller guards it with `if !path.is_file()`. The helper never tests the path itself: under the strict lane it panics, otherwise it prints a skip line and returns.
- **Evidence**:
  - Strict run today: `BYROREDUX_REQUIRE_GAME_DATA is set, but ".../Fallout 3 goty/Data/Fallout - Textures.bsa" is not a file`. The file is there (1,120,257,480 bytes).
  - Lenient run of the same binary prints `Skipping: ... not found`, then runs the census and passes (12,261 `.dds`, 0 invalid headers).
- **Impact**: `real-data-gates.yml`'s `parsers` job sets the strict variable and is the only scripted lane for this suite, so it can never be green. The census #7358 pinned is never asserted there, and a standing red hides a new one.
- **Related**: #7358, #3850, #5660 (an earlier standing red in this lane).
- **Suggested Fix**: wrap the call in `if !path.is_file() { require_archive(&path); return; }`. Folding that check into the helper would stop the next caller repeating it.

### LOW

#### PAR-D2-2026-12-07-01: A `.tri` or `.lip` that is found but does not decode is dropped with no message
- **Severity**: LOW
- **Dimension**: Error Semantics
- **Location**: `byroredux/src/npc_spawn/resumable/runtime.rs` (`spawn_runtime_head`), `byroredux/src/npc_spawn/resumable/prebaked.rs` (`HeadSpeech::install`), `byroredux/src/systems/dialogue_face.rs` (`DialogueFace::sample`)
- **Status**: NEW
- **Trigger Input**: a modded head `.tri` with a truncated morph table, or a `.lip` with a bad zero run or an unaccepted `(version, flags)` pair.
- **Description**: `TriSpeech::parse` and `LipClip::parse` return `Option`, and all three consumers take `None` as "nothing to do". A defective file therefore looks like an absent one. The EGM read a few lines below the `.tri` read warns once through `report_once("egm-parse", ..)` for exactly this case (#7130).
- **Evidence**: `.and_then(|bytes| byroredux_facegen::tri::TriSpeech::parse(&bytes))` with no `Err` or `None` arm; `self.curves = LipClip::parse(source);`. A usable embedded FUZE lip is also not tried when a bounded but defective sidecar outranks it.
- **Impact**: a speaking actor's mouth stays still and the log says nothing. Vanilla content is unaffected (see the next finding for the counts).
- **Suggested Fix**: warn once per path when bytes were found and a `.lip` does not parse, and when a head `.tri` carrying speech names is refused. Returning a typed error would give the field context the reader contract asks for; non-speech `.tri` files must stay quiet.

#### PAR-D4-2026-12-07-02: The speech readers have no corpus sweep, and one voice-line test skips silently under the strict lane
- **Severity**: LOW
- **Dimension**: Corpus Gates
- **Location**: `crates/facegen/tests/parse_real_facegen.rs`; `crates/audio/tests/voice_corpus.rs` (`check_lip`); `crates/audio/src/fuz.rs` (`real_voice_line_parses_and_decodes`)
- **Status**: NEW
- **Description**: three gaps against contract (d).
  - The facegen tests decode a few named greetings and head files. No test runs `LipClip::parse` or `TriSpeech::parse` over a whole archive.
  - `voice_corpus.rs` checks the FUZE lip payload's length against the header, not that the curves decode.
  - `real_voice_line_parses_and_decodes` returns green when `Skyrim - Voices_en0.bsa` is missing even with `BYROREDUX_REQUIRE_GAME_DATA` set (only the missing-directory arm checks it).
- **Evidence**: measured today through the real readers, so a sweep can pin these:

  | Game | `.lip` payloads | decoded | empty | refused |
  |---|---|---|---|---|
  | FNV (`Voices1`) | 52,581 | 52,581 | 0 | 0 |
  | FO3 | 25,737 | 25,737 | 0 | 0 |
  | Skyrim SE (`Voices_en0`) | 75,408 | 73,118 | 1,338 | 952 |

  All 952 refusals are `(version 1, flags 9)` in creature voice types (dragons, hagraven, rieklings). None decodes when read as flags 13, so they are not the same layout and no defect is claimed.

  | Game | `.tri` | speech targets | no speech names | refused with speech names |
  |---|---|---|---|---|
  | Oblivion | 85 | 16 | 69 | 0 |
  | FNV | 49 | 23 | 26 | 0 |
  | FO3 | 49 | 23 | 26 | 0 |
  | Skyrim SE | 569 | 100 | 468 | 1 (`khajiitmustache01alpha.tri`) |

- **Impact**: a change to the zero-run or table layout would leave every default and ignored lane green except the named samples.
- **Related**: #7532 (its commit notes other silent skips remain), #7533.
- **Suggested Fix**: add one ignored sweep per reader with the counts above, and send the missing-archive arm through the same strict check as the missing-directory arm.

## Gate Matrix

| Crate | Size caps | Error policy | Version gate | Corpus sweep | CI lane (manual-only `parsers` job) |
|---|---|---|---|---|---|
| bsa | yes | yes; open-table reads now labelled | yes | yes; one broken gate (D4-01) | yes, currently cannot pass |
| bgsm | yes | yes | yes | yes | yes |
| sfmaterial | yes | yes | yes | yes | yes |
| loose `.mat` (bin) | no work bound (D1-01) | falls through to CDB | n/a | none (vanilla ships none) | none |
| hkx | yes | yes | yes | yes | yes |
| facegen `.egm` / `.egt` | yes | yes | magic | yes | yes |
| facegen `.lip` / `.tri` | yes | silent `None` (D2-01) | yes | named samples only (D4-02) | yes (samples) |
| xwma + FUZE | yes | typed errors; short decode warns (#7413) | tag + `fmt` shape | yes; coverage test skipped by name (#7413) | yes |
| menuxml | yes | yes | n/a | yes | yes |
| bink2 / binkaudio / video | yes | yes; refused packets leave no state | yes | yes | yes |
| game-detect | yes | yes | n/a | fixtures | default lane |

## Test runs

**Default lane** (`cargo test` over bsa, bgsm, sfmaterial, hkx, facegen, menuxml, game-detect, bink2, binkaudio, video, xwma): all green. The thirteen size guards the skill names each ran and passed. `cargo test -p byroredux --bin byroredux asset_provider`: 304 passed, 24 ignored.

**Strict real-data lane** (`BYROREDUX_REQUIRE_GAME_DATA=1`, release):

| Crate | Result | Wall |
|---|---|---|
| facegen | 8 passed | 2 s |
| sfmaterial | 5 passed | 6 s |
| menuxml | 14 passed | 6 s |
| bsa | 35 passed, 1 failed (D4-01) | 9 m 01 s |
| video | 1 passed (every installed movie) | 8 m 53 s |

Not run: `bgsm` (only an example file changed) and `hkx` (no commits); the `xwma` corpus and the audio voice / music corpora.

## Checked and dropped
- Skyrim `.lip` flags 9: creature voices only, a different layout (table above).
- A non-finite `TextureReplacement` red value from a compiled CDB passes `clamp` and reaches `Material::resolve_pbr` as NaN, where the NaN backstop replaces it. The loose decoder filters it earlier. Malformed input only, no wrong memory or crash.
- `BsaArchive` / `Ba2Archive` table changes since the baseline (folder-hash count, `heap_bytes`, labelled reads, `ChunkSite`): no new allocation from a file field.
- `ArchiveSet`'s path index: a wrong or colliding hint is checked against the archive before it is used.
- Movie paths and loose non-asset files refuse `..` and non-bare components.

## Notes for `/audit-sync` (not findings)
- The skill's Dimension 1 says BA2 sums raw DX10 `unpacked_size`s with no ceiling. `read_dx10_records` now caps the running sum per record (`checked_chunk_total`).
- The comment in `Ba2Archive::extract_dx10_mips` says chunk order is "validated at open"; open only warns on a non-monotonic order.

Suggested next step: `/audit-publish docs/audits/AUDIT_PARSERS_2026-12-07.md` (labels: `import-pipeline` for D1-01, D2-01; `test-gap` for D4-01, D4-02).
