# #7898 — RT-11: p6-loading-model checks a line before it can be written

Labels: low, ui, game:skyrim, bug, test-gap, tech-debt

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/p6-loading-model.sh` (leg 2)
- **Game / Cell**: Skyrim
- **Baseline / Current**: pass / fail 2 of 2
- **Description**: It waits for `model stage`, then immediately greps `presented before scene teardown`.
- **Evidence**: The line is in the kept engine log, up to 1 s later. All other checks pass.
- **Impact**: A false failure.
- **Related**: none
- **Suggested Fix**: Wait for the later line.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
