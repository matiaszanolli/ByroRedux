# #7464: A walk that moves a little each step is never counted as stuck: the Oblivion Moth priest can stay near (360, 677, 653), neither taking the pathgrid nor giving up

https://github.com/matiaszanolli/ByroRedux/issues/7464
labels: bug, medium, ai, game:oblivion, physics

In `TempleMothCatacombs02`, the Moth priest's Find walk can stop near (360, 677, 653), part way along the route, and stay there. It neither switches to the pathgrid nor gives up on its target. This is separate from the first-ramp wedge fixed in #7454.

## Observed (2026-11-28, hidden display)

**Normal clock, walking code of 90744bb4d** (90-second walks, position and Find target sampled about every 3 seconds):

| Walks | Past the first ramp | Held at the spot to the end | Reached the end of the route |
|---|---|---|---|
| 5 normal | 5 of 5 | 3 of 5 (runs 1 to 3, from about 21 s) | 2 of 5, at 44 and 70 s |
| 3 with the pathgrid forced on from the first step (temporary local switch in `GridWalk::stepped`) | 3 of 3 | 0 of 3 | 3 of 3, at 37 to 40 s |

Of the two that got through, one left after about 30 s at the spot and one barely paused. While held, the sampled position stays within about 2 units and the Find target never changes.

These walks ran in the shared checkout, with other uncommitted work compiled in.

**Older walking code, every frame forced to 1/60 s** (temporary local probe): four walks, on fa81d4e37 and on that commit plus the first #7444 fix, all stopped here. They bobbed between about `y` 676.4 and 678.9 with the same target until the logs ended. So #7454 did not create the hold.

**Why it shows up more since #7454.** In earlier timed walks on a normal clock, most that reached the spot went straight through. Those had usually been stuck at the first ramp first.

## Likely cause
- A straight walk takes the pathgrid only after `GridWalk::AFTER_BLOCKED_SECS` (1.5 s) of unbroken blocking (`byroredux/src/components/navmesh.rs`).
- The Find gives up on a target only after `LOCOMOTION_STUCK_REPICK_SECS` (2.5 s) of unbroken blocking (`advance_stuck_repick`, used by `systems/find_package.rs`).
- A step counts as blocked only when that one step delivers less than `LOCOMOTION_BLOCKED_FRACTION` (0.25) of what it asked (`systems/locomotion.rs`).

A walker that keeps moving a little, back and forth or up and down, clears both timers while getting nowhere. The unchanged target shows the give-up never fired, and forcing the pathgrid gets past the spot. Being stuck at the first ramp would have turned the pathgrid on earlier, which fits the older walks.

## Not established
- Whether the pathgrid switch fired in the held walks. It was not logged there.
- What the geometry is at the spot, and what each step does there on the committed code.

## Notes
- `m42-oblivion-packages.sh` does not catch this: it asks for 500 units in 30 s, which the priest covers before the spot. Its "route ends at a closed door" note has not been checked.
- Any change to how a walk counts as stuck affects every NPC mover in every game, not only Find.

## Related
#7454, AIP-WALK-003.

## Acceptance Criteria
- [ ] What holds the walker at the spot is identified from its geometry and step results
- [ ] A walker that makes no net progress for a stretch of time counts as stuck even if single steps move it, so the pathgrid switch and the give-up can fire
- [ ] A test with synthetic geometry covers that case, and a slow walk that is still progressing is not counted as stuck
- [ ] On a normal clock the priest gets past the spot in five of five walks

