# #7732: Equipment changes made by ObScript item scripts are drained before the appearance and Papyrus consumers see them

State: OPEN
Labels: bug, medium, gameplay, scripting

Found by reading the code at `33521fddf` during the 2026-12-05 audit-skill sync. Not reproduced in a running engine.

**Problem.** An item script's `RemoveMe` or `player.UnequipItem` appends to `EquipmentEventBatch` while `obscript_item_system` runs. #7653 ordered the extension adapter after that system. Two other consumers were not:

- `equipment_appearance_system` is only ordered before `event_cleanup_system` (`byroredux/src/boot/schedule/late/script_cleanup.rs`) and is registered earlier, in `late/equipment_appearance.rs`.
- `papyrus_provider_system` is registered earlier, in `late/script_hosts.rs`.

So the cleanup drains those entries before either one sees them. `obscript_item_system` also clones the batch before running its blocks (`crates/scripting/src/obscript_objects.rs`), so it misses entries its own scripts add.

The #7653 fix commit (3690bdb73) notes this and says it needs its own look. What the player would see has not been checked.


