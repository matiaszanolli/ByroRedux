# #7890 — PAR-D4-2026-12-07-02: The speech readers have no corpus sweep, and one voice-line test skips silently under the strict lane

Labels: low, import-pipeline, audio, bug, test-gap

**Source**: `docs/audits/AUDIT_PARSERS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Corpus Gates
- **Location**: `crates/facegen/tests/parse_real_facegen.rs`; `crates/audio/tests/voice_corpus.rs` (`check_lip`); `crates/audio/src/fuz.rs` (`real_voice_line_parses_and_decodes`)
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

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
