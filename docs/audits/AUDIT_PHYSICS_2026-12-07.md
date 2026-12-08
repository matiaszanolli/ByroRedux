**HEAD**: 325a9f05f · **Baseline**: `docs/audits/AUDIT_PHYSICS_2026-11-22.md` (HEAD `a97d2123c`) · **Audited**: all six dimensions (each has commits since the baseline) · **Unchanged since baseline (skimmed)**: `crates/physics/src/{convert,config,ragdoll}.rs`, `byroredux/src/ragdoll.rs`, `crates/nif/src/import/collision/`

# PHYSAL / Physics Audit — 2026-12-07

## Executive summary

| Severity | New |
|---|---|
| CRITICAL | 0 |
| HIGH | 1 |
| MEDIUM | 1 |
| LOW | 1 |

The headline is PHYS-2026-12-07-01: shields worn by NPCs keep their own Dynamic Havok body, so the shield stays where the actor first stood. The code path predates this window. The 2026-09-29 audit saw that NPC gear keeps its `bhk` collision, called it content-dependent and did not file it. This pass measured the content.

Process:
- One auditor, no sub-agents. The engine was not launched.
- Data probes were small throwaway binaries outside the tree, linked against the frozen worktree's `byroredux-nif`, `byroredux-physics` and `byroredux-bsa`.

Tests at HEAD:

| Suite | Passed | Ignored |
|---|---|---|
| `byroredux-physics` | 283 | 0 |
| bin `ragdoll` | 70 | 14 (real data) |
| bin `character` | 71 | 0 |
| bin `locomotion` | 26 | 0 |
| bin `water` | 180 | 4 |

Real-data ragdoll gates, run with `--ignored`: `ragdoll::installed_tests` 9/9 (FO3 and FO4), the Skyrim skeever replay 1/1, and the XRGD censuses (FNV, FO3, FO4, entry counts) all pass.

