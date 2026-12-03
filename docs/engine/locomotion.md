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
| V6, V7, V9 | The census establishes named files. Standing, stair and slope blends, Fallout 4 vault state entry and its sideways and backward gait selection need graph traces. A filename alone cannot settle any of these. |
| V8 | A climb idle's hand path and root curve must be compared with multiple target anchors. File presence establishes that a candidate exists. |
| V10 | The Fallout KF census shows authored `Blend` keys. The GECK text-key reference gives 30 units per second and first-step foot markers. The kNVSE default for a call lacking both ease-in keys does not establish the vanilla missing-key rule. Oblivion's units and missing-key rule stay open. [GECK text keys](https://geckwiki.com/index.php?title=NiTextKeyExtraData), [kNVSE ActivateAnim](https://geckwiki.com/index.php?title=ActivateAnim) |
| V12, V13, V14, V15 | Per-title original foot IK, ledge response and first-person pose, acceleration/braking, and non-lethal reaction need original-game measurements or format-backed source evidence. |
| V16 | The census resolves humanoid and horse chains and reports the unresolved families. The name-and-height rule does not establish a chain for those families. |
| V17 | The Fallout 4 rotation-jump list needs comparison with the original spline control points before it can be used to set a switch bound. |
| V19, V21, V22, V24 | Clip translation data documents pose motion. Capsule-driving spans, precisely which poses play during a switch, turning rates and runtime route displacement need additional evidence. |
| V20 | The legacy NIF layout carries angular limits. Establishing whether PHYSAL can drive a joint without an authored motor is a separate implementation and verification task. [NIF constraint format](https://github.com/niftools/nifxml/blob/develop/nif.xml) |
| V23 | Controlled walking experiments include a 10% grade (about 5.7°). This is a measured condition, with no maximum implied. The original games' tilt and walkable slope still need evidence. The owner fixes the game limits before Phase 5 tuning. [Equine treadmill experiment](https://doi.org/10.1111/j.2042-3306.2010.00222.x) |
