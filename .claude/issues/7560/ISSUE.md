# #7560: Script drops (DropObject, DropMe) lose a dropped item's improvement quality and condition

**Labels**: bug,low,gameplay,inventory,scripting,game:skyrim,game:fnv,game:fo3
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7560

**Severity**: LOW
**Location**: `crates/scripting/src/fragment/vm/natives/reference.rs` (`dropobject`), `crates/scripting/src/obscript_quests.rs` (`item_command`, `DropMe`), `crates/scripting/src/fragment/effects/inventory.rs` (`remove_items`)

## Description
Since #7546 a player drop keeps the row's `ItemInstance` (improvement quality, condition): `drop_item` copies it onto the `CreatedReference` with `carry_instance`, and pickup takes it back with `take_instance`. The two script drop paths do not.

Both call `remove_items(world, holder, item, count, None)` and then create a new reference by base form only (Papyrus `DropObject` through `place_at_me`, ObScript `DropMe` through `create_scripted`). Neither calls `carry_instance`, so the new record has `instance: None`.

In `remove_items` with no destination:
- if the whole row goes, its instance is released to the `ItemInstancePool`;
- if only part of a row goes, the instance stays on the remaining copies and the dropped ones carry nothing.

`remove_items` takes plain rows before instanced ones, so state is lost only when a drop reaches an instanced row.

## Impact
An item dropped by a script and picked up again has lost its state: an improved item comes back unimproved, and a Fallout 3 / New Vegas weapon or armor below full condition comes back with no condition record, which means full condition. How many installed scripts drop such an item has not been measured.

## Suggested Fix
Have the removal report the instance state of each copy it takes, and give it to the matching dropped reference with `carry_instance`. `DropObject` with a count above 1 creates one reference per copy, possibly from rows with different state, so a single value for the whole call is not enough. Reuse the carry/take pair added for #7546 and keep the lock scoping `remove_items` documents.

## Related
`remove_items` **with** a destination has a similar gap: when it takes only part of a row, it moves `ItemStack::new(item, take)`, which has no instance. A condition-carrying row with a count above 1 shares one instance, so the moved copies lose it. A fix to the removal should cover this case too.

_Found while fixing #7546. Confirmed by reading the code at `7e8b34ea8`; not reproduced by a test or in a running engine._

## Completeness Checks
- [ ] **TESTS**: a regression test drops an instanced item through both `DropObject` and `DropMe` and picks it up again
- [ ] **SIBLING**: other callers of `remove_items` that create a reference or move part of a row are checked
