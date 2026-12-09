# #7435: Natural character movement — tracking (PRD character-movement)

State: OPEN

Tracking issue for **Natural character movement**, the promise in [`docs/prd/character-movement.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md) (ACTIVE, revision 7). Prefix `MOT-`.

Walking, transitions, feet on stairs and slopes, short climbs and partial physical reactions, built from each game's own clips on top of the Rapier kinematic controller. Motion is promised per need and per game: where the data for a need is missing, the engine adapts what ships or reports that it does not serve the need. It never invents or borrows a clip, and never buys looks with control response or determinism.

Wave 1 is Oblivion, Fallout 3 and New Vegas. Wave 2 is Skyrim and Fallout 4. Fallout 76 and Starfield are out until the engine can read their clips.

An independent review of revision 3 returned 29 findings, folded into revision 4. The owner accepted the decisions it raised (Q11 to Q16, with Q4 and Q10 revisited). Revision 5 adds a turn rate limit and a horse body check (Q17), and revision 6 bounds what a horse can physically do (Q18), both at the owner's direction. Revision 7 corrects one census figure after #7444 and changes no requirement. The wording of revisions 4 to 6 is still marked `revise` in the PRD's log.

**Decisions (PRD [§10](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#10-decisions-required)):**
- Q1: movement runs on the fixed 60 Hz tick, with interpolated rendering.
- Q2: determinism is promised on the same machine and binary, not across platforms.
- Q3: the capsule owns displacement outside marked spans.
- Q4: the engine may choose a transition duration, labelled as its own; an authored one wins. Confirmed after the `Blend` keys were found.
- Q5: short traversal only; no ladders or long climbing routes.
- Q6: traversal is off by default until Phase 6 publishes a check of quest routes against reachable ledges.
- Q7: no Fallout 76 or Starfield clip reader here.
- Q8: no motion matching. The phase-data limits (`MOT-MM`) still apply.
- Q9: partial physical reactions only.
- Q10 (amended): Phase 0 fixes the limits offline data supports; each other limit is fixed once its instrument has a baseline and before tuning.
- Q11: first-person traversal shows camera or hand motion from the game's clips.
- Q12: player speeds stay until Phase 0 has measured every gait, and foot sliding is limited.
- Q13: blocking colliders follow the sampled pose; separate hit colliders follow the final pose.
- Q14: if Skyrim's motion data cannot be read, actors keep walking at a speed labelled as an engine choice.
- Q15: the transition goal covers Fallout 4's behaviour graph.
- Q16: smooth stairs, horse body tilt, partial reactions and the slip bound are required.
- Q17: bodies turn no faster than a limit that never delays camera or movement; the horse's drawn body stays out of stairs and ramps.
- Q18: horses do nothing physically impossible: lean is capped, and movement keeps them off ground steeper than they can walk, ridden or not.

| Phase | Issue |
|---|---|
| Phase 0: census, verification and baseline | #7436 |
| Phase 1: fixed-tick movement and derived motion data | #7437 |
| Phase 2: gaits and transitions | #7438 |
| Phase 3: warping and response | #7439 |
| Phase 4: feet on stairs and slopes (bipeds) | #7440 |
| Phase 5: creatures | #7441 |
| Phase 6: short traversal | #7442 |
| Phase 7: partial physical reactions | #7443 |

A phase closes when its exit is measured on every in-scope game of the waves it names. In place of a measurement, a need may be reported Unserved only for a reason other than `not built` (§3.1): `not built` never closes a phase for a need that one of the phase's MUST requirements serves. A SHOULD left unbuilt is recorded with its reason in the phase issue. Every phase from 1 on also passes S7.

**Neighbouring work, owned elsewhere:** #6663 (Starfield walk source, FO4 NAVM routing; AI Packages Completion) and #6674 (modded behaviour graphs; Legacy Mod Compatibility).

The parent closes when every phase issue is closed and PRD §9's last phase exit holds.

## Acceptance Criteria
- [ ] MOT-G-001: *Planted feet stay put.* Planted-foot slip (§8) is inside its bound on every in-scope game and gait.
- [ ] MOT-G-002: *No pops.* Switch discontinuity (§8) stays inside its bound on every switch between locomotion clips, whether locomotion selection or an actor's behaviour graph makes it (§10 Q15).
- [ ] MOT-G-003: *Feet meet the ground.* Foot height error and swing-foot penetration (§8) stay inside their bounds on the stair and slope fixtures.
- [ ] MOT-G-004: *Every game gets what its data allows, and says so.* Every locomotion need of every in-scope skeleton family has a reported disposition.
- [ ] MOT-G-005: *Control stays responsive.* Input response (§8) is no worse than its bound against the baseline recorded before the tick change.
- [ ] MOT-G-006: *A ledge is climbed.* The ledge scenarios (§7.2) are completed by a continuous traversal move.
- [ ] MOT-G-007: *Same ticks, same result.* The determinism scenario (§7.2) passes with every feedback layer enabled.

