# #8034: INC-07: quest scripts almost never see a bed sleep

Labels: high, scripting, game:oblivion, game:fo3, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-07.

- **Severity**: HIGH
- **Dimension**: scripting
- **Location**: `crates/scripting/src/obscript_quests.rs:396-410`, `byroredux/src/menu_stack.rs:187-192`
- **Status**: NEW (the #7834 fix is incomplete; not a regression)
- **Changed in**: 9f403bc19
- **Description**: the pending sleep lasts one paused frame. Quest `MenuMode` blocks run only when their cadence timer is due, and the timer is not reset at Confirm.
- **Evidence**: `is_pc_sleeping` reads `PendingSleep`, which `step_request` consumes in the same frame; `menu_mode_elapsed` has no other writer. The test passes `dt = 10.0` with no earlier paused frame.
- **Impact**: at a 16 ms frame the chance of being due is about frame time over cadence, so about 1 in 300 for Oblivion's 5 s default (`VampireScript`, `MS02Script` and others) and 1 in 6 for FO3's `MS10QuestScript`. Arithmetic, not measured or reproduced live.
- **Suggested Fix**: clear `menu_mode_elapsed` when a bed sleep is confirmed; test with ordinary 1/60 s frames.

## Notes
- Follow-up to #7834.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
