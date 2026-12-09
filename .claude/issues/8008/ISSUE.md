# #8008: TD8-2026-12-09-08: A `// removed by #4402` breadcrumb sits where the deleted test used to be

Labels: low, import-pipeline, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (`// removed:` breadcrumb)
- **Location**: `byroredux/src/asset_provider/tests/bgsm_merge.rs:2897-2902`
- **Status**: NEW
- **Effort**: trivial
- **Description**: A six-line comment records that #4286's `bgsm_winning_the_slot_does_not_clear_a_nif_enabled_remap` pin "was
  removed by #4402" and points at the two tests that now cover the case. It documents a test that no longer exists.
- **Evidence**: `grep -rn bgsm_winning_the_slot_does_not_clear_a_nif_enabled_remap byroredux` finds only this comment.
- **Impact**: Noise in a 2900-line test file; the surviving tests already carry the rule and #4402 in their own docs.
- **Suggested Fix**: Delete the block. (Other "#N removed the X" sentences in production docs are history in explanatory prose,
  Dim 3 territory, and are not filed here.)

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
