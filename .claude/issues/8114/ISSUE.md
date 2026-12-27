# #8114 — ECS-2026-12-26-D7-01: An aborted save load empties the live evicted-actor snapshots

https://github.com/matiaszanolli/ByroRedux/issues/8114
Labels: high,save-load,ecs,bug

Found by the ECS audit of 2026-12-26 at c80175595, by reading the code; not reproduced at runtime.

- **Severity**: HIGH (silent loss of saved gameplay state)
- **Dimension**: Component lifecycles
- **Location**: `byroredux/src/cell_loader/reference_state.rs:340-362`
- **Status**: NEW (#6081 covered the other ledgers, before this store was saved)
- **Description**: `without_parked_state` removes `StreamStateSnapshots` for the reload and afterwards inserts an empty default, whether or not the reload succeeded. `PersistentReferenceStates` is put back; this store is not. `LiveReloadLedgers` (`save_io/live_load.rs:70`) does not capture it either.
- **Evidence**: `reload_exterior_session` returns `None` with "keeping the current session" when the worldspace cannot be rebuilt, from inside that wrapper. `save_reload_does_not_capture_or_consume_outgoing_rows` asserts the empty store after a failed reload.
- **Impact**: The session the player keeps playing forgets evicted actors' package progress, and since #7857 the next save records the loss.
- **Related**: #6081, #7857
- **Suggested Fix**: Keep the removed store and reinsert it when the reload fails; leave the empty one only on success.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related sites
- [ ] **TESTS**: A regression test pins this specific fix
