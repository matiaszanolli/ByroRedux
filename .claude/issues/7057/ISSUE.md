# #7057: M66: Door runtime — tracking (PRD door-runtime)

https://github.com/matiaszanolli/ByroRedux/issues/7057

State: open
Labels: enhancement, gameplay, scripting, physics

Tracking issue for **M66 — Door runtime**, the promise in [`docs/prd/door-runtime.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/door-runtime.md) (APPROVED 2026-11-19, rev 5).

A placed door that is not a load door (a `DOOR` reference with no teleport) is scenery today: no prompt, no open state beyond a script flag with no presentation consumer, no motion, no collision change, no key check for an actor, and the `DOOR` flags, sounds and `Open by Default` are unread. The PRD gives every such door one state machine (`closed` / `opening` / `open` / `closing`) and one motion, chosen once at the model boundary from what the model authors: an authored `NiControllerSequence` (nine in ten placements or more in every game, per the Phase 0 census), a behaviour-graph event (reserved: no in-cell door uses one), or an engine swing for a model that authors none (a minority). The player, a script and an actor all change the state through the same `ActivateEvent`; collision follows the motion; locks, sounds, record decode and saves are consumers of the one state.

It is the prerequisite of AIP-DOOR-002…006 in the AI packages PRD (#6634): an actor opening a door in its way, which ends the Oblivion Find gate's route (`m42-oblivion-packages.sh`, `STRICT_FIND=1`).

**Decisions (§10, all decided 2026-11-19; each takes the recommendation):**
- **Q1** a door reverts to its default state on same-session cell re-entry, and a cell restored from a save keeps the saved state (DRT-STATE-003, DRT-SAVE-001).
- **Q2** plain doors get one labelled approximate swing, its constants in one place, until Phase 0 sources the original's values (DRT-MOVE-002).
- **Q3** Fallout 4 in wave 3, Starfield census-only.
- **Q4** the milestone is a new Tier 7 row, M66 (added to ROADMAP at approval).

## Phases (PRD §9)
- [ ] #7058 Phase 0: census, verify items and the design (no engine code)
- [ ] #7059 Phase 1: state, activation, scripts, saves, authored sequences, swing and sound (Oblivion, FO3, FNV)
- [ ] #7060 Phase 2: Skyrim door flags, sounds and live leg
- [ ] #7061 Phase 3: Fallout 4 doors and a Starfield census

Depends on M28.5 (character controller), M44 (audio) and M47.2 (scripts and the activation event).

Verify items the sources do not settle: #7062.
