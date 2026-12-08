# Gameplay Audit — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: `docs/audits/AUDIT_GAMEPLAY_2026-11-23.md` (04bf89c44) · **Audited**: 1 (inventory and equipment), 2 (interaction, containers, loot), 4 (combat and death), 5 (player feedback and flow), 6 (state coverage, order, determinism) · **Unchanged since baseline (skimmed)**: 3 (consumables and timed effects)

## Executive Summary

| Severity | Count |
|----------|-------|
| CRITICAL | 0 |
| HIGH | 0 |
| MEDIUM | 1 |
| LOW | 1 |

- All nine findings of the baseline report are closed (#7337 to #7345), as is the follow-on #7346.
- The new crafting, modification, barter, Skyrim hand-equipment and VATS playback code was read at the transaction level. No index-stability, damage-path or death-reconciliation defect was found.
- **Games and cells exercised**: no engine run and no smoke gate (suite rules). Evidence is code reading, targeted unit tests (773 passed, 0 failed, 42 ignored; then 245 passed, 0 failed, 7 ignored) and one parser probe over the installed `FalloutNV.esm` and `Fallout3.esm`.
- NPC decision logic and save-format discipline were left to the `ai` and `save` audits.

## Invariant Matrix

| Invariant | State | Basis |
|-----------|-------|-------|
| Single damage path | verified | VATS queued attacks go through `HitEvent` into `combat_damage_system` |
| Death reconciled once | verified | Production `Dead` inserts are only in `combat.rs`; kill experience stays guarded by the health share |
| Inventory index stability | verified | Crafting, modification, barter and script removal paths read; the combat and inventory test filters pass |
| Fail-closed consumables | verified | `consume_item` is still atomic after the `spend_one_from_row` refactor |
| Stage order | verified | `boot::schedule` and scheduler-access tests pass |
| State saved or re-derived | verified | Registry-completeness test passes; the live-load request drain matches the skill's list |

## Findings

### GP-D2-2026-12-07-01: Non-playable armor is listed and can be looted in the Fallout 3 and New Vegas container menus, then cannot be put back

- **Severity**: MEDIUM
- **Dimension**: 2 (interaction, locks, containers and loot persistence)
- **Location**: `byroredux/src/inventory/actions.rs:13` (`snapshot_for`); `byroredux/src/inventory/loot.rs:252` (`transfer_loot`); `byroredux/src/menuxml_container.rs:449` and `:496`
- **Status**: NEW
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

### GP-D1-2026-12-07-01: Crafting module docs still say Fallout 4 recipes and armor weight edits are not modelled

- **Severity**: LOW
- **Dimension**: 1 (inventory and equipment model)
- **Location**: `byroredux/src/crafting.rs:39-40`; `byroredux/src/crafting/modify.rs:15-17`
- **Status**: NEW
- **Trigger**: none (documentation).
- **Description**: `crafting.rs` says Fallout 4's component-based `COBJ` (`FVPA`) "reads as no ingredients and so offers nothing". `parse_cobj` now decodes `FVPA` (`crates/plugin/src/esm/records/misc/equipment.rs:468`) and the recipe catalog turns those rows into ingredients. `modify.rs` lists an armor's weight among the properties not modelled, while `armor_weight` in the same file models it (6b689accf, #7658) and `inventory/catalog.rs` consumes it.
- **Evidence**: the two doc comments against `crafting.rs:369-389` and `modify.rs:70-81`.
- **Impact**: A reader would treat shipped behaviour as a declared gap, and an audit could skip it on that basis.
- **Related**: #7658. The module's first line also names only Skyrim `COBJ`.
- **Suggested Fix**: Rewrite both "Not modelled" sentences to match what shipped.

## Dimension 3 (unchanged)

The consumable, restoration and timed-effect paths have no commits since the baseline. The one adjacent change, the shared `spend_one_from_row` helper used by `consume_item`, was read and keeps the all-or-nothing behaviour. The matching test filters pass.

## Considered and dropped

- A VATS attack skipped on a downed target advances the take index and restarts the camera one frame later: not visible.
- VATS spends no ammunition: documented in `docs/engine/vats.md`.
- `ActiveBarter` is not in the live-load drain: open menus capture the quickload key, so only a console load reaches it.

## Known-Open Register (cited, not re-filed)

- #6350 and #6644 to #6650: VATS phases (limbs, playback and camera, menu, perk hooks, Fallout 4).
- #6657, #6659: perk condition subjects, hooks and the Fallout 4 dialect.
- #7057, #7059 to #7062: door runtime.
- #7654, #7656, #7659, #7661, #7662, #7664, #7670, #7760 to #7766, #7788, #7791: crafting phases and retail traces.
- #7801: the `p2-melee-core` gate cannot check the player's swings once NPCs hit back.
- Save-load revival of a ragdolled player never calls `stand_up` (skill gap ledger, no issue).

## Publishing

`/audit-publish docs/audits/AUDIT_GAMEPLAY_2026-12-07.md`

Labels: `gameplay` plus `inventory`; `game:fnv` and `game:fo3` for GP-D2-2026-12-07-01.
