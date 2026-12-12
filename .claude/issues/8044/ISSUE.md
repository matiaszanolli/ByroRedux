# #8044: INC-17: the blocking-collider push does not move colliders

Labels: medium, physics, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-17.

- **Severity**: MEDIUM
- **Dimension**: physics
- **Location**: `byroredux/src/boot/schedule/pre_physics.rs:37`, `crates/physics/src/sync.rs`
- **Status**: NEW
- **Changed in**: 8f082597c
- **Description**: it only sets the next kinematic position, which Rapier applies at `step()`, later in the frame.
- **Evidence**: rapier 0.36.1 `set_next_kinematic_position`.
- **Impact**: MOT-SIM-007 is not met; refused targets are counted twice.
- **Suggested Fix**: move the collider poses and refresh queries, or remove it and record the requirement as open.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
