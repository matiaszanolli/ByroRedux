# #7847 — PAR-D4-2026-12-07-01: The FO3 texture DDS census fails every strict run and reports a present archive as missing

Labels: medium, import-pipeline, game:fo3, bug, test-gap

**Source**: `docs/audits/AUDIT_PARSERS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: Corpus Gates
- **Location**: `crates/bsa/tests/bsa_real.rs`, `fo3_textures_bsa_dds_header_census`
- **History**: NEW (added by 7fa135c9d, closing #7358)
- **Trigger Input**: `BYROREDUX_REQUIRE_GAME_DATA=1` with FO3 installed.
- **Description**: `require_archive(&path)` is called unconditionally. Every other caller guards it with `if !path.is_file()`. The helper never tests the path itself: under the strict lane it panics, otherwise it prints a skip line and returns.
- **Evidence**:
  - Strict run today: `BYROREDUX_REQUIRE_GAME_DATA is set, but ".../Fallout 3 goty/Data/Fallout - Textures.bsa" is not a file`. The file is there (1,120,257,480 bytes).
  - Lenient run of the same binary prints `Skipping: ... not found`, then runs the census and passes (12,261 `.dds`, 0 invalid headers).
- **Impact**: `real-data-gates.yml`'s `parsers` job sets the strict variable and is the only scripted lane for this suite, so it can never be green. The census #7358 pinned is never asserted there, and a standing red hides a new one.
- **Related**: #7358, #3850, #5660 (an earlier standing red in this lane).
- **Suggested Fix**: wrap the call in `if !path.is_file() { require_archive(&path); return; }`. Folding that check into the helper would stop the next caller repeating it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
