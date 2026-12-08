# #7862 — AI-2026-12-07-D1-01: Continue If PC Near never holds for exterior actors placed in the persistent CELL

Labels: low, ai, gameplay, bug

**Source**: `docs/audits/AUDIT_AI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 1 (selection and schedules)
- **Location**: `byroredux/src/npc_spawn/package_flags.rs:190` (`player_in_actors_cell`); `byroredux/src/cell_loader/exterior/persistent.rs:457`
- **History**: NEW (incomplete fix of #7680)
- **Trigger**: An exterior worldspace, an actor from the persistent CELL inside the arrival window, running a package with PKDT `0x200`, with the player in the same grid square as the actor when the schedule window closes.
- **Description**: `player_in_actors_cell` compares the `CellFormId` of the actor's `CellRoot` with that of the player's grid cell. Persistent references that are local on arrival are spawned under the persistent root, which carries the persistent CELL's form ID. That ID never equals a grid cell's ID.
- **Evidence**: `persistent.rs:455-457` inserts `CellFormId(cell.form_id)` with `cell` the persistent CELL. `CurrentCellRoot` is set only by the interior load (`cell_loader/load.rs:842`), so the exterior branch of the helper is the one that runs.
- **Impact**: Those actors drop the package at the end of its window while the player stands beside them. Interiors and tile-streamed actors behave correctly.
- **Related**: #7680, #6076.
- **Suggested Fix**: For an actor under the persistent root, derive its grid square from its position and compare squares. Add a test beside `continue_if_pc_near_uses_the_live_exterior_grid`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
