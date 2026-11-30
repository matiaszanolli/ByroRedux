# #7546: SYNC-2026-11-30-01: Fallout 3 / New Vegas weapons and armor with authored condition below full cannot be dropped

**Labels**: medium,gameplay,inventory,bug,game:fnv,game:fo3
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7546

**Severity**: MEDIUM
**Location**: `byroredux/src/inventory/actions.rs` (`drop_item`), `byroredux/src/inventory/mod.rs` (`apply_fallout_condition`)

## Description
`drop_item` refuses every row where `stack.instance.is_some()`. That guard came from #7343, so an improved item would not lose its quality.

Since `648b5935e`, `apply_fallout_condition` also gives an item instance to any FO3/FNV weapon or armor whose authored `COED` condition is below 1.0. It is reached from placed references (`cell_loader/references/attach.rs`) and from NPC loadouts (`npc_spawn/equip.rs`, `materialize_fallout_conditions`).

`apply_fallout_condition` sets one instance on the whole `ItemStack`, so a conditioned row with a count above 1 shares it.

## Impact
Those items can never be dropped. The player is told "An improved item cannot be dropped.", although the item is not improved.

## Suggested Fix
Do not simply exempt condition-only instances: a dropped reference carries only a base form, so condition would be lost on pickup (the #7343 problem). Carry the instance on the created reference, then relax the refusal. If the refusal stays for now, make the message accurate.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **TESTS**: a regression test pins this specific fix
- [ ] **SIBLING**: the same pattern checked in related code
