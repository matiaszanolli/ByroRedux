# #7855 — RT-7: Cube and combustion golden frames no longer match

Labels: medium, renderer, bug, test-gap

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: MEDIUM
- **Dimension**: Golden frames
- **Location**: `byroredux/tests/golden_frames.rs` baselines
- **Game / Cell**: synthetic labs
- **Baseline / Current**: combustion captured `cc9bc7338` (10-22), cube `7cdc0c7ff` (09-21) / 90.55% of pixels differ (max 86); 0.12% differ (max 76)
- **Description**: Combustion is a whole-frame tone shift. Cube differs on silhouette edges only; it passed on 10-31.
- **Evidence**: `/tmp/audit/byro-1207/runtime/golden/`. The shaft lab passes.
- **Impact**: Two of three golden cases are permanently red. Which commit moved each was not established.
- **Related**: #5854 (closed; same pattern for the combustion golden).
- **Suggested Fix**: Review the two images, then re-bless. The CI lane is manual dispatch only, so run it with renderer changes.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
