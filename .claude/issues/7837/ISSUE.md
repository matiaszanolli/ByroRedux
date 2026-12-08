# #7837 — GP-D2-2026-12-07-01: Non-playable armor is listed and can be looted in the Fallout 3 and New Vegas container menus, then cannot be put back

Labels: medium, gameplay, inventory, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_GAMEPLAY_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 2 (interaction, locks, containers and loot persistence)
- **Location**: `byroredux/src/inventory/actions.rs:13` (`snapshot_for`); `byroredux/src/inventory/loot.rs:252` (`transfer_loot`); `byroredux/src/menuxml_container.rs:449` and `:496`
- **Trigger**: Fallout 3 or New Vegas, any cell. Open the corpse of an actor whose base lists a Non-Playable `ARMO` (for example a Fallout 3 actor carrying the NPC Pip-Boy and its glove), then take the row or press Take All.
- **Description**: The parser sets `CommonItemFields::non_playable` from the Fallout `BMDT` flag. The engine uses it to refuse a deposit (`fallout_item_transfer_restriction`) and to keep the item out of barter. Nothing uses it on the way in. `snapshot_for` lists every non-zero row, so the container pane and the player's own pane show the item. `transfer_loot` moves it for both `LootSelection::Amount` and `LootSelection::All`.
- **Evidence**:
  - `snapshot_for` skips only `stack.count == 0`; it has no flag test.
  - `menuxml_container.rs:471` calls the restriction for the player-side deposit only. `transfer_loot` never calls it.
  - NPC spawn pushes every expanded inventory entry into `Inventory` (`byroredux/src/npc_spawn/equip.rs`, the loop over `resolved.inventory.inventory`).
  - Probe through `parse_esm` on the installed masters, counting direct inventory entries only (leveled lists not expanded, so a lower bound):

    | Master | Non-playable items | `NPC_` bases listing one | `CONT` bases listing one |
    |--------|--------------------|--------------------------|--------------------------|
    | `FalloutNV.esm` | 55 | 214 | 3 |
    | `Fallout3.esm` | 19 | 97 | 1 |

    The most common are `PipBoyNPC` and `PipBoyGlove` (69 actor bases each in Fallout 3) and `DamWarFaceMask` (149 actor bases in New Vegas).
- **Impact**: Looting these actors puts engine-only apparel into the player's inventory, where it can be seen, cannot be stored ("This item cannot be transferred.") and cannot be sold. Dropping it is the only way out.
- **Related**: `byroredux/src/scaleform_fo4_container.rs:65` already hides non-playable rows, but that filter cannot fire today: `crates/plugin/src/esm/records/items.rs:866` sets the flag only for `GameKind::Fallout3NV`. `docs/engine/ui.md` records the deposit protection and says nothing about the take side.
- **Suggested Fix**: Apply one non-playable predicate at the two shared seams: leave such rows out of the presentation snapshot, and leave them on the source in `transfer_loot`. `LootSelection::All` currently takes the whole row vector, so keeping some rows must preserve their positions, because the source's `EquipmentSlots` indexes into them.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
