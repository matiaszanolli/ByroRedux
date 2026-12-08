# #7879 — FO3-D2-001: The FO3 declined-dialogue real-data pin is red again (1 009, pinned 1 152) (regression of #7357)

Labels: low, scripting, dialogue, legacy-compat, game:fo3, bug, test-gap

**Source**: `docs/audits/AUDIT_FO3_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 2 (ESM data slice); owner `/audit-scripting`
- **Location**: `crates/scripting/tests/condition_catalog_real_data.rs:125`
- **History**: Regression of #7357
- **Description**: `955e9676e` (2026-11-30) added a catalog row for condition function 255, `GetOffersServicesNow`, and did not re-pin the FO3 leg.
- **Evidence**: `FO3 declined INFOs 1009 of 22327, quests 0`, assertion `left == right` fails. A raw walk finds 145 `Fallout3.esm` INFOs carrying function 255 and none in `FalloutNV.esm`, which is why the New Vegas pin (609 / 68) still passes.
- **Impact**: A red `--ignored` gate that no CI lane runs hides the next real movement. No runtime defect: those INFOs are now evaluated rather than declined.
- **Suggested Fix**: Re-pin to 1 009 and extend the test's history comment. This is the third silent drift of this number, so a catalog change should name this test in its checklist. The skill's Dim 2 text ("1 152") needs the same update.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
