# #7857 — SAVE-2026-12-07-D1-01: Package progress of non-resident actors (travel, escort, force-greet) is not carried by a save

Labels: medium, save-load, ai, bug

**Source**: `docs/audits/AUDIT_SAVE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 1 - Snapshot completeness (apply side in Dim 5)
- **Location**: `byroredux/src/cell_loader/reference_state.rs:1104` (`park_unresolved_snapshot_rows`), `:300` (`without_parked_state`); `byroredux/src/cell_loader/stream_snapshot.rs`; `byroredux/src/save_io/registry_completeness_tests.rs:527` and `:1454`
- **History**: NEW (residue of closed #5054)
- **Data-Loss Class**: silent-drop
- **Description**: Eviction keeps an actor's state in two stores: the saved `PersistentReferenceStates` and the unsaved `StreamStateSnapshots` (`ActorStreamSnapshot`: pose, `TravelState`, `Traveled`, `Escorted`, `ForceGreetDirective`). Two paths lose the second set. (1) A save taken while an actor is resident in the exterior hysteresis ring holds those columns, but the load does not respawn it, and `park_unresolved_snapshot_rows` rebuilds only `ReferenceState` / script state (`Transform` only as a corpse pose), so the rows are discarded. (2) A save taken after the actor's tile was evicted has no source for them at all, and the load removes the live store.
- **Evidence**: `park_unresolved_snapshot_rows` reads none of the four progress columns. The only producer of `StreamStateSnapshots` rows is `capture_actor_snapshots` at unload. The allowlist reason says persisting the store would be "a second, staler source of truth for state the save system already owns", which is not true for an actor that is not resident. The guard `every_delta_column_is_parked_or_explicitly_not` counts the `STREAM_SNAPSHOT` list as covered and never checks the load path. `stream_snapshot.rs`'s module doc does state the store does not survive a save; the finding for path (2) is that the loss has gameplay effects the later additions did not account for (#7695 made the one-shot greet survive a save and an eviction, each alone).
- **Impact**: After load, a finished escort or errand can run again and fire its package fragments a second time (the #6294 hazard), and a pending scripted greeting is dropped.
- **Related**: #5054, #6294, #7695
- **Suggested Fix**: Save the `ActorStreamSnapshot` rows keyed by `FormIdPair` (or fold the four progress fields into the parked `ReferenceState`), and have the load park them for non-resident references. Extend the parity guard to require a load-side consumer.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
