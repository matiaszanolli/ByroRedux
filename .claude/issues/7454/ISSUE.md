# #7454: Oblivion NPC walk depends on frame timing: the Moth priest can wedge at a ramp foot for 90+ s, so m42-oblivion-packages passes by chance

https://github.com/matiaszanolli/ByroRedux/issues/7454
labels: bug, medium, ai, game:oblivion, physics

In `TempleMothCatacombs02`, the Moth priest's Find walk can wedge at the foot of the first ramp, sometimes for more than 90 seconds. How long it lasts changes from run to run. `docs/smoke-tests/m42-oblivion-packages.sh` requires 500 units of travel in 30 seconds, so it passes or fails by chance:

```
FAIL -- the priest walked only 5 units in 30 s ... it is held at the ramp again
```

AIP-WALK-003 records this ramp as fixed (PRD `ai-packages-completion`, revision 13).

## Observed (2026-11-28, hidden display)

**Smoke test.** It passed its one run on fa81d4e37 (1,113 units). It failed three runs in a row on fa81d4e37 plus the first #7444 fix (5, 37 and 68 units). That fix looked like the cause, so the walk was compared directly.

**Timed walks, normal clock.** Same two builds, run alternately, priest position sampled about every 3 seconds. Seconds until the priest was past the ramp (`x < 1900`):

| Build | Seconds |
|---|---|
| fa81d4e37 | 10, 18, 25, 31, 36, 40, 67, 70, and one not past at 89 |
| with the first #7444 fix | 33, 39, 41, 49, 55, 55, one not past at 88, and one 45-second run not past at 43 |

Wedged positions were about `x` 2036 to 2070, `y` 534 to 560. While wedged, the Find drops one target after another as `cannot reach`.

**Fixed frame length.** A temporary local probe, not committed, forced every frame of the held engine to 1/60 s and logged the position every 60 ticks. `BYROREDUX_FIXED_DT` does not apply to a held engine once its benchmark ends. Two runs of each build gave the same positions in every sample they shared (49 to 51 per comparison). All were past the ramp by the sample at tick 240, 4 seconds in. The walk then stops at the closed door, as the PRD expects (AIP-DOOR).

So the #7444 change does not alter the walk, and the wedge depends on frame timing.

The walking code has not changed between fa81d4e37 and b081d3c02. The timed walks were not repeated on b081d3c02.

## Not established
Which part of the step turns uneven frame lengths into a wedge. The step is `step_toward_detailed` in `byroredux/src/systems/locomotion.rs`, driven from `systems/find_package.rs` with the frame's `dt`.

## Related
MOT-SIM-002 (movement PRD, #7437) puts the NPC movers on the fixed 60 Hz tick. The fixed-length result makes that a candidate cure. It has not been shown to be one: the probe fixed every system's frame length, not only the mover's.

## Acceptance Criteria
- [ ] The cause of the wedge under uneven frame lengths is identified
- [ ] A test walks an NPC up a ramp below the slope limit with uneven step lengths and reaches the top
- [ ] On a normal clock, the priest gets past the ramp in a consistent time across repeated runs
- [ ] `m42-oblivion-packages.sh` passes five runs in a row

