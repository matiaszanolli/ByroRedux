# Physics

ByroRedux runs a Rapier3D-backed physics simulation on top of the
`CollisionShape` / `RigidBodyData` components the NIF importer has been
populating since N23.6. The bridge lives in its own crate
(`byroredux-physics`) so that `core` stays physics-agnostic and the
loose-NIF viewer path can opt out just by not inserting the
`PhysicsWorld` resource.

Source: [`crates/physics/src/`](../../crates/physics/src/)

> History note: this doc opened as the M28 Phase 1 ("make the parsed
> collision data live") writeup. The simulation has since grown a
> kinematic character controller (M28.5), a one-collider-per-part spawn
> path (#373), render-geometry compatibility proxies for opaque
> FO4+/FO76/Starfield packed Havok, and a `ContactConfig` resource that
> unifies the contact tunables. Sections below are reconciled against the
> tree as of 2026-08-07; the milestone-by-milestone narrative is kept where
> it still explains a design decision.

## At a glance

| | |
|---|---|
| Backend             | [Rapier3D 0.36](https://rapier.rs) over parry3d 0.31 (glam 0.33 math, BVH broad phase) |
| Fixed tick rate     | 60 Hz with a sub-step accumulator, capped at 5 substeps/frame (`PHYSICS_DT`, `MAX_SUBSTEPS`) |
| Gravity             | −686.7 BU/s² (≈ −9.81 m/s² scaled to Bethesda units, 1 m ≈ 70 BU) |
| Units               | Bethesda units throughout — Rapier never sees metres |
| Character           | M28.5 kinematic capsule controller — gravity + collide-and-slide + jump |
| Compatibility       | Classic `bhk` shapes decode directly; opaque packed Havok gets layer-aware render-geometry proxies with per-cell coverage telemetry |
| Tests               | Unit coverage spans the physics crate, character controller, NIF collision translation, and cell-loader fallback policy |

## Data pipeline

Physics is additive on top of everything the importer already does:

```
NIF (.nif)
  └─ parse_nif()                              crates/nif/src/
      └─ bhk*CollisionObject → bhkRigidBody → bhkShape chain
         └─ import/collision/mod.rs::extract_collision  crates/nif/src/import/collision/mod.rs
            └─ (CollisionShape, RigidBodyData)       physics-agnostic ECS components
         └─ summarize_collision_authoring()          classic / packed / phantom census
            └─ CachedNifImport                       survives the parse/import boundary
               └─ cell_loader / scene spawns          byroredux/src/cell_loader/spawn.rs
                  - Transform + GlobalTransform
                  - CollisionShape
                  - RigidBodyData
                  - layer-aware compatibility proxy when packed data is opaque
                     └─ physics_sync_system registers in Rapier
                        - RigidBodyHandle + ColliderHandle(s) → RapierHandles
```

No parser or importer changes were needed for M28 Phase 1 — the
collision data was already sitting on entities since N23.6, it just
wasn't being read by anything. The physics system is the thing that
makes it live. (FO4 / FO76 / Starfield are the exception — see
[Packed-Havok geometry fallbacks](#packed-havok-geometry-fallbacks)
below.)

## Crate layout

```
crates/physics/src/
├── lib.rs         Crate root, re-exports
├── config.rs      ContactConfig resource — TriMesh flags, contact skin, KCC offset
├── convert.rs     collision_shape_to_parts + pose_from_trs (engine TRS → Rapier Pose)
├── components.rs  RapierHandles (body + collider) + CharacterController (M28.5)
├── world/         PhysicsWorld resource + KCC move_character / cast_ray_down
│   │              helpers (#5311: mod.rs / queries.rs / recovery.rs)
│   │              (move_character lives in world/queries.rs)
└── sync.rs        physics_sync_system — the 4-phase per-tick bridge
```

All Rapier types are confined to this crate. Since rapier 0.32 Rapier
speaks glam too — its `Vector` / `Rotation` are the workspace's glam 0.33
`Vec3` / `Quat` — so vectors cross the boundary unchanged and
`convert.rs` only builds a `Pose` from an engine translation + rotation
(`pose_from_trs`, which renormalizes the quaternion). The handful
of helpers that *must* surface a Rapier handle (the KCC's
`exclude_collider`) keep it behind a `CharacterMoveParams` field so
callers still don't `use rapier3d::prelude::*`.

The public surface (`lib.rs`):

- `components::{CharacterController, RapierHandles}`
- `config::{ContactConfig, TriMeshFlagBits}`
- `sync::{physics_sync_system, set_kinematic_translation, set_linear_velocity}`
- `world::{CharacterMoveParams, CharacterMoveResult, PhysicsWorld, PHYSICS_DT}`

## The physics_sync_system

The system lives in [`sync.rs`](../../crates/physics/src/sync.rs) and
runs in `Stage::Physics`, after transform propagation. It early-returns
if no `PhysicsWorld` resource is present — which covers test fixtures and
embedders that omit the resource, **not** a loose-NIF viewer opt-out: the
shipping binary inserts `PhysicsWorld` unconditionally in
[`boot/world.rs`](../../byroredux/src/boot/world.rs) (`build_world`), so every path including
`cargo run -- mesh.nif` runs the full tick (#2880).

It's structured as four phases plus a 2.5 buoyancy hook:

**Phase 1 — Register newcomers.** Collect every entity that has
`(CollisionShape, RigidBodyData, GlobalTransform)` but not yet a
`RapierHandles` into a `Vec<Newcomer>` (so the read locks release before
the `PhysicsWorld` + `RapierHandles` write locks are taken). For each:

- Map `RigidBodyData.motion_type` to a Rapier `RigidBodyType` via
  `motion_type_to_rapier`: `Static → Fixed`, `Keyframed →
  KinematicPositionBased`, `Dynamic → Dynamic`, `CharacterKinematic →
  KinematicPositionBased`.
- Set initial position from `GlobalTransform` via `pose_from_trs`, and
  apply `linear_damping` / `angular_damping` from `RigidBodyData`. Rapier
  applies stored damping only on the rigid-body writeback path, which skips
  multibody links, so for ragdoll links `step` re-applies it every stepping
  frame as an explicit force/torque through `apply_multibody_link_damping`
  (#5540). That pass resets, then rewrites, the user force of every awake dry
  link, so the water pass registers any link it puts a force on through
  `note_water_force_target` (surface drag/buoyancy and a placed current's
  force, #5698) to keep the two from fighting.
  `CharacterKinematic` bodies additionally lock rotations (so the player
  stays upright); everything else follows the body data verbatim.
- Flatten the engine shape into a `Vec<(Isometry3, SharedShape)>` via
  `convert::collision_shape_to_parts` and attach **one `Collider` per
  part** — friction / restitution / a `default_contact_skin_bu` margin
  copied onto each, and the body's mass distributed evenly across parts.
  This one-collider-per-part shape is the #373 fix; see
  [Shape mapping](#shape-mapping).
- Attach a `RapierHandles { body, collider }` component (the first
  collider is the representative handle the ECS keeps; Rapier owns the
  rest through the parent-body relationship) so the entity is skipped on
  subsequent frames.

The shape flattening runs first, for the whole batch, across the rayon
pool: it is nearly all of registration's cost (building each TriMesh's BVH
and edge topology — 851 of 859 ms for the 15 941 bodies of FO4 Commonwealth
0,0 radius 1) and reads nothing but its own newcomer. Bodies and colliders
are then inserted serially, in newcomer order, under the `PhysicsWorld`
lock.

There is no longer a separate "synthesize a capsule for an unshaped
`PlayerBody` marker" branch. As of M28.5 the player character is spawned
explicitly (capsule `CollisionShape` + `CharacterKinematic`
`RigidBodyData`) and flows through this same unified newcomer path — see
[Player character (M28.5)](#player-character-m285).

**Phase 2 — Push kinematic transforms.** For every `Keyframed` body
(doors, lifts, scripted props), copy the current `GlobalTransform` into
Rapier via `set_next_kinematic_position`. `CharacterKinematic` bodies are
**skipped here** — they're driven explicitly by the controller's
`set_kinematic_translation` call, and pushing the ECS transform would
race the KCC-corrected pose write.

**Phase 2.5 — Buoyancy.** Call `water::apply_buoyancy`, which adds
Archimedes lift and submerged damping to every dynamic body inside a
`WaterVolume` (the WATAL physics sink — see
[watal.md](watal.md) for the model itself).

The scan runs once per render frame, but the **lift** it registers
(`water::WaterLift`) is re-derived at the top of every fixed substep
(`PhysicsWorld::refresh_water_lift`, #5547) from the body's current pose and
velocity, adding only the change to rapier's persistent user force. Holding
the frame-start lift over up to `MAX_SUBSTEPS` × rapier's internal solver
steps made the float-vs-sink threshold scale with the render frame rate
(≈4.8 BU at 60 fps, ≈28 BU at 12 fps); a vertical heave damping
(`heave_hold_damping`, ∝ 1/AABB height) covers the remaining K-step hold for
bodies under ~7 BU. The wave-height sample and the other forces (current,
wind, link drag) stay frame-held.

The target set has **two** sources, not one. The first walks
`RapierHandles` and keeps rows whose `RigidBodyData` says `Dynamic`. That
misses every ragdoll body: `build_ragdoll` records their handles only on
the `Ragdoll` component and never writes a `RapierHandles` row, and
`activate_ragdoll`'s #1772 teardown deletes the bone entities' own
`RapierHandles` + `RigidBodyData` rows so the keyframed followers stop
fighting the multibody. So a second pass walks `Ragdoll` and takes each
body's collider and authored damping from `RagdollBuoyancy` (#3492).
Until that pass existed, a corpse that fell into water sank at full
gravity with its air damping and emitted no `WaterContact` — so the
splash / ripple, underwater-audio and FX consumers saw nothing for it
either. Anything that adds a new way to create a dynamic body must ask
which of the two passes will find it.

**Its position in the sequence is the correctness property.** These are
*forces*, so they have to land before the step that integrates them: run
after Phase 3 and every float lags a frame, which reads as a water bug
rather than an ordering bug. It is numbered 2.5 rather than renumbering
3/4 because it is a hook into an existing sequence, and because it carries
its own labelled `BYRO_PROFILE` bracket (`buoyancy=`) alongside the four
originals.

It is a no-op when the cell has no `WaterPlane` entities, and is
wake-disciplined so it never pins the static-scene fast path awake — with
one deliberate exception: a body that streamed in *already submerged*
spawns asleep, so the phase is passed `n_new > 0` to force a scan on the
frame it registers (`sync.rs`). Skipping that frame is what #2871 pinned.

**Phase 3 — Step.** Call `PhysicsWorld::step(dt)`, which drains the
accumulator at the fixed 60 Hz tick rate (see below). Logs at `trace`
when more than one substep ran.

`step` returns `0` whenever the accumulator has not yet reached
`PHYSICS_DT` — the normal case above 60 fps, where several frames bank
sub-tick time before one full tick is due. A `0` return is not "the
simulation is idle" (#2879).

The pipeline runs over Rapier's BVH broad phase (`BroadPhaseBvh`), which
is also the scene-query index: `PhysicsWorld::queries(filter)` borrows its
tree, so there is no separate query pipeline to rebuild. It never creates
a pair that no `ActiveCollisionTypes` admits — static placements overlap
densely, and fixed-on-fixed pairs never reach the narrow phase — and a
body that leaves the fixed type (`PhysicsWorld::set_motion_type`, Papyrus
`SetMotionType`) has its colliders re-inserted, so its overlaps with fixed
colliders are reported on the next step. (Under rapier 0.22 the engine
wrapped the MultiSAP broad phase in `FixedPairFilterBroadPhase` for both;
`world/broad_phase_tests.rs` keeps the regression guards.)

Colliders registered on a frame that steps nothing — the static-scene fast
path, or a sub-tick frame — are queued (`queue_query_refresh`) and inserted
into that BVH at the end of `step` via `BroadPhaseBvh::set_aabb`, so a
streaming frame never touches the whole collider set.

Explosion containment layers, outermost first: rapier's per-internal-substep
speed cap (`IN_STEP_LINEAR_SPEED_CAP_BU_PER_S`, 28 000 BU/s — rigid bodies
only; multibody links integrate outside it); rapier's NaN quarantine, which
the engine converts from "disabled" into "parked" (re-enabled, rolled back,
slept, articulation detached); the per-substep displacement restore; and
the end-of-substep sanity clamp with its lifetime clamp → park → detach
ladder. The rapier 0.22 `sap_axis.rs` broad-phase panic (#5161, #5488) has
no counterpart in the BVH broad phase.

**Phase 4 — Pull dynamic transforms back.** For every `RapierHandles`
entity whose `RigidBodyData.motion_type == Dynamic`, read the
`Pose` out of Rapier and write its translation and rotation back into the
local `Transform`. Static / keyframed /
character bodies are driven the *other* way (engine → Rapier) so they
never flow back. Updates are collected into a `Vec` before the
`Transform` write lock is taken.

## Fixed tick with accumulator

Rapier is a variable-dt solver in theory but stability and
determinism are much better if you feed it a fixed step. `PhysicsWorld`
owns an accumulator that collects wall-clock `dt`, drains it in
`PHYSICS_DT = 1.0/60.0` slices, and caps at `MAX_SUBSTEPS = 5` per
frame to prevent spiral-of-death on hitches:

```rust
self.accumulator += frame_dt.max(0.0);
let max_acc = MAX_SUBSTEPS as f32 * PHYSICS_DT;
if self.accumulator > max_acc {
    self.accumulator = max_acc;       // drop oldest
}
let mut steps = 0u32;
while self.accumulator >= PHYSICS_DT && steps < MAX_SUBSTEPS {
    self.pipeline.step(&self.gravity, &self.integration_parameters, /* … */);
    self.accumulator -= PHYSICS_DT;
    steps += 1;
}
```

`step()` returns the number of substeps it ran. 60 Hz matches Skyrim and
FO4's internal physics rate. The cap means worst case is a 5× frame
skew recovery window, beyond which the engine visibly slows down but
never catastrophically blows up.

## Player character (M28.5)

The M28 Phase 1 player was a **dynamic capsule** steered by writing
`set_linear_velocity` — enough to prove the pipeline end-to-end, but it
fought `physics_sync_system` Phase 4 over `Transform` writes and never
behaved well for gameplay. **M28.5 replaced it with a kinematic
character controller** (`byroredux/src/systems/character.rs`):

- `scene::setup_scene` spawns a player body entity carrying
  `CharacterController::HUMAN`, a `CollisionShape::Capsule`, and a
  `RigidBodyData { motion_type: CharacterKinematic, .. }`, and records
  the entity in the `PlayerEntity` resource. It is gated on
  `PlayerMode::Character` (interior cell / exterior grid / explicit
  `--player`; `--mesh` / `--tree` / `--fly` boot in `FlyCam`).
- `physics_sync_system` Phase 1 registers it as a
  `KinematicPositionBased` Rapier body with rotations locked.
- `character_controller_system` (`Stage::PrePhysics`, dispatched by
  `player_controller_system`) integrates gravity +
  jump, builds a `desired_translation`, asks Rapier's
  `KinematicCharacterController.move_shape` (via
  `PhysicsWorld::move_character`) for the collide-and-slide-corrected
  motion, writes the result onto the body `Transform`, and pushes it
  into Rapier with `set_kinematic_translation`.
- `camera_follow_system` (`Stage::Late`, after the physics step) pins
  the active camera to `body_pos + eye_height * Y`, with rotation from
  `InputState.{yaw, pitch}`. It writes both `Transform` and
  `GlobalTransform` on the camera because there's no propagation pass
  left in `Late`, and the audio listener / water submersion both read
  `GlobalTransform` later in the frame.

`fly_camera_system` and `character_controller_system` are
runtime-mutually-exclusive (each early-returns on the wrong
`PlayerMode`). Registering them as separate parallel-stage systems made
the M27 declared-access analyzer pair them and surface a `Transform` +
`PhysicsWorld` `WriteWrite` conflict that's structurally impossible at
runtime, so they're folded under one `player_controller_system`
dispatcher whose declared access is the union of both. `F` toggles
between modes (`toggle_player_mode`, modelled on Bethesda's `tcl`): on
Fly → Character it snaps the body to the camera's position minus
`eye_height` and re-arms gravity.

## Ragdolls and authored corpse poses

`combat::reconcile_dead_actor` activates production ragdolls for live deaths,
placed actors authored as `Starts Dead`, and the save-load reconciliation
sweep. The `ragdoll <id>` console command is the manual debug path. When an
actor carries an `XRGD` pose, reconciliation tries the transient
`AuthoredRagdollPose` before seeding the ragdoll bodies. Pose interpretation is
keyed on the rig, by its ragdoll bodies' bone names, rather than selected by
`GameKind`: each verified rig carries its own entry-to-body map (entry order,
FO4 bone id, or FO4 skeleton node order for the creature rigs); an unsupported
skeleton or refused pose leaves the current pose in
place and does not prevent ragdoll activation. The component is consumed once
and is not saved. The evidence and entry mapping are documented in
[`physal.md`](physal.md).

### Controller tuning

`CharacterController::HUMAN` is sized to a vanilla-Skyrim Nord male:

| Field | Value | Notes |
|---|---|---|
| `half_height` | 46.0 BU | capsule, excludes caps |
| `radius` | 18.0 BU | |
| `eye_height` | 52.0 BU | camera mount above body centre |
| `move_speed` | 220.0 BU/s | ~3.14 m/s; `ControlLeft` sprints ×2 |
| `jump_velocity` | 506.6667 BU/s | tuned for 2× jump height + 1.5× hang time vs. the original 380.0/−1373.4 pair |
| `gravity` | −1220.8 BU/s² | ~1.78× `PhysicsWorld` gravity (arcade jumps, floatier than the original 2×) |
| `terminal_velocity` | −2000.0 BU/s | clamp so high-`dt` falls don't tunnel thin floors |
| `step_height` | 32.0 BU | auto-step; covers canonical Bethesda stairs |
| `max_slope_climb_deg` | 50° | matches Bethesda NavMesh slope limit |
| `snap_to_ground` | 32.0 BU | holds the capsule on terrain rolls |

Runtime state (`vertical_velocity`, `is_grounded`, `wants_jump`) lives
on the same component and is written each frame by the controller.

Two subtleties worth keeping in mind when reading the controller:

- **First-frame `dt` clamp.** The controller clamps `dt` to 1/30 s. The
  first scheduler tick after boot ships a `dt` equal to wall-clock from
  `App` construction to first frame — for a Whiterun cell load that's
  ~8 s of BSA decode + NIF parse + Vulkan upload. Unclamped, gravity ×
  dt would teleport the character ~15 km below the cell on frame 0.
- **Grounded probe instead of gravity integration.** When grounded and
  not jumping, the controller sends a fixed `-step_height` downward
  probe rather than the gravity-integrated motion, so Rapier's
  `snap_to_ground` re-engages every frame without accumulating drift
  that would otherwise let the capsule creep through inclined floor
  trimeshes after a few hundred frames.

### Spawn placement

Because the player must spawn on real architecture, `setup_scene` runs
one early `physics_sync_system(world, 0.0)` (register-only, no step),
calls `PhysicsWorld::update_query_pipeline()` to insert every collider
into the query BVH (scene queries otherwise only learn about new
colliders as a side-effect of `pipeline.step()`), then picks a spawn
position in
precedence order:

1. **Door teleporter** — the `Transform` of any `DoorTeleport` (XTEL)
   REFR, nudged inward toward the static-collider AABB centre by 64 BU
   so the capsule lands on architecture rather than projecting off a
   thin threshold floor. (#1295: when there are no static colliders the
   inward nudge degrades to zero and the spawn log warns explicitly.)
2. **Ray-cast down** — `PhysicsWorld::cast_ray_down` from `aabb.max.y +
   50` against fixed colliders only, placing the capsule above the first
   solid floor.
3. **AABB + slack** — `aabb.max.y + 200` when the ray finds nothing.
4. **No static colliders** — bare `cam_pos − eye_height`.

`PhysicsWorld::static_colliders_aabb()` (the diagnostic backing this and
the controller's frame-0 sanity log) walks every fixed-body collider and
returns the combined AABB + count, or `None` if there are no statics.

## Shape mapping

`convert::collision_shape_to_parts(shape, cfg)` flattens a
`CollisionShape` into a **flat `Vec<(Isometry3, SharedShape)>`** — every
`Compound` tree is walked depth-first and its leaves are emitted as
individual parts with composed transforms. `physics_sync_system` then
attaches one `Collider` per part. This replaced the original
single-`SharedShape::compound` mapping: parry forbids
composite-inside-compound (TriMesh / HeightField / Polyline / Compound),
and the old path fired a "Nested composite shapes are not allowed" panic
storm (~9,555 panics / 30 s on exterior cells) on Oblivion `bhkListShape`
chains and any TriMesh-in-compound mix. One-collider-per-part is Rapier's
idiomatic answer and works for every valid mix. See #373.

| Engine variant | Rapier part |
|---|---|
| `Ball { radius }` | `SharedShape::ball` (clamped to ≥ 1e-3) |
| `Cuboid { half_extents }` | `SharedShape::cuboid` |
| `Capsule { half_height, radius }` | `SharedShape::capsule_y` |
| `Cylinder { half_height, radius }` | `SharedShape::cylinder` |
| `ConvexHull { vertices }` | `SharedShape::convex_hull` (falls back to a tiny ball if Rapier rejects the hull as degenerate) |
| `TriMesh { vertices, indices }` | `SharedShape::trimesh_with_flags` using `ContactConfig::trimesh_flags` (falls back to a tiny ball if the mesh is empty) |
| `Compound { children }` | depth-first flatten — emits N primitive/mesh parts, never a nested compound |

An input that produces no viable leaves (an empty compound) still emits
a single tiny-ball part so the caller can register a collider rather
than skipping the entity. The soft fallbacks matter — some NIF collision
data is broken in ways only Rapier's BVH builder spots, and a
soft-failure keeps the cell loading instead of panicking on one corrupt
shape.

### ContactConfig

`config::ContactConfig` is an ECS resource that unifies the contact
tunables that previously lived as inline literals at three sites
(`convert.rs` TriMesh flags, `sync.rs` per-collider skin, `world.rs` KCC
offset). Defaults match the pre-unification inline values:

| Field | Default | Meaning |
|---|---|---|
| `trimesh_flags` | `FIX_INTERNAL_EDGES` | transitively ORs in `ORIENTED \| MERGE_DUPLICATE_VERTICES`; fixes per-edge normal flips at shared triangle seams so a sliding capsule isn't pushed *through* a wall |
| `default_contact_skin_bu` | 1.0 BU | per-collider Rapier margin — a stable gap the narrow phase resolves penetration from |
| `kcc_offset_bu` | 4.0 BU | `KinematicCharacterController.offset`; at 70 BU/m a 0.5 BU skin was only 7 mm and let the swept cast graze TriMesh edges |

`TriMeshFlagBits` mirrors `rapier3d::parry::shape::TriMeshFlags` (u16)
1:1, with pin tests in `config.rs` asserting the bit values against
parry's definitions so a Rapier upgrade can't silently change what gets
applied at collider creation. That is how the 0.36 upgrade surfaced
parry 0.19's change: `FIX_INTERNAL_EDGES` no longer implies `ORIENTED`,
so the default names both (`FIX_INTERNAL_EDGES | ORIENTED`) to keep every
collision mesh built exactly as before.

### Contact coefficient combine rule

Rapier decides the effective friction / restitution of a contact pair
per collider, via a combine rule. Both engine collider producers —
`sync.rs::register_newcomers` and the ragdoll bone builders — set
`config::CONTACT_COEFFICIENT_COMBINE_RULE` =
`CoefficientCombineRule::GeometricMean`, matching Havok, which combines
both coefficients as a geometric mean `sqrt(a * b)`
(`hkpMaterial::getFrictionCombineRule` /
`getRestitutionCombineRule`, `havok-2013/Physics2012/Dynamics/Common/hkpMaterial.inl:49-57`).
Rapier's default `Average` rule would let a restitution-0 object bounce
off a restitution-0.8 floor at an effective 0.4 (and a friction-0
surface slide under any partner); the geometric mean gives 0. Because
`GeometricMean` has rapier's highest combine-rule priority, any pair
with one engine-built collider uses it whatever the other collider asks
for. Pinned by
`restitution_zero_body_does_not_bounce_on_restitution_floor`
(`world/mod.rs` tests).

### Surface materials and contact events

Every collider also carries the body's authored **Havok surface
material** in its user-data, so gameplay can ask "what kind of ground
is this". At the NIFAL parser-to-canonical boundary,
`RigidBodyData::surface_material` is reduced by `body_surface_material` to
the first authored leaf from `resolve_shape_with_materials`. Zero is authored
STONE on Oblivion/FO3/FNV and NONE on Skyrim and later. The leaf-aligned
per-part sequence is stored in `RigidBodyData::part_surface_materials`;
`collision_shape_to_parts` maps it 1:1 onto parts so a compound body whose
bhk children carry
different materials reads back per-part. Both are `serde(skip)`-ed:
the NIF is re-parsed on load and the values re-derived. Terrain has no
bhk shape: a LAND tile's collider carries the LTEX Havok material of the
tile's dominant ground texture (#6048, `land_surface_material` in
`cell_loader/terrain.rs`) — the `HNAM` material byte on Oblivion/FO3/FNV,
the same enum the bhk leaves use. Skyrim and FO4 name it by `MATT` form
instead, and the `MATT`'s `MNAM` name hashes (`BSCRC32`, lowercase) to the
id the game's collision shapes carry (`EsmCellIndex::material_type_havok`):
`SkyrimHavokMaterial` on Skyrim bhk leaves, and on FO4 the same hashes
measured in its Havok blobs (the importer does not yet read materials out
of those blobs, so FO4 placed shapes still report 0). LTEX
friction/restitution are decoded but not translated (no source gives their
scale). Consumers:

- `PhysicsWorld::surface_material_under` — a ground-probe ray that
  returns the hit collider's material byte; `footstep_system` feeds it
  to `select_footstep_sound`, preferring `FootstepConfig`'s authored
  per-material entry over the default sound.
- Contact-force **impact events**: dynamic bodies' colliders subscribe
  their pairs to `ActiveEvents::CONTACT_FORCE_EVENTS`; the step drains
  only the `started` force-threshold crossings (rapier 0.35+'s
  "first step a pair's force exceeds its threshold" signal — Havok's
  collision-listener impact), and `impact_audio_system` plays one
  one-shot at the pair midpoint per crossing that clears
  `ImpactConfig`'s force floor. Both sound maps ship empty until the
  IPDS/IPCT impact records are decoded — the plumbing is
  content-agnostic and pinned by tests
  (`contact_force_started_event_carries_surface_materials`,
  `parts_carry_their_leaf_surface_materials`).

## NIF collision extraction

`crates/nif/src/import/collision/mod.rs` walks the bhk shape tree and
produces the physics-agnostic `(CollisionShape, RigidBodyData)`.
`extract_collision` dispatches on the concrete `bhk*CollisionObject`
subclass, which is effectively the per-game boundary:

| Block | Game line | Extractable today |
|---|---|---|
| `BhkCollisionObject` → `BhkRigidBody` | Universal (dominant pre-FO4) | **yes** (`extract_from_classic`) |
| `BhkNPCollisionObject` | FO4 / FO76 / Starfield ("Niagara Physics") | Blob is opaque; surfaced as `CollisionAuthoring::NewPhysicsStub` and approximated at spawn |
| `BhkPCollisionObject` | Skyrim+ trigger volumes / phantoms | Parsed and classified as `CollisionAuthoring::Phantom`; needs a dedicated runtime sensor path |
| `bhkSPCollisionObject` | FO3 DLC specialised phantom wrapper | Parsed through the phantom wrapper layout (not misclassified as a classic rigid body) |

`examine_collision_kind` returns the per-reference `CollisionAuthoring`
discriminator (`None` / `Classic` / `NewPhysicsStub` / `Phantom` /
`Unrecognised`). `summarize_collision_authoring` reuses the same classifier
to retain a scene-level `CollisionAuthoringSummary` in `CachedNifImport`.
That summary is the production signal the spawn policy consumes, so an empty
decoded-collision array no longer conflates "intentionally no collision" with
"packed collision exists but is undecodable".

The classic path's `resolve_shape` handles every parsed `bhk*Shape`
variant and maps each to a `CollisionShape`. The **NIFAL collision audit
(Session 42)** closed two long-standing leaks where parsed shapes fell
through to the "unsupported shape" `debug!` and the authored collision
silently vanished:

- `BhkMultiSphereShape` → a `Compound` of `Ball` children, one per
  offset sphere (a single centred sphere collapses to a bare `Ball`).
- `BhkConvexListShape` → a `Compound` of resolved convex sub-shapes
  (FO3 / FNV / Skyrim destructibles + debris), mirroring `BhkListShape`.

The full live set is: `Sphere`, `MultiSphere`, `Box`, `Capsule`,
`Cylinder`, `ConvexVertices`, `MoppBvTree` (skips MOPP, recurses into the
wrapped shape — Rapier builds its own BVH), `List`, `ConvexList`,
`Transform`, `NiTriStrips`, `PackedNiTriStrips`, `CompressedMeshShape`
(Skyrim+), and `SimpleShapePhantom`. The remaining non-leaks are the
two undecodable container kinds in the table above, not parsed-but-dropped
shapes.

Havok coordinates are Z-up and live in **Havok metres**, so the importer
**multiplies** every position / radius by the per-game Havok scale and
converts (x, z, −y) to engine Y-up. The scale is detected at parse time
by `havok_scale_for` and stored on `NifScene::havok_scale`: **7.0** for
Morrowind / Oblivion / FO3 / FNV, **69.99125** for Skyrim LE/SE / FO4 /
FO76 / Starfield (unknown variants fall back to 7.0). By the time a
shape reaches Rapier it's already in Bethesda units — no conversion
happens in the physics crate.

> Correction (was stale in the M28 writeup): the importer does **not**
> "remove" a 7.0 Havok scale — it *applies* `havok_scale` (7.0 or
> 69.99125 depending on game) to convert Havok metres to Bethesda units.

## Packed-Havok geometry fallbacks

FO4 / FO76 / Starfield moved static-architecture collision into the
Havok content-system blob (`bhkNPCollisionObject` → `bhkPhysicsSystem`),
which `extract_collision` does not deserialize yet (a multi-day project).
Without any static collider the M28.5 character controller has nothing
to ground against and the player falls through the floor.

The spawn policy now has two deliberately different approximations:

- **Architecture:** `synthesize_static_trimesh` builds one precise static
  `CollisionShape::TriMesh` per eligible rigid render submesh, in
  placement-local units. It takes no scale parameter: the shared
  `collision_shape_to_parts` converter applies `GlobalTransform::scale`
  exactly once at the Rapier sink (#2860), so a producer that also baked it
  would emit scale² geometry (`docs/engine/physal.md` §2 states the same
  contract; #3064/#3065 fixed this producer, #3959 the proxy below). It is
  the stand-in for architecture whose authored collision the importer
  declined, and for FO4+ or unknown-provenance models with none. A
  classic-dialect model (BSVER below FO4's 130: Oblivion, FO3, FNV, Skyrim)
  that authors no body gets no stand-in, because the original engine gives
  it none: `missing_collision_fallback` returns `None` when
  `CollisionAuthoringSummary::walk_through_by_authoring()` holds, so FNV's
  sky planes and cave fungus stalks and Skyrim's water planes stay
  walk-through (#6549). An alpha-tested submesh is skipped unless the NIF
  authored collision the importer cannot read and a measured share of at most
  5% of its surface fails its own alpha test (`spawn/alpha_cutout.rs`, memoised
  per mesh on `CachedNifImport`; vertex alpha is left out of the measure, as it
  is an authored fade on these bodies; Refs #6677).
- **Clutter and actors with confirmed packed authoring:** all eligible render
  geometry is unioned after mesh-local translation/rotation/scale, producing
  one conservative placement-local AABB. The resulting cuboid is
  `Keyframed`, parented to the visual placement root, and carries no
  `MeshHandle`; it follows scripted placement motion without entering the
  renderer or pretending the unknown packed body has a trustworthy mass.

Both paths require `collisions.is_empty()`, so decoded classic collision always
wins. Decals, alpha-tested cards, fire-refraction geometry, non-finite data,
and empty geometry cannot seed a packed proxy. Crucially, Clutter/Actor proxy
selection additionally requires `CollisionAuthoringSummary.new_physics > 0`;
we do not manufacture collision for content that authored none.

`PlacementSpawnTimings` reports a per-placement packed fallback/unresolved
pair. The reference loader aggregates it and emits one cell summary:
`Packed collision compatibility: N placements approximated, M unresolved`.
This makes approximation coverage visible without a per-object log storm.

## Gravity and units

`PhysicsWorld` gravity is `Vector::new(0.0, -686.7, 0.0)` — that's
−9.81 m/s² × 70 (Bethesda's 1 m ≈ 70 BU convention). All collision
geometry is already in Bethesda units by the time it reaches the physics
crate (see [NIF collision extraction](#nif-collision-extraction)), so no
further conversion is needed inside Rapier.

## What the physics layer does NOT include yet

These are intentionally deferred:

- **Constraints / joints** — `bhkRagdollConstraint` /
  `bhkLimitedHingeConstraint` / `bhkPrismaticConstraint` (and the
  malleable/breakable wrappers) are decoded and threaded into ragdolls for the
  classic-chain games (Oblivion / FO3 / FNV / Skyrim) by **PHYSAL** (the
  physics abstraction layer — see [`physal.md`](physal.md)), which builds them
  as Rapier multibody joints with Havok-convention limits (#5536: the authored
  range applies to θ_Havok — negate+swap on the non-flip edge, pass through on
  the flip edge) and soft 30 Hz limit springs (#5538), and writes the
  simulated poses back onto the skeleton. `bhkHingeConstraint` and stiff
  spring stay parse-only; active (motorised) ragdolls are PHYSAL follow-ups.
  The real-data articulation gate (FO3 skeleton, six environments × two
  yaws — four physics audits recorded it "not run" while it was red):
  ```bash
  # 1.96 toolchain cargo; the module path is ragdoll::installed_tests — a
  # filter like `ragdoll_installed` matches 0 tests and exits green.
  BYROREDUX_FO3_DATA=/mnt/data/SteamLibrary/steamapps/common/Fallout\ 3\ goty/Data \
    cargo test -p byroredux --bin byroredux -- --ignored ragdoll::installed_tests
  ```
- **FO4+ Havok content-system blob** — `bhkNPCollisionObject`'s
  serialised physics system isn't decoded. Geometry proxies above provide
  collision presence and placement tracking, but not authored mass, motion
  type, constraints, material filters, or ragdolls.
- **Trigger volumes / phantoms** — `bhkPCollisionObject` wrapping a
  `bhkPhantom` (including FO3 DLC `bhkSPCollisionObject`) is classified
  correctly but still needs a dedicated runtime sensor path rather than a
  solid rigid body. ESM XPRM trigger volumes already use the scripting
  trigger system; this gap is specifically NIF-authored phantoms.
- **Collision events into scripting** — contact events now exist at the
  physics boundary (`register_newcomers` subscribes dynamic bodies'
  colliders to `ActiveEvents::CONTACT_FORCE_EVENTS`, the step drains the
  `started` force-threshold crossings, and `impact_audio_system` consumes
  them for surface-material-driven impact sounds), but the `ActivateEvent`
  / `HitEvent` scripting-marker plumbing from those contacts stays
  deferred.
- **Havok MOPP BVtree consumption** — Rapier builds its own BVH over
  trimeshes, so the MOPP bytecode stays opaque (`BhkMoppBvTreeShape`
  recurses straight into its wrapped shape).

See [ROADMAP.md](../../ROADMAP.md) for the full milestone plan.
