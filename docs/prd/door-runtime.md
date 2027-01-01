# Door Runtime — Product Requirements

**Status**: ACTIVE (2027-01-01). Revision 13 clarifies when the character controller can pass the locked door in the Oblivion scenario. See §12 for the revision history.

**Tracking**: #7057 (parent). Phases: #7058 (0), #7059 (1), #7060 (2), #7061 (3). Phase 0 residuals: #7062.

**Scope**: a placed door that is not a load door (a `DOOR` reference with no teleport, in any cell) gets an open state, an open and close motion, collision that follows the motion, a lock gate, its authored sounds, a prompt for the player, script parity and a saved state. Actors use the same door by raising the same activation; that behaviour is [AIP-DOOR-002…006](ai-packages-completion.md#511-door-passage-aip-door), not this document. Outside it: load doors (they work: `queue_door_transition`, [Cross-cell actor travel](cross-cell-actor-travel.md)), Oblivion-gate random teleports, door damage and destruction, lockpicking policy (`lockpick.rs` owns it), and navmesh door semantics ([NAVM Pathfinding §2](../engine/navmesh-pathfinding.md#2-scope)).

**Related**: this document states the *promise*; the designs below own the *how*. Every mechanism promised here has an owner in this table, or Phase 0 writes the missing design.

| Mechanism | Owning design |
|---|---|
| Open state, `ActivateEvent`, script effects (`SetOpenState`, `GetOpenState`) | [Scripting](../engine/scripting.md) |
| Motion source per game, translated once at the model boundary | [NIFAL](../engine/nifal.md) |
| Door motion through an authored sequence, and a behaviour graph event where a game needs one | [Animation](../engine/animation.md) |
| Keyframed collision that follows an animated node | [Physics](../engine/physics.md) |
| Saved state and its restore on load | [Save / load round trip](../engine/save-load-roundtrip.md) |
| Actors opening a door in their way | [AI Packages Completion — PRD](ai-packages-completion.md) (AIP-DOOR) |
| The door state machine, the motion translation and the snap | [Door Runtime design](../engine/door-runtime.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119 meanings, as in the related designs. Requirement IDs use the `DRT-` prefix.

---

## 1. Product thesis

A cell in these games is a set of rooms joined by doors, and the player opens them. When this PRD was drafted (2026-11-19), the engine loaded every door as a piece of scenery with collision: the load doors worked and every other door was a wall. In Oblivion a large share of the interiors hold such a door ([census](ai-packages-completion.md#511-door-passage-aip-door)), so they could not be walked through, and no actor could cross them either. The Oblivion live gate found it by accident: after the walk faults were fixed, the Moth priest's route to a container ended at a closed door.

The runtime is for the player first and for actors second. One door state, one activation event and one motion serve both, so an actor opening a door is an `ActivateEvent` with the actor as activator, and the door neither knows nor cares who raised it.

The corollary that shapes every requirement: **a door has one state machine, and everything else is a consumer of it.** The scripts' `SetOpenState`, the player's prompt, an actor's package, the motion, the collision and the sound read and write that one state; no second door model grows beside it, and where the games differ (a keyframed sequence, a behaviour-graph event, an engine-driven snap) the difference is chosen once at the translation boundary, never branched on in a system.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **In-cell door** | A placed `DOOR` reference with no `XTEL` teleport. It leads nowhere; it opens a way inside its cell. |
| **Load door** | A `DOOR` reference with a teleport. Out of scope; already served by `DoorTeleport`. |
| **Door state** | `closed`, `opening`, `open` or `closing`. It is the value `GetOpenState` reports: 0 none, 1 open, 2 opening, 3 closed, 4 closing (GECK *GetOpenState*; `obscript_effects/getters.rs`). |
| **Default state** | The state a door returns to when its cell is unloaded and re-entered. Set by the reference's `Open by Default` flag (CS *GetDoorDefaultOpen*; CS and GECK *Reference*). |
| **Door motion** | How a door model moves between its two states: an authored sequence, a behaviour-graph event, or an engine snap (§3). |
| **Snap** | The motion the engine drives for a model that authors none: an instant change between the closed pose and a labelled approximate open pose, a rotation about the model's hinge (Q2). |
| **Activator** | Whoever raises the `ActivateEvent`: the player, an actor's package or a script. |

---

## 3. Core model

A door has one state (§2) and one motion. The motion is chosen at the model boundary from what the model authors, and the three classes are the whole vocabulary.

| Motion class | What the model authors | Plays as | Reported by |
|---|---|---|---|
| **Sequence** | A `NiControllerManager` with `Open` and `Close` sequences | The sequence on the object's animation player | `door.state` names the sequence |
| **Graph event** | A behaviour graph (`BSBehaviorGraphExtraData`) with an open event | The event on the object's graph | `door.state` names the event |
| **Snap** | Neither | An instant change to the open pose about the hinge, and back (Q2) | `door.state` says `snap` and its axis and angle |

The inventory below is the state at HEAD on 2026-11-22. The state before the work, on 2026-11-19, is revision 7's §3. Which requirements are built is the [design's Phase 1 status](../engine/door-runtime.md#5-phase-1-status-7059); this table names the symbol behind each part.

| # | Part | Class | At HEAD |
|---|---|---|---|
| 1 | Prompt for an in-cell door | player | `InteractionKind::OpenDoor` / `CloseDoor` from the door's state (`byroredux/src/interaction.rs`) |
| 2 | Open state | state | sequence-backed in-cell doors with both `Open` and `Close` clips carry `TwoStateActivator` from spawn, seeded from `Open by Default`; `attach_door` returns false without both clips. Doors with no authored motion still lack door state; the snap fallback remains pending ([Phase 1 status](../engine/door-runtime.md#5-phase-1-status-7059)). |
| 3 | The `TwoStateTransitionBatch` consumer | state | `door_motion_system` plays the transition, holds `is_animating` while it runs and parks the pose at rest (`byroredux/src/systems/door.rs`) |
| 4 | An authored `Open` / `Close` clip | motion | `DoorMotion::Sequence` holds the clip handles (`byroredux/src/components/door.rs`) |
| 5 | A door through a behaviour graph | motion | reserved: no in-cell door uses one ([census](../engine/door-runtime.md#1-census-how-in-cell-doors-move)) |
| 6 | Collision that follows a moving door | physics | the collider rides the animated node, so no door code moves it ([design §3](../engine/door-runtime.md)); DRT-MOVE-004's controller test is not written |
| 7 | Lock gate | lock | `door_activation_verdicts` refuses an activator whose own inventory holds no key (`key_held_by`); a script's `OnActivate` runs first |
| 8 | `DOOR` record | decode | `DoorData`: the per-game `FNAM` flags (`DoorFlags`) and the `SNAM` / `ANAM` / `BNAM` sounds (`crates/plugin/src/esm/cell/base_objects.rs`); `BNAM` is not played (#7062) |
| 9 | Reference `Open by Default` (`ONAM`) | decode | decoded onto the placement (`open_by_default`) |
| 10 | Saved state | save | `TwoStateActivator` is saved; a restored door snaps to its pose without animating, and one restored mid-motion clears `is_animating` (#7226) |
| 11 | The snap and the closing rule | motion | not built: DRT-MOVE-002 and -005 (Q2 re-decided 2026-11-22; #7062) |
| 12 | Explainability | dx | `door.state` (`byroredux/src/commands/door.rs`) |

The Phase 0 census ([design §1](../engine/door-runtime.md#1-census-how-in-cell-doors-move), DRT-REC-003, 2026-11-19) measures the classes: in every game with a census, nine in ten or more in-cell door placements are `Sequence` doors with clips named `Open` and `Close`; the `Graph event` class holds one base, a Skyrim hinge trap that is not a door; and `None` is a minority, mostly ladders, trapdoors, hatches, elevator doors and door frames, plus a few hinged doors that author nothing (Oblivion's `ICDoorInt01`, `CastleDoor02`, `FarmHouseDoor01`). Starfield's door models name neither a sequence nor a graph in the NIF, so its motion is not read (decision Q3).

---

## 4. Goals and non-goals

### 4.1 Goals

- **DRT-G-001 — The player opens a door.** Every unlocked in-cell door a live gate activates opens and closes on the player's activation. Counted as the §8 metric "Doors opened live", which is 1 for each gate that passes.
- **DRT-G-002 — One state, every consumer.** The player, a script and an actor change a door's state through the one activation, and all three see the same state.
- **DRT-G-003 — The door is not a wall once open.** An open door lets the character controller through, and a closed one stops it.
- **DRT-G-004 — Authored data first.** Where a model authors its motion or a record authors its sounds, those play; the engine's snap is the fallback for a model that authors none.
- **DRT-G-005 — No second door model.** The state is the existing `TwoStateActivator` or its direct replacement; no parallel component carries open or closed.

### 4.2 Non-goals

- **DRT-NG-001.** Load doors, including cross-space routing for actors. They work and are owned by [Cross-cell actor travel](cross-cell-actor-travel.md).
- **DRT-NG-002.** Oblivion-gate and other random-teleport destinations (`TNAM`): a load-door feature.
- **DRT-NG-003.** Door damage, destruction and the Papyrus destruction stages.
- **DRT-NG-004.** Lockpicking policy and lock levels. `lockpick.rs` owns them; DRT only calls its gate.
- **DRT-NG-005.** The `Automatic Door` flag on an in-cell door. The [GECK Door documentation](https://geckwiki.com/index.php/Door) describes proximity activation for teleport doors and reports a player freeze when the flag is used without a destination. ByroRedux preserves the bit for `door.state` and uses normal manual activation for in-cell doors. Behavior in the other originals remains an evidence gap under #7062.
- **DRT-NG-006.** Which doors an actor chooses to use or avoid when routing, including `Minimal Use`: AIP-DOOR-004, which this PRD feeds with the decoded flag (DRT-REC-001).

---

## 5. Requirements by area

### 5.1 Door state (`DRT-STATE`)

- **DRT-STATE-001.** Every in-cell door MUST carry the door state from spawn, seeded from the placement's `Open by Default` value. Observable: a fixture test finds `closed` for a default-closed placement and `open` for a default-open placement.
- **DRT-STATE-002.** The state MUST be four values, `closed`, `opening`, `open` and `closing`, and `GetOpenState` MUST read them as 3, 2, 1 and 4 (GECK *GetOpenState*: 1 open, 2 opening, 3 closed, 4 closing; `getters.rs` already maps `is_open` with `is_animating` to 2 for opening and `is_animating` alone to 4 for closing, so `is_open` is the state the door is heading to). The existing two booleans MAY stay as the representation. Observable: the existing getter tests plus one per transition state.
- **DRT-STATE-003.** A door MUST return to its reference's default state when its cell is unloaded and re-entered in the same session (CS *GetDoorDefaultOpen*). Whether the original applies this rule to exteriors is **Phase 0: verify**; the promise here is the owner's decision. Observable: a test opens a default-closed door, unloads and reloads the cell in one session, and reads `closed`.
- **DRT-STATE-004.** `SetOpenState`, `SetDefaultOpen`'s runtime read, and Papyrus `SetOpen` MUST drive the same transition as an activation: the motion plays and the collision follows (DRT-MOVE-001, -004). Observable: a test that raises `Effect::SetOpen` and sees the transition begin.

### 5.2 Activation and locks (`DRT-ACT`)

- **DRT-ACT-001.** An `ActivateEvent` on an unlocked in-cell door MUST start the opposite transition for any activator. Observable: a fixture test shows a player activation and an actor activation each start the opposite transition.
- **DRT-ACT-002.** The player's prompt for an in-cell door MUST read `Open` while it is closed and `Close` while it is open (`ui_labels.rs` defines both). Observable: `InteractionState::prompt_verb` over a door fixture in each state.
- **DRT-ACT-003.** A locked door MUST refuse an activator that carries no key and has no pick, as `activation_is_blocked` does for the player today, and the key MUST be read from the *activator's* inventory. Observable: a test with a keyless actor refused and a keyed one admitted. For a locked *load* door the CK documents the rule: "Actors other than the player do not need to unlock load doors to travel through them. But they need to be the owner, or be a member of the owning faction, or have the key in their inventory. Otherwise their AI package will not start" ([CK: Locking and Unlocking Doors](https://ck.uesp.net/wiki/Locking_and_Unlocking_Doors)). Whether the same owner, faction or key rule lets an actor through a locked *in-cell* door is **Phase 0: verify** (#7062).
- **DRT-ACT-004.** A script's `OnActivate` MUST still run first and a script that blocks the default activation MUST keep the door shut, as the load-door path does (`interaction.rs:1722`). Observable: the existing blocked-activation test over a door fixture.
- **DRT-ACT-005.** An `ActivateEvent` received while an in-cell door is transitioning MUST be ignored, not queued (the original game's mid-motion behavior is **Phase 0: verify**, §6 row 4). Observable: a test sends a second event during a transition and confirms no follow-up transition begins after the first settles.

### 5.3 Motion and collision (`DRT-MOVE`)

- **DRT-MOVE-001.** A `Sequence`-class door MUST play the authored `Open` or `Close` `NamedSequences` clip for the target state. Observable: fixture tests confirm the animation player receives the `Open` clip on opening and the `Close` clip on closing.
- **DRT-MOVE-002.** A door model that authors neither MUST snap about its hinge between its closed pose and a labelled approximate open pose, with no transition time: the hinge axis and the open angle are the only invented values, held as constants in one place (§6 row 1, decision Q2). Their sourced values are **Phase 0: verify** (#7062): CS and GECK say only that animating doors "run their animation when activated", and a hinged door with no authored animation has no source. Observable: a test that a snap door reaches the open pose on one activation and the closed pose on the next.
- **DRT-MOVE-003.** The motion class MUST be chosen once, at the model translation boundary, and the door systems MUST NOT read the game kind to pick it. Observable: a text-scan guard over the door systems, as AIP-WALK-004's guard over the walk systems.
- **DRT-MOVE-004.** A door's collision MUST follow its motion, so that the character controller passes an open door and stops at a closed one. The keyframed-body path exists (row 6); this requirement is that the door's collider is on the moving node. Observable: a physics test that walks a controller into a closed door fixture (stopped) and through the same fixture opened (passes).
- **DRT-MOVE-005.** A door MUST NOT close onto a body standing in its swept volume: while a capsule overlaps it the close MUST hold, and no body may be left embedded in a closed door. What the original game does is **Phase 0: verify**, and holding the close is an engine choice meanwhile (§6 row 5). Observable: a test that holds a capsule in the doorway during `closing` and finds the door `open` and the capsule free.
- **DRT-MOVE-006.** A `Graph event`-class door MUST send the authored event for its target state to the behaviour graph. Observable: a fixture test confirms opening and closing transitions send their respective authored events.

### 5.4 Sounds (`DRT-SND`)

- **DRT-SND-001.** The door's open sound MUST play when it starts opening and its close sound when it starts closing, through the M44 audio path at the door's position. The `SNAM` (open), `ANAM` (close) and `BNAM` (loop) sounds are decoded under DRT-REC-002. When the loop sound plays is **Phase 0: verify** (CS names it "Selects the looping sound" and nothing more). Observable: a test that a transition queues one sound at the door's position.

### 5.5 Record decode (`DRT-REC`)

- **DRT-REC-001.** The `DOOR` `FNAM` flags MUST decode per game onto the door component: Oblivion bits 0 to 3 `Oblivion Gate`, `Automatic Door`, `Hidden`, `Minimal Use`; Fallout 3 and Fallout New Vegas bits 1 to 4 `Automatic Door`, `Hidden`, `Minimal Use`, `Sliding Door` (bit 0 unnamed); Skyrim bits 1 to 5 `Automatic`, `Hidden`, `Minimal Use`, `Sliding`, `Do Not Open in Combat Search` (bit 0 unnamed) (xEdit `wbDefinitionsTES4.pas:2170-2176`, `wbDefinitionsFO3.pas:4090-4098`, `wbDefinitionsFNV.pas:4584-4590`, `wbDefinitionsTES5.pas:4845-4852`). The bit positions are the ones above, translated in `crates/plugin`. Observable: a fixture test per game that each flag lands in the component.
- **DRT-REC-002.** The `SNAM`, `ANAM` and `BNAM` sound references MUST decode onto the door component (xEdit `wbDefinitionsTES4.pas:2167-2169`, `wbDefinitionsFO3.pas:4087-4089`, `wbDefinitionsFNV.pas:4581-4583`, and `wbDefinitionsTES5.pas:4842-4844`, where they name `SNDR` sound descriptors, not `SOUN` records). Observable: a fixture test that the three form IDs reach the component.
- **DRT-REC-003.** A census MUST report, per game and over the in-cell door bases, how many author a `Sequence`, how many a `Graph event` and how many neither, from checked-in code, not from a script (the standard AIP-DX-003 sets). Observable: `byroredux/examples/door_motion_census.rs` and the table it prints ([design §1](../engine/door-runtime.md#1-census-how-in-cell-doors-move)), linked from §8.
- **DRT-REC-004.** The reference's `Open by Default` (`ONAM`, an empty subrecord in the Oblivion, Fallout 3, Fallout New Vegas, Skyrim and Fallout 4 definitions: `wbDefinitionsTES4.pas:3230` and the siblings) MUST decode onto the placement. Observable: a fixture test that a placement carrying `ONAM` reads open by default.

### 5.6 Saves (`DRT-SAVE`)

- **DRT-SAVE-001.** A door's `TwoStateActivator` state MUST be saved and restored. Observable: a round-trip test saves an open door and confirms that its restored state is open.
- **DRT-SAVE-002.** Adding the door state MUST NOT change the saved shape if the existing `TwoStateActivator` carries it; if a field is added, `FORMAT_MAJOR` and the registry shape guard change in the same commit. Observable: the registry-completeness and shape-guard tests stay green.
- **DRT-SAVE-003.** A restored door MUST be posed to match its restored state without replaying a transition. Observable: a round-trip test confirms an open door is at its open pose immediately after restore.
- **DRT-SAVE-004.** A restored door's collider MUST match its restored state. Observable: a round-trip test confirms a restored open door is passable and a restored closed door blocks the controller.

### 5.7 Explainability (`DRT-DX`)

- **DRT-DX-001.** `door.state [<entity>]` MUST print, for the entity or for every in-cell door in the cell, its base form, state, default state, lock, flags, motion class with its sequence, event or snap parameters, and its sounds. Observable: a command test over a fixture of each motion class.

---

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | The hinge, angle, speed and direction of a door with no authored motion are not documented in the sources read | An instant snap to a labelled approximate open pose: the hinge axis and the angle are the only invented values, replaced when #7062 sources them (DRT-MOVE-002, Q2 re-decided 2026-11-22) | None | A door that opens about the wrong axis or to the wrong angle, and with no visible motion; DRT-MOVE-002 names the constants in one place and #7062 closes them |
| 2 | A door returns to its default state when its cell is unloaded and re-entered (CS *GetDoorDefaultOpen*) | The same within a session; a cell restored from a save keeps its saved state (Q1) | None | A quest that left a door open loses it on re-entry, as in the original; a save is not affected (DRT-STATE-003, DRT-SAVE-001) |
| 3 | An actor passes a locked load door if it is the owner, a member of the owning faction or carries the key ([CK: Locking and Unlocking Doors](https://ck.uesp.net/wiki/Locking_and_Unlocking_Doors)); whether that rule holds for an in-cell door is **Phase 0: verify** (#7062) | The activator needs the key or a pick until Phase 0 sources the in-cell rule (DRT-ACT-003) | None | An NPC refused a door the original would open; the give-up path keeps it from freezing (AIP-DOOR-003) |
| 4 | What the original does with an activation while a door is moving is not documented in the sources read | An activation during a transition is ignored (DRT-ACT-005) | None | A player's second press is dropped where the original may reverse the door; Phase 0 verifies it and DRT-ACT-005 follows the answer |
| 5 | What the original does when a door closes onto a body is not documented in the sources read | The close holds until the doorway is clear (DRT-MOVE-005) | None | A door that stays open longer than the original's; Phase 0 verifies it and DRT-MOVE-005 follows the answer |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes | Wave 1. The largest affected share of interior cells (the [census](ai-packages-completion.md#511-door-passage-aip-door)) and the live gate that found the gap; most doors author `Open` and `Close` sequences, and a fifth of its placements author nothing, so it is the game that exercises the snap |
| Fallout 3 | yes | Wave 1. Same record shape as Oblivion's plus `Sliding Door`; authored sequences on the animated doors |
| Fallout: New Vegas | yes | Wave 1. The reference title; its authored sequences exercise the `Sequence` class |
| Skyrim (LE / SE / AE) | yes | Wave 2. Its doors author the same `Open` and `Close` sequences, so the Phase 1 runtime serves them; the wave adds its record decode (`SNDR` sounds, five flags) and a live leg |
| Fallout 4 | yes | Wave 3 (decision Q3). The census finds sequence doors, so the Phase 1 runtime serves them |
| Fallout 76 | no | Out of the sibling PRD's scope ([AIP-NG-005](ai-packages-completion.md#42-non-goals)) |
| Starfield | no | Census only (decision Q3): no door motion source has been read, and its animation text tables have no reader |

### 7.2 Acceptance

A scenario passes when:

1. **Fixtures:** the `cargo test -p byroredux --bin byroredux` cases named in §5 pass, with no game data.
2. **Oblivion live:** `docs/smoke-tests/door-runtime.sh oblivion` (written in Phase 1; data: Oblivion) boots `TempleMothCatacombs02` and checks reference `00094D23` (the in-cell door where the Moth priest's route ends, level 10, base `0000C519`).
   Without key `0009DAC6` in the player's inventory, activation leaves the door shut and the character controller blocked.
   With the key in the player's inventory, activation opens the door and the controller can pass (DRT-MOVE-004).
   A door whose base authors no motion (`ICDoorInt01`, `CastleDoor02` or `FarmHouseDoor01`) snaps open and shut (DRT-MOVE-002).
   The [AI Packages Completion PRD acceptance scenarios](ai-packages-completion.md#72-acceptance) cover the actor's passage and refusal cases.
3. **FNV live:** the same script with `fnv` opens one authored-sequence door and leaves a locked one shut.
4. **Skyrim live:** the same script with `skyrim_se` opens one sequence door and leaves a locked one shut (Phase 2).
5. **Saves:** the round-trip test of DRT-SAVE-001 passes, and `Locked` doors stay shut in each live run.

---

## 8. Metrics

The numbers live in ROADMAP's Tier 7 table, in the row `M66 Door runtime` (decision Q4), added when the PRD was approved; it links this PRD and depends on M28.5, M44 and M47.2.

| Metric | Definition | Granularity |
|---|---|---|
| Door motion coverage | in-cell door bases by motion class (`Sequence`, `Graph event`, none) ÷ in-cell door bases, from the DRT-REC-003 census | per game |
| Doors opened live | unlocked in-cell doors a live gate finds `open` ÷ unlocked in-cell doors the gate activates (DRT-G-001) | per game, per gate |
| Actor passage | `m42-oblivion-packages.sh` runs that end with a container activation ÷ runs | per run |

---

## 9. Delivery sequence

**Phase 0 — Census, sources and the design (no engine code).** The DRT-REC-003 census over the five games; the verify items named in §5 (the hinge and its timing, the closing rule, the loop sound, the default state against a saved game, the locked in-cell door, the in-cell `Automatic Door`), each settled from a CS, GECK or CK page, a UESP page or an observation of the original game, or filed as an issue; `docs/engine/door-runtime.md` written, with the state, motion and snap and the choice between `TwoStateActivator` and a replacement (DRT-G-005). Decisions Q1 to Q3 taken (rev 2); the verify items the sources do not settle are #7062. Exit: the census is checked in and its table is linked from §8, every verify item is closed or filed, and the design links from §3.

**Phase 1 — State, activation, scripts and saves (wave 1).** DRT-STATE-001…004, DRT-ACT-001…005, DRT-REC-001, -002, -004 and DRT-SAVE-001…004, with the authored-sequence class of DRT-MOVE-001 (the doors the census finds in every game), the snap for the doors that author nothing (DRT-MOVE-002), the collision (DRT-MOVE-004) and the closing rule (DRT-MOVE-005) and the sound (DRT-SND-001); Oblivion, Fallout 3 and Fallout New Vegas. Milestone dependencies: M28.5 (the character controller), M44 (audio), M47.2 (scripts and the activation event); the work runs under M66 (decision Q4). Exit: `door-runtime.sh` passes on Oblivion and FNV (an authored-sequence door opening and a locked door staying shut on each, and a snap door on Oblivion), and every fixture test in §5.1 to §5.6 passes.

**Phase 2 — Skyrim (wave 2).** Skyrim's door flags and `SNDR` sounds (DRT-REC-001, -002) and DRT-DX-001; its doors move through the Phase 1 sequence class. Exit: `door-runtime.sh skyrim_se` opens a sequence door and leaves a locked one shut. This leg passed in `FalkreathJarlsLonghouse` on 2026-12-01. [Fixtures and results](../engine/door-runtime.md#6-skyrim-and-fallout-4-verification).

**Phase 3 — Fallout 4 (wave 3).** The Fallout 4 `DOOR` record, flags and sounds, whose doors move through the Phase 1 sequence class (decision Q3), and the Starfield census row. Exit: a Fallout 4 live leg opens a sequence door, or the phase is withdrawn with the census figure that shows why. `door-runtime.sh fo4` passed in `InstituteFEVLab` on 2026-12-01. The Starfield census covers 235 bases and reports which NIFs require external animation data to classify. [Fixtures and results](../engine/door-runtime.md#6-skyrim-and-fallout-4-verification), [census](../engine/door-runtime.md#1-census-how-in-cell-doors-move).

---

## 10. Decisions required

Each decision needs the project owner. The recommendation is the first option.

1. **Q1 — Door state across a cell unload.** The CS says a door returns to its default state when its cell is unloaded and re-entered, regardless of the state it was left in (*GetDoorDefaultOpen*). Recommended: follow it for a cell re-entered in the same session, and restore the saved state when the cell comes back from a save (saved games keep what the player did). A door a quest opened then closes again on re-entry, as in the original. Alternative: keep the state across unloads. Doors stay as left, which matches how containers and other reference state already persist, and which no source says the original does.
   **Decided** (2026-11-19): the recommendation — a door reverts to its default state on same-session re-entry, and a cell restored from a save keeps the saved state (DRT-STATE-003, DRT-SAVE-001).
2. **Q2 — The swing before the original's timing is sourced.** Oblivion's plain doors author no motion (§3), and no source read gives the hinge, angle or speed. Recommended: ship one labelled approximation now (DRT-MOVE-002, §6 row 1) and replace it when Phase 0 settles the values; the doors then open and close with a visible swing. Alternative A: swap a door between its closed and open poses instantly, with no swing. It needs no invented numbers, and costs the visible motion and the sound's timing. Alternative B: defer plain doors until the values are sourced. Oblivion's actors and player stay behind closed doors until then.
   **Decided** (2026-11-19): the recommendation — one labelled approximate swing now, its constants in one place, replaced when Phase 0 sources the values (DRT-MOVE-002, §6 row 1).
   **Premise corrected** (rev 7, Phase 0 census): the question assumed Oblivion's plain doors author no motion. Most of them do; only about a fifth of Oblivion's placements, and far fewer elsewhere, author none, and the CS says a script cannot open a door "possibly ones without animations" without locking the game. The decision stands and now covers a minority of doors; the owner can reopen it (an instant pose swap, or no motion for those doors) at the next revision.
   **Re-decided** (2026-11-22, review round 2): the approximate swing was not built, its timing unsourced (#7062), so Phase 1 could not exit. A door that authors no motion now snaps: it changes instantly between its closed pose and a labelled approximate open pose, the hinge axis and the angle being the only invented values, held in one place and replaced when #7062 sources them (DRT-MOVE-002, §6 row 1). Considered and not chosen: the approximate swing as first decided, a passable door whose model keeps its closed pose, and no motion at all.
3. **Q3 — Fallout 4 and Starfield.** Recommended: Fallout 4 in wave 3 (its graph doors reuse the Skyrim path) and Starfield census-only, as the cross-cell travel PRD treated it. Alternative: both out for now. The wave-3 phase disappears and Fallout 4 doors stay as they are.
   **Decided** (2026-11-19): the recommendation — Fallout 4 in wave 3, Starfield census-only (§7.1, Phase 3).
4. **Q4 — Where the milestone lives.** A player-facing door runtime is a README §1 T1 trigger (a new milestone), and no ROADMAP row covers doors: M42 is the AI row, and the Playable vertical slice is closed and carries no metrics table. Recommended: a new Tier 7 row `M66 Door runtime` that links this PRD and holds its metrics, as M65 did for Sneak and detection, depending on M28.5, M44 and M47.2; AIP-DOOR (M42) depends on it. Alternative A: fold it into the M42 row as M42.12. There is one fewer milestone, but a player feature then lives inside an AI row that is already the longest in the table, and M42's exit waits on it. Alternative B: list it among the closed Playable vertical slice's follow-ons. That is the smallest edit, and it leaves the metrics with no table.
   **Decided** (2026-11-19): the recommendation — a new Tier 7 row `M66 Door runtime`, added to ROADMAP when the PRD is approved (§8).

---

## 11. Document map

| Need | Go to |
|---|---|
| What actors do at a door | [AI Packages Completion — PRD](ai-packages-completion.md#511-door-passage-aip-door) |
| The state machine, the motion classes and what is built | [Door Runtime design](../engine/door-runtime.md) |
| The motion census of in-cell doors by game | [Door Runtime design §1](../engine/door-runtime.md#1-census-how-in-cell-doors-move) |
| Which interiors hold an in-cell door (the actors' census) | [AI Packages Completion — PRD](ai-packages-completion.md#511-door-passage-aip-door) |
| Activation, script effects and the open state | [Scripting](../engine/scripting.md) |
| Keyframed collision | [Physics](../engine/physics.md) |
| How a model's motion is translated | [NIFAL](../engine/nifal.md) |
| Saved state | [Save / load round trip](../engine/save-load-roundtrip.md) |
| Load doors and cross-space routes | [Cross-cell actor travel](cross-cell-actor-travel.md) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-19 | First draft, from decision Q8 of the AI packages PRD: the HEAD state of in-cell doors, the three motion classes, seven requirement areas, three decisions | — |
| 2 | 2026-11-19 | Owner's decisions Q1 to Q3 folded in, all as recommended: doors revert on same-session re-entry and keep saved state, one labelled approximate swing for plain doors, Fallout 4 in wave 3 and Starfield census-only | owner: revise |
| 3 | 2026-11-19 | Review round 1, finding 6 folded in: decision Q4 (the ROADMAP home) added and decided, §8 and Phase 1 name M66; the round's other six findings are open | claude: revise |
| 4 | 2026-11-19 | Review round 1's remaining findings folded in: the `GetOpenState` mapping (3, 2, 1, 4), Skyrim's five door flags with bit positions, two engine-choice rows in §6 (activation mid-swing, closing onto a body), the authored-sequence class moved into Phase 1, census numbers linked, the Moth door selected by rule, one denominator for the door goal | claude: revise |
| 5 | 2026-11-19 | Approved by the owner: PROPOSED → APPROVED; every decision (Q1 to Q4) decided, the gate passes; the `M66 Door runtime` row added to ROADMAP | owner: approved |
| 6 | 2026-11-19 | Tracking issues filed (#7057, phases #7058–#7061) and the PRD moves APPROVED → ACTIVE; Phase 1's exit no longer includes the Oblivion Find gate, which needs AIP-DOOR-002 and so waits on this PRD | — |
| 7 | 2026-11-19 | Phase 0 census folded in: sequences are the in-cell door in every game, no door uses a behaviour graph, the swing covers a minority (Q2 premise corrected, decision stands); Skyrim and Fallout 4 phases rewritten to the sequence class; the Moth door named (reference `00094D23`, locked, key `0009DAC6`); the design document written and linked | — |
| 8 | 2026-11-22 | Review round 2 folded in: §3 rewritten at HEAD by symbol, linking the design's Phase 1 status, and the "Today" clauses of DRT-STATE-001, -003, -004, DRT-ACT-002, -003 and DRT-SAVE-001 dropped; §1 dated to the draft; Q2 re-decided by the owner (a door that authors no motion snaps to a labelled open pose; the motion class is renamed Snap), with DRT-MOVE-002, §6 row 1, scenarios 2 and 3 and Phase 1's exit aligned; §8 points at the M66 row, its live metric counts unlocked doors, and the numbers are published there; §11 gains the design and the motion census; the CK citations name *UnlockOwnedDoorsInCell*; the status line trimmed and #7062 on the Tracking line | claude: revise |
| 9 | 2026-11-22 | DRT-ACT-003 and §6 row 3 cite CK *Locking and Unlocking Doors* for a locked load door (owner, owning faction or key), in place of revision 8's *UnlockOwnedDoorsInCell*, which revision 8 wrongly called the only source; the in-cell case stays **Phase 0: verify** (#7062) | — |
| 10 | 2026-11-24 | Link to the AI Packages Completion PRD for the actor's passage and refusal scenarios | — |
| 11 | 2026-12-01 | Record the Skyrim SE and Fallout 4 live sequence gates (#7060, #7061), clarify the Starfield census, and cite the GECK's in-cell `Automatic Door` result (#7062) | — |
| 12 | 2026-12-31 | Correct the sequence-class state inventory (#8186); split compound state, activation, motion and save requirements into single-observable IDs (#8187) | codex: revise |
| 13 | 2027-01-01 | Clarify the controller outcomes with and without the key in the Oblivion acceptance scenario (§7.2, DRT-MOVE-004, #8188) | — |
