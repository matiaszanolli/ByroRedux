# #8050: INC-23: schedule docs and leftovers from the refactor

Labels: low, ecs, tech-debt, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-23.

- **Severity**: LOW
- **Dimension**: ecs
- **Location**: `docs/engine/game-loop.md:142-189`, `early.rs`, `input_actions.rs:1038`, `pre_physics.rs:28`, `systems/wander.rs:531`
- **Status**: NEW
- **Changed in**: 8f082597c
- **Description**: comments still describe the old stages; `ai_locomotion_enabled` is duplicated; `WanderSystem` is never constructed.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
