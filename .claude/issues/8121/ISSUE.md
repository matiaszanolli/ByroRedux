# #8121 — ECS-2026-12-26-D5-03: `docs/engine/ecs.md` describes the old scheduler

https://github.com/matiaszanolli/ByroRedux/issues/8121
Labels: low,ecs,doc-rot,documentation

Found by the ECS audit of 2026-12-26 at c80175595, by reading the code; not reproduced at runtime.

- **Severity**: LOW (doc rot)
- **Dimension**: Scheduler wiring
- **Location**: `docs/engine/ecs.md`, "Stages" and "Declared access"
- **Status**: NEW
- **Description**: The `Stage` listing has no `PrePhysics` and gives `Physics = 3`, `Late = 4` (now 4 and 5). The text says an undeclared pair is classified `Parallel`, but `AccessConflict` has `None`, `Unknown` and `Conflict`. It says there are nine parallel systems; there are 8.
- **Suggested Fix**: Update the three passages.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related sites
