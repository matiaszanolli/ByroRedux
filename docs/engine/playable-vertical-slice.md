# Playable Vertical Slice

**Status:** complete — P0–P5 closed (started 2026-08-09; P5 hardening gates
landed 2026-10-01). Follow-on work continues under the standard roadmap
priorities; this document is the record of what each phase proved.

This plan defines the shortest route from “loads and renders Bethesda content”
to “can be played as a game.” It is intentionally narrower than full engine
parity: one curated Skyrim SE route must work without debug-console assistance
before compatibility breadth or further renderer polish can take priority.

## Mid-term outcome

The reference slice starts in a Skyrim SE interior, lets the player walk to and
activate a door, transitions to the exterior, completes one small authored
objective involving an NPC or activator and one hostile encounter, changes
inventory/equipment, saves, exits, reloads, and continues from the restored
state.

The slice is “playable” only when all of these gates hold:

1. Normal keyboard/mouse input is sufficient after launch; `byro-dbg` is not
   required to move, interact, fight, navigate UI, or save/load.
2. Character movement, collision, camera, activation, and interior/exterior
   transitions survive a 30-minute session without a soft lock or falling out
   of the world.
3. One authored quest/objective path advances from world actions and presents
   enough dialogue/objective feedback for the player to understand the next
   action.
4. One combat loop supports attack, hit, health, death, and loot. One weapon
   family is sufficient for the gate; breadth follows after the slice closes.
5. Inventory/equipment changes, quest state, world-reference state, player
   pose, and current cell survive save → process exit → reload.
6. The reference path has an automated smoke script plus a written manual
   visual/input checklist. Vulkan validation remains clean in a debug run.

## Execution order

### P0 — Input and world interaction

Goal: the player can discover and activate one canonical target without a
console command.

- Keep physical device state at the platform edge; expose stable gameplay
  actions with held/pressed/released semantics and runtime bindings.
- Select exactly one camera-forward interactable within a bounded reach.
- Emit canonical `ActivateEvent` markers so package, script, and player-driven
  activation share one consumer path.
- Route XTEL doors through the existing deferred cell-transition orchestrator.
- Present a minimal native `[E] Open/Activate` HUD prompt.
- Add occlusion and collider-to-reference resolution once the first real-data
  smoke identifies the required collision ownership mapping.

**Closed 2026-08-10:** [`p0-door-interaction.sh`](../smoke-tests/p0-door-interaction.sh)
passes the production Bannered Mare exit route: camera-forward XTEL target →
native `[E] Open` prompt → one bound E-key edge → canonical `ActivateEvent` →
deferred arrival in `WhiterunWorld (6,-2)`. The smoke exposed one real-data
lookup gap: exterior destination doors stored in worldspace persistent CELLs
were absent from `cell_for_refr_form_id`; persistent references now map to
their authored exterior grid, including floor-correct negative coordinates.
The existing `PhysicsSourceForm` collider ownership path passed the fixture's
line-of-sight gate without further correction.

### P1 — Reliable character control

Goal: walking around the reference route is boringly reliable.

- Migrate movement/jump/sprint from raw `KeyCode` checks to the action layer.
- Add mouse-button and gamepad physical sources without changing gameplay
  consumers.
- Pin character spawn, floor recovery, slopes, stairs, door thresholds, and
  cell-transition placement in the reference interior/exterior pair.
- Add pause/input-focus semantics so native UI, Scaleform, and gameplay never
  process the same input event.
- Record a deterministic traversal smoke: spawn → walk route → cross door →
  cross exterior cell boundary → return.

**Current state (2026-08-16):** character and fly-camera WASD, jump/ascent, and
sprint/boost consumers read `ActionState`; fly-camera Q descend remains a
debug-only physical axis. The action snapshot refreshes once in `Stage::Early`
and is shared with `Stage::Update` interaction, preserving one-frame edges.
Regression tests pin remapped movement actions and focused-UI transfer clearing
world keys/cursor capture into release-only action edges. The native Escape
menu now owns pause/focus/cursor transfer, Shift is the default sprint/boost
binding, Q is fly-camera descend, and settings-backed key rebinding swaps
collisions without losing an action. Mouse sensitivity and invert-Y apply live
and persist with the rest of the universal registry.

The deterministic character gate now passes via
[`p1-character-traversal.sh`](../smoke-tests/p1-character-traversal.sh): the
real capsule walks away from and back to the Bannered Mare threshold, activates
both sides of the XTEL pair, crosses `WhiterunWorld (6,-2) → (6,-3) → (6,-2)`
through live collision/streaming, and returns grounded to the interior. The
smoke's bounded holds resolve through live bindings, its look fixture writes
the normal mouse-look accumulator, and no camera/body teleport participates in
the route. Door transitions now honor an explicit `--radius`, allowing the gate
to retain a radius-1 exterior ring. Gamepad physical sources remain open; they
are a follow-on, not a P1 blocker (the slice as a whole closed 2026-10-01).

#### Live-environment recheck (2026-09-16)

The absence of `/dev/dri` inside the coding sandbox is **not** evidence that
this host cannot run the engine. An approved outside-sandbox `vulkaninfo
--summary` identified the RTX 4070 Ti (NVIDIA 580.178.04), working display
access, and the validation layer. After rebuilding both release binaries from
the current worktree (HEAD `2e2f40b23` plus local changes), the existing P1
gate ran under `xvfb-run -a`, with isolated debug port 19876.

FNV remains **FAIL**: startup, Character mode, grounding, the door prompt,
and the 120-frame forward input countdown all completed, but walking did not
leave the door's interaction volume. The initial bench eye position was
`(536.001, 3575.700, -472.000)`; after the hold the body was
`(547.02, 3523.70, -507.53)`, grounded, with door entity 792 still selected
at distance zero. Failure artifacts are retained locally at
`/tmp/byro-p1-traversal.ozRSGf`. This run does not prove the historical
fall-through-floor arm fixed or still present: it stopped before that arm.

The fixture camera was not applied. P1 passes `--camera-pos=...` and
`--camera-forward=...`, while `parse_string_arg` intentionally accepts only
space-separated values. Its warning is hidden by this gate's log filter.
Independently, `plan_character_spawn` prefers the first eligible door and a
64-BU nudge toward the aggregate static-collider AABB centre over the camera
column. Thus correcting argument spelling alone does not establish valid
character placement. The next movement fix must verify actual capsule
placement and clearance, then rerun the unchanged walk/transition assertions;
these observations are not a reason to weaken the gate.

The Skyrim SE control also **FAILS**, later in the route: interior walk-away
and return, the outbound XTEL transition, and both exterior boundary crossings
`(6,-2) -> (6,-3) -> (6,-2)` passed. All intermediate return-road waypoints
completed, but the final reverse-door approach exhausted twenty 30-frame
backward holds at `z=7356.99`, short of the required `z>=7670`, while remaining
grounded. Artifacts: `/tmp/byro-p1-traversal.GpvgyI`. This supersedes the older
green P1 result for the current worktree; the cause of that final obstruction
is not yet isolated (collision versus fixture trajectory/overshoot or input
drift). In particular, an intermediate blocked sample still had yaw/pitch
`0/0`, but the final retained status had `69.8/8.7` despite `run_hold` reseeding
look before each segment; the virtual display does not by itself prove input
isolation. Both
smoke processes exited with status 1 and cleaned up their engine processes;
neither was abandoned on an observation timeout. No panic/VUID/error-pattern
matches appeared in their retained logs, but these were release runs, not the
required validation-enabled debug run or 30-minute soak.

The follow-up input audit found and fixed a separate focus-lifecycle defect:
`WindowEvent::Focused(false)` now releases held keys/buttons, debug input,
and cursor capture before any native or Scaleform menu can consume the event.
Raw device mouse motion now requires both actual window focus and gameplay
capture, and closing a menu cannot recapture an unfocused window. Refocusing
alone does not recapture the cursor; a gameplay click does. Tests cover the
focus/capture combinations, idempotent release, held mouse-button cleanup,
and unchanged sensitivity, inversion, and pitch clamping. All **2,193 engine
tests passed** with lock-order checking (34 ignored). This fixes the Alt-Tab
input contract; it has not yet been verified with live OS focus changes and
does not establish the cause or resolution of either traversal failure.

The FNV collision follow-up reproduced a concrete startup defect: after its
inward probe failed, the door fallback accepted floor at `y=3455.7` directly
under the door pivot `(536,3460,-472)`. A downward cast with penetration
continuation could find that floor despite the final capsule intersecting the
door panel. Floor support alone was not a valid spawn certificate.

Door-local floor probes now also check final capsule clearance with the same
solid-world query filters, including kinematic architecture and excluding
sensors/live actor bones and the caller's excluded player body. If both normal
columns fail, startup tries eight directions at 64 and 128 BU, retaining the
collision-ready exterior-cell boundary. The wide door-column fallback also
checks clearance. Tests reproduce the occupied-column floor hit, reject it,
find a clear nearby candidate, retain self-exclusion/filter behavior, and
reject candidates outside the foreground cell. **2,195 engine tests** passed
with lock-order checking (34 ignored); **170 physics tests** passed.

The rebuilt live FNV probe selected `(472.29,3523.70,-465.90)` instead of the
door pivot. After the same 120-frame forward hold, the capsule reached
`(444.83,3539.20,-595.77)`, grounded, and `interaction.status` reported
`target=none prompt=none`. Startup/bench logs are retained at
`/tmp/byro-spawn-check.HFXOUI`; the pre-fix comparison is at
`/tmp/byro-spawn-diagnosis.8CZV3E`. This verifies escape from the original
blocked spawn, not the complete cross-cell route or a general safe-spawn proof.

The unchanged full FNV P1 gate subsequently passed walk-away, grounded return,
prompt recovery, and bound activation. Its selected first door (entity 792,
source collider form `00108BD6`) actually leads to WastelandNV `(-17,1)` at
Z-up `(-67452,4900,8352)`, and that transition completed. The fixture instead
expects exit `0010618E` to `(-17,0)`. This exposes the previously noted ignored
fixture pose/first-door selection mismatch after the movement obstruction was
removed. Do not change the expected grid to paper over it: the intended route
must first select its authored door, then pass its original boundary/return
assertions. This run's artifacts are `/tmp/byro-p1-traversal.0RNNYp`.

Explicit startup poses now take precedence: in Character mode,
`--camera-pos x,y,z` supplies the eye position and fixes the capsule's XZ
column. A bounded capsule probe near the expected feet finds clear walkable
floor, rather than choosing the first door or raycasting onto the roof.
An unsupported requested column fails the automatic Character-mode gate;
`--player` still explicitly forces the capsule at that requested eye position.
Default startup without a position override retains the door-search ladder.
Three regression tests cover competing doors, an unsupported column, and a
roof above the intended floor; the full engine suite passed **2,198 tests**
with lock-order checking (34 ignored).

P1 now passes camera arguments in the CLI's supported space-separated form.
The live FNV rerun passes interior walking/return and reaches the intended
WastelandNV `(-17,0)` exit. It then fails the outbound exterior leg: twenty
30-frame forward holds leave the grounded player at
`(-67762.86,8451.60,-3593.49)`, yaw/pitch `0/0`, short of `z<=-4150`.
Artifacts: `/tmp/byro-p1-traversal.wC6ts4`. The fixture's straight exterior
line was derived from grid arithmetic, not a measured walk around authored
obstacles; collision and route geometry now need inspection at this position.
The wrapper exited 5 after its own temporary-directory cleanup warning;
the smoke reported the traversal failure, and port 19876 was verified free.

`scripts/check-playable-smoke-contracts.sh` now pins the supported P1 argument
spelling and passes. Its stale Battleaxe assertion was also updated to the
fixture's already-existing War Axe leaf after rerunning the installed Skyrim
master's `probe_combat_fixture`: `000236A5` (Greatsword, 17 damage) and
`0002C672` (War Axe, 9 damage) are emitted; the selected reference `000383F7`
still has base `000E9895`, Health 50, and the Greatsword. No gameplay gate or
destination assertion was relaxed. Skyrim traversal, full FNV traversal, the
debug-validation run, and the 30-minute soak remain unclosed.

The subsequent FNV road-route recheck **passes the full P1 gate**. Live
inspection confirmed the arithmetic northward leg walked into the saloon
and neighboring buildings. The fixture now backs into the road, walks west
across `(-17,0) -> (-18,0)`, returns across the same boundary, and approaches
the same authored saloon entrance. No collision bypass or movement teleport
was added. The fresh automated run reached outbound `x=-69908.54`, inbound
`x=-67907.29`, entrance alignment `x=-67747.62`, and final approach
`z=-3457.17`; grounded checks, both bound door activations, correct interior
return, exactly two activations, and two streaming crossings all passed.
The command was `BYRO_DEBUG_PORT=19876 BYROREDUX_SMOKE_TIMEOUT=90 xvfb-run -a
bash docs/smoke-tests/p1-character-traversal.sh fnv`, exiting 0 with 3,149
source-cell entities. The smoke-contract checker also passed. This supersedes
the FNV P1 failures above, but is a release traversal check, not evidence of
debug-validation, long-soak, quest/dialogue, or all-game playability closure.

The immediate Skyrim SE control rerun also **passed the full P1 gate** with
the unchanged Skyrim route: both streaming crossings, final reverse-door
approach (`z=7797.21`), bound return activation, and grounded interior return.
The same command with `skyrim_se` exited 0 and reported 5,857 source-cell
entities. This supersedes the earlier failed Skyrim route observation, but
does not isolate which prior correction resolved it or prove repeatability
under different frame timing. Both P1 results remain release-only evidence.

