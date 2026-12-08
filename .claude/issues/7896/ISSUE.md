# #7896 — RT-9: p5-save-restart rejects the second pose-restore line

Labels: low, save-load, game:fnv, game:fo3, bug, test-gap, tech-debt

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/p5-save-restart.sh` (loading-cover `awk` check)
- **Game / Cell**: FNV, FO3
- **Baseline / Current**: pass / "save loading cover lifecycle out of order"
- **Description**: `0cd2257ce` (#7694) calls `restore_loaded_pose` twice, so the line is logged twice.
- **Evidence**: A copy accepting a repeated line passes both games, including the later pose and re-save checks.
- **Impact**: The restart gate never reaches its pose and re-save checks.
- **Related**: #7694
- **Suggested Fix**: Accept a repeat, or log only the final restore.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
