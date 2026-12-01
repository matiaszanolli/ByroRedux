# #7593: MODS-D5-01: Extension state on a reference whose cell unloads blocks every later save, and the guest's row is lost to that reference when it reloads

Labels: high, tech-debt, save-load, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD persist.rs capture_saved_state counts any live row whose entity has no FormIdComponent and returns UnpersistableRows (save_io/commands.rs returns on it); handles are cleared only by begin_world_generation (production: restore_saved_state; the host method is cfg(test)), bind_entity is the only retained->live move, cell_loader never calls the extension host, ExtensionCommand has only Set/IncrementI64; design doc 6.1 promises absent forms are written back.

**What was run**: only the save refusal. The title's second clause (the reloaded reference does not get its row back) comes from reading the code and has not been run.

## Finding

- **Severity**: HIGH
- **Verification (audit)**: **Reproduced** by a temporary test in an isolated copy of `12831ea37`: the control capture saved 1 row; after the despawn, capture returned `1 extension row(s) target transient entities without stable form identity; refusing a lossy save`. The second claim (a reloaded reference starts with empty state) was not tested. Needs an installed native package; none ships with the engine.
- **Dimension**: 5 (saved state)
- **Location**: `byroredux/src/extensions/persist.rs:144-171` (`capture_saved_state`); `byroredux/src/extensions/dispatch.rs:148-183` (`bind_entity`, the only move between `retained_rows` and live rows); `byroredux/src/extensions/mod.rs` (`EntityHandleRegistry`, entries are never removed per entity)
- **Status**: NEW
- **Confidence**: CONFIRMED from code (not run)
- **Mechanism**: native host
- **Game**: all
- **Description**: Live component rows are keyed by `EntityRef`. `handles.by_handle` maps that to a raw `EntityId` and is only cleared by a new world generation, which happens in production only in `restore_saved_state` (a successful live load; `ExtensionHost::begin_world_generation` is `#[cfg(test)]`). Nothing in `cell_loader` or streaming calls into the extension host when a cell is unloaded (the only external callers of the extensions module are boot, save commands, live load, `scene.rs` principal registration, console and the schedule). `World::despawn_batch` removes `FormIdComponent` and IDs are never reused. At the next save, `forms_by_entity` has no entry for the despawned entity, so the row counts as `unpersistable` and capture returns `UnpersistableRows`. The reference had a stable form identity; the host just never moved the row to `retained_rows` under it. `ExtensionCommand` has only `Set` and `IncrementI64`, so a guest cannot remove the row, and nothing else does. Saves stay refused for the rest of the session. The only exit is a successful load of an older save, which discards progress. If the cell reloads, the new entity gets a new handle; no retained row exists, so the guest reads empty state and starts a second row, while the orphan keeps blocking saves. The same is true after a live load whose reload fails after teardown (`live_load.rs`, `outcome == None` returns before `restore_extension_state`).
- **Evidence**: `persist.rs:149-155`: `let Some(form) = forms_by_entity.get(entity) else { unpersistable += 1; continue; };` then `Err(UnpersistableRows)`. `save_io/commands.rs:364-369` returns on that error. Documented contract, `docs/engine/sandboxed-linked-mods.md` §6.1: "missing packages and temporarily absent forms remain opaque and are written back unchanged, while returning forms rebind before event delivery." `crates/sdk/README.md` says the same ("retains rows for missing packages/forms"). Both hold only for rows that came out of a save. The error text ("target transient entities without stable form identity") is also wrong for this case. Vanilla gameplay state of an evicted reference is parked (`cell_loader::reference_state`); extension rows have no counterpart. `transient_entity_rows_abort_instead_of_producing_a_lossy_save` covers only a live entity with no form.
- **Impact**: Any package with own-component state subscribed to activate or cell-load. The shipped test component (an activation counter) is enough: activate a load door, walk through it (the activation is delivered in Late, the transition unloads the cell after the scheduler), and every save and quicksave fails (all go through `capture_extension_state` in `save_io/commands.rs`). With cell-load state, any exterior streaming eviction does it. A row on a really transient entity (projectile, created object) also blocks saving permanently after that entity is gone.
- **Trigger Conditions**: one installed package that writes component state on a reference that is later despawned.
- **Confirming test** (in `extensions/tests.rs`): `let slot = ExtensionHostSlot::from_host(host_with_package("org.example.unload")); let host = slot.host().unwrap(); let (mut world, entity) = world_with_form_and_host(slot, form_pair_for_test());` then `dispatch_activations([RawActivation { subject: entity, subject_form: Some(form_ref(form_pair_for_test())), activator: None, activator_form: None }])`; assert `capture_extension_state(&world, &mut empty_snapshot())` is `Ok(1)`; `world.despawn(entity)`; capture again. Expected: `Ok(1)` with the row saved under the form. Actual (predicted): `Err` "1 extension row(s) target transient entities ... refusing a lossy save". Second half: spawn a new entity with `FormIdComponent(pool.intern(form_pair_for_test()))`, dispatch again with the same `subject_form`; expected `count == 2`, predicted a second row with `count == 1`.
- **Related**: #4139 (same "handle outlives its entity" class, in the continuation queue). Save side → /audit-save.
- **Suggested Fix**: On cell unload (before `despawn_batch`, with the form map still available), move the rows of victim entities that have a form into `retained_rows` and drop their handle entries, so `bind_entity` rebinds them. Decide separately what happens to rows on entities with no form (drop with a diagnostic when the entity despawns; keep the refusal only while it is alive).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
