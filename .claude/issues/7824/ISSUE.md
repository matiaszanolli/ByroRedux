# #7824 — SK-D3-2026-12-07-01: A script write on a still-disabled actor is thrown away at `Enable()`, or replaces its whole loadout and blocks saving

Labels: high, gameplay, scripting, inventory, save-load, legacy-compat, game:skyrim, bug

**Source**: `docs/audits/AUDIT_SKYRIM_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: `d20818e7c` touched a cited file. The cited code was re-checked and the reported condition is still present; line numbers may have shifted.

- **Severity**: HIGH
- **Dimension**: NPC equip (found through the Skyrim quest-actor path; the code is shared by every game)
- **Location**: `byroredux/src/npc_spawn/resumable/mod.rs:360-368` and `resumable/prebaked.rs:203-207` (build into the waiting root); `byroredux/src/cell_loader/reference_state.rs:330-500` (`capture`) and `:640-675` (`restore`); `crates/scripting/src/fragment/effects/inventory.rs` (`add_stack`)
- **History**: NEW. The unload path dates from the identity stubs (#4327); the live-enable path is from `5bde9f0db` (#7465, closed).
- **Description**: A disabled actor is an identity-only root with a `FormIdComponent` and no `Inventory`. Scripts resolve it like any reference, and `add_stack` gives it an `Inventory::new()` holding only the added items. A scripted actor-value write likewise creates a bare `ActorValues`. Two things can then happen:
  1. **`Enable()` while the cell is loaded.** The actor build now fills that same root, and unconditionally `insert`s the record's `Inventory`, `ActorValues` and `SpellList` over it. The script's items and values are gone.
  2. **Cell unload before `Enable()`.** `capture` keeps a row for any identity-bearing entity that has an `Inventory`, so the stub parks the added items as the actor's complete inventory, with `equipment: None` and `weapon: None`. When the actor is later built, `stamp_quest_reference` calls `restore`, which replaces the authored inventory with the parked list, removes `EquippedWeapon`, and leaves the authored `EquipmentSlots` in place because the row has no equipment. Its `InventoryIndex` values now point at the wrong rows or past the end.
- **Evidence**: call path as above; no step between them merges or repairs. `crates/save/src/validate.rs` (`validate_equipment`) rejects an `EquipmentSlots` index outside its `Inventory`, and the save driver refuses the write when validation is non-empty. Traced in code, not reproduced in a running engine.
- **Trigger conditions**: a fragment or script `AddItem` (or actor-value write) on a reference that is still disabled. 1,390 of 10,504 `Skyrim.esm` `ACHR` are Initially Disabled. How many vanilla scripts write to one before enabling it was **not measured**.
- **Impact**: path 1 loses the script's items (a quest note or key the actor should carry). Path 2 strips the actor of its authored gear, and when the loadout had more equipped rows than the parked list, every save is refused while that actor is resident.
- **Related**: #7465, #4327, #5065.
- **Suggested Fix**: Treat what a stub collects as changes on top of the authored actor: apply the stub's items and values after the build's stamps, and have `capture` park a `PlacementContentWithheld` root's inventory as pending additions, never as a replacement. Pin both paths with one test each that ends in `validate_world`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
