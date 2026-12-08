# #7842 — OBL-D2-2026-12-07-04: The quest-item flag is read only for FO3/FNV, and no drop path checks it on any game

Labels: medium, esm-plugin, inventory, legacy-compat, game:oblivion, bug

**Source**: `docs/audits/AUDIT_OBLIVION_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 2 into gameplay (`/audit-gameplay`)
- **Location**: `crates/plugin/src/esm/records/dispatch_items.rs:58`, `byroredux/src/inventory/actions.rs:290-315` (`drop_item`)
- **Description**: `quest_item` is set only when `game == Fallout3NV`, so it is false on every Oblivion item. `drop_item` checks only that the row is unequipped and the base can be picked up. The only consumers of the flag are the container deposit and barter filters.
- **Evidence**: `Oblivion.esm` sets record flag `0x400` (xEdit *Quest Item*) on 282 item records: 75 `MISC`, 57 `KEYM`, 48 `BOOK`, 34 `CLOT`, 33 `WEAP`, 23 `ARMO` and 12 others. UESP *Oblivion:Quest Items*: "A Quest Item cannot be dropped or sold".
- **Impact**: Quest keys, books and artifacts can be dropped or left in any container, which can strand a quest. FO3/FNV quest items are blocked from deposit but can still be dropped from the inventory menu.
- **Related**: `SetQuestObject` declines for lack of a reader (`docs/engine/scripting.md`).
- **Suggested Fix**: Read the flag on Oblivion (including the `CLOT` and `SLGM` arms, which bypass this dispatch) and make `drop_item` refuse quest items through the same restriction function the deposit uses.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
