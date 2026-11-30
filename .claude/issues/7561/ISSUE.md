# #7561: Jail confiscation loses the improvement quality and condition of confiscated items

**Labels**: bug,low,gameplay,inventory,scripting
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7561

**Severity**: LOW
**Location**: `crates/scripting/src/jail.rs` (`confiscate_stolen_goods`, `deposit_inventory`, `EvidenceChestDeposit`, `EvidenceDeposit`), `byroredux/src/cell_loader/reference_state.rs` (`deposit_into_reference`), `byroredux/src/crime.rs` (`evidence_deposit_system`)

## Description
Both jail paths move the player's goods into a chest by item and count only. Neither passes the rows' `ItemInstance` state (improvement quality, condition).

- `confiscate_stolen_goods` calls `remove_items(world, player, item, taken, None)`, which releases or leaves behind the rows' instances, and then queues an `EvidenceDeposit { chest, item, count }`.
- `deposit_inventory` (`SendPlayerToJail`) deposits `(item, count)` through `EvidenceChestDeposit` first, then calls `remove_items` with no destination.

`deposit_into_reference` adds plain items: `add_items` for a loaded chest, or a parked `StoredStack` with `instance: None`.

## Impact
Goods taken from the player and later recovered from the chest have lost their state: an improved item comes back unimproved, and a weapon or armor below full condition comes back with no condition record, which means full condition.

## Suggested Fix
`remove_items` now returns the state of the copies it takes (#7560), which can feed the deposit. The deposit function, the queued `EvidenceDeposit` and `deposit_into_reference` would need to accept it. `StoredStack` already has an `instance` field. `deposit_inventory` deposits before it removes, so that a chest that cannot be reached leaves the goods with the player (#6573); a fix must keep that. Whether the evidence record in the saved ledger also needs the state, and so a save format change, has not been checked.

_Found while fixing #7560. Confirmed by reading the code; not reproduced by a test or in a running engine._

## Completeness Checks
- [ ] **TESTS**: a regression test confiscates an instanced item and takes it back from the chest, loaded and unloaded
- [ ] **SIBLING**: other count-only item moves are checked
