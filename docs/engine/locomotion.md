# Character locomotion

[Character movement requirements](../prd/character-movement.md) · [Phase 0](https://github.com/matiaszanolli/ByroRedux/issues/7436) · [Clip census](locomotion-census.md)

## Data ownership

Resolve the skeleton family, graph, clip paths, and movement units at asset
translation. A locomotion set describes a family in the loaded game and
includes the idle, directional gaits, starts, stops, reversals, turns, airborne
phases, sneak variants, grades, traversal, and reactions. Archive layering
continues to choose clip overrides. Runtime systems take the resolved set and
its source metadata. The capsule and animation clocks use the same elapsed
simulation ticks after Phase 1.

Build a derived record when a set's clip is imported. Bind leg chains against
the same skeleton and binding used for pose sampling. Store plant intervals
with provenance, phase only for cyclic motion, a distance curve only when
the source supplies displacement, and capsule-driving spans with their origin.
Preserve the imported pose, annotations, and extracted motion. A skeleton or
clip replacement invalidates the dependent record. Derived records live in
the session and are rebuilt from the user's archives on load.

Use a verified touchdown label where its gait and foot agree with the
reference contact windows. Derive lift-off from foot motion. New Vegas's
four contrary gaits use the derived contact route. Skyrim horse group labels
narrow the search to a leg pair and the individual contact still comes from
the hooves. The reference instrument measures the interval to the named
foot's landing. The window tolerance belongs to the PRD. [Footfall census](locomotion-census.md#footfall-labels-against-foot-contact)

Havok graph actors keep the graph's choice of pose. Gait selection for those
actors writes resolved variables and events, then observes the chosen clip.
The graph's transition data comes through its decoded transition effect.
KF transition data comes from the clip where supported by the corresponding
format evidence. Durations chosen by ByroRedux are reported as engine choices.

### Reference contact windows

The independent `locomotion_census --contact <game> <humanoid|horse> <cyclic clip path>`
tool reads a clip and skeleton from the local archives. Pose the clip at a
nominal 60 samples per second and measure the contact bones in world space,
including clip travel when readable. A leg is low when an ankle, toe or hoof
lies within 20% of that leg's largest lift range above the bone's lowest
height. When the clip supplies displacement, require the same bone's
horizontal speed to stay within 35% of the clip's mean horizontal speed.
The instrument labels height-only measurements when no travel is readable.
Skip static traces whose largest lift range is no more than 0.5 units.
Fill swings shorter than three samples, then discard plants shorter than
three samples, counting runs across the loop seam. Report half-open windows
from the first planted sample to the first swinging sample. A missing
window on any leg fails the measurement. The instrument stays independent
of the runtime plant detector. The command emits a local TSV with leg name,
touchdown time, lift-off time, seam crossing, and the rule used.

```bash
cargo run --release -p byroredux-nif --example locomotion_census -- \
  --contact 'Fallout New Vegas' humanoid meshes/characters/_male/locomotion/male/mtforward.kf
```

### Opt-in fixed scheduler

`BYROREDUX_FIXED_SIMULATION=1` opts into the 60 Hz gameplay scheduler. It
banks elapsed time below one tick, runs at most five catch-up ticks per
frame, and logs every whole tick dropped above that cap. Each simulation
tick sees the same `DeltaTime` and advances `TotalTime` once. The VATS
and menu paths keep their zero-time service. The engine reports total
completed and dropped ticks at shutdown.

Set the option when running `p1-character-traversal.sh <game> --simulated-time`
to route S7's timed holds through the fixed scheduler. The app still services
cell loads and streaming between rendered frames.
Camera extraction blends the previous and latest tick positions using the
remaining fraction of a tick. It reads the current tick's camera orientation.
The view snaps at camera cuts and deferred pose changes. VATS uses its own
camera clock. Actor interpolation, tick-indexed load and input replay, and
the full S1/S9 acceptance checks remain Phase 1 work.

## Fallbacks by need

These are the fallbacks when a need is Unserved. The runtime diagnostic
reports the need, source where applicable, and the reason for the fallback.
Phase 0 records the existing behaviour and the phases that will add a pose.

| Need | Fallback | Reason to report where it applies |
|---|---|---|
| Idle | Keep the retained idle or the skeleton's rest pose if it has no playable idle. | `no clip` or `no reader` |
| Gait | Keep capsule motion and the available walk pose. Skyrim's walk clip can still play at an engine-selected capsule speed where displacement cannot be read. | `no clip`, `no reader` or `no displacement source` |
| Start | Switch to the available moving pose as movement starts. | `no clip` or `not built` |
| Stop | Switch to the available idle pose as movement stops. | `no clip` or `not built` |
| Reversal | Apply the normal controller response to the new direction and keep the available gait pose. | `no clip` or `not built` |
| Turn | Change capsule heading using the controller and let the existing pose source follow the body. | `no clip` or `not built` |
| Airborne | Keep the controller's jump, fall and landing behaviour and the available pose. | `no clip` or `no reader` |
| Stance | Keep the stance and speed rules in Sneak and Detection. An absent sneak variant keeps the available pose. | `no clip` or `no reader` |
| Grade | Keep the controller's step and slope behaviour and play the sampled animation. A foot beyond surface reach keeps the sampled pose. | `no leg chain`, `no clip` or `not built` |
| Traversal | Keep ordinary jump and movement. | `no clip`, `no reader` or `not built` |
| Reaction | Keep the sampled pose and existing death and knockdown ragdoll paths. | `no joint data` or `not built` |

## Tick and pose boundaries

The default scheduler advances the player controller and NPC movers once per
frame. The Phase 1 design moves gameplay inputs, movement, and all state that
feeds the next tick to a 60 Hz clock. Stage held player actions until they change.
Retain ordered input edges until a tick consumes them once. The tick driver
owns the accumulator and drop counter. Simulation drops whole ticks for every
participant together and records the loss in the replay. Interpolation presents
the previous and latest tick states without feeding any result back into the
simulation.

Sample the selected pose before using it to pose movement-blocking colliders.
Only an authored or explicitly classified capsule-driving span proposes root
displacement. The KCC checks that proposal against collision geometry. The
transition, warp, foot, hand and reaction layers then consume immutable tick
inputs and write the output pose. Hit colliders use that output on the tick.
Off-screen skips can apply to presentation work after the tick-owned hit
pose is resolved. A later animation owner such as a script, furniture or a
ragdoll retains its turn and playback authority.

The [Debug CLI](debug-cli.md) owns Phase 1's `byro-dbg input.replay <manifest>`
surface. The CLI will read the manifest and pass the replay to the engine.
One manifest gives the start fixture, ordered plugin profile, seeds and a
sequence of canonical player actions and load or streaming events indexed by
tick. Apply that sequence before the normal movement system for each tick.
Render grouping is a separate driver parameter. At the same tick across
runs, compare stable actor IDs, capsule transforms and MOT-SIM-002 state.
Report dropped ticks and the first differing tick. The existing `input.hold`
uses rendered frames and cannot supply this input surface.

## Traversal and saved state

Test reach, the far-side standing volume and approach clearance against the
same collision geometry used by the controller. Refuse without clearance.
An accepted request supplies a start support point, landing point and the
anchored authored or adapted motion. Check the controller displacement at
each tick and use normal trigger handling along that swept path. A lost
support, death or knockdown releases the traversal and lets the normal fall
or ragdoll owner take over. First-person presentation samples the selected
clip's camera or hand track. Disable traversal until the quest-route check
in MOT-TRV-006 has run under the owner's default rule.

Save the last validated standing support pose through M45's existing player
pose field when saving in mid-traversal. Restore that pose and start in the
ordinary controller state. The transient progress, obstacle anchor, foot
locks, and reaction offsets need no save fields for MOT-TRV-008. Phase 6
must verify that the serialized pose and cell still describe a supported
standing location, including after a live load.

## Physical reaction dependency

PHYSAL supplies joint limits, motor capability, and the handoff to a full
ragdoll. The movement layer can submit a bounded upper-body impulse and
blend the resulting pose back toward the sampled pose. Capsule and package
motion remain on their ordinary paths. Oblivion's legacy constraint format
carries no authored motor target, so motor-driven reaction capability remains
unverified for its rigs. The Phase 7 baseline needs a PHYSAL active-motor
slice with a per-joint capability query and a simulated test for death during
a partial reaction. [PHYSAL active ragdoll](https://github.com/matiaszanolli/ByroRedux/issues/7712) · [NIF constraint format](https://github.com/niftools/nifxml/blob/develop/nif.xml)

## Baseline and acceptance routes

The [baseline report](locomotion-baseline.md) records the measurements from
the current per-frame engine. Run `docs/smoke-tests/mot-locomotion.sh <game>`
to repeat the player leg. It uses the named start from the baseline report,
samples `player.status` before and after two opposing 24-frame holds,
and saves the samples and build revision in `results.json`. The Phase 1
baseline instrument `player.motion.trace` records the controller's requested
horizontal displacement, the capsule positions before and after collision,
and both frame and controller durations. The driver reports when motion
first reaches 90% of the requested speed along the requested heading on the
dry route. This is a live rendering baseline with frame-counted input.
`mot-locomotion.sh <game> <repetitions> --pose` pairs an idle trial with a
right-strafe trial from the same standing pose. Each probe presents a
common starting frame, then advances the current per-frame scheduler once
per draw at a diagnostic 1/60 s. The reported distance is the largest
separation between matching skinned bone origins submitted for raster
draw, with the capsule translation removed. The comparison uses joints
present in every frame of both trials and also reports the total observed
joint count. Differing starting poses and frames that fail to present
invalidate the pair. The curves give the pre-tick values for choosing the
PRD threshold.
Phase-exit reports
go under `docs/audits/` as `MOT_phase<N>_<commit>.json`, with aggregate metrics
and reproducible route metadata. Shipped clip keys and motion curves stay in
the user's installation.

S7 follows the P1 door and streaming route. The pre-tick baseline uses
`p1-character-traversal.sh <game> --simulated-time` and `input.hold.sim`.
Each requested hold runs at 1/60 s per scheduler update through ordinary
input bindings. The report saves the completed holds and samples positions,
grid coordinates, and ground state at settled waypoints. The Phase 1 replay
driver will retain these route observables when running independent simulation
ticks. Keep the existing P3, package procedures,
eat/sleep, Oblivion package and Skyrim ambient legs and record their
individual results. This player baseline does not measure S1 or S9 determinism.

## Phase 0 evidence

The pending source and original-game checks are tracked in [#7713](https://github.com/matiaszanolli/ByroRedux/issues/7713).
The PHYSAL dependency [#7712](https://github.com/matiaszanolli/ByroRedux/issues/7712) tracks V20.

| Verify | Result |
|---|---|
| V1, V2, V3, V5, V11, V18 | The checked-in census regenerates from the installed games. It covers label timing, readable displacement, Skyrim LE, ground-height clip endpoints and available first-person tracks. |
| V4 | `meshes/animationdatasinglefile.txt` in both Skyrim editions matched the published layout end to end. LE has 327 indexed projects and 39 motion blocks. SE has 429 indexed projects and 49 motion blocks. `MT_WalkForwardSlow`, `MT_WalkForward` and `MT_WalkForwardFast` share a motion index within `DefaultMale.txt` (965 in LE, 1100 in SE). The index refers to the character file's animation list, so resolve it within its character project and binding. The runtime reader belongs to Phase 1. [Format and emitter](https://github.com/bryantmh/tes4skyrim/blob/master/asset_convert/havok/animation_data.py) |
| V6 | **Settled — gap declared.** No actor slope/stair clips found in census. SSE behavior terms: no actor locomotion slope/stair/uphill/downhill/incline/grade names; only object stairs (`dweretractablestairs`, `apostairanim`) and pitch variables (aim/flying). FO4 terms: `bCCOnStairs` variable exists but used only in death expression `FlailDeathAnim if (bCCOnStairs==1 || bCCSupport!=1)`; no slope/stair actor clips/states found. `locomotion_8wayblend` has Direction/Speed blender with no slope/stair children. |
| V7 | **Gap declared.** FO4 vault clips exist in archive (`RifleCoverCrouchedLeftVault`, `RifleSneakVault`, `RifleIdleReadyKneelRightVault48/64/80` etc.) but NO vault clip is referenced in any decoded behavior graph state. Vault variables (`fVaultDistance`, `fVaultHeight`) and events (`sneakVault64`, `coverVault`, `vaultEnd`) declared in `weaponbehavior.hkx`, `raiderrootbehavior.hkx`, injured wrappers, but no state/transition consumes them. Graph state that plays vault clips unknown. Local CK wiki lacks vault animation page. |
| V8 | **Settled — gap declared.** FNV climb idles have substantially different root paths: trench wall (NonAccum 0,66,0→4.1,137.4,-22.8), half door (stationary), window (backward 120 units), cliff canyon (321,1259,-25). Hand positions constant at (18.1,0,-0) relative to body in all clips. Clips are anchored to specific geometry and would not survive re-anchoring without modification. |
| V9 | **Settled.** FO4 `locomotion_8wayblend` is an 8-direction parametric blender (Direction [0,1], Speed) with children for all 8 directions including backward/left/right strafing. Unarmed backward/strafe clips exist in archive (`Animations\1HM\WalkBackward.hkt`, `WalkLeft.hkt`, `WalkRight.hkt`, `WalkForwardLeft.hkt`, `WalkForwardRight.hkt`, `WalkBackwardLeft.hkt`, `WalkBackwardRight.hkt`) selected by graph's Direction/Speed parameters. |
| V10 | **Partially settled — gaps declared.** KF `Blend` keys exist in FO3/FNV (e.g., `Blend: 9` at t=0.033s, `Blend: 6` FNV forward) but NOT in Oblivion or Skyrim. CS wiki calls `Blend: 9` "unknown". GECK wiki doesn't specify units. kNVSE default for missing keys doesn't establish vanilla rule. `m:L`/`m:R` keys mark left/right first-step markers. GECK text keys document "30 units per second" for transition speed. **Oblivion units and missing-key rule: GAP.** |
| V12 | **Gap declared.** No foot IK settings in GMSTs. Skyrim/FO4 CK wiki mentions `SetFootIK` debug command only. No per-title original foot IK evidence found. |
| V13 | **Gap declared.** No ledge behavior evidence in GMSTs, wiki, or data. |
| V14 | **Partially settled — springs GAP.** GMSTs: Oblivion `fMoveRunMult=3`, `fMoveCharWalkMin=90`, `fMoveCharWalkMax=130`; FNV `fMoveBaseSpeed=77`, `fMoveRunMult=4`, `fMoveSneakMult=0.57`; Skyrim/FO4 `fMoveCharWalkBase=100`, `fFastWalkInterpolationBetweenWalkAndRun=0.1`, `fJogInterpolationBetweenWalkAndRun=0.65`. No explicit acceleration/braking spring settings found. |
| V15 | **Gap declared.** Skyrim/LE: `fStagger*` GMSTs (`fStaggerBlockAttackMult=-0.0001`, `fStaggerMassOffsetBase=2.1`, `fStaggerPlayerMassMult=2.5`). FO4: `fBumpReactionIdealMoveDist=128`, `fBumpReactionMinMoveDist=75`. No evidence of partial physical reactions (torso/arm) in data. |
| V16 | **Partially settled.** The [census](locomotion-census.md#creature-leg-chains) rule (a bone named for a foot, toe, hoof, paw, finger or claw in the bottom 15 % of the bind pose) resolves 138 of 224 skeleton rows to 2, 4, 6 or 8 legs; 9 rows give another even count and 8 an odd one, which the census says need a look by hand. It finds no leg in 69 rows, 52 distinct families (several appear in more than one game). Re-read from the skeletons on 2026-12-15 (`locomotion_census --rig <game> <path>` lists each one's bones and bind heights), those 52 split three ways. **No bone named for a leg, knee or foot (20 families, plus `eyebot`'s Fallout 4 rig): nothing for the rule to find.** What they carry instead is arms, tails, fins or nothing limb-like (a turret, a light, a swarm): `boxtest`, `dlc01/handycreateabot`, `dlc02/netch`, `dlc04/bloodworm`, `dlc04/swarm`, `icewraith`, `minisentryturret`, `nvfestus`, `nvpenthouemaincomputer`, `nvsporeplant`, `nvtumbleweed`, `nvvoid`, `robot`, `sentryturret`, `slaughterfish`, `stingwing`, `vertibird`, `willothewisp`, `witchlight`, `zaxeye`. **Leg-named bones but no foot-named bone (14 families): legs the rule cannot place**, because it needs a foot-type name: `bloatfly`, `chaurus`, `dlc01/chaurusflyer`, `dlc03/fogcrawler`, `dlc04/cavecricket`, `dwarvenspider`, `mirelurkking`, `mosquito`, `nvcazadores`, `nvmantis`, `nvmrhouse`, `nvraven`, `radroach`, `yaoguai`. **Foot-named bones, none in the bottom 15 % (18 families, including `eyebot`'s Fallout 3 and New Vegas rigs): the lowest one sits this far up the bind height**: `nvsecuritron` 18 %, `hunger` 20 %, `wraith` 20 %, `elytra` 25 %, `dlc03/hermit` 31 %, `giantant` 31 %, `mirelurk` 35 %, `dlc02/dwarvenballistacenturion` 39 %, `dlc02/hmdaedra` 52 %, `sentrybot` 53 %, `ghost` 59 %, `dwarvenspherecenturion` 62 %, `mirelurkqueen` 64 %, `wisp` 64 %, `mudcrab` 65 %, `eyebot` 70 %, `blowfly` 72 %, `mistergutsy` 72 %. Whether each walks is not settled: a raised claw or finger can be the only foot-named bone, and a creature that floats has none near the ground. The last two groups, 32 families, need a hand-written chain or another rule before MOT-LEG-001 uses them. |
| V17 | **Gap declared.** `clip_census_ba2` flags 1,712/13,989 FO4 clips (12.2%) with quaternion dot < 0.8 between consecutive **expanded samples**. Raw spline control points not compared; could be decode fault (quaternion double-cover) or authored motion. Control-point comparison needed. |
| V19 | **Gap declared.** No marker in KF format for capsule-driving spans. FO3/FNV `Blend` keys at various times (climb clips at 3.8s, 4.7s, 16.3s); Oblivion has none. No engine code reads `Blend` for capsule drive. Engine choice needed. |
| V21 | **Partially settled.** FO3/FNV: GECK wiki confirms "two animations blend together... both play simultaneously during transition period". Skyrim/FO4: HKX graphs have transition effects with blend durations (FO4 `mtbehavior`: walkStart/runStart 0.5s, idleStop 0.3-0.5s, TurnStop 0.2s, jumpLand 0.1s). **Oblivion: GAP** — no evidence in CS wiki or KF data. |
| V22 | **Partially settled.** Skyrim/LE/FO4: `fActorDefaultTurningSpeed=6.2832` (360°/s), `fFlyingActorDefaultTurningSpeed=1.5708` (90°/s). **Oblivion/FO3/FNV: GAP** — no `fActorDefaultTurningSpeed` GMST found. |
| V23 | **Gap declared.** Treadmill study: 10% grade (~5.7°) measured, maximum open [DOI](https://doi.org/10.1111/j.2042-3306.2010.00222.x). No horse-specific slope/tilt GMSTs. No walkable slope or max tilt documented in wiki. Skyrim horse has `FootFront`/`FootBack` labels but no slope limit. |
| V24 | **Gap declared.** No evidence in GMSTs/data whether NPCs move by clip root motion or set speed. Skyrim/FO4 behavior graphs use extracted motion when `bGraphDriven`/`bAnimationDriven` set; AI movers default to 100 units/s. |
| V20 | The legacy NIF layout carries angular limits. Establishing whether PHYSAL can drive a joint without an authored motor is a separate implementation and verification task. [NIF constraint format](https://github.com/niftools/nifxml/blob/develop/nif.xml) |