All six findings of the 2026-11-22 audit are fixed (#7278, #7279, #7280, #7281, #7282, and the `physics.md` stand-in wording).

**PHYSAL verdict**: the three source-boundary seams are still the only per-game branches. `GameKind` / `bsver` do not appear in `crates/physics/`, `ragdoll.rs`, `ragdoll_pose.rs`, `systems/character.rs` or `systems/locomotion.rs`.

**Collision data traced**: Skyrim SE `ARMA` worn models, Oblivion, FNV and FO3 `ARMO` worn models. FO4 and Starfield worn models were not probed.

## Solver invariant matrix

| Invariant | State | Evidence |
|---|---|---|
| Fixed step, accumulator clamp, substep budget | verified | no change to `step`; the new opt-in 60 Hz scheduler (`fixed_simulation.rs`) passes `1/60` per tick and its interpolation is render-only |
| Wake discipline / spawn-asleep | verified | #7278 newcomer latch is set by every registration and taken once per tick |
| Lock order | verified | #7474 diagnostics read one storage at a time |
| Phase order (register, push, buoyancy, step, pull) | verified | `sync.rs` |
| Explosion recovery ladder | verified | `world/recovery.rs` unchanged |
| Teardown / row retirement | drifted for water state | activation and `stand_up` restore the body rows, but not the water contact (PHYS-2026-12-07-02) |
| One physics presence per actor (skeleton bodies or capsule) | drifted | held for the player only (PHYS-2026-12-07-01) |

## Findings

### PHYS-2026-12-07-01: NPC shields keep their Dynamic `bhk` body, so the shield is left behind where the actor first stood
- **Severity**: HIGH
- **Dimension**: Character & NPC Controller (actor collision)
- **Location**: `byroredux/src/npc_spawn/resumable/mod.rs:503`, `:656-674` (`parent_equipment_part` / `parent_part`); `byroredux/src/npc_spawn/loot_appearance.rs:963`, `:1269-1276`; `byroredux/src/scene/nif_loader.rs:1448-1458`
- **Status**: NEW
- **Description**: A shield's worn model is also a world object and carries a Dynamic `bhkRigidBody` on its NIF root node. The NPC equipment load inserts `CollisionShape` + `RigidBodyData` on that node, which is the part root, and parents it to the actor. Nothing removes or keyframes it: `keyframe_live_ragdoll_bones` walks the skeleton map only. The player's two attach paths do strip it (`player_body.rs:396-397`, `loot_appearance.rs:1270-1275`). The next physics tick registers a free Dynamic body, and `pull_dynamic` then rewrites the part root's local `Transform` every frame so that its world pose equals the body's. The body does not follow the actor.
- **Evidence**:
  - Through `import_nif_scene`, root-node Dynamic bodies appear on **23** Skyrim SE `ARMA` models (Iron, Steel, Hide, Imperial, Stormcloak, Daedric, Ebony and other shields, plus one creature prop) and **29** Oblivion `ARMO` worn models (shields), mass 2 to 85. All 23 Skyrim meshes are unskinned children of that node.
  - FNV has one (`dlc04confederatehatgo.nif`); FO3 has none.
  - Skyrim.esm: 426 `NPC_` records have a default outfit that can resolve to a shield (leveled lists included), and 449 carry one in inventory. These are record counts, not equipped actors.
  - Probe: the imported `iron\shield.nif` and `imperialshield.nif` bodies, attached to an actor as `parent_equipment_part` does and driven by the real `physics_sync_system`. The actor walked 500 BU in 5 s; the shield stayed at `(0, 0, 0)`.
- **Trigger Conditions**: Oblivion or Skyrim, any cell with an NPC wearing a shield (guards, soldiers, bandits). Mid-life equips and appearance restores take the same path.
- **Impact**: The shield mesh stays at the actor's first position while the actor walks away. A loose body of up to 85 mass sits there, collides with the player and props, falls once something wakes it, and is a buoyancy target.
- **Related**: #2866 (parent-relative write-back, which is why the part is held at its world pose), #7398 (hand equipment). Separate gap for `/audit-nifal` or `/audit-gameplay`: these meshes author a `Prn` attach bone, and no code reads it, so with the body removed the shield would sit at the actor root instead of on the arm.
- **Suggested Fix**: Strip `CollisionShape` / `RigidBodyData` from every equipment and body-part subtree in one shared helper used by all attach paths, replacing the two player-only copies. The skeleton attach must stay exempt. Pin it with a test that attaches a part carrying a Dynamic body to a non-player actor.

### PHYS-2026-12-07-02: A ragdoll bone's `WaterContact` stays wet for good after the actor stands up
- **Severity**: MEDIUM
- **Dimension**: Water / Buoyancy
- **Location**: `byroredux/src/systems/revive.rs:59` (`stand_up`); `crates/physics/src/water.rs:703` (`clear_stale_water_contacts`) and the target collection in `apply_buoyancy_with_scratch`; consumer `byroredux/src/systems/water.rs:427` (`make_water_interaction_system`)
- **Status**: NEW
- **Description**: The buoyancy scan writes `WaterContact` only for Dynamic rows and for bones listed in a `Ragdoll`. `stand_up` removes the `Ragdoll` and restores keyframed rows, so the bones leave both sets with their last contact in place. Nothing else writes or removes it. A scripted `SetMotionType` from Dynamic to Keyframed or Static on a wet body leaves the same state.
- **Evidence**: Probe with the real `build_ragdoll`, `physics_sync_system` and `remove_ragdoll`: contact `submerged_fraction = 0.495`, waterline `(0,0,0)` while down in water; the same values 10 s after standing up and moving 2000 BU out of the water. The interaction system emits a `RippleEvent` for every contact with a fraction above 0 and below 0.98.
- **Trigger Conditions**: an actor that is knocked down (`PushActorAway`), revived or recovers from essential bleedout in water.
- **Impact**: A ripple event every frame on that water plane, so `water_audio_system` replays the ripple sound on its cooldown at the spot where the actor fell, until the cell unloads. Ripples are chosen strongest-first per surface, so it can also mask a real one. `water.contacts` reports the bone as wet.
- **Related**: #3492, #1531, #7279
- **Suggested Fix**: Reset the contacts of the freed bones in `stand_up` (and on a motion-type change away from Dynamic), or have the scan clear any wet contact whose entity is no longer a target and is not the player.

### PHYS-2026-12-07-03: `phys.shapes` counts the actor stand-in capsule as authored collision
- **Severity**: LOW
- **Dimension**: Queries & Diagnostics
- **Location**: `byroredux/src/npc_spawn/fallback_physics.rs:108-140` (`install_fallback_actor_collider`); `byroredux/src/memory_report/collision.rs:33`, `:71`
- **Status**: NEW
- **Description**: The census prints `authored = CollisionShape rows - SynthesizedCollider rows`. Only the two fallback spawners in `cell_loader/spawn.rs` add the marker. The stand-in capsule given to an actor with no bone collision is also an engine fallback (`FallbackActorCollider`) and is counted as authored. MRS-TEL-004 asks for "authored versus fallback colliders".
- **Evidence**: `install_fallback_actor_collider` inserts `CollisionShape`, `RigidBodyData`, `ActorBoneCollider`, `ActorColliderOwner` and `FallbackActorCollider`, and no `SynthesizedCollider`.
- **Trigger Conditions**: a cell with actors whose skeleton authors no bodies (FO4 and similar).
- **Impact**: The diagnostic overstates authored collision by one per such actor. No runtime effect.
- **Related**: 0def84e78
- **Suggested Fix**: Insert the marker in `install_fallback_actor_collider` and widen the marker's doc, which says "from render geometry".

## Checked, not filed

- **River ripple heading under a gusting wind** (`water.vert` and `authored_wave_height_over_bed`): the heading is still `normalize(authored + wind)` and the phase is `dot(absolute position, heading)`, so far from the origin a small wobble moves the crest a lot. This is recorded as "not fixed here" in the closing comment of #7563 and has no open issue. The visible size on real river records was not measured. Owner: `/audit-exterior`.
- **#7454 settle sweep sliding back down a ramp**: it cannot, since the slide angle is 70 degrees against a 50 degree climb limit.
- **#7279 rescan filter**: the only contact producers are the scan and the player controller, whose row is `CharacterKinematic`.
- **FO4 XRGD zero-offset tail** (`38e7304a9`): applied on the two FO4 mapping branches only.
- **`room_around` VATS probes** (#7725): the target's stand-in capsule and bones are masked by the solid filter.
- **Get-up ground ray** (`knockdown.rs`, starts 64 BU above the ragdoll centre): could land on low furniture; no case established.

## Known-open register (this pass)

- Unchanged and still open: #6048, #6065 (the zero-offset-tail poses now resolve), #6632, #6677, #7458.
- The register in the skill needed no correction.
- Skill drift for `/audit-sync`: Dim 2 and Dim 4 `Paths` omit `byroredux/src/fixed_simulation.rs` and `byroredux/src/input_actions/replay.rs`; Dim 4 omits the equipment attach paths, where PHYS-2026-12-07-01 lives.

Publish with `/audit-publish docs/audits/AUDIT_PHYSICS_2026-12-07.md` (labels `physics`; `water` for -02; `game:skyrim` and `game:oblivion` for -01).
