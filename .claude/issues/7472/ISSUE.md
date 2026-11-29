# #7472: ECS-2026-11-28-D7-01: Every interior load and worldspace bootstrap replaces `JsonUtilStore`, dropping unsaved changes

**Labels**: high,ecs,scripting,bug

Audit finding **ECS-D7-01** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: HIGH. Script-written persistent state is lost silently after an ordinary cell transition. Reach is limited to scripts on the Papyrus VM that use `JsonUtil`.
- **Dimension**: 7 (resource lifetime)
- **Location**: `byroredux/src/mcm_files.rs` `install_json_util`, called from `byroredux/src/scene/scene_runtime.rs:268`.
- **Status**: NEW (`757e73838`, 11-23)
- **Confirmation**: read; not reproduced at runtime.
- **Description**: unsaved documents live only in `JsonUtilStore::open`. `install_json_util` ends in an unconditional `insert_resource(JsonUtilStore::new(..))`. It runs from `populate_scene_runtime`, which `InteriorCellApplyJob::finish` (`cell_loader/load.rs:799`) and the exterior bootstrap (`scene/world_setup.rs:1594`) both call. Disk writes happen only through the script `Save` and `Unload` natives and through `save_modified()` at game save. The type has no `Drop` flush. Nearby session state in the same function uses `init_resource`.
- **Impact**: a script sets a value, the player goes through a door, then saves. `save_modified` finds nothing to write. The next read reloads the old file, so the value also reverts during the session.
- **Related**: ECS-D7-02.
- **Suggested Fix**: install only when the resource is absent (or the base master or profile changed). Keep `discard()` as the load-time reset. Test: dirty a document, run the install again, assert `save_modified() == 1`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **TESTS**: A regression test pins this specific fix
