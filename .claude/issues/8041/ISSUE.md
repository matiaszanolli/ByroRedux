# #8041: INC-14: the input snapshot is refreshed after its consumers

Labels: medium, ecs, gameplay, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-14.

- **Severity**: MEDIUM
- **Dimension**: ecs
- **Location**: `byroredux/src/boot/schedule/pre_physics.rs:49`, `byroredux/src/systems/character.rs:74`
- **Status**: NEW
- **Changed in**: 8f082597c
- **Description**: `player_controller_system` is the only production caller of `refresh_action_state`, and it moved from `Early` to `PrePhysics`.
- **Evidence**: `vats`, `sneak`, `seat`, `interaction`, combat, bow and cast run earlier in the frame.
- **Impact**: one frame of added latency on non-movement actions.
- **Suggested Fix**: refresh in an `Early` exclusive system.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
