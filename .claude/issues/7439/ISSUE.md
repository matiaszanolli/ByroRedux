# #7439: Natural movement Phase 3: stride and orientation warping, distance matching

State: OPEN

Part of #7435. PRD revision 7: [§9 Phase 3](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#9-delivery-sequence), [§5.6](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#56-warping-and-distance-matching-mot-wrp).

Adapt the shipped clips to what the capsule is really doing.

Waves 1 and 2. Depends on Q12, V14; Skyrim warping depends on V4.

Requirement text below is copied from the PRD, which wins if they ever differ.

## Acceptance Criteria
- [ ] MOT-WRP-001: At every capsule speed the scripted routes produce, an actor's stride, playback rate or both MUST adapt so that planted-foot slip stays inside its bound, leaving out the ticks counted under MOT-WRP-004, whose share of planted ticks MUST stay within the sliding allowance (§8.1, §10 Q12).
- [ ] MOT-WRP-002: A heading with no Authored gait clip MUST be served as Adapted by turning the legs toward the heading while the torso keeps its facing.
- [ ] MOT-WRP-003: Where a start or stop clip and its distance curve exist, the clip's time SHOULD be chosen by distance matching.
- [ ] MOT-WRP-004 (warping layer): Every pose correction in layers 4 to 6 MUST have a limit; past it the engine MUST leave the foot to slide or miss and not distort the pose further, and MUST count the event.
- [ ] MOT-WRP-005: A game with no start or stop clips MUST still start and stop inside the switch discontinuity bound, using the transition layer and the springs.
- [ ] MOT-GAIT-009: Capsule acceleration and braking SHOULD follow springs fitted per gait from that game's start and stop clips; where a game has none, the spring values MUST be labelled as an engine choice.
- [ ] MOT-GAIT-016: The body's horizontal offset from its capsule MUST be damped, speed-capped and never larger than the body offset limit (§10 Q3, §8.1).

**Exit:** S2 and S3 pass in full: across the speed sweep, slip and the limited-tick share are inside their bounds; torso yaw error and leg twist on the diagonal route, stop-point error where distance matching runs, discontinuity at starts and stops, pose distortion and body offset are inside theirs; and S7 matches.

