# #8042: INC-15: camera and player body trail the controller by a frame

Labels: medium, ecs, gameplay, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-15.

- **Severity**: MEDIUM
- **Dimension**: ecs
- **Location**: `byroredux/src/systems/character.rs:735-746, 876-887`
- **Status**: NEW
- **Changed in**: 8f082597c
- **Description**: the controller writes `Transform` after `PostUpdate` propagation; `camera_follow_system` reads `GlobalTransform`.
- **Evidence**: `Stage::PrePhysics` follows `Stage::PostUpdate`, and nothing propagates again that frame.
- **Impact**: one extra frame of movement latency in character mode for camera, listener, body and colliders.
- **Suggested Fix**: run the movement stage before propagation.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
