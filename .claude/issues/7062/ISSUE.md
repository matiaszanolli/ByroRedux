# #7062: M66 Phase 0 verify: door behaviours no source settles (swing, closing, mid-swing, loop sound, default state, actor locks, Automatic Door)

https://github.com/matiaszanolli/ByroRedux/issues/7062

State: open
Labels: documentation, enhancement, gameplay

Part of #7057 (Phase 0, #7058). Door Runtime PRD **Phase 0: verify** items that the sources read in Phase 0 do not settle (design: `docs/engine/door-runtime.md` §2). Each is settled from a CS / GECK / CK / UESP page or by observing the original game, then folded into the PRD with its source.

## Acceptance Criteria
- [ ] DRT-MOVE-002: the hinge axis, angle, duration and direction relative to the activator of a hinged door that authors no animation (Oblivion `ICDoorInt01`, `CastleDoor02`, `FarmHouseDoor01`); and whether the original opens such a door at all (CS *SetOpenState* says that calling it on doors "possibly ones without animations, causes the game to lock up").
- [ ] DRT-MOVE-005, PRD §6 row 5: what a door does when it closes onto a body.
- [ ] DRT-ACT-001, PRD §6 row 4: what an activation does while a door is moving (ignored, queued or reversed).
- [ ] DRT-SND-001: when the loop sound (`BNAM`) plays.
- [ ] DRT-STATE-003: whether the return to the default state reaches exteriors, and how the original treats it for a cell restored from a save.
- [ ] DRT-ACT-003: whether an actor passes a locked in-cell door by ownership, faction or key. In `TempleMothCatacombs02` the first door on the Find priest's route (reference `00094D23`, key `0009DAC6`) is locked and he does not carry the key, so this decides whether the AI packages PRD's Oblivion Find gate can pass through it.
- [ ] DRT-NG-005: what the `Automatic Door` flag does to an in-cell door that leads nowhere.
