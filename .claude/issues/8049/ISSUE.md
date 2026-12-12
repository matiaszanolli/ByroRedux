# #8049: INC-22: a live regression test was deleted with dead code

Labels: low, gameplay, combat, test-gap, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-22.

- **Severity**: LOW
- **Dimension**: tech-debt
- **Location**: `crates/core/src/combat.rs` tests
- **Status**: NEW
- **Changed in**: 5044fd74c
- **Description**: `the_damage_settings_follow_the_load_order` (#7199) went because one assertion used the removed `hand_to_hand`.
- **Suggested Fix**: restore it without that assertion.

## Notes
- Related: #7199.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
