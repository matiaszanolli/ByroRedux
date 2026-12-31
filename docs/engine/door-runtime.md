# Door Runtime

**Status**: PARTIAL. Authored door motion has live coverage on Oblivion, Fallout: New Vegas, Skyrim SE, and Fallout 4. Starfield has a census. The snap fallback and obstruction checks remain open in #7059, and original-game evidence is tracked in #7062. [Door Runtime PRD](../prd/door-runtime.md).

**Scope**: an in-cell door, a `DOOR` placement with no teleport. Load doors and what an actor does at a door are out of it ([Cross-cell actor travel](cross-cell-travel.md); the AI packages PRD's AIP-DOOR).

## 1. Census: how in-cell doors move

`door_motion_census` (checked in at `byroredux/examples/door_motion_census.rs`, PRD DRT-REC-003) reads every `DOOR` base that is placed with no teleport in an interior cell, finds its model in the mesh archives and classes it by what the model authors. Measured 2026-11-19 over the vanilla masters:

| Game | In-cell door bases | `sequence` bases / placements | `graph` bases / placements | `none` bases / placements |
|---|---|---|---|---|
| Oblivion (with Shivering Isles meshes) | 204 | 135 / 1,745 | 0 / 0 | 69 / 411 |
| Fallout 3 | 146 | 134 / 2,014 | 0 / 0 | 12 / 36 |
| Fallout: New Vegas | 137 | 109 / 1,379 | 0 / 0 | 28 / 99 |
| Skyrim SE | 99 | 92 / 1,523 | 1 / 43 | 6 / 18 |
| Fallout 4 | 164 | 161 / 2,368 | 0 / 0 | 3 / 7 |
| Starfield (census only) | 235 | — | — | — |

```bash
cargo run --release -p byroredux --example door_motion_census -- <Master.esm> <meshes archive>...
# Oblivion: Oblivion - Meshes.bsa and DLCShiveringIsles - Meshes.bsa; Skyrim: Skyrim - Meshes0.bsa and Meshes1.bsa;
# Fallout 4: Fallout4 - Meshes.ba2.  DOOR_CENSUS_LIST=1 lists every base; DOOR_CENSUS_CELL=<cell> lists one cell's doors.
```

What the table says:

- **`sequence` is the largest class.** Authored sequences cover 81% of the counted Oblivion placements and over 90% in each of Fallout 3, Fallout: New Vegas, Skyrim SE and Fallout 4. The common sequence names are `Open` and `Close`.
- **`graph` is not a door class today.** The only base is a Skyrim hinge trap (`Traps\HingeTrap\TrapHingeTrigger01.nif`, 43 placements). No in-cell door names a behaviour graph. The PRD's `Graph event` class stays in the vocabulary for a game that needs it and has no work in it now.
- **`none` includes several shapes of door.** It covers 411 of Oblivion's 2,156 placements, including ladders, trapdoors, hatches, elevator doors, and static frames. The named hinged cases for a snap test are Oblivion's `ICDoorInt01`, `CastleDoor02` and `FarmHouseDoor01`, Skyrim's `FarmhouseDoor01`, and FNV's `HotelDoor01` and `BlackDoor` (DRT-MOVE-002).
- **Starfield is census-only.** The 235 bases cover 6,298 placements. The three base-game mesh archives resolve 231 bases (6,293 placements). Those NIFs contain no sequence or behaviour-graph reference, so the tool reports them as `unclassified`. Starfield can author motion in external animation data. The remaining 4 bases (5 placements) are `missing`. The 2026-12-01 run used `Starfield - MeshesPatch.ba2`, `Starfield - Meshes01.ba2`, and `Starfield - Meshes02.ba2` in that order.

## 2. What the sources settle

| Question | Source | Answer |
|---|---|---|
| What activating a door does | CS *Activate* | the default activation of a door "Opens" |
| That a door animates | CS and GECK *Door* | "Animating doors run their animation when activated. Usually this means swinging open" |
| The state numbers | CS and GECK *GetOpenState* | 0 none (not a door), 1 open, 2 opening, 3 closed, 4 closing; `SetOpenState` takes 0 closed and 1 open, "NOT the same values" |
| Script open of an unanimated door | CS *SetOpenState* | "Will animate open/closed if the door is loaded. Calling this to open on certain doors, possibly ones without animations, causes the game to lock up" |
| The default state | CS *GetDoorDefaultOpen*, CS and GECK *Reference* | the state a door reverts to when its cell is unloaded and re-entered; `Open by Default` sets it |
| `Minimal Use` | CS and GECK *Door* | NPCs do not use the door when path finding through the cell |
| Find a door | CS *Find Package* | "Open it. Go through for load doors." |
| Locks and actors | CK *Locking and Unlocking Doors* | for load doors: an actor must own the door, be in the owning faction or carry the key, "otherwise their AI package will not start" |
| `Automatic Door` without a destination | [GECK Door](https://geckwiki.com/index.php/Door) | The GECK wiki reports that the flag on a non-load door freezes the player in place. ByroRedux reports the flag and uses the usual manual activation for in-cell doors. |

The [CS SetOpenState notes](https://cs.uesp.net/wiki/SetOpenState) report a freeze on some doors. They suggest missing animations as a possibility. The triggering models and the effect of ordinary player activation still need observation (DRT-MOVE-002).

[#7062](https://github.com/matiaszanolli/ByroRedux/issues/7062) still needs original-game observations for the unanimated hinge and whether player activation moves it, an obstructed close, a second activation during motion, when `BNAM` starts and stops, exterior unload and save-load state, and actor access to a locked in-cell door. The [CS default-state docs](https://cs.uesp.net/wiki/GetDoorDefaultOpen) describe cell re-entry. The [CS setter docs](https://cs.uesp.net/wiki/SetDoorDefaultOpen) add that a nonpersistent door forgets a script's change to its **default** after unload. Exterior and save-load behavior of the **current state** still need measurements.

## 3. Shape of the runtime

**State.** The door state is the existing `TwoStateActivator` (`is_open`, `is_animating`; `crates/scripting/src/vm_state.rs`), which the save registry already carries and `GetOpenState` already reads (DRT-G-005). `is_open` is the state the door is heading to, and `is_animating` says it has not arrived: open and animating is *opening*, closed and animating is *closing*. The spawn path adds the component to every in-cell door (DRT-STATE-001); the Papyrus recogniser keeps filling it for `default2StateActivator` scripts. The `doOnce` and `activatedOnce` fields stay as they are.

**Authored data.** A second, immutable component, `DoorData`, carries what the record and the placement author: the decoded flags (DRT-REC-001), the three sounds (DRT-REC-002), the default state (DRT-REC-004) and the motion class with its clip handles or swing parameters. It carries no open or closed state, so there is still one state machine.

**Motion.** `Sequence` is selected at attachment when the imported `NamedSequences` contain `Open` and `Close`. A system plays the matching clip through the object's animation player when `TwoStateActivator` changes, sets `is_animating` for the clip's length, and clears it on the last frame (DRT-MOVE-003). Decision Q2 calls for a labelled instant `Snap` pose about the hinge when a model authors neither clip. `Graph event` remains reserved for a model with authored graph motion.

**Collision.** Keyframed bodies already follow their entity's `GlobalTransform` (`crates/physics/src/sync.rs`, `push_kinematic`), and the door models author the collision object on the moving node (`bhkCollisionObject` beside the sequences). So the collider follows the clip with no new physics code, which DRT-MOVE-004's test proves. DRT-MOVE-005 (a closing door over a body) is the one physics addition: a capsule overlap test against the door's collider, run while `closing`.

**Activation.** The one entry is the existing `ActivateEvent`. A system consumes it for an in-cell door that is not locked to its activator, flips `is_open`, starts the motion and queues the sound. The player's prompt reads the state (`Open` or `Close`, DRT-ACT-002). An actor's package raises the same event (AIP-DOOR-002).

**Saves.** `TwoStateActivator` is saved (DRT-SAVE-001); a restored door must sit at the pose for its saved state without replaying the transition (DRT-SAVE-003), and its collider must match that state (DRT-SAVE-004), so restore seeks the `Open` clip to its last frame when open.

## 4. Phase 0 status

| PRD Phase 0 item | State |
|---|---|
| Motion census (DRT-REC-003) | done: §1, the example is checked in |
| Verify items | the sourced ones recorded in §2; the rest filed as #7062 |
| The Moth door (PRD §7.2 scenario 2) | `TempleMothCatacombs02`, reference `00094D23`, base `0000C519`, a `sequence` door, **locked** (level 10, key `0009DAC6`, `TG08AncestorMothCatacombKey`); the priest who searches for a container (`TG08MothPriestBossMale01`) is not among the four actors that carry the key |
| This design | this document |

## 5. Phase 1 status (#7059)

| Requirement | State |
|---|---|
| DRT-REC-001, -002, -004 (the `DOOR` flags and sounds, `Open by Default`) | built: `DoorData` and the placement's `ONAM`, per game |
| DRT-STATE-001 (the state from spawn, `Open by Default` spawns open) | built: `attach_door` seeds `TwoStateActivator::is_open` from the default; `GetOpenState` reads it |
| DRT-MOVE-001, DRT-ACT-001, DRT-ACT-005 (the authored `Open` / `Close` clips; an activation toggles the door and a second event during motion is ignored) | built: `door_motion_system` and its `TwoStateTransitionBatch` consumer |
| DRT-SND-001 (open sound as it starts opening, close sound as it starts closing) | built 2026-11-20: `door_sound` picks `SNAM` / `ANAM`, `scripted_sound::play_sound_record` plays it at the door through M44; the loop sound (`BNAM`) is deliberately not played, when it plays being unsourced (#7062). Unit-tested for the pick; the audible path rides the script-sound helper and is unverified live until `door-runtime.sh` |
| DRT-STATE-003, DRT-SAVE-001, -002, -003 (default on re-entry, saved state and restored pose) | built 2026-11-20: a unit test pins the re-entry default (the state is on the placement's entity, the unload despawns it, the next visit seeds `Open by Default`); a restored state over that seed snaps to its pose without animating (`a_door_at_rest_in_a_state_its_pose_does_not_show_snaps`) and `TwoStateActivator` round-trips in the save tests, with no shape change (DRT-SAVE-002). DRT-SAVE-004, the restored collider matching that state, is not pinned yet. |
| DRT-ACT-002, -003, -004 (prompt, lock and the activator's key, `OnActivate` first) | built 2026-11-20: `door_activation_verdicts` sets a `DefaultActivation` verdict on each activation aimed at a door before `two_state_activator_system` reads it. *Refused* when the door is still `Locked` and the *activator's own* inventory has no key (`interaction::key_held_by`; the player's key or pick is settled at the press and has taken the lock off by then), or a script took the default processing over (`default_activation_blocked`); *admitted* otherwise, including a native `Activate`, whose default processing for a door is the toggle. The refusal leaves the event for the scripts, so `OnActivate` still runs. A lock is held against a native activation too (unsourced either way; PRD row 3). An actor's key admits it without unlocking the door for others |
| DRT-MOVE-002, -004, -005 (snap, collision and an obstructed close) | Open in #7059. Moving-node colliders use the existing keyframed physics path. Controller-passage coverage, the snap fallback and the obstruction rule remain pending. |
| DRT-MOVE-006 (behaviour-graph event motion) | Reserved: the census finds no in-cell door using a behaviour graph. |
| DRT-DX-001 (`door.state [entity]`) and the live gate | built 2026-11-20: `door.state` lists state, lock and key, default, flags, motion clips and sounds; `docs/smoke-tests/door-runtime.sh [oblivion\|fnv]` passes live on both and is in the smoke-contract loops: Oblivion `CheydinhalFightersGuild` (an authored-sequence door opens and closes, a level-50 keyless lock stays shut) and `TempleMothCatacombs02` (the Find-route door `00094D23` stays shut without `0009DAC6` and opens for its carrier); FNV `JacobstownLodge` (a door that is `Open by Default` spawns open and goes closed and back, a level-75 lock stays shut). Both report their sounds. Not covered: whether the sounds are audible, a swing door (unsourced, #7062), and a door at rest reads its new state for the frame between the toggle and the clip's start (`two_state_activator_system` runs after `door_motion_system`), so a second activation inside that frame is ignored as mid-motion |
| `docs/smoke-tests/door-runtime.sh` | written 2026-11-20 (`180080de7`; the keyed-door and FNV legs `0be04d94d`): `door-runtime.sh [oblivion\|fnv]`, the live gate of the DRT-DX-001 row above |

## 6. Skyrim and Fallout 4 verification

The 2026-12-01 live runs checked the shared sequence class, the default-open state, and keyless lock refusal. `door.state` includes the base form, clip handles, flags and sound IDs. The fixture test imports and plays the `Open` clip from both installed models. The plugin fixture checks all five flag bits and all three descriptor fields, including `BNAM`.

| Gate | Cell | Sequence door and verified sound descriptors | Keyless door that stayed shut |
|---|---|---|---|
| `door-runtime.sh skyrim_se` (#7060) | `FalkreathJarlsLonghouse` | `000F477C`, base `000C78A3`, open `0003C816`, close `0003C819` | `000F484A`, level 50 |
| `door-runtime.sh fo4` (#7061) | `InstituteFEVLab` | `001D191B`, base `0008158A`, open `000E7587`, close `000E7588` | `00223279`, level 50 |

These gates cover authored sequences. The Phase 1 snap and obstruction work still gates #7057. [Door Runtime PRD §9](../prd/door-runtime.md#9-delivery-sequence).
