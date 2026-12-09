# #8012: TD9-2026-12-09-03: new assertion-free census probes sit in the test tree: `ai_package_census.rs` (seven tests) and `window_daylight_card_census`

Labels: low, esm-plugin, ai, tech-debt, bug, test-gap

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `crates/plugin/tests/ai_package_census.rs:221-259` (seven `census_*` tests) and `:195-206` (`census_furn_snam_markers`); `byroredux/src/cell_loader/nif_import_registry_tests.rs:1233-1286`
- **Age**: d20818e7c (2026-12-07) and 93c214510 (2026-12-08, Fix #7948)
- **Status**: NEW (same class as closed #6402 and #5857)
- **Effort**: small
- **Description**: `ai_package_census.rs` is a report generator: its only assertion is `assert_eq!(index.game, game)`; every table is `println!`. Its doc says it "reproduces ALL census tables" of the PRD. One of the tables is a placeholder: `census_furn_snam_markers` counts every `FURN` record as "with SNAM" and says so in a comment ("This is a placeholder - the actual count requires decoding"), then prints that as the FO4/Starfield "FURN SNAM marker" count. `window_daylight_card_census` documents "Asserts nothing" and prints `card|`/`placed|` lines. Both are `#[ignore]`d and in no pin or corpus lane (plugin and the bin are not in the parsers loop), so they run only by hand.
- **Evidence**: `grep -n assert crates/plugin/tests/ai_package_census.rs` shows one hit (line 34). The #6402 fix (fc43d2ad8) moved this shape to a pinned measured fact or out of the test tree; the skill lists "tests that `println!` without an assert" as a finding.
- **Impact**: Seven ignored tests look like coverage in `--ignored` counts and in the 591 total; the FURN number is wrong by construction and could be quoted into a PRD table. They cannot fail on a parser regression.
- **Related**: #6402, #5857 (VM timing census got a ceiling), the `examples/` ceilings in `example_targets_hold_their_per_crate_ceilings`
- **Suggested Fix**: Move both to `examples/` (plugin example ceiling re-measured in the same commit), or pin each measured figure with an `assert_eq!` against the PRD table; delete or really decode the FURN placeholder.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
