# #7801: p2-melee-core cannot check the player's swings once NPCs hit back: combat.status records no aggressor

Labels: medium, bug, test-gap, combat, gameplay, game:fo4

`docs/smoke-tests/p2-melee-core.sh` assumes the player is the only attacker. On Fallout 4 the fixture's ghoul pack fights back, so the gate cannot check the player's own swings.

## Cause

`CombatState` (`byroredux/src/combat.rs`) is session-wide: `hits_landed` and `last` cover every combatant, and `CombatTraceEntry` records the target but not the aggressor. `combat.status` therefore cannot say which hit was the player's. The doc comment on `CombatState` still says the player is the only melee producer.

The gate reads `last_target` / `health_before` / `health_after` after each swing and expects exact `attacks=N hits=N` totals.

## Evidence (FO4, `MedTekResearch01`, target REFR `000860BE`, 2026-12-07)

- As the gate stands: the pack kills the player. `attacks=1 hits=12 kills=1`, `last_target` is the player (`health_before=5.0 health_after=-3.0`). The gate fails waiting for `grounded=true`.
- With the player's Health raised by `setav` so they survive: `attacks=2 hits=20`, `last_target` is again the player (`health_before=99949.0`), and the gate fails with `swing 1 began from the wrong Health value`.

The first result is the same with and without the pending #6632 faction-parsing change. Other games' fixtures were not run, so whether they are affected is unknown.

## Suggested fix

Record the aggressor on `CombatTraceEntry`, and have `combat.status` report the player's own counters and last swing separately from the session-wide ones. The gate then asserts on the player's lines and can run against a live pack. The alternative, a debug command that holds NPC combat for the gate, would test less.

The fixture also needs to keep the player alive (raise Health before swinging).

## Related, found on the same gate

The fixture target `00084CEC` never spawns (its enable parent starts disabled) and the gate still expects Block on `C` rather than `X` (`9feaee8c5`). Both are being fixed separately and are not part of this issue.

## Completeness Checks
- [ ] **SIBLING**: other gates that read `combat.status` checked for the same assumption (`fo4-ragdoll.sh` does)
- [ ] **TESTS**: a test pins that an NPC hit does not overwrite the player's last swing
