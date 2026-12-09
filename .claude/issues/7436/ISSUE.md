# #7436: Natural movement Phase 0: census, verification and baseline (no engine code)

State: OPEN

Part of #7435. PRD revision 7: [§9 Phase 0 and verify list](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/character-movement.md#9-delivery-sequence).

Tooling, a design document and measurement. No engine behaviour changes; the derived motion data later phases consume is engine code and belongs to Phase 1.

A claim about an original engine, format or tool needs an external source. This repository and its issues are not one. Do not decode game executables to settle an item. An item with no source is filed as an issue or recorded as a declared gap.

Take the baseline at `fc766e09f` or later: before that commit, NPCs walked facing backwards.

## Acceptance Criteria
- [x] MOT-DX-005: The clip census behind §3.4 to §3.6 MUST be a checked-in tool whose report regenerates from the installed games.
- [x] V1 (MOT-DATA-002): When `Enum: Left` / `Enum: Right` fire against foot contact, per KF game, and what share of locomotion clips carry them: closed or filed. Settled by: The census, comparing event times with foot-bone height; CS and GECK wiki; census, 2026-11-28, closed: labels name the landing foot in Oblivion and Fallout 3, and do not in four New Vegas gaits (§3.5)
- [x] V2 (MOT-DATA-002, MOT-LEG-006): The same for `FootLeft` / `FootRight` on Skyrim and Fallout 4, and what the Skyrim horse's `FootFront` / `FootBack` mark: closed or filed. Settled by: As V1; CK and Fallout 4 CK wiki; closed 2026-11-28: Skyrim and Fallout 4 labels name the landing foot where one lands; the horse's name the front or rear pair in most cases (§3.5)
- [x] V3 (MOT-DATA-004): The displacement source of every base-set clip: closed or filed. Settled by: The census; closed 2026-11-28 for every clip the engine can read
- [x] V4 (MOT-DATA-004): Skyrim's bound-animation text format, and how a block names its clip: closed or filed. Settled by: An external format description checked against the shipped files; else a declared gap Verified against the shipped LE and SE archives in `ff7f41167`.
- [x] V5 (§7.1): Skyrim LE's base set, events and displacement: closed or filed. Settled by: The census on the LE archives; closed 2026-11-28: matches SE
- [x] V6 (MOT-FT-002): Whether any slope or stair motion ships under another name (graph blend children, a pitch variable): closed or filed. Settled by: Behaviour-graph dumps per Havok game; the census per KF game Filed in #7713.
- [x] V7 (MOT-TRV-003): What the Fallout 4 vault clips are for, and which state plays them: closed or filed. Settled by: Graph dumps; Fallout 4 CK wiki Filed in #7713.
- [x] V8 (MOT-TRV-003): Whether the Fallout 3 and New Vegas climbing idles survive being re-anchored to other geometry: closed or filed. Settled by: Root and hand paths from the clips Filed in #7713.
- [x] V9 (MOT-GAIT-001): Where Fallout 4 gets unarmed backward and strafing motion: closed or filed. Settled by: Graph dumps and the census Filed in #7713.
- [x] V10 (MOT-TRN-004): What carries a transition duration for KF sequences: the units and meaning of the `Blend` keys and any related ones, what `m:L` / `m:R` are, and what a clip without a key uses: closed or filed. Settled by: CS and GECK wiki; the text keys and records in the data Filed in #7713.
- [x] V11 (MOT-TRV-003): Which jump, fall, land and crouch clips have contact spans an anchor can use: closed or filed. Settled by: The census; closed 2026-11-28: the census lists which clips start or end with feet at ground height; a fall loop at standing height also reads so, and its name decides
- [x] V12 (§6 row 2): Whether each original adjusts feet to the ground: closed or filed. Settled by: External sources (UESP, CK wikis) Filed in #7713.
- [x] V13 (§6 rows 3 and 7): What each original does at a jump toward a ledge, and what it shows in first person during such a move: closed or filed. Settled by: External sources Filed in #7713.
- [x] V14 (§6 row 5): Each original's player acceleration and braking: closed or filed. Settled by: External sources and the games' settings Filed in #7713.
- [x] V15 (§6 row 6): Each original's non-lethal hit reaction: closed or filed. Settled by: External sources and the games' settings Filed in #7713.
- [x] V16 (MOT-LEG-001): Which bones form the leg chains of each creature family: closed or filed. Settled by: The shipped skeletons; 2026-11-28: the humanoid and horse legs are read; many creature skeletons stay unresolved by the name-and-height rule Filed in #7713.
- [x] V17 (MOT-TRN-001): Whether the rotation jumps the Fallout 4 clip census flags are decode faults or authored motion: closed or filed. Settled by: The flagged tracks compared with their source control points Filed in #7713.
- [x] V18 (MOT-TRV-011): Which wave 1 and wave 2 games ship first-person clips a traversal can use: closed or filed. Settled by: The census on the first-person directories; closed 2026-11-28: every readable game names first-person jump or landing clips, and none a first-person climb or mantle
- [x] V19 (MOT-DATA-001, MOT-GAIT-007): What marks the capsule-driving spans of a KF clip: closed or filed. Settled by: The census; CS and GECK wiki; else a labelled engine choice Filed in #7713.
- [x] V20 (MOT-PHY-003): Whether Oblivion ragdolls, whose constraints carry no motors, can be driven: closed or filed. Settled by: PHYSAL's decoder and nif.xml; else `no joint data` Filed in #7712.
- [x] V21 (§6 row 1): Whether both clips play during a transition on Oblivion, Skyrim and Fallout 4: closed or filed. Settled by: External sources (UESP, CK wikis) Filed in #7713.
- [x] V22 (§6 row 8): How fast each original turns the player's body and NPCs, in place and while moving: closed or filed. Settled by: External sources and the games' settings Filed in #7713.
- [x] V23 (§6 row 9, §8.1): How steep a slope a real horse walks, and how steep each original lets one walk and how far it tilts it: closed or filed. Settled by: External sources on horses; UESP and the CK wikis; the games' settings Filed in #7713.
- [x] V24 (§6 rows 4 and 10): Which source drives an actor along each original game's route. Filed in #7713.
- [x] Design: `docs/engine/locomotion.md` is written (locomotion sets, derived motion records, pose layers, traversal, reactions) and linked from the PRD's Related table
- [x] MOT-SUP-003: the design holds the per-need fallback table
- [x] Smoke script: `docs/smoke-tests/mot-locomotion.sh` is written, listed in `docs/smoke-tests/README.md`, and names each game's cell and route
- [x] Scenario S7: the headless route is specified, and the S7 baselines today's build can give are recorded (PRD §7.2)
- [x] Baseline: the movement baseline names its commit (`fc766e09f` or later) and names any metric that must wait
- [x] [Animation § State machine](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/animation.md#state-machine-the-consumer-anchored-slice-ar-09--4128) is corrected on authored blend durations (PRD §3.5)
- [x] ROADMAP has the milestone entry with its milestone dependencies
- [x] An issue is filed for PHYSAL's active-ragdoll slice, which Phase 7 needs
- [ ] Limits: the owner has fixed the PRD §8.1 limits that offline data supports; each other limit names the phase that must record its baseline first

**Exit:** the generated census is checked in, every verify item is closed or filed, the baseline table names its commit, and each §8.1 limit is either in this PRD as a revision or listed with the phase that must record its baseline first.

