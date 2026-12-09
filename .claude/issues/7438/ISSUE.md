# #7438: Natural movement Phase 2: gaits and transitions

State: OPEN

Part of #7435. PRD revision 7: [§9 Phase 2](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#9-delivery-sequence), [§5.4](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#54-gaits-and-displacement-mot-gait), [§5.5](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#55-transitions-mot-trn).

Today NPCs and the third-person player body swap in one forward walk (Fallout 4 NPCs are driven by their behaviour graph), and the KF paths switch clips with a hard cut. MOT-SUP-005 and -006 correct two walk-clip choices: Oblivion plays `handtohandforward.kf` although `_male\walkforward.kf` is archived, and Skyrim plays `1hm_walkforward.hkx`, which carries no foot events, although `male\mt_walkforward.hkx` is archived with them.

Waves 1 and 2. Depends on Q3, Q4, Q13, Q15, Q17, V9, V10, V17, V21, V22; Skyrim gaits depend on V4.

Requirement text below is copied from the PRD, which wins if they ever differ.

## Acceptance Criteria
- [ ] MOT-GAIT-001: A moving actor MUST play the gait clip of its movement heading relative to its body, among the headings its set holds as Authored.
- [ ] MOT-GAIT-002: An actor's speed band MUST be chosen by comparing capsule speed with the authored speeds of its set's gait clips, by the band rule and hysteresis of §8.1.
- [ ] MOT-GAIT-003: The player's third-person body MUST resolve gaits through the same locomotion set and selection as an NPC of that skeleton.
- [ ] MOT-GAIT-004: An airborne actor MUST play its set's jump, fall and land clips where they are Authored.
- [ ] MOT-GAIT-005: A standing actor that changes heading SHOULD play its set's turn clip.
- [ ] MOT-GAIT-006: Authored start, stop and reversal clips SHOULD be played when the matching change of motion happens.
- [ ] MOT-GAIT-007: Which spans of a clip drive the capsule MUST be data in the clip's record or its authored graph (MOT-DATA-001), not a rule inside a state machine. Outside those spans the capsule's motion is the authority (§10 Q3).
- [ ] MOT-GAIT-008: Positional response and rotational response MUST be separate settings, each one entry in the settings registry.
- [ ] MOT-GAIT-010: Easing MUST NOT change where an actor ends up: a package destination is reached within today's arrival tolerance, and a seat or furniture entry starts from the same authored pose as today.
- [ ] MOT-GAIT-011: Clip and graph decoders (`crates/nif`, `crates/hkx`) MUST keep returning the authored values; easing MUST live in the runtime.
- [ ] MOT-GAIT-012: Locomotion selection MUST NOT replace playback that another owner holds: scripted idles, cinematics, combat takes, furniture, death.
- [ ] MOT-GAIT-013: On an actor whose behaviour graph chooses its clips, this PRD's selection MUST act through the graph's variables and events, and MUST NOT override the graph's chosen clip. On such an actor MOT-GAIT-001 and -002 are met by the variables fed to the graph, and `anim.locomotion` names the clips the graph chose.
- [ ] MOT-GAIT-014: A sneaking actor SHOULD resolve each need through its set's sneak clips where they are Authored. Which clips the player's stance uses is SNK-STN-008's.
- [ ] MOT-GAIT-015: A graph actor's AI walking speed MUST come from the extracted motion of its walk gait clip, in place of the default it moves at today (§3.7 row 4).
- [ ] MOT-GAIT-017: The facing of the third-person player body and of an NPC MUST change on the locomotion tick, no faster than the turn rate limit (§8.1, §10 Q17). Exempt are a facing that a script, a teleport, a load, a seat or furniture entry, or another owner of playback sets (MOT-GAIT-012), and the turn an authored span drives (MOT-GAIT-007). A conversation partner turning to the speaker is not exempt (§3.7 row 18).
- [ ] MOT-GAIT-018: The turn rate limit MUST NOT delay the camera's look or the capsule's movement direction.
- [ ] MOT-TRN-001: A switch between locomotion clips, whether locomotion selection or an actor's behaviour graph makes it, MUST carry each bone's pose and velocity from the outgoing motion, within the switch discontinuity bound.
- [ ] MOT-TRN-002: A skeleton in transition SHOULD sample no more clips per tick than the same skeleton out of transition.
- [ ] MOT-TRN-003: The transition layer MUST work on any pose source: KF clip, HKX clip or behaviour-graph output.
- [ ] MOT-TRN-004: An authored transition duration or an authored "no blend" MUST be used where the game supplies one; any other duration MUST be labelled an engine choice (§10 Q4). Today the HKX transition effect's duration is decoded (`crates/hkx/src/behavior.rs`), and the `Blend` keys of Fallout 3 and New Vegas are unread (§3.5). **Phase 0: verify** what those keys mean and what a KF clip without one uses (V10).
- [ ] MOT-TRN-005: A switch between two cyclic gaits SHOULD enter the new clip at the matching step phase. Today only a behaviour graph's synced blend group shares a phase (§3.7 row 4).
- [ ] MOT-SUP-005: An unarmed Oblivion biped's forward walk MUST resolve to `_male\walkforward.kf` when it is archived (§3.7 row 2).
- [ ] MOT-SUP-006: An unarmed Skyrim biped's gaits MUST resolve to the unarmed `mt_` clips when they are archived (§3.7 row 3). A clip whose displacement source is unread stays subject to MOT-DATA-004.
- [ ] MOT-SIM-007: Before any layer after sampling ships, each actor MUST have blocking colliders posed from the layer-2 sample and separate hit colliders posed from the final pose, both on the locomotion tick (§10 Q13). Today the player's sweep is blocked by actor bone colliders (§3.7 row 17).
- [ ] MOT-DATA-006: An actor that fires footsteps today (§3.7 row 10) SHOULD fire them at plant-window touchdowns in place of accumulated distance when its gait clip has plant windows. This promises no NPC footsteps.
- [ ] MOT-DX-003: Each pose layer MUST have a runtime switch, for an A/B comparison on one running scene.
- [ ] MOT-DX-006: Telemetry MUST report CPU time per pose layer and the number of skeletons it ran on.
- [ ] MOT-DX-007: In steady state the pose layers MUST add no heap allocation per tick.

**Exit:** the gait-selection, facing and switch-discontinuity observables of S2 and S3 pass, and S8 passes; S7 matches; and discontinuity, slip (not yet held to a bound), input response and pose cost are published against the baseline.

