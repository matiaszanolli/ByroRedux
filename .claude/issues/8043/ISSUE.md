# #8043: INC-16: combat feedback now runs before walk animation

Labels: medium, gameplay, combat, animation, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-16.

- **Severity**: MEDIUM
- **Dimension**: ecs
- **Location**: `byroredux/src/boot/schedule/post_update/combat_feedback.rs`, `pre_physics.rs:171`
- **Status**: NEW
- **Changed in**: 8f082597c
- **Description**: the documented order is inverted, and the ordering assertion was replaced with a file-contains check.
- **Evidence**: `combat_anim.rs:527-531` states the contract.
- **Impact**: a hit on the frame of a walk decision can have its animation overwritten.
- **Suggested Fix**: register combat feedback after the walk system and restore the assertion.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
