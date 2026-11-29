# #7465: A scripted Enable() does not bring in a disabled actor until the cell reloads: the live enable edge covers objects only

https://github.com/matiaszanolli/ByroRedux/issues/7465
labels: bug, medium, gameplay, scripting

A scripted `Enable()` on an actor that was disabled when its cell loaded is recorded, but the actor does not appear. The live enable edge added after #5065 covers objects only. #5065 listed actors among the affected cases (Skyrim `HelgenKeep01` actors, the MS10 pirates).

## Observed (2026-11-28, hidden display, FNV)
Cell `hooverdamintoliverarea`. Six `VHDOliverTrooper` references (`00140CAE` to `00140CB2`, and `00140CB5`) are initially disabled under the enable parent `VHDOliverTrooperEnableMarker` (`00140CAC`), itself initially disabled.

| Console query | Before | 20 s after `obscript.cmd 0x00140CAC 1021` (Enable) |
|---|---|---|
| `GetDisabled` (`0x1023`) on the marker | 1 | 0 |
| `GetDisabled` on trooper `00140CAE` | 1 | 0 |
| entities with `FindPackageBehavior` | 0 | 0 |

So the enable state reaches the trooper through its parent, but no actor is built. `FindPackageBehavior` stands in for that here: before bf0c70bfb, when these troopers did spawn, the Find smoke check saw them install it. `VHDOliverTrooper` lists `VHDLegionOliverTrooperRetreatPackage` (`0014C636`) first, conditioned on `GetQuestVariable(00137AB9, 12) == 9`, so a check of the fix should look for the actors themselves rather than rely on this one package.

## Cause (from the code)
- `advance_actor_synth` (`byroredux/src/cell_loader/references/mod.rs`) gives a disabled actor only an identity stub (`spawn_logical_quest_reference` plus its script) and runs no NPC job (#4327).
- `cell_loader/enabled.rs` realizes only roots marked `PlacementContentWithheld`. The loader sets that mark in `cell_loader/spawn.rs`, on the placement path for objects. The actor stub never gets it.

By the code, the actor appears at the next load of the cell. That was not tested live.

## Impact
Any quest that brings an actor in with `Enable()` while the player is in the cell shows nothing. An alias bound to the stub drives scenes and packages with an actor that has no body (as #5065 described).

## Not in scope
The live `Disable()` edge, which ROADMAP tracks separately.

## Related
#5065, #4327, #4813, #7453 (where this was found).

## Acceptance Criteria
- [ ] An `Enable()` on a disabled actor in a loaded cell, set on the reference itself or through its enable parent, builds the actor without a reload
- [ ] It is built into the same entity, so scripts, script variables and aliases that hold the stub still point to it
- [ ] Its scripts get the load event once, as a realized object's do
- [ ] A regression test covers the actor case
- [ ] A live check on the Hoover Dam marker shows the troopers appear
- [ ] ROADMAP's "enable edge is live for objects only" note is updated

