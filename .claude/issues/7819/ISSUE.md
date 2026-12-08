# #7819 — SAVE-2026-12-07-D5-01: A load with no cell loaded yet has no FormID translator, so every saved plugin FormID is dropped

Labels: high, save-load, bug

**Source**: `docs/audits/AUDIT_SAVE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: 5 - Live load-apply
- **Location**: `byroredux/src/save_io/live_load.rs:767-796` (capture), `:833` (second restore), `:949-959` (park and overlay); `byroredux/src/save_io.rs::session_translator`
- **History**: NEW (introduced by the stable-FormID slices 49f58723c, 070e124d2, c50456a03)
- **Data-Loss Class**: silent-drop
- **Description**: The drain takes `session_translator(world)` before the reload and reuses that value for the pre-reload ledgers, the post-reload `restore_resources`, the parked rows and `apply_deltas`. The translator is the `LoadOrderIdentity` resource, which only `install_form_resolver` inserts, and only on a cell or exterior load (`cell_loader/load.rs:596`, `scene/world_setup.rs:1587`). A session with nothing loaded has none. `session_plugin_list` returns `None` in that state and the drain deliberately falls back to the save's own plugin list, so the load goes ahead. The reload installs `LoadOrderIdentity`, but the captured `translator` is still `None`.
- **Evidence**: `translated(None, f)` runs `f` plainly. `stable_form_id::from_repr` returns `None` for a `Repr::Pair` with no scope, so a field reads as 0 and a list or map entry is dropped (pinned in `stable_form_id_tests.rs`, "reads as absent with no translator"). The doc comment on `session_translator` says that without a profile "the FormIDs stay numbers", which is true only for a save written without a translator. Reaching the state: `--load N` with `--esm` or `--game` but no `--cell` / `--grid` / `--wrld` and no `[defaults].cell` (`scene.rs` logs "--esm requires either --cell or --grid" and installs no context, then `main.rs:1267` queues the load); a boot request `Action::Continue { slot }`, which emits only `--load N` (`crates/boot-request/src/args.rs`; the launcher does not offer Continue today); or F9 / `load` in a loose-NIF or failed-cell session. `docs/engine/save-load-roundtrip.md` section 5 treats boot-time `--load` as the same path. The smoke gates pass `--cell` together with `--load`, so none of them reaches it.
- **Impact**: Every `Inventory` stack reads base form 0, and `sweep_absent_inventory_stacks` then empties all of them. Perks, spells, quest stages, globals and the FormID-keyed reference ledgers are dropped. The only warning is "N inventory stack(s) of plugins that are not loaded removed", the load logs completion, and the next save writes the stripped state. The slot that was loaded is still intact on disk.
- **Related**: #6676; LMC-SAV-002
- **Suggested Fix**: Build the translator from the load order the reload will use (resolve it before the pre-reload restore, or take `LoadOrderIdentity` again after the reload and handle the pre-reload ledgers with the same order). Refuse the load when the snapshot holds identity pairs and no translator exists. Add a drain test with no `LoadOrderIdentity`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
