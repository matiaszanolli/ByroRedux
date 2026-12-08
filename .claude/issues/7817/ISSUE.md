# #7817 — RT-1: After a load that does not cover every resident actor, saving is refused

Labels: high, save-load, inventory, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: HIGH
- **Dimension**: Smoke gate (mods / save)
- **Location**: `byroredux/src/save_io/live_load.rs` (post-reload `restore_resources`, line 834); `byroredux/src/inventory/mod.rs` (`apply_fallout_condition`)
- **Game / Cell**: FNV (code path is FO3 and FNV), `GSProspectorSaloonInterior`
- **Baseline / Current**: gate written 11-23 to pass / fails 2 of 2 on a clean build
- **Description**: The cell reload spawns actors first, and a damaged Fallout weapon or armour piece allocates an entry in the live `ItemInstancePool`. The load then replaces the whole pool with the saved one. An actor with no saved inventory row keeps ids that point into the discarded pool. `byroredux-save`'s validator then refuses every save.
- **Evidence**: `lmc-profile-change-save.sh` loads slot 3, made in a cell of a plugin that is no longer loaded, so the player stays in the saloon. The load logs 10 `[ItemInstance] ... not live in ItemInstancePool` warnings (entities 8486, 8510, 8673), and `save 4` answers `save ABORTED: 10 referential-integrity issue(s)`. `648b5935e` (11-30) added the spawn-time allocation, a week after the gate was written.
- **Impact**: The player cannot save after the load. Whether leaving the cell clears it was not tested. By reading the code (not observed): any resident actor or container with no saved row, such as one added by a new mod, takes the same path. If the saved pool does hold an entry at a dangling id, the actor would silently share another item's state and pass validation.
- **Related**: #4135 (the same pool, other direction). Seen once on 11-30 on a build with uncommitted work and not filed; this is the clean-build reproduction.
- **Suggested Fix**: After installing the saved pool, re-allocate (or clear) the instances of resident inventories that the delta overlay will not replace. Pin it with a test that loads a snapshot lacking a spawned actor's row.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
