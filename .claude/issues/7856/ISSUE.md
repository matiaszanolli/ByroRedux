# #7856 — SAVE-2026-12-07-D5-02: `Globals` is replaced by the saved table, so a mod added since the save has no GLOB values

Labels: medium, save-load, bug

**Source**: `docs/audits/AUDIT_SAVE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 5 - Live load-apply
- **Location**: `byroredux/src/save_io/live_load.rs:833`; `byroredux/src/cell_loader/load.rs::ensure_globals_resource`; `crates/scripting/src/globals.rs::Globals`
- **Data-Loss Class**: silent-drop
- **Description**: `Globals` holds every GLOB of the load order (`from_records`), not only the changed ones, and it is saved. `ensure_globals_resource` seeds it only when the resource is absent. `restore_resources` then overwrites the whole map with the saved one, and nothing merges the authored values of records the save never saw. Among the saved resources this is the only one found that is a full record-derived table; the others hold runtime overrides. (Start Game Enabled quests of an added mod were checked and do start, through `quest_startup_system`.)
- **Evidence**: No production writer inserts a missing GLOB: the only `Globals::from_records` call in the engine is inside the `is_none()` guard. Readers then see a missing form: `GetGlobalValue` and "Use Global" comparands give 0.0 (`condition/eval/global.rs`, `condition/eval.rs::comparand_value`), ObScript `CMD_GET_GLOBAL` gives 0.0, the Papyrus VM's `GlobalVariable.Value` gives `None` (`fragment/vm/interp.rs`), and the FNV schematic path fails with "the schematic's bonus cannot be read".
- **Impact**: After loading an older save with a new mod (or a new version of one that adds globals), the mod's toggles, thresholds and counters read 0 instead of their authored values. The next save keeps the table without them, so the state lasts for the playthrough unless a script writes each one. LMC-SAV-003 requires that new records resolve on load.
- **Related**: #6676; LMC-SAV-003
- **Suggested Fix**: After the restore, insert the authored value for every GLOB in the reloaded record index that the saved map lacks (saved values win). Pin it with a load test whose session has one GLOB more than the save. The `ensure_globals_resource` comment "no production writer exists yet" is also stale.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
