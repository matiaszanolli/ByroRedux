# #7453: m42-package-procedures: the Hoover Dam Find check fails; its six troopers are placed disabled, so a fresh load has none

State: OPEN · Labels: bug, medium, ai, game:fnv, test-gap

The last check of `docs/smoke-tests/m42-package-procedures.sh`, the live gate for the Find procedure, fails:

```
FAIL -- no Oliver trooper installed FindPackageBehavior (DefaultFindPlayerPackage)
```

The three checks before it pass, and it is the last one, so nothing is skipped. It failed the same way on fa81d4e37 and on b081d3c02 (2026-11-28, hidden display).

## The troopers are not in a freshly loaded cell
From a read of `FalloutNV.esm`, cell `HooverDamIntOliverArea` (`00133172`):

- `DefaultFindPlayerPackage` (`00140D3E`) is carried by one NPC record, `VHDOliverTrooper` (`00140CA3`).
- All six placed references to it (`00140CAE` to `00140CB2`, and `00140CB5`) are flagged initially disabled and have enable parent `00140CAC`, not inverted.
- That parent, `VHDOliverTrooperEnableMarker`, is itself initially disabled.

The engine withholds a reference whose enable parent is disabled (`reference_is_disabled`, `byroredux/src/cell_loader/spawn.rs`; #4813, #6077).

A logged boot of the cell on b081d3c02 matches the data. At 8 s and at 30 s no entity had `FindPackageBehavior`. Three actors selected a package and five had `Dead`, which is the number of enabled living actors (General Oliver and two rangers) and enabled dead legionaries the cell places. The logged run did not list the actors by name.

## Not established
What changed. fcd1cce4a (2026-10-24) added this check and records it passing live: "six Hoover Dam troopers install it and start hunting the player". #4813 and #6077 are both older than that commit. It has not been bisected.

## For whoever picks it up
`VHDOliverTrooper` lists `VHDLegionOliverTrooperRetreatPackage` (`0014C636`) ahead of the Find package. Its one condition is `GetQuestVariable(00137AB9, 12) == 9`, so with the troopers enabled, that variable also decides which package wins.

Until this is fixed, Find has no passing live gate on New Vegas. Parent tracking: #6634, Phase 1 #6656.

## Acceptance Criteria
- [ ] The change since fcd1cce4a is identified, and it is settled whether leaving the six troopers out of a fresh load is correct
- [ ] The Find check runs on actors that are present, by enabling the marker first or by using another vanilla placement
- [ ] It still requires both `FindPackageBehavior` and a started `FindProgress`
- [ ] `m42-package-procedures.sh` passes

