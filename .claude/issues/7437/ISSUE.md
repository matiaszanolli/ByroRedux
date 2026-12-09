# #7437: Natural movement Phase 1: fixed-tick movement and derived motion data

State: OPEN

Part of #7435. PRD revision 7: [§9 Phase 1](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#9-delivery-sequence), [§5.1](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#51-clip-supply-mot-sup), [§5.2](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#52-tick-and-determinism-mot-sim), [§5.3](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#53-derived-motion-data-mot-data).

Two foundations: movement moves onto the fixed tick, and each locomotion clip gets a derived record. Today the player controller and NPC movers step once per frame. Scenario numbers (S1 to S10) are in PRD §7.2; the limits this phase fixes are in §8.1.

Waves 1 and 2. Depends on Q1, Q2, V1 to V5, V19, and V16 for those skeletons; Skyrim records depend on V4. Its first slice builds whatever S7 and the instruments need that Phase 0 could not, and records their baselines on per-frame movement; the tick follows.

Requirement text below is copied from the PRD, which wins if they ever differ.

## Acceptance Criteria
- [ ] MOT-SIM-001: Given one load, one set of random seeds, one load and streaming schedule counted in ticks and one sequence of per-tick inputs, every actor's capsule position and the state of MOT-SIM-002 at tick N MUST be bit-identical however the ticks are grouped into rendered frames, on the same machine and binary (§10 Q2; cross-platform identity is not promised). A replay MUST be able to set the seeds and the schedule. Today this does not hold (§3.7 row 14), and [P2P Co-op § 3.2](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/p2p-coop.md#32-determinism-inventory) lists further sources of divergence; any that reaches this state in S9 is fixed here.
- [ ] MOT-SIM-002: The player controller, the NPC movers and all state that feeds back into capsule motion (clip selection, step phase, marked root motion, traversal progress, springs) MUST advance only on the locomotion tick.
- [ ] MOT-SIM-003: Rendered actor and camera positions MUST be interpolated between ticks, so a display faster than the tick rate shows movement on every frame.
- [ ] MOT-SIM-004: Simulation time dropped under load MUST be counted and printed, so a determinism run can tell that it lost ticks.
- [ ] MOT-SIM-005: Loading a save MUST resume each actor in an authored pose with no transition, foot lock or reaction offset carried over; pose-only layer state MUST NOT be saved.
- [ ] MOT-SIM-006: A pose layer from 3 to 7 MUST NOT write anything that a feedback layer, or a physics query that moves a capsule, reads.
- [ ] MOT-SIM-008: Simulation time dropped under load MUST be dropped as whole ticks, for every tick-driven system together, so that dropping never changes what a tick computes.
- [ ] MOT-SUP-001: Each actor skeleton family MUST resolve a locomotion set that gives every need of §3.2 a disposition and, unless it is Unserved or Simulated, a source clip.
- [ ] MOT-SUP-002: Per-game differences MUST be resolved at the asset translation boundary; no movement or pose-layer system may read the game kind. This extends AIP-WALK-004 beyond the walk-animation systems it names.
- [ ] MOT-SUP-003: An Unserved need MUST leave the actor on the fallback that the design's per-need table names, with the reason reported. Phase 0 writes the table; each entry is behaviour the actor has today or has from authored data.
- [ ] MOT-SUP-004: Every clip in a locomotion set MUST come from the loaded game's own archives or the user's loaded content.
- [ ] MOT-SUP-007: The repository and the shipped binary MUST contain no clip, derived motion record or other motion data taken from game files; records are derived from the user's installation.
- [ ] MOT-DATA-001: Every clip in a locomotion set MUST have a derived motion record: plant windows per leg chain; a step phase if it is cyclic; a distance curve if it has a displacement source; and the spans in which it drives the capsule (MOT-GAIT-007), each naming its source: the authored graph, an authored label, or a labelled engine choice. **Phase 0: verify** what marks such spans in a KF clip (V19).
- [ ] MOT-DATA-002: A touchdown time MUST come from the clip's authored foot event where one exists and Phase 0 has confirmed its timing (V1, V2); otherwise it MUST be derived from the foot bone's height and speed. The end of a plant window is derived from bone motion. Both ends MUST agree with the reference windows of MOT-DATA-007 within the window tolerance (§8.1).
- [ ] MOT-DATA-003: Each plant window MUST record whether it is authored or derived.
- [ ] MOT-DATA-004: A clip's displacement MUST come from that game's authored displacement source. A clip with none, or with one the engine cannot read, MUST be reported `no displacement source`, and no speed is made up and presented as authored. Where Skyrim's source stays unread (V4 ends in a declared gap), the actor MUST keep walking with its set's walk clip at a speed labelled as an engine choice (§10 Q14). Today the Skyrim samples have no source that the engine reads (§3.5), and `walk_speed_for` falls back to a default. **Phase 0: verify** the Skyrim bound-animation format and how a block names its clip (V4).
- [ ] MOT-DATA-005: Deriving a record twice from the same clip bytes MUST give identical records.
- [ ] MOT-DATA-007: A reference derivation of plant windows that shares no code with the runtime's records MUST compute them from the user's installation, by a rule the Phase 0 design fixes, and MUST be checked against a synthetic bone trace with known contact times. Contact metrics (§8) are taken over its windows; a gait clip for which it or the runtime record has no window fails the run and never scores zero.
- [ ] MOT-LEG-001 (bipeds and the Skyrim horse): Leg chains, with each leg's contact point, MUST be data per skeleton family; the feet and warping layers MUST hold no code for a particular creature.
- [ ] MOT-LEG-003 (bipeds and the Skyrim horse): A skeleton with no leg-chain data MUST play unadjusted and report `no leg chain`.
- [ ] MOT-LEG-006 (bipeds and the Skyrim horse): An event that names a leg group instead of one leg MUST be resolved to per-leg plant windows from bone motion. The horse's `FootFront` and `FootBack` are taken for such events from their names alone; **Phase 0: verify** what they mark (V2).
- [ ] MOT-MM-001: A derived motion record MUST hold at most one step phase per clip, and no per-leg, per-bone or per-contact phase channel.
- [ ] MOT-MM-002: Clip or frame selection MUST NOT use a per-leg or per-contact phase value, or plant-window state, as a match criterion. Plant windows serve foot placement and audio.
- [ ] MOT-DX-001: `anim.locomotion <entity>` MUST print, per need variant, the disposition, the source clip or the reason, and the clip playing now.
- [ ] MOT-DX-004: A headless scripted route MUST print, in a machine-readable form with the commit it ran at, every §8 metric the build can measure, and name those it cannot.

**Exit:** S1 and S9 pass; S7 matches; and derived-record coverage and disposition coverage are published for both waves.