The FNV gate passed again after adding original LSCR artwork/tips around
door transitions. It now also asserts that each loading screen presents
before scene teardown and dismisses after a ready destination frame; both
ordered lifecycles, the original walking route, two streaming crossings,
and grounded interior return passed (exit 0). Visual captures and remaining
cross-game/startup/save-loading work are tracked in
[UI loading-screen integration](ui.md#original-game-loading-screens-during-scene-transitions).

### Water focus — playable traversal + EX-13 visual closure

**Active next push (2026-08-10).** Water temporarily leads the queue by explicit
project direction. “Right” means one coherent surface/volume contract survives
authoring, rendering, physics, player traversal, and cell/LOD boundaries; it does
not mean adding another isolated shader effect.

The reference fixture starts with Skyrim Tamriel grid `(2,-10)`
(`BleakfallsBarrowPath`, the proven water-adjacent streaming repro), then adds one
older-generation profile to catch false Skyrim-only assumptions. Closure gates:

1. `water.dump` proves the intended worldspace default/CELL override, WATR source,
   plane height, volume, material, and flow; `water.contacts` proves the same flow
   reaches dynamic-body physics.
2. A character can enter, swim horizontally and vertically, float/clamp at the
   surface, exit onto land, and cross a water-adjacent cell boundary without
   falling, sticking, or losing input. Camera waterline hysteresis must not strobe.
3. Fixed above-surface, grazing-angle, underwater, shoreline, and full-detail↔LOD
   captures show finite reflection/refraction, readable depth absorption, moving
   normals, bounded foam, no dry ocean tiles, and no visible water seam.
4. Dynamic clutter rises, settles, and drifts downstream without pinning the
   physics world awake. Calm water must still reach the static-scene fast path.
5. One scripted GPU smoke retains screenshots plus `water.dump`,
   `water.contacts`, `tex.missing`, frame/streaming telemetry, and fails on Vulkan
   validation errors or non-finite output. A short manual swim/shoreline checklist
   covers input and perceptual judgments that image-health statistics cannot.

Order within the push:

- W0: freeze camera/player poses and baseline artifacts on the two real-data
  profiles; use the new diagnostics before changing visuals.
- W1: make kinematic character contact/swimming consume the canonical water
  volume/flow; add enter/surface/exit and boundary regressions. **CLOSED
  2026-09-09** — see the W1 block below.
- W2: close default-water, CELL override, shoreline, and LOD coverage/seam gaps.
- W3: tune reflection/refraction/absorption/normals/foam against the frozen
  captures, finishing only WATR fields whose real bytes are verified.
- W4: add underwater audio, breath/drowning, and splash/ripple feedback after the
  traversal and visual gates are stable.

**W0 closed 2026-09-04:** `m-exteriors.sh water` now freezes paired
above-surface and submerged fly-camera poses on the Skyrim `(2,-10)`
`RiverWater` tile and the older-generation FNV Lake Mead `(19,13)` CELL water.
The gate retains both captures plus an unescaped transition log and requires
the intended WATR source, canonical camera-containing volume, Skyrim's nonzero
authored flow, finite pre-tonemap output at both poses, and a non-trivial image
delta across the waterline. The first captures also exposed a real visibility
defect: the water shader built a complete reflected/refracted `surfaceColor`
and then attenuated that result a second time with low authored alpha. Output
coverage now includes the Schlick Fresnel share while preserving authored zero
opacity as fully transparent. Skyrim mesh-bound water also no longer treats
generic `Material` defaults as authored opacity/reflectivity.

**W1 closed 2026-09-09:**
[`docs/smoke-tests/w1-water-traversal.sh`](../smoke-tests/w1-water-traversal.sh)
drives the real `CharacterController` capsule shore → swim → dive → surface →
shore → water-adjacent cell boundary on both frozen profiles, entirely through
`ActionBindings` → `ActionState` → the Rapier KCC (`input.look` writes the same
yaw/pitch accumulator mouse look owns, and here pitch is a *movement* input —
no teleport participates in any route leg). Four reference-anchored controller
corrections came out of it, each cited to OpenMW's movement solver (WATAL §9
Q3) and unit-pinned: full 3D pitched swim movement, swim input taking
precedence over the buoyancy spring (a held dive previously stalled ~23 BU
below the neutral point — "swim down" did not exist), the
"don't swim up into the air" surface clamp, a swimmer never reading grounded,
and a water exit that starts from rest instead of inheriting the spring. The
player also now publishes a canonical `WaterContact` — it is the one body the
dynamic buoyancy pass structurally cannot see — so it appears in
`water.contacts` and in a new `player.status` water line.

Measured on the closing runs: FNV Lake Mead enters at the beach, dives past
depth 100 (fully submerged, camera underwater), holds the waterline through
240 frames of hard upward swim (`y=2577.28` against a 2600 surface), exits
grounded at `vertical_velocity=0.00`, keeps support swimming across the
(20,13)→(19,13) edge, and logs exactly one camera waterline enter/exit pair —
no strobe. Skyrim's authored White River at Tamriel (4,-11) runs the same
route; its water is ~96 BU deep bed-to-surface, so the fixture declares
`W1_HEAD_SUBMERSION=0` and gates the descent on passing the passive float
depth instead. Fixture geometry, not the engine, decides which side of the
exit the boundary crossing falls on, so that too is a declared fixture field.

