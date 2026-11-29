# #7533: TD9-2026-11-28-03: New real-data gates for the LMC decode table, `xwma` and `audio` are in no lane

https://github.com/matiaszanolli/ByroRedux/issues/7533
labels: low, esm-plugin, audio, test-gap, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW (no closed CRITICAL/HIGH fix cited)
- **Dimension**: 9 (ignore triage / lanes)
- **Location**: `crates/plugin/tests/decoded_table_real_data.rs:40-75` (6 tests); `crates/xwma/tests/corpus.rs:176` plus `corpus/oracle.rs:271` and `corpus/process.rs:143`, `:205`; `crates/audio/tests/voice_corpus.rs:39`; `crates/audio/tests/support/xwma_stream.rs:219`, `:284`. Also `.github/workflows/real-data-gates.yml` (`for crate in bsa bgsm sfmaterial hkx facegen menuxml spt ui pex video`).
- **Age**: 55f4f8bee (2026-11-23, table); 04c6eef82 and 361c9d49d (2026-11-24, xwma and audio)
- **Effort**: small
- **Description**: no workflow job or pin row runs any of these.
  - The decode table is the sharpest case. The test header says a row that no parser decodes any more means the sub-record is "*dropped*: the one failure that loses a mod's data". The six `--ignored` tests are the only freshness check; the default-lane tests in `esm/opaque.rs` cover parsing, round-trip and header of the table, not agreement with the parsers. `data/decoded_subrecords.toml` has one commit (55f4f8bee), and 19 later commits touch `esm/records/` or `esm/cell/`. I did not verify whether the table is stale.
  - `crates/xwma` is new FFmpeg FFI over archive input. Its corpus decode, CPU-flag identity and 1,000 bit-flip termination tests run only by hand. They read `BYROREDUX_SKYRIMSE_DATA` / `BYROREDUX_FO4_DATA`, which the `parsers` job already exports.
- **Impact**: drift in either surface is found only if someone remembers the command. All real-data workflow lanes are manual-only today (#5905), so the practical gap is that no scripted run includes these.
- **Related**: #6670, #7413, #7415, #6993, #5905.
- **Suggested Fix**: add `xwma` to the parsers loop (the oracle test also needs `ffmpeg`/`ffprobe`, so skip it or provide them). Run `--test voice_corpus` and the two vanilla `xwma_stream` tests by name, since the whole `audio` ignored suite needs a sound device. Give the decode table its own step (`-p byroredux-plugin --test decoded_table_real_data`) after checking its peak memory.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
