# #7653: MODS-D5-08: An equipment change emitted by an ObScript item script runs after the extension equipment adapter and is drained undelivered

Labels: low, tech-debt, bug, game:oblivion, game:fo3, game:fnv

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

Order confirmed in boot/schedule/late.rs (extension_dispatch before script_cleanup). But run_item_blocks builds the host with reference=None, so a command with no explicit caller gets caller None, and unequip_item (needs_caller, live_caller) declines; RemoveMe is handled as a bare item command and calls remove_items, which emits the unequip synchronously.

### Correction (this overrides the finding text below where they differ)

**Correction to the trigger and confirming test.** A bare `UnequipItem X` inside an item script does **not** run: `run_item_blocks` builds `ObScriptCommandHost` with `reference = None` (`obscript_objects.rs`), `call` only defaults the caller when a reference exists, and `unequip_item` declines without a live caller. The confirming test as written would decline and prove nothing.

Reachable paths, traced through the host (synchronous, so the finding is no longer only inferred):
- `UnequipItem` with an **explicit** caller (`player.UnequipItem X`, or a ref variable set from `GetContainer`): `obscript_cmd::run` -> `unequip_item` -> `emit_equipment_changes`.
- A bare `RemoveMe` in an `OnEquip` block: `item_command` -> `fragment::remove_items`, which releases the equipped slot (when the whole row goes) and calls `emit_equipment_changes`.

Either appends to `EquipmentEventBatch` after `extension_equipment_dispatch_system` has run, and `event_cleanup_system` then drains it. Use one of these two forms in the test. No vanilla or mod script was checked for either form.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: 5 (event delivery)
- **Location**: `byroredux/src/boot/schedule/late/script_cleanup.rs` (`obscript_item_system` registered after `extension_dispatch`, before `event_cleanup_system`); `crates/scripting/src/obscript_objects.rs:563-630`; `crates/scripting/src/obscript_effects/inventory.rs:142-170` (`unequip_item` calls `emit_equipment_changes` inline)
- **Status**: NEW
- **Confidence**: PLAUSIBLE (ordering CONFIRMED; that `ObScriptCommandHost` runs `UnequipItem` synchronously inside the item system was inferred from the command table and the handler, not traced through the host)
- **Mechanism**: native host
- **Game**: Oblivion, FO3, FNV
- **Description**: An item script's OnEquip/OnAdd block that calls `UnequipItem` appends to `EquipmentEventBatch` during `obscript_item_system`, after `extension_equipment_dispatch_system` has run. The cleanup then drains the batch. A subscriber sees `equipped = true` and never the matching `false`. (`obscript_item_system` cloned the batch before running, so it misses the new entry too: that half is /audit-scripting's.) The schedule test pins adapter-before-cleanup but not adapter-after-every-producer.
- **Impact**: A mod's worn-item tracking goes stale for restricted items that refuse equipping.
- **Confirming test**: world with `ObScriptItemScripts` for item X whose OnEquip is `UnequipItem X`, and an equipment-subscribed host; emit equipped=true; run `extension_equipment_dispatch_system`, `obscript_item_system`, `event_cleanup_system` in schedule order; count guest deliveries. Expected 2, predicted 1.
- **Related**: #7481 (open; a different producer/consumer pair in the same stage).
- **Suggested Fix**: Register `obscript_item_system` before the extension equipment adapter and have it re-read the batch until no new entries, or queue its equipment changes for the next frame.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