The wider shoreline/LOD perceptual capture set (W2/W3) remains open. Its
first chosen defect is closed: **W2-01 (#5243, 2026-10-04)** — the distant
LOD water was one flat sheet at the worldspace default, painting phantom
ocean across authored-dry cells and burying override-height water (distant
Lake Mead) below its own basin; distant water is now per cell at each
cell's effective XCLW height, chosen by the W0/W1 captures' elevated
`water_term` evidence and the five-game XCLW census (`xclw_census.rs`).

**Bootstrap landed 2026-08-10:** live dynamic-body current drag now consumes
`WaterFlow` in the same pre-step as buoyancy, with bounded velocity matching and
real Rapier coverage. `water.dump` and `water.contacts` are registered and the
cross-game exterior smoke records both and fails if an XCLW no-water sentinel
escapes into live bounds. A real Skyrim `(2,-10)` probe exposed the second
sentinel spelling (`FLT_MAX`) and the missing tri-state at the CELL→WRLD fallback:
the fix preserves absent XCLW as “inherit” while an authored sentinel stays dry.
(Corrected 2026-11-25: `FLT_MAX` is the "default height" placeholder and now
inherits; see [watal.md](watal.md). The extra planes lay wholly under their
terrain, which the spawner now suppresses.)
The rebuilt probe reduced the fixture from 16 water planes to the expected two
(one LOD plane plus the authored `RiverWater` tile), retained flow
`[0.878, 0, 0.479] @ 90`, and resolved every texture. W0's fixed above/underwater
capture set is still open.

### P2 — Minimal combat and actor response

Goal: one hostile encounter has a complete cause-and-effect loop.

- Add canonical Attack/Block action consumers and weapon timing state.
- Resolve camera/weapon traces to ECS entities and emit the existing `HitEvent`.
- Apply damage through `ActorValues`; drive stagger/death state and disable AI
  participation on death.
- Play one attack/hit/death animation family and spatial sound family.
- Make a dead actor lootable and persist its dead/looted state.

Defer weapon-family breadth, advanced perks, dismemberment, and generalized
behavior-graph parity until the one-family closure gate passes.

**Fixture frozen 2026-08-10; grounded placement corrected 2026-08-17:**
[`p2-combat-fixture.md`](p2-combat-fixture.md) pins direct NPC reference
`000383F7` in `BleakFallsBarrow01`, a level-1 Draugr with explicit creature /
Draugr factions, a death-item list, and one two-handed weapon family. The
surface trace found the first implementation blockers: Skyrim NPCs currently
receive no `ActorValues`; weapon records stay inventory-only; actor ray hits
end at bone bodies without canonical placement-root ownership; the ragdoll
template lives on the skeleton root; and `HitEvent` has cleanup but no
production producer or damage consumer.

**Live recheck (2026-09-16):** the current Skyrim gate passed the blocked
swing and seven 8-damage hits against the 50-Health Draugr, but initially
crashed during process-restart restore in Rapier's multi-SAP broad phase
(`proxy.aabb.maxs ≈ 2.68e11`; retained save/logs:
`/tmp/byro-p2-melee-core.7n1lJf`). Corpse reconciliation can activate a ragdoll
before the fresh bones have their first physics sync. Activation removed
kinematic `RigidBodyData` only from bones already carrying `RapierHandles`,
so the next sync created overlapping follower bodies alongside the dynamic
ragdoll. Activation now removes every ragdolled bone's follower recipe,
including not-yet-registered bones. The regression failed before the change;
17 ragdoll tests and all 2,207 engine tests then passed (34 ignored).

The retained crash save subsequently ran 120 benchmark frames and exited 0.
The full Skyrim P2 rerun also passed (exit 0), including the original combat,
floor, ragdoll and loadout gates and a new explicit check that the same killed
FormID remains `GetDead = 1` after restart. The gate now waits for the save
drain before comparing restored state, so unchanged default inventory cannot
masquerade as a successful load. This does not close animation/audio polish,
live loot mutation, corpse-pose fidelity, debug validation, or P2 as a whole.

The FNV recheck remains **FAIL**, now at a different point than the historical
bystander hit: the blocked swing and 19 damaging hits reached the intended
GSTrudy reference (`entity 1136`, Health 240 -> 88), with floor support intact.
The twentieth damaging swing was acknowledged by `input.press attack` after
`combat.approach` reported `physics_synced=true`, but `combat.status` stayed
at `attacks=20 hits=20 kills=0 cooldown=0.000 blocking=false` (including the
initial blocked hit) until the 90-second gate timeout. The engine remained
responsive and the player grounded. Artifacts:
`/tmp/byro-p2-melee-core.8tjgKv`. No forced hit or retry was substituted;
the input/action-consumption failure still needs diagnosis. The later
read-only attempt to inspect player death state arrived after cleanup and
connected to nothing, so it supplies no evidence about the cause.

Two diagnostic FNV reruns then **passed the full P2 gate** (exit 0): one
blocked hit, 30 damaging hits at 8 damage, GSTrudy death/ragdoll, save/process
restart, restored loadout, and `GetDead = 1` on the same placed FormID. Artifacts
are `/tmp/byro-p2-melee-core.8b2Tgs` and `/tmp/byro-p2-melee-core.GyvZhv`.
The second uses the new exact `cooldown_ready` status instead of treating
three-decimal `cooldown=0.000` as proof of readiness. Two regression tests
pin sub-millisecond cooldown and missing-state behavior; all 2,209 engine
tests passed (34 ignored). Queued/refreshed/cancelled key-pulse and rejected
combat-edge debug logs now distinguish the failure boundaries, and smoke
failure cleanup captures bounded read-only state before terminating.
Neither run reproduced the missing edge, so its original cause remains
**unproven**; the readiness correction and green reruns are not evidence that
the intermittent input failure is conclusively fixed.

Follow-up corpse inspection exposes a separate **blocking physics failure**
that P2's death/loadout assertions do not cover. Saved local placements were
applied before fresh global transforms reached the bones; a regression
initially seeded a restored body's physics pose at the origin instead of its
saved placement. Restore reconciliation now propagates the hierarchy before
activation. It also removes actor-owned and skeleton-owned animation players
and stacks, with matching scheduler declarations and regression assertions.
The 23 combat tests pass, but these are not proof of live corpse stability.
The retained FNV save from `/tmp/byro-p2-melee-core.GyvZhv/saves` still fails:
an isolated release restore on 2026-09-17 UTC panicked in Rapier multi-SAP
with body bounds around 1e11. Logs are retained in
`/tmp/byro-corpse-placement.WzTUOw/restore-panic.stderr`. Earlier inspection found
million-unit bone coordinates despite correct actor-root placement. The
animation cleanup therefore does **not** resolve the articulation instability;
corpse pose fidelity and stable post-restore physics remain unverified.

Isolation on the same retained FNV save narrows this to ragdoll contact
simulation, independently of the saloon scene and ECS update loop. Rebuilding
the exact activation spec in a fresh `PhysicsWorld` with zero gravity and no
scene colliders survived 600 fixed 1/60-second ticks, although maximum bone
displacement grew to 412 units by tick 540 (not a stability pass). Replaying
with normal gravity and only one static cuboid floor, top at Y=3456, instead
jumped to **69,650,440 units of displacement at tick 75**. No other actors,
animation sampling, save overlay, or per-frame ECS writeback ran in this
isolated replay. This rules out needing saloon mesh contacts or ongoing
animation as the trigger, but does not yet distinguish imported joint data,
mass/inertia, or multibody solver behavior. Temporary activation instrumentation
was removed; its source and the two logs remain under
`/tmp/byro-corpse-placement.WzTUOw/` as `flat-floor-probe.rs`,
`isolation-zero-gravity.stderr`, and `isolation-flat-floor.stderr`.

The next isolated comparison kept the full authored articulation but raised
solver iterations from 4 to 16: all 600 ticks remained bounded, with maximum
displacement settling near 120 units. Diagnostic alternatives (removing joint
limits, replacing authored masses with equal masses, or replacing shapes with
balls) also avoided divergence, but were not adopted because they discard
authored behavior. `build_ragdoll` now requests 12 **additional body-local
solver iterations**, applying the extra work to interacting ragdoll islands
without raising the world's default budget or altering masses/limits/shapes.
A unit test pins that scope and preservation contract; all 171 physics tests
and 2,210 engine tests passed (34 engine tests ignored).

Two fresh release FNV restores with this change kept the inspected pelvis and
thigh near the saved corpse: pelvis approximately `(-328.3, 3469.0, 172.1)`,
thigh `(-324.3, 3467.3, 177.6)`, `GetDead = 1`. Repeated inspection in the first
run remained bounded; the viewed `solver-budget-corpse.png` shows a fallen
corpse. Logs, diagnostic variant source, and screenshot are retained beside
the earlier artifacts (`isolation-variants.stderr`, `variant-probe.rs`,
`solver-budget-first.stderr`, `solver-budget-repeat.stderr`). Temporary probes
were removed from runtime code. This resolves the observed FNV divergence in
these runs, not exact saved bone-pose restoration, long-soak stability,
all-game ragdoll behavior, or performance under many simultaneous corpses.
The retained Skyrim SE crash save also completed a 120-frame release replay
with this change (exit 0, one reconciled dead actor, restored player pose).
That is a crash-regression check, not a visual or bone-coordinate stability
check for Skyrim; the benchmark reported about 51 ms in systems per frame,
without a matched pre-change run to attribute the cost.

P2 now checks the missing property directly: the read-only
`ragdoll.status <actor_id>` command resolves the actor's skeleton and samples
every Rapier body, reporting completeness, finite poses/velocities, maximum
distance from actor placement, and maximum linear speed. Six unit tests cover
normal placement-relative measurement, missing/empty bodies, million-unit
finite displacement, non-finite placement, and bad arguments. The smoke gate
requires twenty consecutive complete/finite samples over at least ten seconds,
all within each humanoid fixture's 512-unit bound; it never retries an invalid
sample into success. Both FNV and Skyrim SE **passed the strengthened full
combat/save/process-restart gate**. FNV artifacts are retained at
`/tmp/byro-p2-melee-core.i8yLRN`: 18/18 live bodies throughout, maximum measured
distance 81.906 BU initially, settling near 58.6 BU. Skyrim's passing run used
normal automatic artifact cleanup. All 2,216 engine tests passed (34 ignored),
as did shell syntax and smoke-contract checks. This is a bounded short-window
physics regression gate, not proof of exact saved poses, sleeping, collision
fidelity, or long-term stability.

### P3 — Inventory and native game UI

Goal: the player can understand and change game state without diagnostics.

- Add native HUD bars, crosshair/target prompt, notifications, and objective
  text as presentation consumers of canonical ECS state.
- Add container/corpse/pickup interaction and an inventory screen.
- Wire equip/unequip through the existing `Inventory`, `EquipmentSlots`, and
  mesh attachment pipeline.
- Add pause/menu input routing and settings-backed key rebinding.
- Preserve Scaleform as a compatibility frontend; native UI is the reference
  slice's reliable path.

**Partial 2026-08-15:** the native HUD now has a configurable crosshair and its
interaction prompt reflects the live Activate binding. Escape opens a modal
pause surface with Continue, categorized Settings, and orderly Quit; simulation
stops while it is open, while rendering and menu interaction continue. Settings
cover FOV, HUD visibility, UI scale, upscaler, mouse look, and the keyboard
actions currently consumed by gameplay, with validated TOML persistence and
stale-entry recovery. Tab now opens a native inventory backed by the player's
canonical `Inventory` / `EquipmentSlots`: it resolves authored item metadata,
filters by category, shows stack/value/weight/equipped state, and mutates armor equip slots. Fallout
4/76 `Mods`, component-bearing `Junk`, and ordinary `Misc` remain distinct.
At that checkpoint, container/corpse transfer, weapon equip, visible player-mesh
attachment, bars, notifications, and objective text remained P3 closure work.

**Container interaction progress (2026-09-16):** nonempty placed CONT references
now expose `Take all` through the normal ray-selected Activate binding (E by
default). A scheduled consumer transfers their canonical inventory into the
player's inventory, before script consumers and without removing ActivateEvent.
Locked targets, non-player activators, and inventories whose base is not CONT
are rejected. Transfers append intact stack rows, preserving instance handles,
counts, and the player's existing equipment indices; a missing player inventory
leaves the source untouched. Reprocessing the emptied source adds no duplicates.
The input-path regression covers selection, E activation, transfer, and removal
of the empty-container prompt; focused transfer tests cover the safety gates.
This is a basic take-all action, not a container browser: selective transfer,
pickup handling, theft/ownership rules, item-added/removed script events,
open/close presentation, and live save/reload validation remain open. No Vulkan
device was available for the live smoke.
Validation: inventory tests 14 passed / 1 ignored; interaction tests 20 passed
with `BYRO_LOCK_ORDER_CHECK=1`; boot schedule tests 11 passed.

**Corpse-loot progress (2026-09-16):** the same activation consumer accepts actors
with the canonical `Dead` marker, excluding the player and living NPCs. Physical
ragdoll targeting resolves `ActorColliderOwner` back to the actor inventory even
when the body has fallen away from its placement bound. Collider-backed corpses
no longer expose a second target at that old bound; intervening walls still block
looting. Taking equipment clears the source's slots/weapon and emits one unequip
event per inventory index (not one per occupied biped slot). Death reconciliation
also clears a respawned weapon when a save overlays an empty corpse inventory.
Regression coverage drives lethal damage through combat, then E activation and
transfer; it also covers obstruction, equipment events, and post-overlay logical
equipment reconciliation. Visible armor meshes are still spawn-time attachments:
stripping/rebuilding corpse visuals and a full live save/reload smoke remain open.

Armor attachment groundwork now preserves actor ownership, inventory row,
resolved FormID, intrinsic race-skin classification, and import-time hidden
partition mask on each successfully loaded armor root in both runtime and
prebaked NPC spawn paths. Multiple ARMA roots can share one inventory row;
ordinary body/head/skeleton attachments are not marked as equipment. This is
spawn-derived metadata, not serialized entity IDs. This metadata alone did not
remove looted meshes: covered body meshes may never have been loaded, and suppressed skin
partitions require rebuilding. Reconciliation must also run after save overlays,
not only in response to unequip events.
Validation: 75 NPC-spawn tests passed (7 ignored), including attachment ownership
and skin/gear classification; the full engine suite passed 2,217 tests
(34 ignored). No live visual-removal claim is made by this metadata change.

Race skin now resolves as an intrinsic body layer without a synthetic inventory
stack or equipment occupant. Actual armor still suppresses its covered regions,
including partial coverage and fully displaced skins; zero-mask creature bodies
remain renderable. Armor-root ownership uses no inventory index for intrinsic
skin. The spawn-to-corpse-loot regression checks that only actual inventory gear
transfers, no skin unequip event is emitted, and real equipment indices stay
valid. An explicitly authored CNTO copy of the same FormID remains an ordinary
item, so this is not a global skin-FormID blacklist. Existing saves containing
old synthetic skin stacks are not rewritten: they cannot be distinguished from
explicit inventory copies by FormID alone. Body-restoration progress follows below.
Validation: all 75 NPC-spawn tests pass with lock-order checking, all 2,217 engine
tests pass (34 ignored), and all four `on_real_skyrim_data` tests pass with
`BYROREDUX_REQUIRE_GAME_DATA=1` (outfits, multi-addon body coverage, zero-mask
creature skins, and helmet FaceGen masks). These are resolution/logic checks,
not a rendered corpse-equipment-removal smoke.

**Corpse appearance restoration (2026-09-17 UTC):** the current take-all path
now reconciles fully empty, unequipped dead actors after scheduler/save/cell
work. Spawn retains recipes for suppressed runtime body parts, partially or
fully displaced race-skin addons, and masked FaceGen (including its tint).
Restoration reuses the live skeleton and ragdoll, imports at most one NIF per
frame, flushes its queued DDS uploads, and waits for geometry residency before
revealing replacements and hiding worn gear. Missing/failed body imports retain
the original outfit. New entities receive the actor's cell ownership; hidden
old meshes remain bounded to that actor and are released by normal cell unload.
Derived recipes/visibility are rebuilt after saves, not serialized as entity IDs.
`npc.appearance <actor_id>` reports progress, failure, and eligibility.

Live checks caught two integration errors not established by the initial unit
tests: DDS uploads needed an explicit drain, and staged hidden meshes needed to
defer skin-slot allocation/first-use uploads until they actually produce a draw.
The latter produced an invisible replacement body until fixed. A palette test
now checks that staging consumes no first-use upload and revealing queues one;
render tests check that animation visibility cannot reveal hidden outfit parts.
The final engine suite passed **2,223 tests** (34 ignored), the NPC suite passed
79 with lock-order checking, and all four required-data Skyrim resolution tests
passed. Temporary CPU-bounds probes were removed.

Artifacts are under `/tmp/byro-loot-visual.xgjzMl/`, using copies of the prior
saves and isolated port 19876. FNV's `fnv-skin-deferred.png` and
`fnv-live-loot.png` show the outfit replaced by the underwear/body after both
post-loot save restoration and normal E activation. The original 18 ragdoll
bodies remained live/finite (max distance about 59–63 BU); slot 5 saved the
restored appearance successfully. A fresh final-build process loaded that new
slot and reproduced the visible body (`fnv-fresh-save5.png`, 18 live/finite
bodies, max distance 60.167 BU). Existing dismemberment-cap/lighting artifacts
are still visible; this is not a visual-polish closeout. No selective-loot or re-equipping claim is
made: this reconciler currently handles complete corpse take-all only.

Skyrim's retained Draugr save completed reconciliation with its intrinsic
zero-mask skin retained (no replacement parts needed), two wearable roots
hidden, and 18 live/finite bodies. Saves succeeded. **Its visual gate remains
open:** `skyrim-restored.png` shows distorted geometry; an unlooted reload had
an invisible corpse at the actual ray-selected body (`skyrim-unlooted.png`),
which remained invisible after looting (`skyrim-live-loot.png`). Logical state
and finite physics do not establish correct skinning. Humanoid Skyrim body/
FaceGen restoration, other titles, and appearance-specific cell-eviction checks
also remain unverified.

**Skyrim race skeleton correction (2026-09-17 UTC):** the distorted-corpse
investigation found that the prebaked spawner always loaded the human rig.
Installed `Skyrim.esm` RACE `DraugrRace` (`00000D53`) instead authors male
`Actors\Draugr\Character Assets\Skeleton.nif` and female `SkeletonF.nif`
in gendered ANAM fields; the parser previously discarded them. The parser
now retains those paths separately from body/behavior MODL entries, gated
to Skyrim's verified layout. Prebaked assembly selects the resolved
Use-Traits race and gender, including the gender used for equipment. The
humanoid convention remains a fallback for absent paths, not for missing
authored assets. Other games' race skeleton layouts are not claimed here.

Validation: 1,009 plugin unit tests passed (28 ignored), 2,225 engine tests
passed (35 ignored), and 81 NPC tests passed with lock-order checks. Five
required-data Skyrim tests passed, including ANAM path decoding, the frozen
P2 actor's selected skeleton, and archive extraction of both Draugr rigs.
The complete Skyrim P2 combat/death/save/fresh-process-reload gate passed
with 20 bounded, finite ragdoll samples; artifacts are retained at
`/tmp/byro-p2-melee-core.5UgJx8/`.

The isolated visual run used copied saves at
`/tmp/byro-race-skeleton.qDzk5y/`. Target ref `000383F7`, actor 35003,
now has 93 named skeleton bones rather than the human rig's 99. Its 18
ragdoll bodies remained live/finite (settled maximum distance 112.900 BU).
At camera `(6684.44,-2442.96,8672.09)`, yaw -142/pitch -65, interaction
selected the actual corpse at 114.20 BU; E take-all completed appearance
reconciliation. **At this stage the visual defect was not fixed:** `selected-before.png`
and `selected-after.png` still show severe stretched geometry, including
before looting. A live `skin.dump 35162` showed all 61 body palette entries
mapped into the external Draugr skeleton, so the next investigation must
check vertex/weight/bind-pose reconstruction and physics-to-skin transforms,
not treat correct skeleton selection or finite physics as visual proof.

**Skyrim SE packed skin-index correction (2026-09-17 UTC):** the next
investigation found a second, independent bug. Packed BSTriShape/global-buffer
bone IDs already index the skin's bone list; only the separate per-partition
bone-index arrays need expansion through `partition.bones`. The #613/#2577
importer applied that expansion to the packed channel again. Its synthetic
tests asserted the same incorrect assumption. nifly's `OptimizeFor`,
`GetShapeBoneWeights`, and `UpdateSkinPartitions` provide the independent
[reader/writer reference](https://github.com/ousnius/nifly/blob/master/src/NifFile.cpp).

A required-data regression compares both channels in installed meshes before
checking imported influences. Before the fix, the packed data agreed with
partition expansion but the importer changed 4,893 of 11,669 weighted lanes
in Draugr male, human body, and hand meshes. After removing the extra remap,
an expanded sample including female Draugr and dynamic FaceGen checked 19,606
lanes with zero disagreement. Inline, single/multiple-partition, and dynamic
buffer fixtures now pin the correct global-ID contract. All 1,327 NIF unit
tests and 2,225 engine tests passed (1 and 35 ignored respectively); the new
installed-data test also passed explicitly with required data enabled.
The final-build Skyrim P2 combat/death/save/fresh-process-reload gate passed
again, including 20 bounded finite corpse samples; retained artifacts:
`/tmp/byro-p2-melee-core.9NQXyh/`.

Live GPU evidence is retained at `/tmp/byro-sse-skin.S5rAvt/`, using copied
saves and isolated port 19876. `selected-before.png` and `after-loot.png`
show a coherent Draugr body, replacing the stretched triangles in the
previous run. The same ref `000383F7` / actor 35003 was selected at 112.71 BU;
E take-all completed reconciliation, kept the intrinsic skin, and hid the
two wearable roots. Its 18 bodies stayed live/finite. New slot 4 was loaded
in a fresh process: `fresh-reload.png` again shows the coherent, looted body,
with reconciliation complete and all 18 bodies finite (maximum distance
116.406 BU, speed zero). The ragdoll settles anew on reload; this is not
exact physical-pose persistence. This closes the demonstrated Draugr
stretching defect, not all actor appearance/animation or per-game visual gates.

**Nested actor-template lists (2026-09-17 UTC):** Skyrim's
`LvlDraugrAmbushMelee2HMale` (`0004A04E`) inherits traits through two LVLN
records (`0001E772` → `00023C07`). The resolver previously stopped at the
second list and retained the shell's placeholder FoxRace, producing canine
meshes. Shared inheritance traversal now follows nested LVLN/LVLC entries
with one bounded budget across lists and NPC/CREA records. Category flags,
intermediate authored fields, and fallback on missing targets remain intact.
The existing deterministic highest-eligible-level / last-authored-tie policy
is preserved; randomized selection and chance-none parity remain open.

The installed-data regression failed before the fix and now resolves
DraugrRace and its authored skeleton. Five new synthetic tests cover shared
categories, level/tie selection, missing targets, cycles, and intermediate
fields. All 1,014 plugin tests and 2,225 engine tests passed (28 and 36
ignored), plus all six explicit installed-Skyrim tests. A fresh isolated GPU
run at `/tmp/byro-nested-actors.w5M2Gv/` confirmed actor 1428 / ref `000E9986`
now owns body mesh 1587 through parent chain `1587 → 1523 → 1428`, using
`textures\\actors\\draugr\\draugr.dds` and a 61-entry skin palette instead of
the canine mesh. This verifies runtime asset selection, not a new visual
animation or combat gate.

The rebuilt engine subsequently passed the complete P2 combat/death/save/
fresh-process-reload gate in both reference games. Skyrim SE took seven
8-point attacks against the 50-health fixture; FNV took thirty against its
240-health fixture. Both restored the killed reference's death state and
the player's inventory/equipment, then passed all 20 finite, bounded corpse
physics samples. Artifacts: `/tmp/byro-p2-melee-core.uPmyhc/` (Skyrim SE)
and `/tmp/byro-p2-melee-core.bz2D3D/` (FNV). These gates protect the shared
resolver changes against reference-route regressions; they do not exercise
every leveled actor, randomized selection, or the remaining games.

**Real-ragdoll loot targeting fix (2026-09-17 UTC):** a live FNV check found
that the above physical-targeting test used a stand-in collider with
`RapierHandles`. Actual ragdoll activation removes that row and stores dynamic
body handles in `Ragdoll`; the interaction ray therefore hit a corpse but
could not resolve its owner. Candidate suppression and both ray-hit/occlusion
lookups now include active ragdoll bodies. The lethal-combat loot regression
now activates a real ragdoll and asserts removal of its old handles; it failed
before the fix. The wall test also uses real activation, preventing the old
placement bound from bypassing an obstruction. All 24 interaction tests pass
with `BYRO_LOCK_ORDER_CHECK=1`, and all 2,216 engine tests pass (34 ignored).

Live FNV validation used a copy of the retained P2 save under
`/tmp/byro-loot-restore.X3g1dd/`, leaving the original untouched. From the saved
character position, `input.look 18.82 -42.86` selected GSTrudy's fallen body
at 127.09 BU and displayed `[E] Take all`. `input.press activate` transferred
her four rows (one base 979403, three base 584962; count 1 each): player rows
and item count rose from 2 to 6, her inventory became empty, and her equipment
slots cleared. Slot 8 validated and a fresh process loaded it successfully:
the same four rows remained in the player inventory alongside the original
two, the corpse stayed empty/dead, and another Activate press added nothing.
All 18 physical bodies remained present/finite. This verifies same-cell FNV
loot/save/process-restart behavior, not Skyrim loot, cross-cell continuity,
theft semantics, or visible removal of spawn-time armor meshes.

**FNV unloaded-reference live validation (2026-09-17 UTC):** starting from
the looted slot 8 above, a setup-only `cam.pos 45 3576 741` plus
`input.look -172.36 0` placed the grounded character at the verified saloon
door. Both exits/entries used the normal `[E] Open` target and
`input.press activate`, not direct cell-load commands. On the first
saloon -> exterior -> saloon round trip, GSTrudy respawned as entity 15598
but remained empty, unequipped, and `GetDead = 1`; all 18 physical bodies
were present/finite, maximum distance 65.581 BU. Player inventory stayed
at six rows/items and two occupied equipment indices.

Slot 7 was written **outside while the saloon was unloaded**. A fresh process
loaded that exterior save (nine streamed cells, 2,738 deltas applied across
2,634 matched FormIDs, zero resident dead actors), then returned through the
normal door. `mesh.info` confirmed the new entity 12451 was still placed
reference `0x104C6D`. It restored empty inventory/equipment, death state,
and 18 finite ragdoll bodies (maximum distance 53.020 BU); the player retained
all six items. This checks the persisted unloaded-reference store rather than
only resident save columns. Both return arrivals were grounded. Save copies,
runner, and logs are retained in `/tmp/byro-loot-restore.X3g1dd/` (slots 7/8,
`loot-cell-roundtrip.stderr`, `engine.stderr`). No implementation change was
needed for this persistence path. These are manual debug-input-driven FNV
checks, not yet an automated P3 gate or cross-game/reset/restock proof.

**Skyrim SE corpse-loot live validation (2026-09-17 UTC):** copied the
retained P2 corpse save into `/tmp/byro-skyrim-loot.Q4p1Kf/saves`, confirming
the target by placed reference `0x0383F7` rather than the duplicated NPC name.
The restored target (entity 36761) had four inventory rows and weapon index 3;
its 18-body ragdoll was finite and at rest. Normal forward input moved the
grounded player closer, then `input.look 84 -38` selected the fallen body at
164.99 BU with `[E] Take all`. Activate transferred all four rows (base IDs
93923, 244868, 244866, 145061; one each): player rows 23 -> 27, total items
207 -> 211. The player's six occupied equipment indices and equipped weapon
`0x00013790` at inventory index 5 remained unchanged. Corpse inventory and
weapon slot cleared and its prompt disappeared.

Slot 8 validated, and a fresh process restored all four transferred rows,
empty corpse inventory/equipment, and `GetDead = 1`. All 18 bodies were
present/finite with zero reported linear speed; another Activate press did
not duplicate items. Runner, copied pre-loot save, post-loot save, and logs
remain in `/tmp/byro-skyrim-loot.Q4p1Kf/`. No Skyrim-specific code change was
needed. Together with the FNV checks this verifies same-cell take-all/save/
process-restart behavior in both reference titles; Skyrim cell eviction,
visible equipment removal, selective looting, and other games remain open.

**Loot save-overlay validation (2026-09-16):** a headless regression now captures
both pre-loot and post-loot worlds, encodes/decodes the real save format, restores
resources, remaps stable FormIDs onto different entity IDs, applies the production
mutable-column overlay, and runs corpse reconciliation. It verifies empty source
inventories, surviving instance-pool handles, preserved player equipment indices,
and no duplication on another activation. All 64 binary save tests pass with
`BYRO_LOCK_ORDER_CHECK=1`. This validates the same-cell persistence machinery,
not a Vulkan-driven load or cross-cell continuity. The existing stream snapshot
stores actor position/package/seat state but not inventory/death state; retaining
looted state across ordinary cell eviction and later revisits was still required
at that checkpoint.

**Eviction persistence progress (2026-09-16):** a separate
`PersistentReferenceStates` resource now captures reference inventories,
equipment, actor values, and death state before cell teardown. Container attach
and NPC placement-identity stamping consume those rows on respawn. Keys include
the plugin identity, and item instances are stored as owned payloads rather than
soon-to-be-freed arena handles. The resource survives worldspace-cache drains
and is registered in saves, so unloaded references are not discarded by saving
in another cell. Save reload bypasses the outgoing session's store during
teardown/respawn, then installs the saved store alongside resident component
deltas. Headless tests cover repeated eviction, empty containers/dead actors,
handle reuse, plugin-key separation, save encoding, and reload isolation.
The new registry entry changes the save-schema fingerprint: older saves are
rejected rather than silently dropping unloaded reference state. Authored cell
reset/restock timing, visual corpse stripping, and a live cross-cell/save/reload
smoke remain open. The initial store captures every unloaded reference carrying
inventory/death state; baseline-difference compaction is not implemented yet.
Validation: the cell-loader suite passed 516 tests (8 ignored), and all 64
save tests passed, with `BYRO_LOCK_ORDER_CHECK=1` enabled for both suites.

**Placed-actor restoration fix (2026-09-16):** spawn-boundary tests now distinguish
two ACHR placements sharing the same NPC base: only the looted placement restores
empty/dead state. They also exposed an older movement-state wiring bug: NPC jobs
requested streaming snapshots by base NPC FormID, but eviction captured them by
placed reference FormID. Both runtime and pre-baked actor paths now defer that
restore until placement stamping, restoring the correct actor's position and
Travel completion without affecting its sibling. The new travel regression
failed before the fix and passes afterward. Save reload also suppresses and
invalidates the outgoing transient streaming cache, preventing its state from
being mistaken for state in the loaded save.

**Key-based unlocking (2026-09-16):** normal Activate input now checks the
authored lock's key FormID against positive-count player inventory stacks.
Looking at a keyed lock does not mutate it; pressing Activate removes the lock
and records an unlocked override in the existing saved `ReferenceLockState`
ledger. Keys are not consumed. The same path supports doors and take-all
containers, while wrong keys, zero-count stacks, missing keys, and keyless locks
remain blocked. Physical-input tests cover the door ledger update and both
locked/unlocked container transfers. Lockpicking remains open.

**Gameplay feedback (2026-09-16):** key unlocks and successful take-all transfers
now feed the native four-second HUD message used by save/load feedback. The
shared `PlayerNotifications` queue retains at most eight pending messages;
same-frame unlock and loot messages display together rather than hiding the
second action in the debug console. Loot feedback reports the total item count,
and an empty/repeated transfer emits nothing. Input-path regressions cover both
keyed and unlocked containers, message order, and held-key non-repetition. This
uses the existing HUD renderer, independent of debug-panel visibility; a live
visual smoke remains pending.

**Cross-game loot progress (2026-09-16):** container loading now resolves
CNTO leveled-list references into terminal item stacks, preserves nested LVLO
counts, and rejects cyclic, zero-count, and 100%-chance-none branches. It uses
the live player's level when available, otherwise level 1. Selection remains
deterministic (highest eligible entry, or all eligible Use All entries);
random rolls, partial chance-none probabilities, and encounter-zone levels
are still open. This is progress toward playability across all games, not
closure of container interaction or the playable slice.

`cargo run -p byroredux-plugin --example probe_container_loot -- <ESM>...`
checks parsed container lists at levels 1, 10, and 50 without Vulkan. The
installed base masters produced these results; stack counts sum the three
levels, and missing item metadata includes specialized non-equipment records:

| Game | Container list references | Resolved stacks | Leaves outside item catalog |
|---|---:|---:|---:|
| Oblivion | 2718 | 7947 | 540 |
| Fallout 3 | 1018 | 8121 | 0 |
| Fallout New Vegas | 4826 | 37059 | 0 |
| Skyrim SE | 2409 | 8922 | 207 |
| Fallout 4 | 1162 | 9020 | 0 |
| Fallout 76 | 1004 | 63502 | 1068 |
| Starfield | 737 | 21725 | 1677 |

No output retained a known LVLI ID or a zero-count stack. Fallout 76 originally
yielded only 105 stacks: its newer four-byte LVLO references were discarded by
the legacy twelve-byte decoder. Game-specific LVLO + LVLV/LVIV scalar decoding
reduced empty parsed lists from 9988 to 701 out of 10784. The decoder also reads
the list-level LVCV chance-none scalar. Layouts were checked against
[xEdit's FO76 definitions](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsFO76.pas).
Global/curve overrides, per-entry chance-none and conditions remain unsupported;
the higher yield proves restored data flow, not authored loot parity.

Soul gems now populate the shared item catalog as well as their typed soul
table. This restores inventory names, value, weight, icon/model and script
metadata, and prevents NPC inventory expansion from dropping SLGM leaves.
The two real-master probes recovered all 381 Oblivion and 216 Skyrim soul-gem
stack occurrences. Enchanting interactions are not implied by this change.

Oblivion CLOT records now enter the wearable item catalog with their authored
value/weight, low-16-bit biped slots, and male/female worn models. Clothing uses
the existing equipment contract with zero armor rating and durability. The
real-master probe recovered all 1176 clothing stack occurrences, and a parser
integration test verifies FormID/script remapping and both gender mesh paths.
General clothing flags and enchanted clothing effects remain follow-up work;
this does not establish visual equip correctness without a live run.

New Vegas CCRD, CMNY, and IMOD now populate the item catalog and world-model
index alongside their existing specialized tables. Cards/money retain authored
value with zero weight; IMOD retains value/weight and uses the native Mods
category. Their layouts follow [xEdit's FNV definitions](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsFNV.pas).
This recovered the remaining 164 occurrences (CCRD 45, CMNY 27, IMOD 92), so
every resolved leaf in the measured New Vegas container probe now has item
metadata. Mod installation and Caravan rules/UI are still separate work.
The full plugin suite passed 980 tests, with 27 ignored; the new integration
test covers plugin remapping, value/weight, models, typed records, and inventory
expansion.

The probe now reports missing catalog leaves by record signature: Oblivion's
540 comprise APPA (165) and LIGH (375). Skyrim's 207 comprise LIGH
(54) and untracked IDs (153). Fallout 76's 1068 and Starfield's
1677 are untracked IDs. These remain concrete follow-up work for usable loot.
The raw-header follow-up identifies Skyrim's untracked `000E0CD5` as SCRL;
Fallout 76's largest missing leaf is CNCY `0000000F` (576 stacks), followed
by LGDI records. Starfield's five most frequent untracked leaves are LGDI.
The probe now prints raw signatures for the five most frequent untracked IDs
so unsupported dispatch can be distinguished from references absent on disk.
Resolver tests (47 equipment tests including three new
loot regressions) and all five container attachment tests passed. Live
interaction/save-reload validation remains pending: this run had no Vulkan
device.

After the FO76 decoder change, the full plugin library suite passed with
977 tests passing and 27 data-dependent tests ignored. The decoder tests pin
companion-field scoping, malformed-entry isolation, finite/bounded scalar
conversion, FormID remapping, and rejection of four-byte LVLO on other games.

#### Skyrim scroll inventory metadata (2026-09-16)

SCRL now enters the item catalog and world-model index as a distinct Scroll
category, including the native inventory and SDK/WIT metadata projection.
The parser retains names, value, weight, and remapped effect identities using
[xEdit's Skyrim SCRL definition](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas).
It does not interpret SPIT casting parameters or EFIT effect magnitudes yet;
scrolls are not registered as learned spells, equipped as weapons, or consumed.
The native inventory explicitly reports casting as unavailable.

The installed Skyrim SE master probe at levels 1, 10, and 50 still expands
8,922 stack occurrences from 2,409 leveled container seeds. Missing item
metadata fell from 207 to **54**, recovering all 153 scroll occurrences;
the remaining missing leaves are LIGH. This measures catalog coverage, not
randomized loot fidelity or scroll casting. Plugin tests pass **982**, with
27 ignored; native inventory tests pass **16**, with one real-data test ignored.
New tests cover full dispatch, model retention, load-order remapping, truncated
payloads, and the native/SDK category. All **70** mod-runtime tests pass,
including Scroll's WIT metadata conversion. Live gameplay verification was not
performed in that run. The missing `/dev/dri` observation was sandbox-local;
the live-environment recheck below establishes GPU access outside the sandbox.

#### Carryable light inventory metadata (2026-09-16)

LIGH dispatch now retains world-model/light data and adds item metadata only
when the authored Can Be Carried flag is set. A plugin override clearing the
flag removes earlier inventory metadata without deleting the world light.
Names, duration, and available value/weight are retained; native inventory and
SDK/WIT expose a distinct Light category. Equipping, held-light emission,
burn-time consumption, and loose-world pickup are not implemented by this
change; native inventory labels equipping unavailable.

Economic offsets follow xEdit's [Oblivion](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES4.pas),
[FNV](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsFNV.pas),
[Skyrim](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas),
[FO4](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsFO4.pas), and
[FO76](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsFO76.pas)
definitions, rather than guessing from payload length. Starfield uses its
[DAT2 layout](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsSF1.pas);
that block has no economic fields, so those remain zero rather than interpreting
photometric data as value/weight. Optional absent economic fields also stay zero.

The installed-master container probes recovered **54** Skyrim and **375**
Oblivion light-stack occurrences. All **8,922** measured Skyrim stack occurrences
now have catalog metadata. Oblivion has **165** missing entries out of **7,947**,
all APPA. These figures cover deterministic leveled container expansion at
levels 1, 10, and 50, not all inventories or full gameplay compatibility.
Plugin tests pass **986** (27 ignored); native inventory tests pass **17**
(one ignored). Tests cover per-game layouts, carryability, truncated data,
world-light preservation, plugin override/remapping, and native metadata.
All **71** mod-runtime tests pass, including Light's WIT category conversion.
Live equipped-light behavior remains unverified and unimplemented.

#### Alchemy apparatus inventory metadata (2026-09-16)

APPA now enters the item catalog alongside its existing apparatus and world-model
indexes. The Oblivion parser decodes its packed 13-byte DATA (type, value,
weight, floating quality); Skyrim's distinct DATA and integer QUAL tier are
decoded separately, following xEdit's
[TES4](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES4.pas) and
[TES5](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas)
definitions. Other game families retain the existing name/model index without
guessing an apparatus payload layout. Truncated fields remain absent/default.
Native inventory and SDK/WIT now expose the Apparatus category; crafting is
explicitly unavailable, and apparatus is not treated as wearable equipment.

The installed Oblivion master probe recovered the remaining **165** apparatus
stack occurrences: all **7,947** measured leveled-container stack occurrences
now have catalog entries. Skyrim remains at **8,922**, also with zero missing
entries. This is catalog coverage at levels 1, 10, and 50, not proof that all
item data or actions are correct. Alchemy effects, crafting, and live gameplay
validation remain separate work. The plugin suite passes **989** tests with
27 ignored, including packed-layout, truncation, remapping, world-model, and
legacy-index preservation regressions.
Native inventory tests pass **18** (one ignored), and all **72** mod-runtime
tests pass, including Apparatus's WIT category conversion.

#### Native restorative consumables (2026-09-16)

The native inventory now offers **Use** for supported immediate Skyrim and
Fallout 3 restoratives. ALCH EFID/EFIT chains retain remapped effect identities and authored
magnitudes; the per-game MGEF reader identifies beneficial vital-value modifiers
using [xEdit's TES5 layouts](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES5.pas).
Resolution uses the existing canonical actor-value lookup, including Skyrim's
`AVHealth` / `AVMagicka` / `AVStamina` spelling. Every effect must resolve before
an item becomes usable; unsupported mixed potions cannot be partly applied.

Use validates the player, selected stack identity/count, equipment state, live
instance handle (when present), and all affected actor values before changing
anything. It restores damage through
`ActorValues::restore`, decrements one item, keeps zero-count slots to preserve
equipment indices, releases the last instance payload, and posts HUD feedback.
The changes live in the existing persisted ActorValues and Inventory components;
the effect catalog is rebuilt from plugin records, not serialized.

The installed Skyrim SE master yields **84** supported immediate restorative
ingestibles (90 structurally immediate chains, six with unsupported effects).
A real-master headless test runs `RestoreHealth01` (`0003EADD`) through the native
action: Health **40 → 65**, potion count **1 → 0**. Synthetic tests cover repeated
use, no overhealing, stale selection, dead players, missing effect targets,
equipment-index stability, last-instance cleanup, and rejection of poison,
scripts, conditions, timed/area effects, and malformed payloads. A headless egui
pointer test clicks the actual Use button and checks its identity-bearing action.
Verification: **993** plugin tests, **21** native inventory tests (lock-order
checking enabled), **12** debug-UI tests, and **64** existing save-I/O tests
passed. The real-master healing test was run explicitly and passed separately.

Consumable persistence now has synthetic and installed-master disk round-trip
tests. They save before use, after one use, and after depletion, then load those
slots backward, forward, and repeatedly into the same reconstructed world using
the production resource restoration, FormID remapping, and mutable-delta helpers.
Assertions cover health and stack counts together, unchanged equipment indices,
colliding item-instance handles, final-instance cleanup, no replayed use feedback,
and further consumption after loading. **66** save-I/O tests passed with lock-order
checking enabled, including the explicitly enabled installed-Skyrim test. This
is headless disk/overlay verification; it does not execute the Vulkan cell-reload
or full pending-load orchestration path.

A subsequent preflight regression reproduced consumption through a freed
instance handle. Consumption now rejects missing pools and freed handles before
changing health, count, or feedback; tests cover both final-item and multi-item
stacks and verify that rejection leaves arena slot reuse intact. The full engine
binary suite passed with lock-order checking: **2,184 passed, 29 ignored**.

The FO3/FNV path now decodes 20-byte integer-magnitude EFITs, self delivery,
72-byte MGEF DATA, and game-local Health/ActionPoints AV indices according to
[xEdit's FO3](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsFO3.pas)
and [FNV layouts](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsFNV.pas).
ENIT's three padding bytes are ignored (shipping records contain `CD CD CD`),
not interpreted as Skyrim poison flags. Counter-effect padding is also ignored.
Skill/attribute-scaled MGEFs remain unsupported; EFIT's redundant AV cache does
not override the MGEF target. Synthetic tests cover these distinctions and
reject truncated/cross-game payloads, non-self delivery, addiction, timed/area
effects, scripts, and conditions.

Installed-master probes identify **five** immediate FO3 restoratives (apple,
carrot, pear, potato, purified water), from seven immediate ALCH chains; FNV has
**zero** supported restoratives from one immediate chain. Both games' Stimpaks
contain CTDA branches, and FNV additionally contains timed healing: neither is
flattened or enabled by this change. The FO3 `WaterPurified` (`000151A3`) test
uses the native action, real disk save/load commands, and live-overlay helpers:
Health **40 → 60 → 80**, stack **2 → 1 → 0**, with backward/forward/repeated loads.
All three consumable disk/overlay tests (synthetic, Skyrim, FO3) passed with
lock-order checking; the plugin suite passed **994 tests, 27 ignored**.

The next ingestion step retains `Aid::authored_effects` separately from the
executable immediate subset. Each effect keeps its duration/area, FO3/FNV
delivery and cached AV, remapped condition FormIDs/global comparands, OR ordering,
string parameters, and original condition flag bytes. Malformed or orphaned
conditions invalidate the chain rather than being dropped. Parsing this metadata
does **not** enable conditional consumption. Installed-master tests verify FO3
Stimpak's two perk-gated branches (30/36) and FNV's four branches (5/6 over six
seconds and 30/36 immediately). The installed FO3 `RestoreHealthStimpak` MGEF also
uses archetype **34**, not the supported value-modifier archetype **0**; condition
evaluation alone is therefore insufficient to enable it. The plugin suite now
passes **996 tests, 28 ignored**, with the installed FO3/FNV chain test explicitly
enabled and passing separately.

Conditional immediate restoration is now connected to native consumption for
the checked `HasPerk` subset (Skyrim function 448; FO3/FNV 449). A separate plan
compiler checks every branch before execution: self/target context, literal
comparands, recognized flags/comparators, supported instantaneous MGEFs, and a
script/poison/addiction-free item header. Unknown functions are not delegated to
the general evaluator's zero fallback, which would make `unknown == 0` succeed.
Known condition lists use the existing OR/AND evaluator at the time of each use;
the caster and target both refer to the consuming player. A native test verifies
that gaining a perk selects the other branch without reinstalling the catalog,
and that all-false conditions change neither health nor inventory. Unsupported
branches cannot be hidden behind a false condition. The plugin suite passed
**997 tests**, and native inventory tests passed **23 tests** with lock-order
checking. This does not implement Stimpak archetype 34 or timed healing.

The installed FO3 master supplies one newly executable conditional item:
`BloodPack` (`00034051`), one unconditional health point plus 19 gated on perk
`00003131`. An explicit real-master native test verifies **40 → 41** without the
perk, then **41 → 61** after granting it in the same world/catalog, consuming one
item per use. Its no-perk path also passes the repeated disk/load-overlay test.
FO3 now exposes five unconditional restoratives plus this conditional one;
Skyrim remains at 84 unconditional/zero conditional, FNV at zero/zero. The full
engine binary suite passed **2,185 tests** before the additional ignored
real-BloodPack test, and both real-FO3 tests passed explicitly with lock-order
checking. No live Vulkan smoke was performed.

Perk ownership now participates in save/load rather than being treated as
spawn-only metadata. `Perks` and nested `PerkRank` serialize stable perk FormIDs
and ranks. Its opt-in replacing column restores populated/empty rows and clears
a saved absence on FormID-matched entities, including the persistent player;
unmatched entities remain untouched. Other component registrations stay additive.
An empty replacing column is retained in the snapshot, whereas an entirely
missing column is not interpreted as a removal. Typed decoding precedes any
replacement, and the overlay policy participates in the registry fingerprint.
**Compatibility:** adding this column changes the save schema fingerprint;
older snapshots are rejected, not migrated or silently default-filled.

A regression first reproduced loss of a saved rank. It now passes populated,
empty, and absent ownership loads backward/forward into the same live world.
The real BloodPack disk/overlay test checks both the 1-point and 20-point paths,
deliberately installing the opposite outgoing perk state before every load.
Verification: **55 save-library tests** and **68 save-I/O tests**, including
explicit installed-master tests, passed; save-I/O ran with lock-order checking.
This remains a headless overlay check, not the Vulkan cell-reload smoke.

The full engine regression suite subsequently passed **2,186 tests** with 31
ignored and lock-order checking enabled. Its first run took 415 seconds with
the last footstep test waiting alongside an ALSA/PipeWire thread. Footstep,
water-event, and reverb logic fixtures now use explicit `AudioWorld::headless()`
instead of opening the host audio device; the next full run took 5.90 seconds.
Production `new()`/`Default` still initialize audio normally. A new audio test
checks that explicit headless playback retains neither queued sounds nor their
shared references. This verifies logic without claiming audible playback or a
diagnosis of the unsymbolized backend wait.

Constant-rate, non-recover restorative Value Modifiers now run over their
authored duration. The inventory catalog uses one checked plan for immediate,
conditional, and timed branches. Use consumes one stack entry; timed branches
restore no health upfront, then tick in simulation seconds with the last frame
clamped to the remaining duration. Zero/invalid deltas do not advance effects,
overheal is discarded, and dead/zero-health actors cannot be revived by ticking.
`TimedRestorations` persists source/AV FormIDs, rate, and remaining time with
authoritative-absence replacement. The new registry column changes the schema
fingerprint again: earlier saves are rejected, not migrated.

Installed New Vegas data now exposes **two** base-restoration plans:
`NVBitterDrink` (`001613BD`, 2 health/second for 18 seconds) and `BloodPack`
(`00034051`, 1 immediate health plus 4/second for 5 seconds with Hematophage).
Real-master disk tests verify midpoint save/load, exact remaining restoration
after an oversized frame, repeated before-use/midpoint loads, inventory counts,
and Blood Pack's no-perk 1-point path. Skyrim remains at 84 immediate plans and
FO3 at five unconditional plus one conditional plan; neither adds a timed item
under the current capability check. Verification: **2,188 engine tests** passed
(32 ignored), **70 save-I/O tests** passed including installed masters with
lock-order checking, and **998 plugin unit tests**, one integration test, and
two doctests passed.

The timed decoder distinguishes FO3/FNV No Duration (bit 7) from Skyrim's bit 9;
it excludes no-death-dispel effects, and Skyrim keyword-dispel, no-recast, and
nonzero taper-duration effects. Layouts are checked against xEdit's
[FNV definitions](https://raw.githubusercontent.com/TES5Edit/TES5Edit/dev-4.1.6/Core/wbDefinitionsFNV.pas)
and [TES5 definitions](https://raw.githubusercontent.com/TES5Edit/TES5Edit/dev-4.1.6/Core/wbDefinitionsTES5.pas).
Rates above are authored base rates, not a claim of Survival/Medicine/perk
scaling parity. Each consumed timed instance currently runs independently;
game/equip-category-specific stacking and replacement remain to be verified
and implemented. These are headless native-action/overlay checks, not a live
Vulkan consumption or door-transition smoke.

Stimpak (`00015169`) now has a native consumption path in both FO3 and FNV.
The FO3/FNV Value and Parts archetype expands into Health plus the seven
canonical body-condition AVIFs. Those actor values are seeded at 100 for
populated FO3/FNV actors and share the existing saved damage/restoration layers;
no duplicate limb-health store was introduced. Missing mappings or runtime
values reject consumption before any inventory or health mutation. The mapping
and archetype follow the GECK [Stats List](https://geckwiki.com/index.php/Stats_List)
and [Base Effect](https://geckwiki.com/index.php/Base_Effect) descriptions.

ENIT's Medicine flag is now retained. Medicine-flagged restorative plans use
the live composed Medicine skill, clamped to its 0–100 range, and authored
`fMagicMedicineSkillBase`/`fMagicMedicineSkillMult` (documented defaults 1/2).
The magnitude multiplier is `base + multiplier * Medicine / 100`, per
[Ingestible Settings](https://geckwiki.com/index.php?title=Ingestible_Settings).
Timed doses snapshot their resolved rate at use time. This also scales FNV's
Bitter Drink, which its master flags as Medicine; the earlier 2/second figure
is its unscaled base, not its effect at a nonzero Medicine skill.

FNV's authored `IsHardcore` (586) conditions now select the saved
`HardcoreMode` resource. `hardcore on|off` changes that flag through the normal
console, and `hardcore` reports it. **This does not yet implement Hardcore
hunger, thirst, sleep, ammo weight, or companion-death rules.** Normal Stimpaks
restore health and limbs immediately; the authored Hardcore branch restores
health alone over six seconds. Fast Metabolism selects the authored 36 vs 30
immediate points, or 6 vs 5 points/second, before Medicine scaling. At Medicine
50, real-master tests verify 60/72 health and limb restoration in normal mode,
and the same health total over time with no limb healing in Hardcore mode.
Save tests cover both perk branches, mode restoration over the opposite live
flag, inventory/pool state, limb damage, and midpoint timed effects. Adding the
mode resource changes the schema fingerprint; prior snapshots are rejected.

Verification: **2,190 engine tests** passed (34 ignored), **71 save-I/O tests**
passed with installed masters and lock-order checking, the two explicit
real-Stimpak tests passed, and **999 plugin unit tests** plus **473 scripting
unit tests** passed. FNV now has three eligible restoration plans (Stimpak, Blood
Pack, Bitter Drink). This is still headless gameplay/overlay evidence; targeted
limb selection, combat limb damage/cripple penalties, Survival scaling,
ingestible stacking parity, and live Vulkan verification remain open.

This is not a general magic system: the remaining games' consumption, other timed effects,
poison application, addiction, scripted effects, other condition functions, linked abilities,
image-space effects, other perk/magnitude modifiers, audio/VFX, and item-use
script event delivery remain unimplemented. Unsupported items stay unavailable
without losing a stack. Live Vulkan gameplay and the consumption-specific full
save/reload smoke remain pending.

**Vitals bars + objective text HUD consumers (2026-09-20):** the two remaining
"presentation consumers of canonical ECS state" from this phase's list are now
live. The native HUD draws the player's vitals bars (bottom-left: per-game
Health/Magicka/Stamina for Skyrim, Health/Magicka/Fatigue for Oblivion, HP/AP
for FO3/FNV/FO4, resolved once per plugin load from the AVIF table into a new
`PlayerVitals` resource stamped by `install_catalog` — not serialized, the
values it reads stay in the saved `ActorValues` column; `current` subtracts the
damage layer from the composed undamaged `max`, so the bar shows exactly what
combat damage and restorative consumption read). It also draws active quest
objective lines (top-left: quest display name + authored objective text) for
running quests whose objectives a fragment has `SetObjectiveDisplayed` and not
completed/failed, composed from `QuestStageState` + `QuestObjectiveState` +
`QuestDefinitionRegistry` (`byroredux/src/objectives.rs`), deterministically
ordered by (quest FormID, objective index) and capped at four lines. Both are
gated by new `interface.show_vitals` / `interface.show_objectives` settings,
suppress during loading screens and benchmark captures, and keep the hidden
overlay's early-return cheap when they have nothing to draw.

**Live HUD gate (2026-09-20):**
[`p3-hud.sh`](../smoke-tests/p3-hud.sh) passes on the live engine — the
Character-mode player at the Bannered Mare (its `ActorValues` proven live by a
`modav` health bump), MS01 advanced to stage 15 through the canonical
`quest.setstage` fragment path, and both captures pixel-verified against the
exact colors `native-ui/src/hud.rs` paints: bars present in both, the objective title
appearing only after the fragment displayed objective 10. Two real defects
the first captures exposed and closed: the bench-window HUD suppression keyed
on `bench.frames_target` (which stays set through `--bench-hold`, so the bars
could never render in any smoke-style session — it now keys on
`harness_active`, keeping automatic `--screenshot` bench captures HUD-free),
and smoke cleanup now stops the engine under its `xvfb-run` wrapper (a leaked
engine's frame-time tail outruns byro-dbg's response window for every later GPU
smoke on the machine; since #7631 it is found by process ancestry, never by who
listens on the debug port). Derivation tools shipped with the gate:
`probe_objective_fragments` (which QUST stages call `SetObjective*` in real
`.pex` bytes) and `dump_stage_fragment_effects` (the production-lowered
effects per stage — MS01 stage 10 displays nothing; 15 is the display stage).

**Live re-equip reconcile (2026-09-20):** `equipment_appearance_system`
(Late, beside the other equipment-event readers) now hides and reveals a
living actor's gear meshes from its `EquipmentEventBatch` — spawn-time armor
roots carry `NpcEquipmentPart` ownership, so an unequip of that row maps
straight onto the meshes to hide, and re-equipping the same item reveals
exactly what the unequip hid. Dead actors stay death-reconciliation's.
Deliberately open halves: newly-acquired gear (no spawn-time root) needs the
corpse-restoration import path applied mid-life, and covered-skin re-exposure
needs biped-coverage composition. The **player** body is a bare capsule
today (no skeleton/meshes, `spawn_player_body`), so player ToggleEquip events
are observed but find no meshes — closing that needs a visible third-person
player body first (race skeleton + skin via the NPC assembly paths), which is
the next structural step for this phase.

**Player body attach (2026-09-28):** the structural step above is closed —
the player is no longer a bare capsule. `player_body::attach_player_body`
(called from `spawn_player_body`, Character mode only) resolves the same
`NPC_ 0x7` record `attach_to_player` consumed, then drives a
`NpcSpawnJob` **player-body variant** (`into_player_body()`,
`npc_spawn/resumable/mod.rs`) to completion with an unlimited budget: race
skeleton, race-skin/outfit armor meshes, and the standard
`NpcEquipmentPart` ownership stamps — the exact machinery every placed NPC
takes. The assembled root parents under the player capsule with the feet
offset (capsule half-extent), and the post-pass retargets every part's
ownership to the player entity (the wearer whose equip events
`equipment_appearance_system` matches) and strips any bhk-derived collision
the imports created. Deliberate NPC-path exclusions (all via the job flag,
pinned by tests): no identity stamps (no phantom second actor beside the
player), no inventory/equipment writes (would orphan the player's real
instance handles), no AI package, no loot-appearance state, no walk/idle
clips, and no bone colliders or ragdoll template — the player's physics
presence stays the capsule, the single body every interaction/occlusion/
combat ray excludes. The two camera-view pieces that make the body
observable: `PlayerCameraView` (FirstPerson default, V key /
`player.view [first|third]`) hides the body's meshes via `HiddenFirstPerson`
in first person and reveals them in third person, and a third-person boom
(`camera_follow_system`, 180 BU along the look direction, no wall collision
yet) plus body yaw following the look accumulator orient it. Gate:
[`p3-player-body.sh`](../smoke-tests/p3-player-body.sh) — Skyrim Bannered
Mare Character mode asserts the attach log, meshes + skeleton + part
ownership via the new `player.body` command, no self-targeting in
`interaction.status`, the first→third→first view toggle, and retains a
third-person capture. Still open at that checkpoint: third-person walk/idle
animation (the body moves rigid with the capsule), mid-life gear import for
newly acquired items (shared with the NPC re-equip scope note above), and
player FaceGen (vanilla ships no facegeom for the player record; #5095
closed the headless half — the pre-baked miss now assembles the head from
the head-part fallback (the race's base parts plus the player's authored PNAM
HDPTs, #5408), so the third-person player has head, eyes, hair and brows; a true per-player FaceGen face remains open).

**Third-person walk/idle animation (2026-09-29):** the rigid-body half is
closed — `player_body::attach_player_locomotion_animation` (the tail of
`attach_player_body`) gives the capsule the same motion-based playback every
placed NPC takes. The placement is the load-bearing decision:
`npc_walk_animation_system` watches a `WalkAnimation` carrier's own
`Transform` for per-tick XZ displacement, and the only entity the character
controller moves is the capsule (the body root hangs under it at a fixed
feet offset, so its local transform never changes) — so the capsule carries
a second `AnimationTarget` (at the body's assembled skeleton, letting a walk
take bind its player), the optional idle `AnimationPlayer`, and the
`WalkAnimation`; the spawn job's `player_body` finalize skips are untouched.
Per-game shape matches NPCs exactly: KF games (Oblivion/FO3/FNV) resolve the
shared `mtidle.kf` idle (desynced off the player record) plus the gendered
`mtforward.kf` walk through the NPC path's registry-warmed loaders (the FNV
child race flag included), while Skyrim+ resolves `SkyrimWalkClip` —
installed at cell load, which precedes the attach at boot — and freezes into
the standing shape when stationary, exactly like its ambient NPCs.
Deliberately no `WalkSpeed` (it feeds the AI locomotion procedures' stride;
the capsule controller owns player movement), and playback is
view-independent: first person hides the meshes (`HiddenFirstPerson`
already skips their palette builds), so a mid-stride view toggle reveals a
body already in stride. `player.body` now reports `anim=walk(…)` (+`idle(…)`
on KF games, `anim=none` when neither resolved), and `p3-player-body.sh`
fails without the walk half. Still open for P3: mid-life gear import for
newly acquired items and player FaceGen (a graceful data miss — vanilla
ships no facegeom for the player record).

**Mid-life gear import (2026-09-29):** the last substantive P3 gap is
closed — equipping a never-worn item now imports and attaches its worn
mesh at runtime, the corpse-restoration machinery applied to living
actors. The chain: `equipment_appearance_system` sees an `EquipmentChange`
whose form id matches no `NpcEquipmentPart` root, resolves the worn mesh
through the spawn path's own resolver (`resolve_armor_meshes` against the
retained body class — same gendered/raced ARMA dispatch a spawn would
have), and queues a `PendingGearImport`; `GearImportLoader` (stepped
beside the corpse loader, same provider cache and one-NIF-per-frame
posture) imports it against the actor's retained bone map, parents it
(the player's gear under the body root, so it turns with the facing yaw
and `set_player_view`'s restamp covers it), stamps the same
`NpcEquipmentPart` ownership the spawn path uses — so every later
unequip/reveal rides the existing paths — and the player's view gate
decides first-person hiding. Two new spawn-retained components make it
work: `NpcSkeletonBones` (the job's bone map, which only corpses retained
before) and `ActorBodyClass` (gender + race), both mirrored onto the
player capsule, the wearer every equip event names. Two canonical debug
doors drive it (`inv.add <form_id> [count]`, `inv.equip <form_id>` — the
latter queues the native menu's own `ToggleEquip` through `apply_action`,
never a separate mutation path). Verified live on Skyrim SE: add + equip
`00013921` queued the import, imported its gendered ARMA mesh against the
living skeleton, drew it on the body in third person, and the
unequip → re-equip cycle hid and revealed it through the standard
appearance paths. Deliberately open halves: biped-coverage composition
(the imported piece doesn't yet displace a mid-life skin beneath it —
the spawn path's displacement logic stays death-restoration's), weapon
models in hand, and NPC wearers are untested live (the path is
actor-generic; only the player route was driven). Remaining P3 scope:
player FaceGen (a graceful data miss — vanilla ships no facegeom for the
player record).

### P4 — Authored objective and dialogue loop

Goal: a small piece of shipping content can be followed and completed.

- Choose and freeze one Skyrim quest/objective fixture whose required PEX,
  QUST, SCEN, DIAL/INFO, PACK, and alias shapes are already mostly covered.
- Connect NPC activation to dialogue selection/presentation.
- Surface objective start/update/complete feedback in native UI.
- Add only the recognizers/condition functions/effects found missing by this
  fixture; do not broaden the catalog speculatively.
- Turn the route into a repeatable smoke with observable quest-stage and
  presentation assertions.

**Fixture frozen 2026-09-20:** [`p4-quest-fixture.md`](p4-quest-fixture.md)
pins MS01 "The Forsworn Conspiracy" (`0x00018B4B`) — the objective-densest
vanilla quest whose fragments lower through the production recognizer chain,
with the stage-15 objective display already gated live by `p3-hud.sh` and
stage 10 kept as the displays-nothing negative control. DIAL/INFO parsing
already exists; the fixture names its first blockers in order: NPC
activation → topic selection (the M47.1 evaluator covers the CTDA shape),
a native response surface, and completion transitions in the objective HUD.

**P4 progress 2026-09-29 (two of three blockers):**
[`p4-quest-fixture.md`](p4-quest-fixture.md) carries the per-blocker detail;
the short form — **blocker 1 (activation → topic selection)**: the
"NPC owns topic" edge is `DialRecord::quest_refs` + the live alias bindings
(`running_quests_binding_entity`); a Late exclusive consumes the player's
`ActivateEvent` on an alias-bound NPC and stamps `NpcDialogueTopic`
(`dialogue.status` reads it); NPCs are interaction candidates ("Talk" prompt)
only while a running quest's alias binds them. **Blocker 1 surfaced the
fixture's first parser trip:** Skyrim authors the quest→topic link as DIAL
**QNAM**, which `parse_dial` didn't read — 117 MS01 topics had empty
`quest_refs`. QNAM now feeds `quest_refs` beside QSTI. Eltrys's authored
cell is `MarkarthWarrens` (probe-pinned), where the live selection runs.
**Blocker 2 (response surface)**: `GameMenuPage::Dialogue` in the native
menu, opened once per fresh selection, showing the response text + the
owned-topic list; topic clicks lower through the same selection
(`select_topic_by_form_id`); input focus without sim pause (vanilla
dialogue is in-world — and a running world keeps the debug server
answerable for route smokes). Verified live: Eltrys activation selects an
MS01 topic, the surface presents his authored line ("What? By the gods,
Betrid....") with the authored prompt list, and the engine screenshot
captures it. Remaining blocker 3: objective-completion transitions in the
HUD, then the route smoke consolidating the whole loop.

**P4 closed 2026-09-30 (#5152/#5153):** blocker 3 landed on both faces —
the spoken line's `TIF_` INFO fragment now decodes and dispatches (OnBegin
at selection, OnEnd on change/close, through the canonical fragment
executor), and objective transitions announce themselves through the
journal banner. The consolidated route
([`p4-quest-route.sh`](../smoke-tests/p4-quest-route.sh)) gates the loop
live in Eltrys's authored cell: populate telemetry, activation → topic
selection → presented response, and the objective chain's real
displayed/completed transitions (15/35/36's pair). One deliberate gap,
documented on the fixture: the force-greet-entered blocking branch is
unmodeled, so player activation selects the authored top-level topic; the
dialogue-fragment stage advance is bin-test-gated until force-greet lands.
The route also surfaced and fixed a live defect: a bare relative `--esm`
launch silently lost string-table discovery (empty `Path::parent`), leaving
every localized string a placeholder.

### P5 — Persistence and session hardening

Goal: the complete slice survives ordinary play behavior.

**Process-restart baseline (2026-09-16):**
[`p5-save-restart.sh`](../smoke-tests/p5-save-restart.sh) passed on FNV and
Skyrim SE using isolated saves and debug port 19876. Each run requires actual
bound-input displacement from startup, writes a validated save, terminates
the engine process, launches a fresh process with `--load 1`, checks the
restored grounded body against the saved pose, and saves again. FNV's original
loading cover presents before restore and dismisses afterward; Skyrim uses
the existing no-artwork fallback. The embedded NIF animation-player hierarchy
fix removed the previously observed save-validation blocker without weakening
validation. Logs and snapshots are retained in `/tmp/byro-p5-save-restart.gPuzHI`
(FNV) and `/tmp/byro-p5-save-restart.4M7liQ` (Skyrim SE).
FNV passed again with the final ordered loading-lifecycle assertion in
`/tmp/byro-p5-save-restart.RXMPkN`; shell syntax and missing-data/SKIP contract
checks also passed for both fixtures.

**Fallout 3 persistence baseline (2026-09-17 UTC):** added `fo3.env`, derived
from installed `Fallout3.esm` CELL `MegatonMoriartysSaloon` (`00003A35`, 458
references), using the interior standoff at door `00003A5F`. The isolated
P5 run passed movement through bound input, grounded save/exit/fresh-process
restoration within one unit, and a subsequent valid save. In the initial run,
the body moved from `(1110.00,-64.01,-2.00)` to
`(1008.76,-64.01,62.52)` and restored at `(1008.77,-64.01,62.52)`.
The final run also required the ordered original loading-cover lifecycle:
LSCR `0002186A` / `Interface\\Loading\\loading_junktown.dds` presents before
teardown, then dismisses after restoration and a destination frame. Artifacts:
`/tmp/byro-p5-save-restart.BShlzZ/` (initial pose measurements:
`/tmp/byro-p5-save-restart.eKPloZ/`). This is lifecycle/log evidence, not a
new screenshot review. FO3 initially declared only this measured gate;
unmeasured door, traversal, and swimming routes still fail configuration
instead of implying coverage. Missing data still exits 77 on supported gates.
Shell syntax and the expanded three-title smoke-contract checks pass.

**Fallout 3 combat/restart failure (2026-09-17 UTC):** added a reproducible
P2 route using installed-data `MegatonMoriartysCustomer01`, reference
`00041709`, base `00041704`, health 180, with the authored lead-pipe inventory
leaf `00004337`. The normal bound-input attack path killed it in 23 attacks
at 8 damage, with floor support and an 18-body ragdoll. Inventory/equipment
and the same reference's death marker survived a fresh-process reload, but
the restored corpse failed `finite=true` despite all 18 bodies being present.
The gate remains **FAIL**, not covered as passing. Artifacts:
`/tmp/byro-p2-melee-core.D8Y2eq/` and repeat
`/tmp/byro-p2-melee-core.FG5ofA/`. The repeat added a mandatory pre-save
physics check, which passed before the restored sample failed. This narrows
the next investigation to restored ragdoll initialization/stepping, without
claiming that the first live sample proves long-term live stability. No
physics fix or relaxed assertion was applied.

**FO3 isolation follow-up:** debug-only `ragdoll seed` logging now records
body pose, scale, and mass at activation. A third full failure is retained at
`/tmp/byro-p2-melee-core.bNdMK1/`: every restored seed is finite, scale 1,
with authored masses approximately 1–9. The restored bind pose differs from
the animated live-death pose. Two explicit installed-data tests now import
the shipped humanoid skeleton and run its complete 18-body articulation for
600 steps at yaw 0 and -90 degrees, first in free fall and then on a single
flat floor at Y=-128. Both tests pass; the floor case also stays within 512
units of the placement. All 26 ordinary ragdoll-filtered tests pass. The
explicit tests require the archive (absence fails rather than silently
passing) and ship no game assets. These are isolation controls, **not a
reproduction or fix**: the full saloon's colliders, actors, and restore timing
remain absent, so the actual P2 gate stays FAIL and needs scene-level contact
and lifecycle investigation next.

The next controls added the saloon's 328 collision nodes from the static-object
index, and then 90 keyframed bone colliders for its five other direct NPC
placements. Both controls use the target's exact master-record position,
rotation, and scale, plus a second orientation offset by -90 degrees. All
four installed tests pass in both debug and release, checking 600 steps per
orientation and the 512-unit bound for supported-floor cases. This does not
reproduce full runtime assembly: item/container collider paths, animated
followers, the player capsule, and save overlays are still absent. The full
reload failure remains open. The next useful comparison is the actual live
physics world before/after the save overlay against these finite controls;
do not attribute it to the skeleton or globally raise solver iterations on
this evidence alone.

Actual-world diagnostics in `/tmp/byro-p2-melee-core.XSKCgo/` show the same
424 total bodies and 208 static colliders before and after restart; death
changes kinematic bodies from 124 to 106 in both sessions. P2 now retains
`phys.stats` at startup and `phys.stats`/`phys.census` around save/restart.
A copied-save replay at `/tmp/byro-fo3-ragdoll-trace.4B5g6J/` uses optional
trace-level root-body logging: the restored root starts finite at
`(1049.374,-63.520,-332.549)`, then jumps to approximately
`(2.108e12,-1.892e11,-3.318e11)` on the next observed simulation frame.
This is an immediate blow-up, not demonstrated gradual settling drift.
Temporary logging found no >100-unit pushes through `push_kinematic`; that
logging was removed, and it does not rule out the separately queued player
motion or smaller collider displacements. A fifth headless control warms,
empties, and repopulates the same physics world before activating the ragdoll;
it also passes both orientations for 600 steps. At this investigation point,
full runtime save restoration still failed; neither stable body counts nor this
limited world-reuse control proved the lifecycle correct.

**FO3 restored-ragdoll recovery (2026-09-17 UTC):** the copied-save replay
showed the first bad solve was a finite-but-impossible displacement, not only
a NaN: the root could jump from `(1049.374,-63.520,-332.549)` to trillions of
BU in one physics substep. `PhysicsWorld` now snapshots every live dynamic
body before each substep (new ragdolls are not yet present in Rapier's active
islands on their first solve), rejects non-finite or >2,048-BU substep movement,
restores the prior pose, and detaches the affected multibody articulation via
Rapier's supported API. This is a contained recovery path, not an assertion
relaxation: it preserves ordinary solver behavior unless a solve is already
invalid. The untouched copied save logs one recovery, then finite corpse
motion without recurrence. The full FO3 P2 gate passed in
`/tmp/byro-p2-melee-core.kHZjTh/`: all 23 real 8-damage attacks, save,
fresh-process reload, inventory/equipment, death marker, and 20 post-restart
finite/within-512-BU ragdoll samples passed. Physics unit coverage includes
both NaN and finite impossible-jump recovery.

The final P2 recheck also passed on the existing reference fixtures: FNV
(`/tmp/byro-p2-melee-core.ZeBhtU/`) and Skyrim SE
(`/tmp/byro-p2-melee-core.HjBBbh/`) each completed their real bound-input
melee kill, isolated save, fresh-process reload, inventory/equipment and death
marker restoration, and the same twenty finite/within-512-BU corpse samples.
Together with the FO3 result above, this verifies the measured combat/restart
route on all three installed legacy-title fixtures; it does not establish the
unmeasured door, traversal, water, quest, or soak routes for every game.

**Fallout 4 P0/P2 routes (2026-09-17 UTC):** `fo4.env` now freezes the
installed vanilla `MedTekResearch01` exterior door `000456BA`, whose probe
derived Y-up standoff selects the authored Commonwealth destination `(5,13)`.
The real-data P0 smoke passed in 17.6 seconds: native `[E] Open`, one normal
`KeyE` binding edge, one canonical `ActivateEvent`, the deferred transition,
and 39,533 loaded source entities. The same fixture's P2 run
(`/tmp/byro-p2-melee-core.UIuOUa/`) passed its blocked-hit arms, all 23
grounded 8-damage attacks against `LvlFeralGhoul` reference `00084CEC` / base
`00075337`, death, slot save, fresh-process reload, and twenty finite,
within-512-BU restored-corpse samples. This ghoul skeleton provides no authored
bone bodies, so spawning creates one torso-height keyframed capsule and a
matching one-body fallback ragdoll template; death replaces that keyframed body
with one dynamic physical body. This proves targeting, combat, death, and
persistence without misrepresenting it as authored multi-bone FO4 ragdoll
fidelity. FO4 character traversal, water, quest, and soak routes remain
explicitly unmeasured configuration errors rather than inferred coverage.

**Fallout 3 P0 door route (2026-09-17 UTC):** `fo3.env` now freezes the
installed `MegatonMoriartysSaloon` door `00003A5F`. The probe-derived Y-up
standoff reached the authored `MegatonWorld (-1,-7)` destination through the
normal `[E] Open` prompt, one `KeyE` binding edge, one `ActivateEvent`, and the
deferred transition. The real-data P0 smoke passed with 2,635 source entities;
P1 traversal remains explicitly unmeasured.

This closes only the pose/process-restart baseline, **not P5**: the native
F5/F9 event path, inventory/equipment/quest/world-state assertions, graceful
quit, debug Vulkan validation, and the 30-minute soak still need live gates.

**P5 hardening closure (2026-10-01):** those gates now exist and pass. All
player input enters through the canonical boundary — `input.press
quicksave`/`quickload` resolve through `ActionBindings` to the same F5/F9
edges the winit handler intercepts, joining the deferred `PlayerSaveAction`
queue (#3113; the debug press is an alternate frontend, not a second
implementation), and the new `engine.quit` console command requests the same
orderly shutdown the window close button and pause-menu Quit use (one frame
later, so a quicksave deferred alongside the quit still executes).

- **Native F5/F9 + graceful quit + validation** —
  [`p5-f5-f9-quicksave.sh`](../smoke-tests/p5-f5-f9-quicksave.sh): two F5
  ring slots (0-based, `SAVE-D3-02` resume) validated through `save.info`,
  F9 in-process pose restore to the *quicksaved* pose (the gate also asserts
  it is neither the pre-save spawn nor the post-save moved pose),
  `engine.quit` exit 0 with the shutdown teardown logged, and the whole
  session under `BYRO_VALIDATION=1` with the Khronos layer reporting zero
  errors. PASS on FNV, FO3, and Skyrim SE.
- **Quest/objective state** —
  [`p5-quest-persistence.sh`](../smoke-tests/p5-quest-persistence.sh) (MS01
  in MarkarthWarrens): the objective chain quicksaved at stage 15, advanced
  through the stage-36 conditional pair (35 displayed, 20 completed, 22
  displayed), F9 **reverts** quest state to the quicksaved point
  (`current-stage: 15`, objective 22 un-displayed — a merge instead of a
  revert fails the gate), the restored chain advances live again, and the
  re-advanced state survives a graceful-quit + `--load` restart.
  `QuestStageState`/`QuestObjectiveState` were already saved resources
  (#1862/SAVE-07); no save-coverage extension was needed — the existing
  change-form set already covered every P0–P4-introduced mutable state the
  gates exercise (caches, bindings, targeting, GPU handles, and transient
  events remain re-derived, not saved).
- **Door transitions** —
  [`p5-door-transition.sh`](../smoke-tests/p5-door-transition.sh) (FNV):
  F5 inside → one bound-input E edge through the authored door → F9
  cross-cell restore back to the interior standoff (≤1 unit) → the restored
  world is playable (the same door opens again) → the exterior quicksave
  survives a graceful-quit restart (`--load`, exterior grid + pose ≤2 units).
- **Combat/looting/equipment** — gated by `p2-melee-core.sh` across
  FNV/FO3/Skyrim SE/FO4 (kill, loot, inventory/equipment, death marker, and
  restored-ragdoll samples across a fresh-process reload); no new coverage
  required. The P5-closure re-run failure was resolved 2026-10-02
  (**#5156** closed): the "spawn at a door" half was authored behavior
  (`authored_spawn`'s COC/XTEL column — the preflight never depended on the
  player pose) and the "GSTrudy never spawns" half was the #4813 Initially
  Disabled decode correctly withholding a scene-gated ACHR; the fixtures
  retargeted to live-at-start actors (FNV GSSettlerCM `0x104F08`, FO3 Nova
  `0x003B3F` — plus a FormID-padding fix in the FO3 pin itself, since
  mesh.info prints `0x{:06X}`). The re-run then exposed #5160 (zero-width
  swing rays threading bone gaps, fixed with a swept 12 BU corridor) and
  the live-fight articulation explosion that kills the engine through
  rapier's multi-SAP (**#5161**, the same instability the 2026-09-17
  restore panic above recorded). Gates of record (2026-10-02): **FNV and
  FO3 PASS end-to-end** (kill → ragdoll → save → process exit → reload →
  persistent kill + finite corpse); Skyrim SE is blocked on #5161
  (fight-triggered — pure load + 75 s idle survives). Artifacts:
  `/tmp/byro-p2-melee-core.GEyXf9` (FNV), `.zFUoas` (FO3), `.IxFvCw`
  (the Skyrim #5161 failure).
- **30-minute soak** — [`p5-soak.sh`](../smoke-tests/p5-soak.sh): repeated
  per-cycle control walks (≥10 BU each way), F5, one door transition out,
  F9 session replacement back; fails on panic, stuck transition, lost
  player control, or RSS growing past 1.5× the 3-cycle warmup baseline, and
  records the full curve to `soak.csv`.
  **Gate of record (2026-10-01): PASS — 30 min, 82 cycles, 82 quicksaves,
  82 door transitions, peak RSS 3344 MiB** (warmup baseline 2588 MiB at
  cycle 3; the 1.5× line was 3882 MiB), no panic, stuck transition, or
  control loss — artifacts `/tmp/byro-p5-soak.X34dol`. The curve shows a
  slow ~0.9 MiB/cycle creep (2.65 → 3.34 GiB over 82 cycles) that stays
  under the gate's unbounded-growth line for 30 minutes but is worth
  re-reading on a longer soak once #5155's restore defect is fixed.
  The soak's shakeout filed **#5155**: an intermittent (~1-in-50 restore
  cycles) quickload restore that pins the body at the exact quicksaved pose
  with `grounded=false` and the fall velocity clamped — both ground-contact
  authorities read no support (details and hypotheses on the issue; the
  first occurrence predated the per-second body samples and physics census
  the gate now captures on that failure). The pose-fidelity assert anchors
  on the engine's own restore line because the pre-F5 poll is stale by
  seconds on the sloped porch (observed cycle 20, 2026-10-01: poll skew of
  ~3.7 units on a grounded, sliding body).
- **Release baseline** — 300-frame release bench on the reference route
  (FNV `GSProspectorSaloonInterior`, `--player`, FSR 3.1 Quality default,
  2026-10-01): **wall_fps=124.6, wall_ms=8.03, frame_p50_ms=8.71,
  frame_p95_ms=9.88**, `frame_max_ms=107.44` (first-frame pipeline compile),
  `draw_ms=7.22` (fence 6.15, `gpu_main_render` 7.08), 2359 entities /
  382 meshes / 803 draws / 25 lights, **peak RSS 1.62 GiB** for the whole
  bench session (`/tmp/byro-p5-baseline.{out,err}` retained). No measured
  blocker to the playability gate; nothing to optimize on this evidence.

With these gates, every P5 requirement from the list above has live
coverage on real data; the phase closes per the work rules.

## Second route — Fallout: New Vegas (2026-10-22)

The work rules end on "once the slice closes, add a second game route to
expose false Skyrim-specific assumptions." FNV is that route: the project's
reference title, already the fixture of most P0/P1/P2/P5 gates, and the one
whose quests run on a different machine (ObScript result scripts, no quest
aliases) from Skyrim's (Papyrus fragments, alias-bound speakers). The P3 and
P4 gates were Skyrim-only, and building their FNV twins found the
assumptions the rule was written for.

**The route.** Boot `GSProspectorSaloonInterior` in Character mode. Sunny
Smiles force-greets the player and offers "Back in the Saddle" (VCG02); her
"teach me" line starts the quest and sets its first stage; the stages the
world sets later (the geckos at the well) display, complete and advance its
objectives; the HUD shows HP / AP / RAD and the objective; the player door,
traversal, melee kill + loot, F5/F9, door saves and restart all hold.

**What the route found** (each fixed, each now gated):

- **Result scripts never ran.** FO3/FNV quests display objectives and set
  stages from the scripts a `QUST` stage item and an `INFO` carry inline;
  the parser kept a `has_script` flag only, so no Fallout-era quest moved on
  its own. Parsed and run now
  ([`scripting.md` §M47.3 — result scripts](scripting.md#m473--result-scripts-2026-10-22)).
- **A force-greet loop.** Sunny's greeting records the meeting in its End
  script (`set VFreeformGoodsprings.bMetSunny to 1`), the variable her
  force-greet package is gated on. With the script never running she greeted
  again after every boot and every reload — the #6052 `dialogue.end`
  workaround in the gates was masking it. Her approach after a restore is
  one candidate for the restored-pose drift the P5 FNV gates showed in this
  session's first baseline; the other is that those gates' windows sat on
  the desktop session and took its input (see "Headless runs" in the
  [smoke README](../smoke-tests/README.md)). Neither was isolated; both are
  gone from the gates of record below.
- **Topics reached only by link were unselectable.** Topic selection
  accepted only a topic an alias-bound running quest owns; FNV quests bind
  no aliases, so every quest topic (reached through the spoken line's
  `TCLT` links) was refused. A topic the open menu offers is selectable now.
- **Two VM defects** that had been setting tutorial stages at every boot,
  invisibly until the stage items ran: `GetPCMiscStat` read its stat code as
  the count, and a condition that read a declined getter took its branch on
  the `0` stand-in. Fixed (stat-code table; fail-closed `If`).
- **Saves broke on the first scripted relation.** Stage 10's `SetAlly` put a
  row in `ObScriptLedger`'s `(faction, faction)` map, and JSON cannot key an
  object by a tuple: every later quicksave failed. Nine tuple-keyed saved
  maps now write `[key, value]` pairs (`serde_pairs`; old saves read
  unchanged — they could only hold the maps empty).
- **#5155 made deterministic, then fixed.** With Sunny no longer nudging
  the capsule after a load, every FNV save → `--load` restore pinned the
  body at the saved pose with `grounded=false` and the fall velocity at the
  clamp — the soak's 1-in-52 signature, now on every restore. The issue's
  "both authorities read no support" was not quite it: the walkable support
  probe only runs for a capsule grounded last frame, a restore hands over an
  ungrounded one, and on that saloon floor the KCC alone sweeps every
  gravity request to zero without calling it ground (on a flat cuboid it
  does, measured). A fall swept to no descent now asks the walkable probe
  once (`fall_blocked`, `systems/character.rs`); the restored capsule is
  grounded on its first frame.
- **A headless FNV player.** `player.body` counted only the pre-baked
  (Skyrim+) path's head parts; the runtime path's race head is marked too.
- **The HUD's Fallout vitals.** HP and AP were drawn; the radiation gauge
  joins them — `RadiationRads` against the master's last `RADS` sickness
  stage (1000 rads on FNV), an accumulating gauge rather than a pool.
- **Tutorials are real.** CGTutorial's items raise the vanilla boxes (first
  rads → "Radiation"), each pausing the world until answered; `ui.answer`
  and `smoke_answer_message_boxes` answer them.

**Gates of record (2026-10-22, headless — `env -u WAYLAND_DISPLAY -u
XDG_SESSION_TYPE xvfb-run -a <gate> fnv`):** `p3-hud` PASS (HP 200/200, AP
80/80, RAD 250/1000 pixel-verified; the objective from VCG02's stage-5 item);
`p3-player-body` PASS (35 meshes, `head_parts=1 face_parts=1`, view toggle);
`p4-fnv-quest-route` PASS (force-greet → "teach me" → result scripts start
VCG02 → stages 45/50 → Sunny's follow-up greet completes 40 → the reply hands
over 60 5.56mm rounds and displays 50 — captures show the HUD banners and the
presented lines); `p5-fnv-quest-persistence` PASS (F9 reverts to stage 10,
the meeting variable survives, no stage script re-runs, restart keeps stage
45); `p2-melee-core` PASS; `p5-save-restart` PASS; `p5-f5-f9-quicksave` PASS
(validation clean); `p5-door-transition` PASS; `p0-door-interaction` PASS;
`p5-soak` PASS — 30 min, 57 cycles, 57 quicksaves, 57 door transitions, 114
quickload restores (none pinned ungrounded: the #5155 signature), peak RSS
2817 MiB (restructured: each cycle returns to the standoff by F9, not a
frame-counted walk back — see the smoke README). `p1-character-traversal`
PASS on a display (its frame-counted route overshoots at Xvfb's ~31 FPS).

**Closed after the gates of record (2026-10-23).** The third-person
checkerboard on the FNV player's outfit and hair was an unflushed texture
batch: the body spawn job's NIF imports only *queue* their DDS data (each
material points at a reserved bindless slot whose descriptor stays the
checkerboard), the cell load's `flush_pending_uploads` had already run, and the
queued handles (327-332, past the cell's 325) were never uploaded. The head and
hands rendered only because the cell's own NPCs had uploaded them.
`attach_player_body` now calls `flush_pending_loose_textures` after the job
(`p3-player-body` capture: hair, shirt and shorts textured). The dialogue page
now heads a line with what the player would click — the INFO's `RNAM` prompt
(1,411 FNV INFOs author one; now parsed as `InfoRecord::prompt`), else the
topic's `FULL`, else its editor ID — instead of
`VCG02GSSunnySmilesTopic000`.

**Open follow-up.** The vanilla MenuXml `RadiationMeter` (`--hud`) is not
wired; the native HUD's RAD gauge is. `hud_main_menu.xml` authors only the
visuals (a bracket image, a pointer arrow at `y=25`, two empty text fields, all
`alpha 0`) and a `_RadiationLevel` trait defaulting to 0; the code that maps
rads to the pointer position, the fade-in and the label strings is not in the
XML, and none of the local GECK/UESP references describes it. It stays unwired
until that mapping is sourced.

### From the beginning — a new game (2026-11-11)

`--game fnv --new-game` (or `--cell GSDocMitchellHouse --new-game` with explicit
archives) starts New Vegas as the original does, and the route runs from Doc
Mitchell's house to Goodsprings with no console step a player would not take.
`docs/smoke-tests/fnv-new-game.sh` gates it end to end.

**The route.** The engine starts the intro quest VCG00 at stage 0 (no record or
script in the masters starts it; its own `MenuMode` block runs under the
original's new-game menus): `FNVIntro.bik` plays full screen, decoded in the engine
(`PlayBink "FNVIntro.bik" 1 1 0 1`: Escape ends it; a Bink 2 file plays
with its first audio track), the player is moved to `VCG01PlayerStartMarkerREF`, and VCG00
hands over to VCG01. Doc's
lines chain through their End result scripts; the five character-creation screens
open on a native page (name, sex and race, SPECIAL from the Vit-o-matic, tag
skills, traits); the player walks to the tester, uses it, sits on the couch for
the psych test, follows Doc to the exit; Doc's outro gives the Pip-Boy, the
Vault 21 jumpsuit and the starting gear; VCG01 ends at 200, VCG02 starts, and the
front door opens onto Goodsprings.

**What the route found** (each fixed, each gated by `fnv-new-game.sh` or a unit test):

- **A stage result script could not write its own quest's variables**
  (`set VCG00.fTimer to 3` in VCG00's stage 90 was refused as "the running
  script"). The guard now compares scripts, not owners (`remote_variable`).
- **Scripted `Say` / `SayTo` lines had nothing to say on FO3/FNV**: the dialogue
  registry held only SCEN-referenced topics. It now also holds every topic a
  script names in its `SCRO`s; a said line runs its INFO's Begin and End result
  scripts (GECK *Category:Dialogue*).
- **`Begin MenuMode [code]` blocks never ran** (GUI-EVT-006). Quest scripts run
  them on their own cadence while a matching menu is open, including the frames a
  native page pauses the world; VCG01 moves 36 → 40 under RaceSex (1036).
- **The character-creation menus were only logged.** `chargen.rs` opens them on
  a native page (`GameMenuPage::CharGen`, labels from the records), reports the
  open one's code to `MenuMode`, and applies the answer: a saved
  `CharacterIdentity` (name, sex, race; v125), SPECIAL bases, tag skills through
  `SetPlayerTagSkill`'s path, traits as perks. A sex or race change rebuilds the
  player's body and reconciles the worn gear. `chargen` answers it from the console.
- **Per-effect spell conditions and value-less marks.** `PlayerConcussed` was
  recast every quest tick (its `Concussion` mark never landed, so
  `HasMagicEffect` stayed 0) and its Perception -4 ignored the effect's
  `GetActorValue PerceptionCondition <= 0` gate. Lasting marks now land, and an
  effect's own CTDAs gate its value while it runs.
- **Player furniture, Travel-to-furniture, ObScript activators.** The player can
  sit (`IsCurrentFurnitureRef`); a Travel package to a chair seats the actor (CS
  *Travel Package*); a reference with an ObScript `OnActivate` block is an
  activation target.
- **Follow-up lines (`TCFU`).** A finished line with follow-ups says the first
  that passes — Doc's whole outro.
- **Equip events from a spoken line were lost** (the gear reconcile ran before
  dialogue in `Late`); and **a Dialogue package's Trigger Location (`PLD2`) was
  ignored**, so a far greeter (Bonnie Springs' Melissa) walked at the player
  and, stuck, greeted from 28,000 units away. `p4-fnv-quest-route.sh` now proves
  Sunny's follow-up waits at her trigger before driving the greeting.
- **A resident `Enable()` brought nothing in** (#5065's enable edge). VCG02's
  sarsaparilla bottles are enable children of the initially disabled
  `VCG02BottleMarkerREF`, which Sunny's bark enables while Goodsprings is loaded;
  they stayed bare roots — no mesh, no body — until the cell reloaded. The
  enable edge now fills the withheld root in place through the reference loader
  (`cell_loader::enabled`), so its scripts keep their entity and variables and
  get the `OnLoad` the original runs when 3D loads. A shot that stops on a bare
  root collision now reaches the placement's `OnHitWith` through
  `PhysicsSourceForm`.
- **Sunny could not leave the saloon** (cross-cell actor travel, PRD
  `cross-cell-actor-travel`, #6850). VCG02 stage 10 sends her to a marker outside; an
  actor now routes to a load door of its own cell whose `XTEL` leads into the
  destination's space, passes it, is recorded in a saved FormID-keyed relocation
  ledger (`ActorRelocations`, save v126) and is spawned in its new cell at the door's
  pose, never in its home cell. `actor.where` reports the state. Behind it:
  exterior and interior NAVM tiles were never made resident (the parser moves every
  cell's NAVMs into the global map; the loaders read the emptied per-cell lists), and
  the cross-tile graph ignored the authored `NVEX` links, so Sunny now walks a real
  route to the shooting range.
- **Sunny's lines never reached the player.** FO3/FNV quests bind no aliases, so an
  NPC offered only topics a spoken line linked to; every running quest's topics are
  now offered (the INFO conditions pick the speaker) and an activation opens on
  GREETING. A Say-Once line is spent when it starts, not when it is asked for (the
  range trigger asks twice in one frame); a Travel package to the current location
  stays where the actor is; and a script's `player.equipitem <weapon>` wields it
  (the bark hands over a Varmint Rifle). `fnv-vcg02-route.sh` gates all of it.

**Fallout 3's birth (2026-11-17).** `--game fo3 --new-game` opens Vault 101 (`Vault101d`)
and starts the quest the shipped `Fallout_default.ini` names in `SCharGenQuest`, CG00
("Birth", `0001f388`), at stage 0: the same start as VCG00, now read from the INI for
both games (`chargen_quest`). The new-game handler of `Fallout3.exe` enables that quest
(`TESQuest::SetEnabled`), and nothing else starts it. CG00's own scripts then run
(stages 0, 5, 6, 8, 9, 10, 18, 20, 22, 38, 40, 42, 60, 62, 65, 80, 85, 90, 100): the "Choose
sex" message box (`ui.answer`), the name entry (`chargen name`), the race and sex page
(`chargen race`), and the quest stops at 100 and CG01 ("Baby Steps") starts at its stages
0, 5 and 10. Every stage's result script reported `Completed`. Observed in one headless
run, driven by the console; nothing was watched on screen, and which commands inside those
scripts had an effect (the imod fades, `addscriptpackage` for the player, the actors'
`evp` animations, the baby's cry) was not checked.

**Oblivion's prison (2026-11-18).** `--game oblivion --new-game` opens the Imperial Prison
(`ImperialDungeon01`) and starts `Charactergen` (`0002466E`) at stage 0. `Oblivion.exe` names it as
the compiled-in default of `sCharGenQuest` (`Oblivion_default.ini` does not set it), and its
new-game handler (`0x5b5df0`) enables it. Stage 5 starts MQ01 (the tutorial quest) and does
`player.moveto CGPlayerStartMarker`. Oblivion's player `MoveTo` was declined because the CS says it
also ends the script; it now queues the move as Fallout's does and ends the script
(`Action::Returned`).

Observed in headless runs, the player standing within 610 units of `CGValenDrethTauntMarker` (the start
marker is about 620 away, so the original player walks a few steps): stages 0, 5, 6, Valen Dreth's taunts
(`tauntCount=4`), 9, then the Emperor conversation through `CharGenMain` (Renote's, Baurus's "Yessir."
which sets 10, Renote's `OnPackageDone` which sets 12) to 13. Baurus's cross-cell travel was what held
it at 9: his package `BaurusGuardMartinCloudRulerGreatHall` carries `GetStage MQ05 >= 90` (false) beside an
uncatalogued condition function (230), and package selection passed a whole list for one unreadable term,
so he left for the Cloud Ruler Temple and his script stopped. Selection now passes a list unless a
readable term refutes it (`evaluate_unless_refuted`), still open on the unreadable ones.

Stage 14 is set by `CGTriggerZoneCellScript`'s `OnTrigger player` on reference `00097A3B` (base
`00097A3C`, model `meshes\Dungeons\Misc\Triggers\TrigZone02.NIF`, scale 1.3). Oblivion authors a trigger
zone as a Havok phantom in its model (a `bhkSimpleShapePhantom` over a `bhkBoxShape`; there is no `XPRM`
on the reference and no `BSBound`), and the engine built volumes from `XPRM` only, so the reference got
no `TriggerVolume` and its `OnTrigger` never ran. A scripted static whose script has a trigger block
and whose model authors a phantom now gets a volume from the cached `phantom_bounds`, oriented and scaled
with the placement (`trigger_volume_from_phantom`, `has_trigger_block`). This zone is a strip about 54
units wide and 534 long across a raised platform at `x ~ 810`.

Observed headless: with the player moved onto that platform once the quest was at 13, stage 14 fired at
once. It stops at 14: stage 15 is set by Glenroy's `OnPackageDone CGGlenroyToMarkerB`, whose package is a
Travel to the player (`PLDT` type 0, target `0x14`, radius 120). The arrival event already fires; Glenroy
never arrives. He walks straight and stalls against geometry near (24, 133, -330), and Oblivion's walk
graph (`PGRD`, no `NAVM`) was not read at all. Travel now routes over a cell's pathgrid
(`systems/pathgrid_path.rs`, `PathGridTile`) once the character controller has blocked its straight walk
for 1.5 s (every walking mover does, see [navmesh-pathfinding.md §11](navmesh-pathfinding.md#11-oblivion-pathgrids-pgrd)); routing every walk over the grid from the start sent the party into the stair walls. It still
stops at 14: the Emperor's party spawn on the prison stairs and hover 100-150 units above the grid's points
(NPCs have no gravity), and the grid's heights do not match the surfaces they stand on, so the grid route
from Glenroy's stall point does not reach the platform either. The next piece is why they spawn above the
stair and hover, not more pathing. Nothing was watched on screen.

**Not modelled yet.** The movies' mute and pause-music flags, Papyrus
`Game.PlayBink`, the INI start sequences, which audio track a movie plays (PRD `bink-video-playback`,
#6855); face sliders (GUI-NG-005); an unwatched actor's offscreen arrival and multi-hop routes
(`cross-cell-actor-travel` Phase 3, #6854); a live `Disable()` (the rest of #5065);
the MenuXml documents these screens have in the original (the page stands in,
GUI-PAGE-002 / Q4).

## Work rules

- Capability beats visual polish until P5 closes, unless a rendering defect
  prevents the player from reading or completing the reference route.
- Every player action enters through a canonical action/event boundary; debug
  commands are alternate frontends, never separate implementations.
- Every phase closes with a real-data smoke. Unit tests protect algorithms and
  lifecycle contracts but do not substitute for a playable route.
- Prefer one deep, observable content fixture over broad partial support. Once
  the slice closes, add a second game route to expose false Skyrim-specific
  assumptions.

## Immediate queue

1. ~~Run W0 on Skyrim `(2,-10)`, freeze the waterline/shore/underwater/LOD
   poses~~ — closed 2026-09-04.
2. ~~Implement W1 character swimming and current response through the canonical
   action + water-contact boundaries; close enter → swim → surface → exit
   first.~~ — closed 2026-09-09.
3. Use the W0/W1 captures to choose the first W2/W3 defect by evidence
   (coverage/seam before local shading polish), then re-run the same fixture.
4. ~~Add P1 gamepad physical sources and resume P2 combat readiness after the
   water gate, carrying the now-passing door-return boundary route through the
   eventual 30-minute soak.~~ — the 30-minute soak itself is now a P5 gate
   (`p5-soak.sh`, closed 2026-10-01); gamepad physical sources and the
   remaining P2-combat polish continue as roadmap work, not slice blockers.
5. W4's underwater audio / breath feedback now has its traversal prerequisite:
   the breath reserve and drowning damage are already live and observable on
   `player.status`, so the remaining work there is presentation.
