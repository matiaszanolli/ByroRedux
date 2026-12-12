# #8046: INC-19: `lmc-activation.sh` can no longer pass

Labels: medium, legacy-compat, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-19.

- **Severity**: MEDIUM
- **Dimension**: runtime
- **Location**: `docs/smoke-tests/lmc-activation.sh:225`
- **Status**: NEW (#7897 is open)
- **Changed in**: 490c53caf
- **Description**: the mod root's index was changed from `3` to `10`, but there are four roots. #7897 is about the plugin indices, which did not change.
- **Evidence**: `plugins.rs` prints `{position:3}` from `enumerate()`.
- **Impact**: the gate stops in leg 6; legs 7 and 8 never run.
- **Suggested Fix**: restore `3` and assert relative plugin order at the #7897 lines.

## Notes
- Related: #7897 (plugin indices in the same script, a different defect).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
