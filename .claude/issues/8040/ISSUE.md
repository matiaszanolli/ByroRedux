# #8040: INC-13: placed references are never released

Labels: medium, esm-plugin, performance, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-13.

- **Severity**: MEDIUM
- **Dimension**: memory residency
- **Location**: `byroredux/src/cell_loader/unload.rs:417-425`, `byroredux/src/cell_loader/load_order.rs:959-975`
- **Status**: NEW (#7722 is open)
- **Changed in**: 8ac90276d, 1db2190e7, 9e2ee817f
- **Description**: unload releases only through `Arc::get_mut`, but `SHARED_PARSE` keeps a clone for the whole session.
- **Evidence**: the slot is set on every parse and never cleared. `session_index_holds_no_unloaded_cells_references` releases from an index it owns, so it cannot see this.
- **Impact**: MRS-IDX-006 and MRS-G-007 are not delivered, memory went up (locator 12–89 MiB, larger `PlacedRef`), and every unload logs a warning.
- **Suggested Fix**: fix INC-08 (#8035) and INC-09 (#8036) first, then give release a way to mutate the shared index.

## Notes
- Related: #7722.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
