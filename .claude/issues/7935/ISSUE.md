# #7935: Placed leveled creatures ignore entry count, creature template, level offset and marker script

Follow-up to #7811 (97de2b987), which spawns actors from placed leveled-creature references but leaves four authored behaviours unapplied.

- **Severity**: MEDIUM
- **Location**: `crates/plugin/src/equip.rs` (`pick_leveled_actor`), `byroredux/src/cell_loader/leveled_actor.rs`, `crates/plugin/src/esm/records/container.rs` (`parse_leveled_list`)

## Gaps
Placement counts are from `Oblivion.esm`, measured during the #7811 fix.

| Authored data | Reach | What happens now |
|---|---|---|
| Entry count above 1 | 1,201 placements can reach such an entry | One actor spawns |
| Creature template (`TNAM`) | 436 placements | The actor keeps its own script and packages |
| Reference level offset (`XLCM`, mostly negative) | 240 placements | Not parsed; the pick uses the player's level alone |
| List marker script (`SCRI`) | 23 lists | Not attached |

## Impact
Fewer enemies than authored, some at the wrong tier, and template or marker behaviour is missing.

## Suggested fix
The four are independent and can land separately. Count above 1 needs more than one actor per reference, so it also affects what `LeveledActorPicks` (saved, keyed by reference and list) stores, and therefore the save format.

Take each rule from documented sources before applying it. For #7811, the CS wiki and UESP worded the level-window rule differently (see its closing comment).

## Completeness Checks
- [ ] **SIBLING**: Checked for `LVLN` references as well as `LVLC`
- [ ] **TESTS**: A regression test pins each behaviour; extend `oblivion_placed_leveled_references_pick_actors` where real data is needed
