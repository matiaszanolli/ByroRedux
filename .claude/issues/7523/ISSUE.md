# #7523: TD6-2026-11-28-03: ROADMAP's parsed-but-unconsumed record list omits `ragdolls` (RGDL)

https://github.com/matiaszanolli/ByroRedux/issues/7523
labels: low, esm-plugin, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 6 - Stub & Placeholder Implementations (record coverage)
- **Location**: `ROADMAP.md:668-691`; `crates/plugin/src/esm/records/index.rs:727`; `crates/plugin/src/esm/records/dispatch_misc_stub.rs:202-206`
- **Age**: the stub arm dates from 7156ce5fd (2026-05-03, #810). **Effort**: trivial
- **Description**: ROADMAP says "Nineteen `EsmIndex` maps built from EDID+FULL-only record types have no reader outside tests/examples" and lists exactly nineteen, split into "owed a consumer" and "candidates to drop". `ragdolls` is a twentieth, in neither group. Its only non-test uses are the insert and `index.rs` bookkeeping. `esm-records.md:471` lists RGDL among the stub arms without saying whether it has a consumer.
- **Evidence**: `grep -rn '\.ragdolls\b' crates byroredux tools` returns `dispatch_misc_stub.rs:204` (insert) and `tests/parse_real_esm.rs:2615` (a count).
- **Impact**: The row that exists to track this per-load allocation is short by one.
- **Related**: #6387, #6805, #6806, #6979.
- **Suggested Fix**: Add `ragdolls` (RGDL) to one of the two groups and change the count to twenty.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
