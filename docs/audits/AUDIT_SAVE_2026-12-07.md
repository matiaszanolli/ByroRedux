# Save / Load Audit - 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: AUDIT_SAVE_2026-11-23.md (audited b65be1e1e) · **Audited**: Dims 1-5, delta-first (931 commits since the baseline) · **Unchanged since baseline (skimmed)**: none

Method: code trace in a frozen worktree plus targeted tests. No engine, smoke gate or game data was run, so each finding below rests on the traced call path, not on a live reproduction.

## Executive Summary

| Severity | Count |
|---|---|
| CRITICAL | 0 |
| HIGH | 1 |
| MEDIUM | 2 |
| LOW | 1 |
| **Total** | **4** |

The write side holds: atomic write, header gates, typed preflight, registry and delta-column parity, and the bump ledger through v158. The 2026-11-23 findings are fixed (#7346 to #7355). The new problems are on the load side, and three of the four come from the move to stable saved FormIDs and the "load the session's plugins" rule (v145-v147, #6676).

- **D5-01 (HIGH):** a load run before any cell or worldspace is loaded has no FormID translator, so every saved plugin FormID reads as absent. Inventory is emptied and quest, perk and ledger state is dropped, and the load reports success.
- **D5-02 (MEDIUM):** `Globals` is replaced wholesale by the saved table, so the GLOBs of a mod added since the save do not exist afterwards.
- **D1-01 (MEDIUM):** the package-progress half of the cell-eviction state is not carried by a save.
- **D5-03 (LOW):** a removed mod's items survive in parked (non-resident) inventories.

### Design claims (`crates/save/src/lib.rs`)

| Claim | Verdict |
|---|---|
| Full snapshot of the live World, one column per component, one blob per resource | CODE-CONFIRMED for resident state. Non-resident actor state is only partly carried (D1-01) |
| "Save size scales with loaded-cell entity count, never with playthrough length" | DRIFTED (as in the baseline): the FormID-keyed ledgers grow with play |
| Versioned container with a CRC over the payload | CODE-CONFIRMED (crate tests pass) |
| Atomic write (tmp, fsync, re-read and verify, rename) and a slot ring | CODE-CONFIRMED |
| `validate` runs before any write | CODE-CONFIRMED (`save_now`) |
| Load runs off-frame, drained between frames | CODE-CONFIRMED. "clears + repopulates storages" still describes `restore_world` only; the live path is reload, `restore_resources`, `apply_deltas` (DRIFTED wording) |

## Data-Loss Class Matrix

| Class | Findings |
|---|---|
| silent-drop | D5-01, D5-02, D1-01 |
| corruption-on-load | none |
| irrecoverable-write | none (D5-01 becomes permanent only if the player saves over good slots afterwards) |
| reference-break | D5-03 (a stack with base form 0 kept in a parked inventory) |

## Completeness Ledger

Registry x `MUTABLE_DELTA_COLUMNS` (40 entries): **no drift**. New since the baseline: the `ForceGreetDirective` delta column (v156) and the resources `StorageUtilValues`, `JcHeap`, `InputEventRegistrations`, `ModEventRegistrations`, `VmModEventBuilders`. The registered columns outside the overlay are the documented exclusions (`ActorCinematicState`, `HorseTetherState`, `AnimationPlayer`, `AnimationStack`, `Children`, `Parent`, `EscortState`, `FollowState`, `FormIdComponent`, `Material`, `Name`, `Seated`). The one completeness gap is on the non-resident side (D1-01).

## Findings

### SAVE-2026-12-07-D5-01: A load with no cell loaded yet has no FormID translator, so every saved plugin FormID is dropped
- **Severity**: HIGH
- **Dimension**: 5 - Live load-apply
- **Location**: `byroredux/src/save_io/live_load.rs:767-796` (capture), `:833` (second restore), `:949-959` (park and overlay); `byroredux/src/save_io.rs::session_translator`
- **Status**: NEW (introduced by the stable-FormID slices 49f58723c, 070e124d2, c50456a03)
- **Data-Loss Class**: silent-drop
- **Description**: The drain takes `session_translator(world)` before the reload and reuses that value for the pre-reload ledgers, the post-reload `restore_resources`, the parked rows and `apply_deltas`. The translator is the `LoadOrderIdentity` resource, which only `install_form_resolver` inserts, and only on a cell or exterior load (`cell_loader/load.rs:596`, `scene/world_setup.rs:1587`). A session with nothing loaded has none. `session_plugin_list` returns `None` in that state and the drain deliberately falls back to the save's own plugin list, so the load goes ahead. The reload installs `LoadOrderIdentity`, but the captured `translator` is still `None`.
- **Evidence**: `translated(None, f)` runs `f` plainly. `stable_form_id::from_repr` returns `None` for a `Repr::Pair` with no scope, so a field reads as 0 and a list or map entry is dropped (pinned in `stable_form_id_tests.rs`, "reads as absent with no translator"). The doc comment on `session_translator` says that without a profile "the FormIDs stay numbers", which is true only for a save written without a translator. Reaching the state: `--load N` with `--esm` or `--game` but no `--cell` / `--grid` / `--wrld` and no `[defaults].cell` (`scene.rs` logs "--esm requires either --cell or --grid" and installs no context, then `main.rs:1267` queues the load); a boot request `Action::Continue { slot }`, which emits only `--load N` (`crates/boot-request/src/args.rs`; the launcher does not offer Continue today); or F9 / `load` in a loose-NIF or failed-cell session. `docs/engine/save-load-roundtrip.md` section 5 treats boot-time `--load` as the same path. The smoke gates pass `--cell` together with `--load`, so none of them reaches it.
- **Impact**: Every `Inventory` stack reads base form 0, and `sweep_absent_inventory_stacks` then empties all of them. Perks, spells, quest stages, globals and the FormID-keyed reference ledgers are dropped. The only warning is "N inventory stack(s) of plugins that are not loaded removed", the load logs completion, and the next save writes the stripped state. The slot that was loaded is still intact on disk.
- **Related**: #6676; LMC-SAV-002
- **Suggested Fix**: Build the translator from the load order the reload will use (resolve it before the pre-reload restore, or take `LoadOrderIdentity` again after the reload and handle the pre-reload ledgers with the same order). Refuse the load when the snapshot holds identity pairs and no translator exists. Add a drain test with no `LoadOrderIdentity`.

### SAVE-2026-12-07-D5-02: `Globals` is replaced by the saved table, so a mod added since the save has no GLOB values
- **Severity**: MEDIUM
- **Dimension**: 5 - Live load-apply
- **Location**: `byroredux/src/save_io/live_load.rs:833`; `byroredux/src/cell_loader/load.rs::ensure_globals_resource`; `crates/scripting/src/globals.rs::Globals`
- **Status**: NEW
- **Data-Loss Class**: silent-drop
- **Description**: `Globals` holds every GLOB of the load order (`from_records`), not only the changed ones, and it is saved. `ensure_globals_resource` seeds it only when the resource is absent. `restore_resources` then overwrites the whole map with the saved one, and nothing merges the authored values of records the save never saw. Among the saved resources this is the only one found that is a full record-derived table; the others hold runtime overrides. (Start Game Enabled quests of an added mod were checked and do start, through `quest_startup_system`.)
- **Evidence**: No production writer inserts a missing GLOB: the only `Globals::from_records` call in the engine is inside the `is_none()` guard. Readers then see a missing form: `GetGlobalValue` and "Use Global" comparands give 0.0 (`condition/eval/global.rs`, `condition/eval.rs::comparand_value`), ObScript `CMD_GET_GLOBAL` gives 0.0, the Papyrus VM's `GlobalVariable.Value` gives `None` (`fragment/vm/interp.rs`), and the FNV schematic path fails with "the schematic's bonus cannot be read".
- **Impact**: After loading an older save with a new mod (or a new version of one that adds globals), the mod's toggles, thresholds and counters read 0 instead of their authored values. The next save keeps the table without them, so the state lasts for the playthrough unless a script writes each one. LMC-SAV-003 requires that new records resolve on load.
- **Related**: #6676; LMC-SAV-003
- **Suggested Fix**: After the restore, insert the authored value for every GLOB in the reloaded record index that the saved map lacks (saved values win). Pin it with a load test whose session has one GLOB more than the save. The `ensure_globals_resource` comment "no production writer exists yet" is also stale.

### SAVE-2026-12-07-D1-01: Package progress of non-resident actors (travel, escort, force-greet) is not carried by a save
- **Severity**: MEDIUM
- **Dimension**: 1 - Snapshot completeness (apply side in Dim 5)
- **Location**: `byroredux/src/cell_loader/reference_state.rs:1104` (`park_unresolved_snapshot_rows`), `:300` (`without_parked_state`); `byroredux/src/cell_loader/stream_snapshot.rs`; `byroredux/src/save_io/registry_completeness_tests.rs:527` and `:1454`
- **Status**: NEW (residue of closed #5054)
- **Data-Loss Class**: silent-drop
- **Description**: Eviction keeps an actor's state in two stores: the saved `PersistentReferenceStates` and the unsaved `StreamStateSnapshots` (`ActorStreamSnapshot`: pose, `TravelState`, `Traveled`, `Escorted`, `ForceGreetDirective`). Two paths lose the second set. (1) A save taken while an actor is resident in the exterior hysteresis ring holds those columns, but the load does not respawn it, and `park_unresolved_snapshot_rows` rebuilds only `ReferenceState` / script state (`Transform` only as a corpse pose), so the rows are discarded. (2) A save taken after the actor's tile was evicted has no source for them at all, and the load removes the live store.
- **Evidence**: `park_unresolved_snapshot_rows` reads none of the four progress columns. The only producer of `StreamStateSnapshots` rows is `capture_actor_snapshots` at unload. The allowlist reason says persisting the store would be "a second, staler source of truth for state the save system already owns", which is not true for an actor that is not resident. The guard `every_delta_column_is_parked_or_explicitly_not` counts the `STREAM_SNAPSHOT` list as covered and never checks the load path. `stream_snapshot.rs`'s module doc does state the store does not survive a save; the finding for path (2) is that the loss has gameplay effects the later additions did not account for (#7695 made the one-shot greet survive a save and an eviction, each alone).
- **Impact**: After load, a finished escort or errand can run again and fire its package fragments a second time (the #6294 hazard), and a pending scripted greeting is dropped.
- **Related**: #5054, #6294, #7695
- **Suggested Fix**: Save the `ActorStreamSnapshot` rows keyed by `FormIdPair` (or fold the four progress fields into the parked `ReferenceState`), and have the load park them for non-resident references. Extend the parity guard to require a load-side consumer.

### SAVE-2026-12-07-D5-03: The removed-mod item sweep does not reach parked inventories
- **Severity**: LOW
- **Dimension**: 5 - Live load-apply
- **Location**: `byroredux/src/save_io/live_load.rs:1263-1291` (`sweep_absent_inventory_stacks`); `byroredux/src/cell_loader/reference_state.rs::load_parked`
- **Status**: NEW
- **Data-Loss Class**: reference-break
- **Description**: The sweep walks live `Inventory` components only. A parked row (`PersistentReferenceStates`, or one built by `park_unresolved_snapshot_rows`) for a non-resident actor or container keeps its `StoredStack`s with `base_form_id` 0 and `count > 0`.
- **Evidence**: `StoredStack.base_form_id` goes through the stable-FormID adapter, so a removed plugin's item decodes as 0. The sweep queries `world.query_mut::<Inventory>()` and nothing else. Resident rows are covered because `restore_resident` runs before the sweep; a row consumed by a later respawn is not.
- **Impact**: When that cell loads, the container or actor gets nameless stacks with base form 0, and they are saved again. LMC-SAV-002 says absent items are removed and listed.
- **Related**: #6676
- **Suggested Fix**: Drop base-form-0 stacks (releasing their instances) from parked rows in the same load step, and count them in the report.

## Notes that are not findings

- `ItemInstancePool` is listed under `NO_FORM_IDS` in the stable-FormID guard although `ItemInstance.mods` (v157) holds OMOD FormIDs. The adapter is applied, so behaviour is correct; the classification is wrong and would not catch a regression there.
- New `NOT_SAVED_BY_DESIGN` reasons spot-checked and found accurate: `Greeted`, `FindProgress`, `DeadBodyState`, `McmHost` / `McmHelperStore`, `ExternalEventRegistrations`, `Background`.
- Extension state: the #7593 / #7652 / #7745 / #7770 fixes are in place; format version 5, minimum 2.
- A fresh NPC spawn gets its `FormIdComponent` only at job completion, so a save mid-job does not remap a half-built actor.
- Save-aborting non-finite values from the Papyrus VM were reported by the scripting audit in this run (SCR-2026-12-07-D2-02) and are not repeated.

## Guards Verified

Run at 325a9f05f:

- `-p byroredux-save`: 42 unit and 15 round-trip tests passed.
- `-p byroredux --bin byroredux` filtered to `save_io`, `registry_completeness`, `serde_default_guard`, `live_reload`, `app_step`, `profile_fingerprint`, `stable_form_id`, `boot::schedule`: 209 passed, 0 failed, 4 ignored (the real-master consumable tests).

None of these covers a drain with no `LoadOrderIdentity`, a `Globals` restore into a larger load order, a load-side consumer for the stream-snapshot columns, or a parked inventory of a removed plugin.

## Known-Open Register (cited, not re-filed)

#7659, #7656, #7654, #7258, #7257, #7256, #7255, #7059, #6937, #6894, #6676, #6671, #6670, #6664, #6646, #6645.

---

Next step: `/audit-publish docs/audits/AUDIT_SAVE_2026-12-07.md`
