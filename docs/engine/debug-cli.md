# Debug CLI (`byro-dbg`)

An external debugger for live ECS inspection. Connects to the running engine
over TCP and lets you query, modify, screenshot, queue asset loads, and watch
live metrics — without restarting the engine. Two front-ends share one wire
protocol: a line-oriented REPL (default) and a ratatui live dashboard
(`--tui`). Query expressions reuse the Papyrus expression syntax; dotted
console commands (`tex.missing`, `mesh.info`, …) dispatch through the engine's
`CommandRegistry`.

**Crates:** `crates/debug-protocol/`, `crates/debug-server/`, `tools/byro-dbg/`
**Tests:** wire, evaluator, listener, command-dispatch, and command-family tests
live beside their implementations.

The listener starts automatically in debug builds. Release builds require
`BYRO_DEBUG_SERVER=1` to opt in. Debug screenshots accept a filename under
`screenshots/`; `tex.dump` reads only archives configured at engine startup and
writes under `texture-dumps/`. Every file path in a `LoadNif`,
`LoadInteriorCell` or `LoadExteriorCell` request must be relative to the
directory of a startup `--esm` / `--master` / `--bsa` arg (or, for `LoadNif`,
archive-relative); absolute and `..` paths are rejected with an `Error`.

> Last reconciled 2026-10-04 (#5150: screenshot response contract,
> `tex.dump` default path, timeout figures). The doc was substantially
> rewritten 2026-05-11 (`478b9c0`); since then the debug-UI plan (Phases 1–5)
> added the `Metrics` / `LoadNif` / `Load*Cell` / `ListGameProfiles`
> protocol surface, the `--tui` dashboard, the `near` /
> `pick` / `door.teleport` / `script.activate` console commands, an enriched
> `mesh.info` (PBR + parent-chain + FormID + markers), save/load, quest/scene,
> gameplay, physics, water, renderer-integrity command families, and a set of robustness
> fixes (#1006–#1011 owner-tagged screenshot bridge + command-queue cap +
> shutdown side-channel; #1173 listener sleep 50 ms → 5 ms).

## Why an External Debugger?

As scenes grow in complexity (exterior cells, 1500+ entities, RT lighting),
`println!` debugging breaks down. The launch-only `--cmd` console commands
are fire-and-forget. We need:

1. **Live inspection** — query any entity, component, or resource while the
   engine is running
2. **Mutation** — tweak transforms, materials, and light properties without
   recompiling
3. **Screenshots** — capture the composited frame from the CLI for automated
   visual regression or issue reporting
4. **Asset loads on demand** — queue a NIF / interior / exterior load against
   a *running* engine without a relaunch (debug-UI Phases 1–5)
5. **Live metrics** — CPU / RAM / VRAM gauges + per-pass GPU times in a TUI
6. **Separation** — a standalone process that doesn't pollute the engine's
   hot path, with near-zero cost when no debugger is connected

## Architecture

```
┌─────────────┐    TCP (JSON)    ┌──────────────────────────┐
│  byro-dbg   │◄───────────────►│  debug-server            │
│ REPL / TUI  │  localhost:9876  │  Late-stage exclusive sys │
└─────────────┘                  └──────────┬───────────────┘
                                            │ &World
                                 ┌──────────▼───────────────┐
                                 │  ComponentRegistry        │
                                 │  (type-erased get/set/list)│
                                 └──────────────────────────┘
```

### Data flow

1. The **TCP listener** runs on a background thread (`std::net`, non-blocking
   accept). Each client gets a reader/writer thread pair.
2. Incoming requests are pushed into a shared `Arc<Mutex<Vec<PendingCommand>>>`
   queue (`CommandQueue` in `crates/debug-server/src/listener.rs`). The queue
   is capped at `MAX_QUEUED_COMMANDS = 64` in-flight commands (#1010); a client
   whose enqueue would exceed the cap gets an immediate "server busy" error
   instead of unbounded buffering.
3. The **drain system** (`DebugDrainSystem`, exclusive, `Stage::Late`,
   registered via `scheduler.add_exclusive(Stage::Late, …)` in
   `crates/debug-server/src/lib.rs`) pops the queue once per frame after all
   gameplay systems have run.
4. The **evaluator** dispatches by request kind:
   - `Ping`, `Stats`, `Metrics`, `ListComponents`, `ListSystems`,
     `FindEntity`, `ListEntities`, `GetComponent`, `SetField`, `WalkEntity`,
     `InspectSkinnedMesh`, `Inspect`, `Screenshot`, `ListGameProfiles` —
     direct resource/query access.
   - `LoadNif`, `LoadInteriorCell`, `LoadExteriorCell` — queued for the
     engine binary to drain on a frame where it holds both `&mut World` and
     `&mut VulkanContext` (mirrors the existing `PendingCellTransition`
     pattern); the request returns `Ok` immediately, unless a path is
     absolute or uses `..` (an `Error`, #5290).
   - `Eval` — first checks if the leading whitespace-delimited token matches a
     name in the engine's `CommandRegistry` resource (so dotted console
     commands like `tex.missing` / `mesh.cache` dispatch through
     `reg.execute(world, expr)`, #518); otherwise falls through to the Papyrus
     expression parser, walks the AST against `&World` + `ComponentRegistry`,
     and returns JSON. See `crates/debug-server/src/evaluator.rs`.
5. The response travels back through an `mpsc` channel → writer thread → TCP.

### Why not tokio?

A human-speed REPL issuing a few requests per second doesn't need async I/O.
`std::net` threads + a mutex queue is simpler, adds no dependency, and keeps
the render thread completely free of async runtime overhead. The TUI polls
`Metrics` at a fixed cadence (the engine refreshes the underlying snapshot at
~2 Hz) and is still comfortably inside the same model.

## Wire Protocol

Length-prefixed JSON over TCP: `[4-byte big-endian length][UTF-8 JSON payload]`.

- Max response: 16 MB (sanity check, not a practical limit)
- Max request: 64 KiB; the server checks the declared length before allocating, and closes the connection when it is over
- Human-debuggable with `netcat` or `socat`
- Serialization: `serde_json` (workspace dependency)
- Encode/decode in `crates/debug-protocol/src/wire.rs` (6 round-trip tests)

Request/response types are defined in `crates/debug-protocol/src/lib.rs`. The
enum is tagged with `#[serde(tag = "cmd", rename_all = "snake_case")]`.

| Request | What it does |
|---------|-------------|
| `Eval { expr }` | Parse + evaluate a Papyrus expression OR dispatch a dotted `CommandRegistry` command (#518) |
| `ListEntities { component? }` | List entities (optionally filtered by component) |
| `GetComponent { entity, component }` | Get full component data as JSON |
| `SetField { entity, component, path, value }` | Modify a single field |
| `ListComponents` | List all registered inspectable types |
| `ListSystems` | List ECS systems in stage order |
| `Stats` | FPS, frame time, entity/mesh/texture counts + draw-pipeline counts |
| `FindEntity { name }` | Find entity by `Name` component |
| `Screenshot { path? }` | Capture the composited frame as PNG. Always saved server-side: `path` names the file, else the server writes `screenshot_<secs>.png` (`screenshot_<secs>_2.png`, `_3`, … when that name is taken, #5147) under its cwd's `screenshots/`; the reply is `ScreenshotSaved` either way (#5150 removed the never-implemented base64 return the doc used to promise) |
| `WalkEntity { entity, max_depth }` | Depth-first hierarchy walk — each visited node's id, depth, parent, children, world + local translation/rotation, and `has_skinned_mesh` / `has_mesh_handle` markers. Inspects runtime trees (NPC spawn chains) without per-component serde derives. |
| `InspectSkinnedMesh { entity }` | Dump a `SkinnedMesh`'s skeleton root, per-bone resolved entity + `GlobalTransform`, bind-inverses, the per-skin global transform, and the computed palette. Pairs with `WalkEntity` for the M41 Phase 1b.x palette-formula investigation (#841). |
| `Inspect { entity? }` | Per-entity component dump — every registered component on the entity as `(name, JSON value)`. `entity: None` reads the world's `SelectedRef` (see "Picked-Ref Workflow"). The inspection half of the Bethesda-console `prid` + introspection pattern. |
| `Metrics` | Live runtime metrics: CPU %, RAM used/total, process RSS, VRAM used/reserved/budget, and per-pass GPU times. Reads the engine's ~2 Hz snapshot without forcing a refresh. Drives the TUI dashboard. |
| `LoadNif { path, label? }` | Queue a loose-or-archive NIF load against the running engine. Returns `Ok` immediately (an `Error` for an absolute or `..` path — see "On-Demand Asset Loads"); the engine drains the queue between frames. |
| `LoadInteriorCell { esm, cell, masters, bsas, textures_bsas }` | Queue an interior cell load by editor ID (same async-via-queue semantics). |
| `LoadExteriorCell { esm, grid_x, grid_y, radius, worldspace?, masters, bsas, textures_bsas }` | Queue an exterior grid load (radius clamped `1..=12` engine-side, like the CLI). |
| `ListGameProfiles` | Enumerate configured game profiles from `assets/debug_profiles.toml` + `~/.byroredux/profiles.toml` (debug-UI Phase 5). |
| `Ping` | Keep-alive / connection check |

Notable response variants (`#[serde(tag = "kind", rename_all = "snake_case")]`):
`Value`, `EntityList`, `ComponentList`, `SystemList`, `Stats`,
`ScreenshotSaved`, `Ok`, `Pong`, `Hierarchy`, `SkinnedMesh`,
`Inspect`, `Metrics`, `GameProfiles`, `Error`.

### `Stats` field breakdown (#1258 / PERF-D3-NEW-03 + #637 / FNV-D5-02)

The `Stats` response now distinguishes registry-wide from scene-scoped counts
and separates the three stages of the draw pipeline:

- `mesh_count` / `texture_count` — registry-wide (never drops on cell unload).
- `meshes_in_use` / `textures_in_use` — distinct non-zero handles held by live
  ECS entities. Scene-scoped; a leak that holds the last reference past unload
  shows up as `<registry>` larger than `<in_use>`.
- `draw_command_count` — pre-batch `DrawCommand` count input to the batcher
  (renamed from the misleading `draw_call_count` in #1258).
- `batch_count` — post-merge `DrawBatch` count from the main raster pass
  (upper bound on GPU draw calls).
- `indirect_call_count` — the actual `cmd_draw_indexed` +
  `cmd_draw_indexed_indirect` invocations — the real "draws" cost.

## Component Registry

The ECS is compile-time typed — there's no runtime reflection. The
`ComponentRegistry` bridges this gap with type-erased closures. The concrete
struct lives in `crates/debug-protocol/src/registry.rs`:

```rust
pub struct ComponentDescriptor {
    pub name: &'static str,
    pub field_names: Vec<&'static str>,
    pub get_json:      Box<dyn Fn(&dyn Any, u32) -> Option<Value> + Send + Sync>,
    pub list_entities: Box<dyn Fn(&dyn Any) -> Vec<u32> + Send + Sync>,
    pub get_field:     Box<dyn Fn(&dyn Any, u32, &str) -> Option<Value> + Send + Sync>,
    pub set_field:     Box<dyn Fn(&dyn Any, u32, &str, Value) -> Result<(), String> + Send + Sync>,
}
```

The closures take `&dyn std::any::Any` (downcast to `&World` inside) rather
than `&World` directly, so the protocol crate doesn't depend on core. The
registry is a `BTreeMap<String, ComponentDescriptor>` keyed by name (lookups
are exact-match first, then case-insensitive), which gives stable name-ordered
iteration for `ListComponents` and `Inspect`.

Each component is registered in `crates/debug-server/src/registration.rs`
using the generic `register_component::<T>()` helper, called from
`register_all(&mut ComponentRegistry)`. Components must derive
`Serialize + DeserializeOwned` (gated behind the `inspect` feature on
`byroredux-core`). The registry is owned by the `DebugDrainSystem`
(`DebugDrainSystem.registry`), not stored as a World resource.

### Currently registered (93 components)

| Component | Fields |
|-----------|--------|
| `Transform` | translation, rotation, scale |
| `GlobalTransform` | translation, rotation, scale |
| `Camera` | fov_y, near, far, aspect |
| `LightSource` | emitter, flags, dimmer, intensity, shadow_flags |
| `Material` | emissive_color, emissive_mult, specular_color, specular_strength, glossiness, uv_offset, uv_scale, alpha, env_map_scale, normal_map, texture_path, glow_map, detail_map, gloss_map, dark_map, vertex_color_mode, alpha_test, alpha_threshold, alpha_test_func |
| `LocalBound` | center, radius |
| `WorldBound` | center, radius |
| `Billboard` | mode |
| `MeshHandle` | (tuple: `"0"`) |
| `TextureHandle` | (tuple: `"0"`) |
| `BSXFlags` | (tuple: `"0"`) |
| `BSBound` | center, half_extents |
| `AnimatedVisibility` | (tuple: `"0"`) |
| `AnimatedAlpha` | (tuple: `"0"`) |
| `AnimatedDiffuseColor` | (tuple) — `NiMaterialColorController` target 0 |
| `AnimatedAmbientColor` | (tuple) — `NiMaterialColorController` target 1 |
| `AnimatedSpecularColor` | (tuple) — `NiMaterialColorController` target 2 |
| `AnimatedEmissiveColor` | (tuple) — `NiMaterialColorController` target 3 (neon signs, plasma glow, muzzle flashes) |
| `AnimatedShaderColor` | (tuple) — `BSEffect/BSLightingShaderPropertyColorController` |
| `AnimatedUvTransform` | (tuple) — animated texture-coordinate transform |
| `AnimationPlayer` | clip_handle, local_time, playing, speed, reverse_direction, root_entity, prev_time (#486 ping-pong snapshot) |
| `AnimationStack` | layers, root_entity |
| `Inventory` | items — M41 Phase 2 equip slice (#896 / be4663b), surfaces NPC outfit contents to byro-dbg |
| `EquipmentSlots` | occupants — biped-slot bitmask coverage, pairs with `Inventory` for the M41 smoke-test workflow |
| `FogVolume` | bounds, extinction_per_meter, single_scatter_albedo, edge_softness, source |
| `Furniture` | markers — authored sit, sleep, and lean points |
| `SandboxBehavior` | (state marker) — idle-in-area procedure |
| `Seated` | furniture — active furniture reference |
| `SleepSurface` | (enum) — `Bed` or `Floor`, picks the lying-down enter clip |
| `WanderBehavior` | wander_radius, form_id |
| `WanderState` | home, target, phase, pick_count |
| `TravelBehavior` | radius, target_form_id, form_id |
| `TravelState` | destination |
| `Traveled` | (marker) — travel package completion |
| `FollowBehavior` | target_form_id, follow_distance |
| `FollowState` | target_entity |
| `EscortBehavior` | target_form_id, destination_form_id, destination_radius, collect_distance, form_id |
| `EscortState` | target_entity, destination |
| `Escorted` | (marker) — escort relationship state |
| `GuardBehavior` | anchor, leash radius, form_id |
| `GuardState` | anchor |
| `FleePackageBehavior` | threat form, minimum distance, refuge form |
| `AmbushBehavior` | ambush zone anchor, zone radius, target form |
| `FindPackageBehavior` | target, count, search area anchor, area radius |
| `FindProgress` | current target, items taken, done |
| `UseWeaponPackageBehavior` | weapon form, target form, bursts, volley shots, harmless |
| `UseWeaponPackageStarted` | (marker) |
| `CastPackageBehavior` | spell form, target form, cast time min/max, cooldown min/max, hold when blocked |
| `CastPackageStarted` | (marker) |
| `PatrolBehavior` | patrol package parameters |
| `PatrolState` | home, target, phase, pick_count |
| `ActorValues` | values — actor-value layers keyed by AVIF FormID |
| `ActorVitals` | health — resolved per-game health AVIF FormID |
| `EquippedAmmo` | 0 (the equipped arrow type's `AMMO` form id, or none; player-archery BOW-AMM-001) |
| `EquippedWeapon` | inventory_index, base_form_id, damage, reach, speed |
| `Dead` | (marker) — actor death state |
| `Sneaking` | (marker) — the player is in the sneak stance (M65) |
| `CreatureAttack` | damage — creature attack profile |
| `Perks` | entries — owned perk ranks |
| `SpellList` | 0 — the actor's spell FormIDs, in arrival order (a perk's Ability spell is one of them, PERK-DX-006) |
| `ActiveMagicEffects` | 0 — the magic effects running on the actor (#7183) |
| `Bleedout` | remaining_secs — an actor down in bleedout; `null` stays down (#7183) |
| `ScriptVariables` | values — a script instance's numeric variables by condition string id (#7183) |
| `WeaponDrawn` | (marker) — the actor's weapon is drawn, `SetAlert 1` (#7183) |
| `CharacterLevel` | level, xp |
| `LevelUpPoints` | skill_points, skill_point_fraction, perk_points |
| `SkillUseLevel` | major_increases, attribute_tallies, pending |
| `DismemberRecord` | gone, killing_blow — body locations recorded severed/exploded (bitmask, 0..=13) and the killing-blow location (VATS-LIMB-008) |
| `CharacterIdentity` | name, female, race_form_id — the player's chargen choices (overrides the base record's sex and race) |
| `FactionReputation` | entries — faction reputation values |
| `Name` | (tuple: `"0"`) — interned entity name |
| `Parent` | (tuple: `"0"`) — hierarchy parent entity |
| `Children` | (tuple: `"0"`) — hierarchy child list |
| `AnimatedMorphWeights` | (tuple) — per-morph weight vector |
| `AnimatedShaderFloat` | (tuple) — `BSEffectShaderPropertyFloatController` |
| `AnimatedTextureFlip` | (tuple) — flipbook frame sets per texture role (#3901) |
| `LightFlicker` | animation_flags, period_secs, intensity_amplitude, movement_amplitude, base_translation, phase_offset_secs |
| `RigidBodyData` | motion_type, mass, friction, restitution, linear_damping, angular_damping, collidable |
| `WaterPlane` | kind, material, damage_per_second |
| `WaterFlow` | direction, speed |
| `WaterVolume` | min, max |
| `WaterCurrentVolume` | volume, flow |
| `SubmersionState` | depth, head_submerged, surface_entity |
| `WaterContact` | surface_entity, depth, submerged_fraction, head_submerged, flow, damage_per_second |
| `CombustionState` | start_time_seconds, lifetime_seconds |
| `SpeedTreeWind` | response, stiffness |
| `RenderLayer` | (enum variant) — depth-bias content layer |
| `TimedRestorations` | effects — pending timed actor-value restores |
| `EatBehavior` | radius, location, form_id |
| `SleepBehavior` | radius, location, form_id |
| `EatSleepState` | destination |
| `EditorPlacement` | translation |
| `CreatureActor` | (marker, no fields) |

Post-#517 the single `AnimatedColor` slot is split into one component per
target. An entity with both a diffuse and an emissive controller now carries
both components side-by-side instead of colliding last-write-wins on a shared
RGB field.

`AnimationPlayer` snapshots include `reverse_direction` and the blend-in/out
timers (#486) so reloading mid-pingpong restores the fold direction instead of
stepping backward across the boundary.

The M41 Phase 2 `Inventory` + `EquipmentSlots` registration is load-bearing
for the `m41-equip.sh` smoke test — `entities Inventory` lights up every actor
with a populated outfit and `inspect <id>` shows the resolved biped slots.

To add a new component: derive `Serialize`/`Deserialize` (behind
`#[cfg_attr(feature = "inspect", ...)]`), then add a `register_component::<T>()`
call in `register_all` (`registration.rs`).

## Expression Language

The evaluator reuses the Papyrus expression parser. Supported patterns:

### Entity resolution

```
42                          → entity by ID
find("TorchSconce01")      → entity by Name
"TorchSconce01"             → entity by Name (shorthand)
TorchSconce01               → entity by Name (identifier)
```

### Component access (member access chains)

```
42.Transform                → full component as JSON
42.Transform.translation    → specific field
42.Transform.translation.x  → nested field (glam x/y/z/w aliases)
```

The evaluator flattens nested `MemberAccess` AST nodes into a chain:
`[root, component_name, field, subfield, ...]`. The root resolves to an
entity ID, the first member resolves via `ComponentRegistry`, and remaining
members drill into the JSON value.

### Built-in functions

```
find("name")               → entity lookup by Name
entities(Transform)         → list entities with component
count(LightSource)          → count entities with component
stats                       → engine performance stats
systems                     → list registered ECS systems
components                  → list inspectable component types
tex_missing()               → textures referenced but never loaded
tex_loaded()                → currently-resident textures + byte size
```

### CommandRegistry dispatch (dotted names)

The engine's in-process `CommandRegistry` resource (defined in
`crates/core/src/console.rs`) also dispatches through the evaluator: when the
first whitespace-delimited token of an `Eval` request matches a registered
command name, the request is handed to `reg.execute(world, expr)` and the
output lines are returned as a newline-joined `Value` string. Pre-#518 these
commands were unreachable from `byro-dbg` because `tex.missing` parsed as
`Ident("tex") . member("missing")` → `find_by_name("tex")` →
`no entity named 'tex'`.

The console commands are registered in `byroredux/src/commands/mod.rs`
(`build_command_registry()`) plus the save/load implementations in
`byroredux/src/save_io.rs`. Current registered commands (**221**) grouped by
purpose:

**FormID arguments are hex**, bare or `0x`-prefixed: `quest.show 18B4B`, `quest.show
0x18B4B` and `inv.add 10` (form 0x10) all address a form the same way
(`parse_console_form_id`, #5817 / #7333). A plain-number argument (a quest stage, an
alias or menu-item id, `r.dbg` bits) is decimal unless prefixed with `0x`. So are
`cond`'s parameters, which are FormIDs for some functions and numbers for others. An
*entity* argument (`<entity|.>`) is still a decimal entity id, or a resident
reference's `0x<FormID>`.

```
# Engine state
help                        → list every registered command
hardcore                    → show or change the active hardcore ruleset
stats                       → FPS / frame time / entity / mesh / texture counts
entities [<Component>]      → list entities (optionally filtered by component)
systems                     → registered ECS systems in execution order
engine.quit                 → request the graceful shutdown (same teardown as
                             window close / pause-menu Quit); the frame that
                             queued it completes first
sys.accesses                → declared-access conflict report (R7) — pre-flight
                             for M27 parallel scheduler (now also covers
                             exclusive systems, #1236 / #1237)
loadscreen.census           → LSCR cover-eligibility census over the loaded
                             index + the deterministic cover pick (legacy
                             image path or Creation-era model + transform)

# Picked reference + spatial selection
prid <entity_id>            → pick a reference for follow-up commands
prid                        → print the currently-picked reference
near [radius=300]           → list entities within `radius` of the camera,
                             sorted by distance (id / name / tex-or-mat path
                             / position; nearest 30)
pick [count=10]             → ray-cast from camera-forward, list entities whose
                             WorldBound (or synthetic 32-unit) sphere the ray
                             pierces, closest-first. Synthetic hits flagged `~`

# Camera control (fly-camera entity, ActiveCamera resource)
cam.where                   → print active camera position + yaw/pitch
cam.pos <x> <y> <z>         → teleport camera to absolute world position (Character
                              mode carries the body, which falls to the floor)
cam.fly [on|off]            → switch the fly camera on/off at runtime (F key);
                              `on` before `cam.pos` to place the camera freely
cam.tp <entity_id>          → teleport camera to over-the-shoulder framing of
                              the entity (200 back + 50 up, look-at).
                              No-arg form uses the picked ref (prid)

# Asset diagnostics
tex.missing                 → entities with fallback texture + expected paths; unresolved
                              textures in roles the shader does not sample for their
                              material (memory_report/dead_textures.rs) are listed
                              apart and left out of the count
snd.failed                  → static sound decode failures this session, with paths and reasons
tex.loaded                  → unique loaded textures + fallback count
tex.dump <bsa> <tex> [out]  → extract one texture from an on-disk archive,
                             decode it, and write a PNG for offline
                             inspection (writes under `texture-dumps/`,
                             default `texture-dumps/tex_dump.png`, then
                             `tex_dump_2.png`, `_3`, … — never overwritten, #5147; quote
                             paths containing spaces). Menu art resolves
                             through the textures\menus / menus80 / menus50
                             resolution sets like the menu renderer; `.tex`
                             font atlases decode too
tex.residency [handle]      → M39 texture streaming: streaming on/off, count
                             and bytes per residency state and whole class,
                             resident / peak / retiring / floor bytes, queued
                             promotions; with a bindless handle, its resident
                             mip range (refreshed on the telemetry sample)
mesh.info <entity_id>       → mesh / texture / material / transform / parent
                             chain / FormID / markers / aux-component dump
                             (see below)
mesh.cache                  → NIF import cache stats. `mesh.cache failed`
                             enumerates every failed-parse path

# Renderer telemetry (R6 / M29.3 / R7 instrumentation)
ctx.scratch                 → per-Vec capacity/len/heap-bytes for every persistent
                             CPU-side scratch buffer (R6 — catches unbounded
                             growth across M40 cell streaming)
skin.coverage               → last-frame skinned-BLAS coverage — dispatches /
                             first-sight / refit counters + slot-pool gauges.
                             Green-bar: `coverage: full` (M29.3 closure)
mem.frag                    → GPU memory fragmentation report
ctx.upscaler                → active reconstruction path: mode, render→output
                             extents, FSR provider version + FP16/FP32
                             permutation, and the GPU memory the SDK reserved
                             for itself (invisible to `mem.frag`, since the FSR
                             backend allocates it directly rather than through
                             gpu-allocator). Plus last frame's `gpu_upscale_ms`
r.upscaler [spec]           → switch reconstruction path live, no relaunch:
                             `r.upscaler taa` or
                             `r.upscaler fsr3 [native-aa|quality|balanced|
                             performance]`. Bare `r.upscaler` reports the
                             active one. Applied at the next frame boundary
                             (the switch rebuilds every render-resolution
                             target), so it prints "queued" and takes effect
                             one frame later

# Skinning + lighting diagnostics
skin.list                   → list SkinnedMesh entities + slot status
skin.dump <entity_id>       → full SkinnedMesh dump — per-bone bind / world /
                             palette matrices, identity-dropout flagging (#841)
light.dump                  → list active LightSource entities + radius / color
light.atten                 → inspect or tune live light attenuation
fog.haze                    → inspect or retune the exterior haze floor (VLM-SH-010):
                             `fog.haze` | `off` | `default` | `<base_per_m> [gain]`;
                             `env.health` shows the applied value (`BYRO_HAZE_FLOOR`
                             seeds it at boot, same forms)
sky.cloud_type              → inspect or override the cloud type (PRD cloud-styles §3.1):
                             `sky.cloud_type` | `off` | `<0 stratus .. 0.5 stratocumulus .. 1 cumulus>`;
                             the weather chooses it otherwise; never saved

# Gameplay, physics, water, and materials
interaction.status          → report the current interaction target/state
combat.status [player]      → combat counters and last hit (`player`: only the player's, #7801)
combat.approach <id|.>      → place the player at a grounded melee approach pose
input.press <action>        → inject a one-frame logical input action
input.hold <action> <frames> → inject a bounded multi-frame input hold
input.hold.sim [<action> <steps>] → hold for a duration in 1/60 s simulation steps, or read its completion status
input.replay [<manifest>|report|cancel] → start a tick-indexed movement replay, check its status, read its samples, or cancel it
input.look <yaw> <pitch>    → inject a camera-look delta
player.status               → report player mode, pose, and control state
player.motion.trace [<action> <frames>] → trace a 1–120 frame input hold, or return the latest JSON trace
player.motion.trace pose [<idle|right|left|forward|backward> <frames>] → capture or read a paired-pose trial
player.view [first|third]   → show or switch the player camera view (V key)
player.body                 → report the assembled player body (root, meshes, view, equipment parts)
inventory.status            → report the player's live inventory/equipment state
inventory.status <form_id>  → also each held row of that form, with its count and condition
craft benches              → list every loaded crafting bench (reference, base, position, `disabled` when its enable state rules it out, #6539) and the player position; answers even when no bench is usable (#7035)
lock.status                 → locked references with their level and how the player could bypass each (pick / hack / none), M43
lock.open <entity>          → open a locked reference the way activating it does (key, pick or hack); raises LOCK / HACK
word.teach <form>           → give the player a word of power (Game.TeachWord); raises NVPE for a new word
jail.send <faction> [fake]  → Faction.SendPlayerToJail as a guard's dialogue calls it; raises ARRT (and JAIL for a real jail)
place.at <base> [dx dy dz]  → create a reference of a base beside the player (PlaceAtMe's machinery), e.g. to bring an actor and an attraction object together (M43)
sm.nodes [filter]           → the loaded Story Manager quest nodes with a node-level reset window (HNAM), M43
conv.status                 → the actors the random-conversation pass can use (a live package that allows random conversations), M43
entity.move <e> <dx> <dy> <dz> → nudge an entity's position (renderer Y-up units), e.g. to stage a mover for the hello event
start.release               → release the launch's explicit start pin (what the first key/mouse press does) so scripted player moves take effect
jail.escape                 → take the player to the jail exit without serving the sentence; raises ESJA once outside (M43)
armor.status                → the player's displayed armor rating, worn pieces and physical damage reduction (Skyrim, M43)
mine.status                 → list the placed proximity mines and their state (waiting / armed / spent), M43 TMEE
attraction.status           → the attraction keywords, object / NPC bases and placed carriers the load order gives the AOBJ system, M43
dialogue.status             → show the activation-selected dialogue topics carried by NPCs
dialogue.end                → end the open conversation and close the dialogue page (the way gates dismiss a boot-time force-greet)
dialogue.select <topic>     → pick a topic in the open conversation through the page's own selection (an offered link topic, or one a running quest owns); `dialogue.status` lists what the line offers
ui.answer [button]          → answer the front message box (`ShowMessage` / `MessageBox`, default button 0); the page closes when none is left — a box pauses the world until answered
chargen [answer]            → show the open character-creation screen (name, sex/race, SPECIAL, tag skills, traits), or answer it as its page would: `keep`, `name <text>`, `race <male|female> <race hex>`, `special <7 values>`, `tags <codes>`, `traits [perk hex...]`
dialogue.forcegreet <entity|.> <pack_formid> → install a force-greet onto an NPC — FO3/FNV Dialogue-procedure PACK or Skyrim ForceGreet-tree PACK (#5367)
sm.event <MNEMONIC> r1=<formid|player> [r2=…] [l1=…] [l2=…] → raise a Story Manager event through the real dispatcher for live gating (#5366)
inv.add <form_id> [count]   → append items to the player inventory (same append invariants as loot transfer)
levelup [skill <Skill> <n> | perk <perk_hex> | xp <n>] → show / spend the banked level-up skill points and perks, or grant XP like `rewardxp` (M47.2; capped at 100; `perk` refuses an unplayable perk, one above the player's level, or one whose level-up conditions fail — naming the function — and a NNAM chain's next rank replaces the held record, PERK-GATE)
pack.ambient [entity|.]     → why an actor runs its package: its list in priority order with schedule / conditions / install-or-decline result, the flag that keeps a closed window open (`kept`) or the Once Per Day hours a package is blocked for (`blocked`), and its walk source; no argument lists every ambient actor (AIP-DX-001/-005/-006)
perk.hooks [consumed|pending|blocked|inert] → the perk entry-point catalog for the loaded game, one line per hook with its state and call site (PERK-DX-002)
perk.compose <hook> <base> [entity|player|.] → compose a value through one perk hook: the result, each applied entry with the running value, and each held entry that did not apply with why (PERK-DX-001, -003)
perk.add <perk> [rank]      → give the player a perk at a rank, skipping its requirements (a diagnostic door for perk-gated content)
inv.equip <form_id> [left]  → toggle a player row's equipment state through the native menu's canonical action; `left` wields a one-handed weapon in the left hand (Hand Equipment)
settings.status             → report loaded gameplay settings
setav / modav               → inspect or mutate an actor value
quest.force <q> <alias> <e|.|0xREFR> → ReferenceAlias.ForceRefTo from the console
script.exec <statement>     → run one Papyrus statement through the VM now
scan.info <e>               → scanned flag and map-marker state a script left on a reference
script.qcall <script> <fn> [e] → run a quest script function now (e.g. FavorDialogueScript Bribe)
script.call <e> <function>  → call a function of the Papyrus scripts on a reference
script.var <e> <name>       → read a Papyrus variable the VM wrote on a reference
cndf <form> <e> [t]         → ConditionForm.IsTrue from the console (Starfield); `cndf list`
bribe.info <e>              → GetBribeAmount's inputs (levels, Speechcraft, Morality) and result
anim.event <e> <event>      → PlayAnimation from the console (props, and Fallout 4 actors' graphs)
anim.var <e> [name [value]]  → a behavior graph's variables: list, read or write (Get/SetAnimationVariable*)
actor.walk <e> <speed> <s> [turns] → walk an actor in a line (a stand-in mover for the graph's locomotion inputs)
anim.pose <e>               → what a reference plays: the clip, or the blended layers with live weights
anim.archetype <e> [kw|none]   → ChangeAnimArchetype from the console (Fallout 4: the actor's idle follows)
cond                        → evaluate a CTDA condition against live ECS state
water.dump / water.contacts → inspect water surfaces and physics contacts
phys.census / phys.stats    → inspect nearby bodies and Rapier telemetry
phys.shapes                 → collision census: colliders (authored / synthesized), shape keys, shapes expected and held, shape builds against placements, engine-copy and physics-shape MiB, trimesh build flags (MRS-TEL-004, MRS-COL-001)
mat.list / mat.dump / mat.set → inspect and live-edit material state; `mat.dump` names the hair class and its signal, `mat.set <e> hair 0|1` switches it (HAIR-OBS-001, -004)
ragdoll                     → inspect or control an actor ragdoll

# Studio material gallery (--studio)
studio.games                → installed games the gallery can import from
studio.find <game> [terms]  → open a game's archives, list meshes matching every term
studio.add <game> <path>    → stand one asset on the floor beside the others; room refits
studio.list                 → placed assets with IDs and world-space bounds
studio.remove <id> / studio.clear → take assets back out (GPU refs reclaimed via unload_cell)
studio.overlay <on|off>     → hide the Studio window so screenshots show only the room

# Renderer and ownership integrity
exposure                    → inspect live auto-exposure state
tonemap                     → inspect or select the presentation tone mapper
rt.masks                    → inspect ray-tracing shadow-mask state
r.health                    → renderer health summary
rt.integrity                → ray-tracing structure integrity checks
hair.walk                   → surface shadow walks that used every alpha-skip layer inside hair, last frame (HAIR-SHD-008)
gi.cache                    → radiance cache state (RCG-DBG-003): cache allocated + size + entry count + per-level voxel edges, update stride + update fraction, occupancy + evictions, miss fraction; GI counters under --rt-test-lod-telemetry; coverage per visibility class is named as not instrumented yet
lod.coverage                → current LOD coverage diagnostics
terrain.seams               → terrain seam diagnostics
terrain.height [all]        → per-layer height maps under the camera: source, state, raw height; `all` tallies every resident cell (#6195)
terrain.blend [band]        → read/set the height-based layer blend band for this session; 0 = off (#6196)
terrain.soften [amount]     → read/set the near-terrain distance softening toward the LOD look for this session; 0 = off
terrain.parallax [off | <range_m> [<depth_m>]]
                            → read/set the near-camera terrain parallax (fade-out distance, relief depth, metres) for this session; off / range 0 = off (#6197)
terrain.patches [on | off | amplitude <m> | range <m> | fine <m> | parallax on|off | rt on|off]
                            → TSD-4.1 terrain displacement patches (#7152): the seam readback (lip-border deviation, shared-border gap incl. fine/coarse borders, per-slot level and max displacement) or the session's on/off, amplitude, range and fine-lattice radius in metres (`fine 0` = all coarse, `fine` ≥ range = all fine), and whether patch draws keep the TSD-3 parallax march (default on) and enter the TLAS (default on; `rt off` keeps them raster-only, #7221)
render.debug                → renderer debug-mode control; `material_lobe` shows hair as `fibre` (green) or `fibre-fallback` (cyan), `hair_tangent` the strand direction as colour (grey not hair, black no tangent; `0.5 + 0.5 u`, so green below half runs down)
r.dbg [0xMASK|+0xB|-0xB]    → read / set / add / clear the DBG_* bit mask at runtime
r.shadowfilter [on|off]     → read or switch the direct-shadow spatial filter
env.health                  → validate live lighting/sky environment state
sky.dump                    → print the per-frame SkyParams the renderer receives (colours, sun, cloud layers)
world.owners                → report owner-tagged world resources
mem                         → the `mem:` line: RSS, peak, swap, VRAM, allocator-held bytes and each memory owner (MRS-TEL-006)
workers.status              → the worker pool: worker count and rule, per class and per kind queued/running/finished/applied/cancelled/failed/dropped, waits, run p50 and longest run, per class its cap and threads busy (WKP-OBS-001)

# Game clock / day-night cycle
time.show                   → day, clock, climate phase, rate, and live sun
time.set <hour|HH:MM>       → set time of day and resample weather immediately
time.scale <factor>         → game seconds per real second (`0` pauses)
time.pause / time.resume    → pause while retaining the last non-zero rate
time.advance <hours>        → advance game hours with multi-day rollover

# World streaming + scripting
cell.owners                 → list cell ownership diagnostics
door.list [radius=2000]     → loaded teleport doors near the camera, nearest first,
                             with the cell each leads to; read-only (queues
                             nothing), so a harness can pick the door that
                             leads where it wants
door.teleport <entity_id>   → inspect a door's XTEL destination (FormID,
                             Z-up position/rotation, resolved parent cell).
                             M40 Phase 2 door-teleport triage
script.activate <entity_id|0xREFR> → emit an `ActivateEvent` on the entity (M47.0
                             console-activate path; activator = PlayerEntity
                             resource or 0)
quest.show / quest.aliases  → inspect quest state, objectives, and aliases
scene.show                  → inspect a live scene and its phase/action state
quest.start / quest.stop    → control quest running state
quest.reset                 → reset an installed quest to never started, as Quest.Reset() does
quest.setstage              → advance a quest through the canonical stage path
perk.run                    → run a perk entry's fragment on the player (perk, entry id, optional target)
terminal.select             → pick a terminal menu item by reference + item id, running its fragment
quest.effects               → inspect the quest effect log
mcm.list                    → the registered Mod Configuration Menus (LMC-UI-002, docs/engine/mcm-host.md)
mcm.open <mod> [page]       → open a config menu (OnConfigOpen, then OnPageReset) and print its page
mcm.page <page|front>       → show another page of the open config menu
mcm.show                    → print the open page: cells, option ids, values, flags, states, dialog
mcm.select <id>             → use an option: select a text/toggle, or open a slider/menu/colour/input/key dialog
mcm.accept <id> <value>     → answer the open dialog (slider value, menu index, RRGGBB, key code, text)
mcm.cancel                  → close the open dialog unanswered
mcm.default <id>            → OnOptionDefault on an option
mcm.highlight <id>          → OnOptionHighlight on an option (the script sets the info text)
mcm.close                   → close the open config menu (OnConfigClose)
inv.use <form_id>            → use a player inventory item or open a readable Skyrim book through the inventory action
inv.repair <target> <donor>  → field-repair one player item with a similar donor through the GECK Item Repair Formula, gated by the Has Jury Rigging perk (FO3/FNV hook 48; #8147)
book.status                  → report the open Book Menu's text and resolved illustrations by authored page
inv.drop <form_id>           → drop one of a player inventory item into the world through the menu's Drop action (M43; raises the Story Manager's REMP)
inv.mods                    → list the player rows that carry installed object modifications, with the row number `craft make <recipe> row <n>` takes (Fallout 4; crafting-support PRD CRFT-SAVE-001)
craft list | open | make <recipe> → list the recipes of the workbench nearest the player / open its crafting page like activating it / craft one through the page's action (M43; raises CRFT)
magic.cast <spell> [target]  → cast a spell through the caster runtime ObScript Cast uses (M47.3)
actor.look <entity|.> <target|none> → force an actor's head to track a reference like ObScript Look (M47.3)
actor.revive <entity|.>      → bring a dead or unconscious actor back like ObScript Resurrect (M47.3)
magic.effects [entity]       → list the magic effects running on a reference (script effects, timed value changes)
spell.ready <spell>          → ready a spell the player knows for the cast action (`C`): reports its name, school, tier and actual cost, and refuses an unknown spell or a Power (player-spellcasting PSC-RDY-002)
spell.cast                   → one cast action for the player, the cast key's own path: the gate (can act, readied, castable, mastery, Magicka), Magicka and Fatigue damage, then the effects; `magic.cast` stays the uncharged script path (PSC-DX-002)
spell.list                   → the player's castable spells (readied marked `*`) with school, tier and what each costs now
cast.status                  → the readied spell, the last cast (started or its refusal), the provisional casting interval and touch reach, the projectile speed and range, and the last Target projectile's fate (PSC-DX-001)
bow.status                   → the readied bow, the equipped arrow and its count, the last shot (released with its draw fraction, speed and range, or the refusal reason), the trajectory in effect (and what the setting asks for), the provisional interval, the range, and the skill feed (`Marksman unfed` / `Archery unfed`) (player-archery BOW-DX-001)
bow.shoot [seconds]          → release the player's bow after a draw of that many seconds (default a full draw): the attack key's own gate, arrow spend and flight, so a smoke script drives the real path (BOW-DX-002)
door.state [entity]         → every in-cell door (the ones that open in place; teleport doors stay `door.list`), nearest the camera first, or the one entity named: reference, state (`open` / `closed` / `opening` / `closing`), lock and its key, default state, `FNAM` flags and the three sounds (door-runtime DRT-DX-001)
plugins.activation          → the plugin profile as given (`--master`… `--esm`), the load order boot activation turned it into, each master hoisted ahead of a dependent and each plugin left out with its reason, the chain back to a missing master included, the archives each plugin pairs with by name, and the mod roots (`--mod-root`) lowest priority first, each with its plugins, archives and loose files, how many of those take a path from an earlier root, and whether it was disabled with its plugins, then the profile fingerprint a save made now would carry once a cell has loaded (legacy-mod-compatibility LMC-ID-003, -007, -011, -012, LMC-AST-002, -010)
plugins.conflicts [formid] [fields] → with no form, how many forms more than one plugin carries and how many were injected, the wins / losses / injections per plugin and the first 40 overridden forms; with a hex form, every plugin that carried it in load order, the winner and the policy (`legacy`, LMC-REC-002), an injected form's ID space, and for a record with lists (levelled list, form list, outfit, container, actor, race, item, or a base object's keyword list) the fold merged (`merge`, LMC-REC-003) its contributors and, per list entry form and field, who decided it and whom they overruled; `fields` also reads each carrier's record back from its file and judges each override against the record it replaced: the sub-records it changed, added or dropped, an identical override (ITM) or a revert (LMC-REC-005, -006, -007). The headless `--plugin-report [formid] [fields]` flag prints the same without a window
weather.force <WTHR|none> [lock] → force the exterior weather like ObScript ForceWeather (saved); the WTHR FormID is hex, bare or `0x`-prefixed; `none` releases it
actor.where <entity|0xREFR> → where an actor is now and its cross-cell travel state: `routing via door entity <id> toward <cell>`, `offscreen, arrives at day <d> <hh:mm> in <cell>`, `unroutable <reason>`, or `in <cell>` / `not loaded, in <cell>`, with its pose (XCT-RPT-001)
actor.where --census          → every actor the relocation ledger or the router knows: home cell, current cell and state, under a tally line (arrived / offscreen / routing / unroutable by reason, XCT-RPT-002)
xct.sweep [limit]             → send every unloaded actor with a cross-space package on its way offscreen, or record it Unroutable with its reason (PRD scenario 4, `docs/smoke-tests/xct-census.sh`)
music.play <formid> → queue a loaded MUSC record on the Script layer. Requires an active audio device. Use music.status to check the resolved track and position
music.status → the music controller (`docs/engine/music.md` §8): the place and the New Vegas audio marker whose area holds the player, Hold, then one line per layer (Sting, Script, Battle, Location) with its outcome (Playing, paused under a higher layer, Silent, Unresolved with the reason, Missing with the path), its source record (EditorID, FormID, the field that named it), the file playing and its position — the controller's own clock with no audio device (MUS-RPT-001, -003)
video.status → the movie player: the movie playing (frame/count, PlayBink flags incl. new_game, and the mute / pause-music hold the audio world applies: `holding world_muted=… music_paused=…`) and how the last request ended: Played, Skipped (a format with no decoder) or Failed (BIK-RPT-001, BIK-PRES-005)
video.skip → Escape sent to the playing movie; it ends if its PlayBink request is interruptable (BIK-RPT-003)
nav.path <entity|0xREFR> <entity|0xREFR> → the navmesh route the AI movers would take between two references: the resident tile and triangle each lands on, and the waypoint count
obscript.cmd <caller|none> <id|GetAV|GetBaseAV|SetAV|ModAV|ForceAV|DamageAV|RestoreAV> [args] → run one ObScript command through the real host and print its answer (M47.3); actor-value commands also accept names, e.g. `obscript.cmd 0x00123456 GetAV Sneak`. Numeric command IDs and arguments remain available for the complete command surface; the caller may also be an entity ID or a resident reference's `0x<FormID>`.
jail.serve                  → serve the jail sentence GoToJail started (the same as resting in the cell bed)
obscript.objects [limit]    → ObScript object scripts attached to placed references: blocks, run counts, declines (M47.3)
script.requests             → the menus and videos ObScript commands asked for (no UI shows them yet)
misc.stat <name> [delta]    → read or change a misc stat (`_` for spaces in the name)
achievement.has <id>        → 1 when a script awarded that achievement (`AddAchievement`), else 0
challenge.status [CHAL id]  → New Vegas challenge progress (hex CHAL form id optional)

# Legacy HUD + focused diagnostics
stealth.sneak [on|off]        → enter/leave the sneak stance through the Sneak key's path; no argument reports it (M65, SNK-DX-002)
stealth.status                → detection rules row, stance, worst level, indicator state and label; per detector distance, LOS, cone, sound/visual/skill terms, value, level, alert state, next tick (M65, SNK-DX-001)
vats.enter / vats.exit        → enter/leave VATS targeting (FO3/FNV freezes the world)
vats.scan                     → re-run the VATS limb scan against live positions
vats.status                   → mode, per-part hit % and AP costs, queue depth (smoke observable)
vats.limbs <entity|.>         → the actor's limb table, each part's condition value (crippled at or below 0), parts recorded gone and the killing blow; reports an unresolved table (VATS-LIMB-001)
vats.queue <part>             → queue a scanned body part by name (e.g. Torso); refused once the queue's AP would exceed the player's pool
vats.confirm                  → charge AP, execute the queue through the combat funnel, exit
hud.on / hud.off            → show or hide the active legacy HUD
hud.values                  → inspect current HUD trait values
hud.heading                 → inspect the active HUD heading
hud.status                  → report HUD profile and visibility
hud.debug                   → toggle HUD diagnostics
ui.menus                    → the M48 menu registry: every open menu bottom to top (name, code, surface, flags), the input owner, pause, menu mode and the movie device count
ui.open <menu>              → open a menu by its game-facing name on its Phase 0 surface (movie, native page, or none); applied next frame
ui.close <menu> [accept|cancel] → close an open menu with the stated result (default accept); applied next frame
ui.host [menu]              → an open Scaleform movie's host calls since it opened, by behaviour class (H1 served, H2 placeholder, H3 unserved, H4 unknown), and its distinct H3 / H4 method names
ui.coverage                 → menu surface coverage for this game (PRD §8): menus on the game's movie (S1, how many fed), document (S2), a native page (S3), none (S4); ROADMAP's compatibility matrix publishes it
depth.stats                 → inspect depth-buffer precision statistics
depth.sample <x> <y> [...]  → sample view-axis depth at up to 32 render-resolution pixels
depth.dump <name>.pfm       → export the full depth field as a PFM file in screenshots/
npc.appearance              → inspect NPC appearance and FaceGen state
ragdoll.status              → report active ragdoll state
sdk.compat                  → summarize SDK compatibility adapters

# Save/load
save <slot>                 → queue an atomic snapshot write
save.info <slot>            → validate and summarize a save container, with the profile it was made with against this session's: the fingerprint when they match, else every plugin, root, extension, grant or policy that changed (LMC-ID-007, LMC-SAV-001)
load <slot>                 → queue a validated live reload
```

`depth.sample` uses zero-based render-resolution coordinates with the origin
at the top left. If no readback is ready, it arms one; call it again after
the next frames to read the samples. It shares the latest capture with
`depth.stats`, so keep the camera fixed and allow a fresh capture after
changing the view. Reported distance is along the camera's view axis in
world units.

`depth.dump` uses the same two-step readback and writes a new, single-channel
little-endian PFM file; it refuses to overwrite an existing file. Values are
view-axis world units, with infinity for background and NaN for invalid depth.
PFM stores rows bottom to top. The depth readback and a screenshot are not
synchronized to the same frame, so comparisons require a fixed camera and
stable geometry; the export itself does not guarantee either.

The dispatcher (#518) only kicks in for the *first whitespace-delimited
token* — args after the name pass through to the command's
`execute(world, args)` so existing `mesh.info 42` / `prid 42` shapes work
without parser changes. The dotted names are deliberately not valid Papyrus
identifiers, so they can't collide with member-access chains.

`help` also works in-engine through the console; the two namespaces are the
same `CommandRegistry`. New commands added via `CommandRegistry::register` on
the engine side automatically become reachable from `byro-dbg` with no
protocol change.

### `input.replay` — tick-indexed movement

Start the engine with `BYROREDUX_FIXED_SIMULATION=1` and load a character
scene. In the `byro-dbg` REPL, run `input.replay <manifest>` with a local JSON
file. The debugger sends the file contents to the engine.

```json
{
  "version": 1,
  "ticks": 60,
  "events": [
    {"tick": 0, "look_degrees": [0, 0], "held": ["forward"]},
    {"tick": 30, "held": ["jump"]},
    {"tick": 31, "held": []}
  ]
}
```

Ticks start at zero. The optional `held` list replaces the current movement
actions and the optional `look_degrees` pair sets absolute yaw and pitch.
Omitted values carry forward. Tick zero supplies the starting look direction.
Supported actions are `forward`, `backward`, `left`, `right`, `jump`, `sprint`,
and `sneak`.

Use `input.replay` to check progress, `input.replay report` to read the initial
capsule state and samples indexed by completed tick, or `input.replay cancel`
to stop the run. The report includes the exact float bits and dropped-tick
count. Compare starting states before comparing tick samples. Set
`"trace_sweeps": true` for up to 600 ticks to include the requested and
corrected movement, total sweep hits and the first four hits at each tick.
The raw hits include runtime collider handles and retain the order in
which the physics query reported them.

To start at the first simulation tick of a freshly loaded scene, pass
`--replay-manifest <file>` with the same game, plugins, location (`--cell`
or `--grid`) and player-start arguments on each run. Use `--skip-movies` for
titles with a startup movie. Replay starts from a fresh scene and rejects
`--load`.
The engine enables the fixed scheduler and prints a JSON report prefixed
with `input.replay: ` before exiting.
`--replay-render-hz <12..240>` sets the render grouping separately and defaults
to 60. Startup reports include the rate, frame count and initial RNG seeds.
An optional `"seeds": {"story_manager": 41, "dialogue": 73}` sets the two
streams before scene load, with both defaulting to `1` and dialogue requiring
a nonzero seed. A gameplay pause interrupts the trial. The report includes
the menu that owns input when one is open.

From either starting location, add a top-level
`"cell_transitions": [{"tick": 15, "destination_ref": 12345}]`
with strictly increasing, zero-based ticks below `ticks`. Set
`destination_ref` to the placed reference's numeric FormID in the active
load order. Its parent cell and authored placement determine the
destination. The engine loads an interior or an exterior radius before
advancing the named tick. `startup.cell_transitions` lists the interior
cell or the exterior worldspace, grid, and resident cells for each
arrival. A failed load or an unscheduled transition stops the replay and
preserves the samples already recorded.

The engine also loads the initial radius before ticking when starting
outside with `--grid <x>,<y>`. Add
top-level `"streaming": [{"tick": 15, "grid": [-18, 0]}]` to move the
streaming center within the current worldspace. Ticks use the same
ordering rules as cell transitions. If both schedules name the same
tick, the engine applies the cell transition first. Each streaming
entry applies the load and unload radii without moving the player.
Between entries, the resident cells stay in place even when the player
crosses a grid boundary. `startup.streaming` reports the resident cell
coordinates after each step.

### `mesh.info` — the "what is this entity?" dump

`mesh.info <id>` is the workhorse for diagnosing a single entity. A bare
`mesh.info` (or `mesh.info .`) dumps the current `prid` selection. It now
prints (in `byroredux/src/commands/assets.rs::MeshInfoCommand`):

- **Transform.local** — translation, the rotation as a Z-up Euler triple in
  degrees, and uniform scale. The quat is canonical; the triple is
  `quat_yup_to_euler_zup`, the exact inverse of the shipping REFR conversion, so
  on a placement root it reads the same `rx ry rz` FNVEdit / the CK show in the
  REFR's `DATA` (#6322). Under a non-default `--rotation-mode` (a diagnostic
  A/B knob) it will not, since the placement was built with another formula.
- **Transform.global** — world translation.
- **Parent chain** — walks up `Parent` links (capped at 32 to guard cycles)
  and reports the `id -> parent -> …` chain. The FormID is attached only at the
  REFR placement root (#1212), so a mesh sub-entity finds it by walking up.
- **FormID** — runtime `FormId` resolved to the plugin-local `LocalFormId`
  (the 24-bit xEdit handle) via the `FormIdPool` resource.
- **Mesh / Texture / Material paths** — including `material_path` when
  `texture_path` is absent (correct FO4 behaviour — the real material lives in
  the external BGSM/BGEM file).
- **material_kind** — shader-type enum (0 = Default lit … 20 vanilla; 100+
  synthesized for GLASS / FX).
- **pbr metal/rough/gloss** — the canonical `metalness` / `roughness` scalars
  (resolved once at the `translate_material` boundary — BGSM-authored or
  keyword-classified, with no render-time fallback after the NIFAL canonical
  material pass, 3ce98db8) alongside the legacy `glossiness` input. This is the
  diagnostic the canonical-material sweep reads to compare each game's material
  convention in-engine (FO4 BGSM gives real per-material PBR; the FNV keyword
  classifier collapses surfaces — see `docs/engine/material-abstraction.md`
  §3a, 9d7e9eea).
- **alpha / emissive / effect_flags / env / vcm** — the remaining material
  fields that hint at the importer path even when no texture resolved.
- **Markers** — `AlphaBlend(src,dst)`, `TwoSided`, `IsFxMesh`, `RenderLayer`,
  `SceneFlags`, `DoorTeleport(→FormID)`.
- **Aux components** — `CollisionShape`, `RigidBodyData`, `LightSource`,
  `ParticleEmitter`, `SkinnedMesh`. Surfaces load-bearing non-mesh entities so
  they stop looking like orphan ghosts.

## Picked-Ref Workflow (`prid` + `inspect`)

Bethesda-console heritage. The original console paradigm is "pick a reference,
then run commands against the picked ref" — `prid 0001A332` selects a target,
then `getpos x`, `getav health`, etc. all operate on it implicitly. byro-dbg
mirrors this with a `SelectedRef` world resource so commands across the console
and the wire protocol read the same selection state.

### `prid` — pick a reference (console command)

```
byro> prid 42
selected: entity 42 (DocMitchell)
byro> prid                    # no arg = print current
selected: entity 42 (DocMitchell)
```

Implementation in `byroredux/src/commands/mod.rs` (`PridCommand`):

- Writes the `byroredux_core::ecs::SelectedRef` resource (world-scoped, not
  per-TCP-client — single-developer-at-a-time is the dev-tool reality).
- Validates the target has a `Transform` *or* `GlobalTransform` before setting.
  Bone-only entities with only a hierarchy parent pass the `GlobalTransform`
  check; orphans without either are rejected with a helpful error.
- Resolves the entity's `Name` through `StringPool` for the output line — same
  path as `entities` uses.
- Not implicitly cleared on cell unload. Bethesda's original `prid` has the
  same sharp edge.

### `inspect [<entity_id>]` — dump every registered component (protocol command)

```
byro> prid 42
selected: entity 42 (DocMitchell)
byro> inspect
Entity 42 "DocMitchell":
  Transform:
    {
      "translation": [3128.5, -148.0, 280.0],
      "rotation": [0.0, 0.0, 0.0, 1.0],
      "scale": 1.0
    }
  GlobalTransform:
    { ... }
  Inventory:
    { "items": [...] }
  EquipmentSlots:
    { "occupants": [...] }
(4 components)
```

Implementation in `crates/debug-server/src/evaluator.rs` (the `Inspect`
request handler):

- Reads either the explicit `entity` arg or the `SelectedRef` resource when the
  arg is `None`. Empty `SelectedRef` + no arg returns a friendly error pointing
  at the `prid <id>` workflow.
- Iterates `ComponentRegistry::iter()` and calls each descriptor's `get_json`
  closure (the same closure that powers `42.Transform` expression access).
  Components the entity doesn't carry return `None` and are skipped.
- Output is registry order (BTreeMap-sorted by name) for stable diffs.

`inspect` is intentionally a **wire-protocol command** (`DebugRequest::Inspect`),
not a `CommandRegistry` console command — the `ComponentRegistry` lives on the
debug-server side (`DebugDrainSystem.registry`), not in the World, and reusing
it via the request variant avoids moving 23 closures across crate boundaries.
The console-side `prid` mutates `SelectedRef` (a world resource) so the
protocol-side `inspect` reads the same picked state.

### Composing with other commands

Commands that previously required an explicit `<entity_id>` argument fall back
to `SelectedRef` when called with no arg. Today:

- **`cam.tp`** (no arg) — frames the picked ref. Empty `SelectedRef` + no arg
  prints a usage hint pointing at the `prid` workflow.

Future Bethesda-console additions (`getpos`, `getav`, `setav`) layer onto the
same `SelectedRef` + `ComponentRegistry` foundation — adding them is a matter
of writing a new `ConsoleCommand` whose `execute` reads `SelectedRef`.

## Spatial Selection (`near` / `pick`)

Two ways to find "the thing I'm looking at" without an in-engine click:

- **`near [radius=300]`** — lists every entity within `radius` units of the
  active camera (`ActiveCamera` resource → its `Transform`), sorted by distance.
  Columns: distance, id, name, tex-or-material path, position. Shows the
  nearest 30. Good for "what's around me here?"
- **`pick [count=10]`** — ray-casts from the camera forward
  (`forward = R_y(yaw)·R_x(pitch)·-Z` derived from `InputState`) and returns
  entities whose `WorldBound` sphere the ray pierces, closest-first by
  ray-parameter. Entities with a degenerate `WorldBound::default()` (zero
  center/radius — the NIF importer didn't surface a usable local sphere) get a
  synthetic 32-unit sphere at their `GlobalTransform.translation`; those hits
  are flagged with `~` in the radius column so the operator knows they're
  approximate. Pair with `mesh.info <id>` on the top hit. Caveat: bounding
  spheres only — a big sphere's edge can register before a small geometry
  inside it, so the first 2–3 hits are usually what you want.

## Camera Control (`cam.*`)

The `cam.*` console commands move the active fly-camera entity from byro-dbg.
Use them to frame a workload (an NPC, a corner of a cell) before reading
per-frame telemetry like `skin.coverage` against a known viewpoint.

| Command | What it does |
|---------|-------------|
| `cam.where` | Print `ActiveCamera` entity ID, world position, yaw/pitch in radians + degrees |
| `cam.pos <x> <y> <z>` | Teleport to an absolute world position (renderer Y-up). Leaves rotation untouched. In Character mode it carries the player body, which then falls to the floor: a lift lands back on the ground and a camera lowered into the terrain is pushed back out |
| `cam.fly [on\|off]` | Switch between the fly camera and the character body (the F key's console form). `on` keeps the camera where it is, so `cam.pos` then places it freely, in the air or at grass height; `off` snaps the body under the camera and is refused when there is no body. No argument prints the mode |
| `cam.tp <entity_id>` | Teleport over-the-shoulder of an entity (200 units back + 50 up, look-at). No-arg form uses the picked ref (`prid`) |

### Look-at math

`cam.tp` computes a fly-camera-compatible `(yaw, pitch)` pair via the
`look_at_yaw_pitch(from, to)` helper in `byroredux/src/commands/mod.rs`. The fly
camera composes rotation as `Q_y(yaw) * Q_x(pitch)` and treats `-Z` as forward;
the look-at inverse is:

```rust
let dir = (to - from).normalize();
let pitch = dir.y.asin();
let yaw = (-dir.x).atan2(-dir.z);
```

The round-trip is verified in `byroredux/src/commands_tests.rs` — `look_at`
cardinal-axis round-trips through the actual glam quat composition, an
offset-origin case, a degenerate zero-distance case, and the
`cam_tp_no_args_uses_selected_ref` / `..._no_selection_reports_usage` pair
(12 console-command tests total). Analytic sign-convention errors are caught
at test compile time.

### Survives `fly_camera_system` overwrite

`fly_camera_system` early-returns when `InputState.mouse_captured` is false —
the default state under `--bench-hold` headless smoke runs. So `cam.pos` /
`cam.tp` values persist across frames without fighting the input loop.

Under active mouse capture (interactive play), the fly camera reads yaw/pitch
from `InputState` each frame and overwrites `Transform.rotation`. `cam.tp`
defensively updates `InputState.yaw` and `.pitch` alongside the rotation so the
orientation survives the next tick — `cam.pos` does not (rotation untouched, so
it doesn't need to).

## Renderer Telemetry

Observability resources are refreshed each frame by the engine binary after
`Scheduler::run` and surfaced via console commands (and, for metrics, the
`Metrics` protocol request + TUI dashboard).

### `ctx.upscaler` / `r.upscaler` — temporal reconstruction path

`ctx.upscaler` reports what is actually reconstructing the frame:

```
byro> ctx.upscaler
  fsr3/quality · FSR 3.1.4 (fp16) · 853x480 -> 1280x720 · 31.8 MB SDK working memory (4.6 MB aliasable)
  gpu_upscale_ms = 0.163
```

Three parts are worth reading carefully:

- **The extents** are `render -> output`. If they are equal under an `fsr3`
  mode you are on Native AA (1.0×), not a reduced preset.
- **The permutation** (`fp16` / `fp32`) is chosen by the SDK from *physical*
  device capabilities, not by the engine — see
  `DeviceCapabilities::shader_float16_supported` for why the engine's
  `shaderFloat16` enable has to agree with it.
- **SDK working memory** is allocated by the FidelityFX Vulkan backend, not by
  `gpu-allocator`. `mem.frag` and the allocator's own totals cannot see it, so
  this line is the only place that reservation is observable. It scales with
  render resolution: 31.8 MB at Quality, 25.3 MB at Performance, ~97 MB at
  Native AA on a 1853×1013 window.

A latched dispatch failure is reported here too — the frame graph degrades to
a native blit rather than dropping frames, which is otherwise silent.

`r.upscaler <spec>` switches live so presets can be A/B'd on one scene instead
of relaunching per data point. Same grammar as `--upscaler` / `--fsr-quality`,
and the same grammar the F3 settings panel stores.

### `ctx.scratch` — scratch-buffer growth (R6)

`ScratchTelemetry` snapshots every persistent `Vec` scratch in the renderer
(gpu_instances, batches, indirect_draws, terrain_tile, tlas_instances) plus the
R1 / #780 material-table dedup ratio. Read to catch unbounded growth across
long sessions or M40 cell streaming where a `Vec::reserve` driven by an outlier
frame would pin capacity at the high-water mark indefinitely with zero
observability.

```
byro> ctx.scratch
VulkanContext scratch buffers (R6):
  name                           len   capacity   bytes_used       wasted
  gpu_instances_scratch         2562       3072    344064 B     57344 B
  batches_scratch                 87         96      4644 B       480 B
  indirect_draws_scratch        2562       3072     61440 B     12240 B
  terrain_tile_scratch             0          0         0 B         0 B
  tlas_instances_scratch        2562       3072    267264 B     44544 B
  total: 677412 bytes used, 114608 bytes wasted across 5 scratches
  materials: 142 unique / 2562 interned (18.0× dedup)
```

### `skin.coverage` — skinned BLAS refit coverage (M29.3 closure)

`SkinCoverageStats` records per-frame dispatches / first-sight / refit counters
+ slot-pool gauges. The green-bar is `coverage: full`
(`refits_succeeded + dispatches_skipped == dispatches_total && slots_failed == 0`:
an entity skipped as unchanged, #1195, needs no refit, so it counts as covered, #7711).
PARTIAL output names the miss count and lists sampled failed entity IDs for follow-up
`inspect <id>`.

```
byro> skin.coverage
Skinned BLAS coverage (last frame):
  dispatches_total       = 6   (visible skinned entities)
  slots_active           = 6 / 64  (pool 9% full)
  slots_failed           = 0   (suppressed until LRU eviction)
  first_sight_attempted  = 0
  first_sight_succeeded  = 0
  refits_attempted       = 6
  refits_succeeded       = 6
  dispatch_vertices      = 48210  (skinned this frame)
  refit_triangles        = 71322  (BLAS-refit this frame)
  coverage: full
```

`dispatch_vertices` and `refit_triangles` (#7150) are the work the skin-dispatch and
BLAS-refit GPU brackets measured, so each bracket reads as a per-vertex / per-triangle rate.
The brackets are fence-lagged, so take rates from a steady scene, not one frame. A skipped
entity (palette unchanged) adds no vertices; only a successful refit adds triangles
(first-sight builds are not counted).

A regression — for example, a slot-pool exhaustion that drops two NPCs from
refit — surfaces as:

```
  coverage: PARTIAL — 2 of 6 visible skinned entities missed this frame
  failed_entity_ids (sample): [128, 142]
```

See `crates/core/src/ecs/resources/telemetry.rs` (`SkinCoverageStats`) for the canonical
schema and `crates/renderer/src/vulkan/skin_compute.rs` (`SkinCoverageFrame`, whose
`note_dispatched` / `note_refit_succeeded` methods
`crates/renderer/src/vulkan/context/skinned_blas_refit.rs` calls) for the per-frame
increments; `draw.rs` only resets the frame.

### `engine.quit` — graceful shutdown request

Flips `GracefulExitRequested`; the top of the next `about_to_wait` runs the
same orderly shutdown the window close button and the pause menu's Quit use
(extension host → streaming unload → renderer teardown → `event_loop.exit()`).
The one-frame delay is deliberate: a quicksave deferred alongside the quit
(`input.press quicksave` + `engine.quit` in one batch) still executes in the
requesting frame's post-scheduler drain before teardown begins. Deliberately
not named `quit` — byro-dbg's REPL intercepts bare `quit`/`exit`/`q`
client-side, so those names would never reach this command.

```
byro> engine.quit
engine.quit: graceful shutdown requested — the current frame completes, then the engine exits
```

### `sys.accesses` — scheduler access conflicts (R7)

`SchedulerAccessReport` runs at startup against the registered systems and
reports declared-access conflicts (Conflict / Unknown). Pre-flight for M27
parallel dispatch — flip the parallel scheduler on only once `Unknown` rows hit
zero. As of #1236 / #1237 the report also covers exclusive systems (previously
only the parallel-eligible lane), so the conflict picture is complete.

```
byro> sys.accesses
Stage Late:
  fly_camera_system            declared: read InputState, write Transform
  spin_system                  declared: write Transform
  Conflict: fly_camera_system ↔ spin_system on Transform (both write)
  ...
```

### `Metrics` — live process / GPU metrics (debug-UI)

The `Metrics` request returns the engine's ~2 Hz sampled snapshot (refreshed by
`metrics_sample_system`): whole-process `cpu_pct`, system `ram_used_mb` /
`ram_total_mb`, engine `process_ram_mb` (RSS), `vram_used_mb` /
`vram_reserved_mb` / `vram_budget_mb` (gpu-allocator), and `gpu_pass_ms`
(per-pass GPU elapsed times — surfaces `SkinCoverageStats::gpu_*_ms` today:
`"skin"`, `"skin_blas_refit"`, `"taa"`). The wire type is hand-mirrored from
`byroredux_core::ecs::MetricsSnapshot` and kept in lockstep with the core type
by hand. This drives the TUI **Metrics** tab.

## On-Demand Asset Loads (debug-UI Phases 1–5)

The `LoadNif` / `LoadInteriorCell` / `LoadExteriorCell` requests queue a load
against the running engine and return `Ok` immediately. The engine drains the
load queue between frames where it holds both `&mut World` and
`&mut VulkanContext` (the same lane as `PendingCellTransition`). This lets you
swap content into a live session without a relaunch.

- `LoadNif { path, label? }` — `path` is either a loose file relative to the
  directory of one of the engine's startup `--esm` / `--master` / `--bsa` args
  (#4752) or an archive-relative `meshes\foo.nif` resolved through the active
  BSA/BA2 set. `label` defaults to the basename and becomes the entity `Name`
  when the NIF carries none.
- `LoadInteriorCell` / `LoadExteriorCell` — carry the `esm`, `masters`,
  `bsas`, `textures_bsas` set (and grid + clamped `radius` + optional
  `worldspace` for exterior) so the load matches what the CLI flags would
  produce. Every one of those paths follows the same startup-root rule as a
  loose `LoadNif` path, and one rejected path rejects the whole load (#5165).

An absolute path or one with `..` is answered with an `Error` up front (#5290).
A relative path that names no file under any startup root still returns `Ok`,
because roots are only resolved when the engine drains the queue; the
rejection then appears in the engine log only.

`ListGameProfiles` (Phase 5) enumerates configured games from
`assets/debug_profiles.toml` (engine defaults) merged with
`~/.byroredux/profiles.toml` (per-user overrides). A `GameProfile` carries a
stable `key`, display `name`, data `root`, main `esm`, default mesh/texture
archives, and curated `sample_cells` the TUI offers as one-click quick-loads.

There is no protocol request for listing loaded assets. A *ListLoadedAssets*
request existed with no handler and no client, and was removed under #4374;
the `tex.loaded` and `mesh.*` console commands (sent through `Eval`) cover
that use.

## TUI Dashboard (`--tui`)

`cargo run -p byro-dbg -- --tui` launches a ratatui live dashboard
(`tools/byro-dbg/src/tui.rs`, debug-UI Phase 3) instead of the line REPL. Four
tabs (cycle with Tab/Shift-Tab):

- **Metrics** — CPU / RAM / VRAM gauges + per-pass GPU times, polled via the
  `Metrics` request at a fixed cadence.
- **Entities** — list of every named entity (one-shot fetch on tab activation;
  `r` refetches).
- **Loader** — a form panel for queueing a `LoadNif` (path + label fields
  today; cell-load fields are the planned extension).
- **Console** — free-form text input, turned into a request the same way as in
  the REPL (shorthands, `input.replay <file>`) → response, so the full
  dotted-command + expression surface is reachable inside the TUI. An entity
  query prints its first rows there and leaves the Entities tab alone. The log
  follows its newest line; there is no scrollback.

## Canonical Workflows

End-to-end recipes that compose the commands above.

### "Why isn't NPC X getting RT shadows?" (M41 + M29.3)

```
byro> entities Inventory                  # list every actor with equip state
byro> prid 142                            # pick the NPC by id
byro> inspect                             # confirm Inventory / EquipmentSlots
byro> cam.tp                              # frame them
byro> skin.coverage                       # verify dispatches_total includes them
byro> skin.dump 142                       # if PARTIAL, dump per-bone palette
```

Closure bar: `coverage: full` AND `inspect` shows `SkinnedMesh`, `Inventory`,
`EquipmentSlots` on the entity, AND `skin.dump` shows zero identity-dropout
palette slots.

### "Did a recent commit regress scratch growth across M40 streams?"

```
byro> ctx.scratch                         # baseline snapshot
... wait through a cell transition ...
byro> ctx.scratch                         # compare wasted_bytes
```

Regression bar: any row's `wasted` should return to a low multiple of
`bytes_used` after the high-water settles. Sustained multi-MB `wasted` across
cell transitions = a `Vec::reserve` that pins on an outlier frame.

### "What's the entity I'm looking at / standing near?"

```
byro> pick                                # ray-cast camera-forward, closest-first
byro> near 200                            # everything within 200 units, by dist
byro> mesh.info 142                       # full dump on the chosen hit
```

`pick` is the closer of the two for "the thing in my crosshair"; `near` is the
radial-sweep version. Both pair naturally with `prid <id>` + `inspect`.

### "Where does this door go?" (M40 Phase 2)

```
byro> pick                                # find the door REFR in the crosshair
byro> door.teleport 88                    # XTEL FormID + position + parent cell
```

### "M41 Phase 2 smoke test"

See [`docs/smoke-tests/m41-equip.sh`](../smoke-tests/m41-equip.sh) for the
canonical scripted version. The interactive form:

```
$ cargo run --release -- --esm Skyrim.esm --cell WhiterunBanneredMare \
    --bsa Skyrim-Meshes0.bsa --textures-bsa Skyrim-Textures0.bsa \
    --bench-frames 300 --bench-hold

$ cargo run -p byro-dbg
byro> entities Inventory
  Entity 12 "saadia"
  Entity 19 "brenuin"
  Entity 23 "mikael"
  ...
byro> prid 12
byro> cam.tp
byro> inspect
byro> skin.coverage
```

## Mutation

Field-level set uses the `SetField` protocol message. The evaluator reads the
component → serializes to JSON → modifies the field → deserializes back →
writes via `query_mut` (interior mutability on `&World`). There is no
whole-component replacement: it would need `&mut World`, which the exclusive
`Stage::Late` system doesn't have. The stub accessor that only returned an
error was removed (#4380); add one back together with a request variant if
the feature is ever wanted.

## Screenshot Capture

The `screenshot` command captures the composited frame from the Vulkan
swapchain and encodes it as PNG. The capture spans frames:

```
Frame N:   drain system receives screenshot request
           → sets ScreenshotBridge.requested (AtomicBool), owner-tagged

Frame N+1: draw_frame()
           → fence wait
           → screenshot_finish_readback() [if pending from earlier]
           → render composite to swapchain image
           → screenshot_record_copy():
               barrier PRESENT_SRC → TRANSFER_SRC
               vkCmdCopyImageToBuffer → host-visible staging
               barrier TRANSFER_SRC → PRESENT_SRC
           → submit + present

Frame N+2: draw_frame()
           → fence wait (GPU done with copy)
           → screenshot_finish_readback():
               map staging buffer
               BGRA→RGBA conversion
               PNG encode (image crate)
               store in ScreenshotBridge.result

           drain system polls result → save to file → respond to client
```

### Robustness (#1006 / #1007 / #1011)

The screenshot path is shared between the in-engine `--cmd screenshot` flow
and the debug server, so the result slot is **owner-tagged**:

- `ScreenshotBridge::take_result_for(owner)` only hands back bytes the matching
  owner requested (#1006), so the debug server never steals a PNG intended for
  the engine's own capture.
- The per-client thread's 30 s `recv_timeout` (`COMMAND_RESPONSE_TIMEOUT`,
  raised from 5 s by `dd99cd0f3`) can outrace the engine's 10-frame
  capture ceiling on a paused / GPU-stalled engine; byro-dbg's own socket
  read timeout is 10 s (the `Failed to configure socket read timeout`
  path in `main.rs`). The drain system honours an
  abandonment `cancel` flag (#1007): it cancels the in-flight GPU capture and
  clears its bookkeeping rather than leaking a straggler PNG into the result
  slot.
- A drain-timeout also cancels the bridge state (#1011).

### Implementation details

- Swapchain images have `TRANSFER_SRC` usage flag (added alongside
  `COLOR_ATTACHMENT` at creation).
- Staging buffer is `GpuToCpu` memory (host-visible, GPU-writable), allocated on
  first screenshot and reused.
- Copy happens inside the same command buffer as rendering — no extra GPU
  submission or sync.
- Swapchain format is `B8G8R8A8_SRGB` — pixels are converted to RGBA during
  readback.

### Relevant files

| File | Role |
|------|------|
| `crates/renderer/src/vulkan/context/screenshot.rs` | Copy commands, staging buffer, PNG encode |
| `crates/renderer/src/vulkan/context/mod.rs` | `ScreenshotHandle` (Arc-shared request/result) |
| `crates/core/src/ecs/resources/capture.rs` | `ScreenshotBridge` (Resource, owner-tagged, bridges renderer↔server) |
| `crates/debug-server/src/system.rs` | Multi-frame screenshot flow in drain system |

## Feature Gating

Everything is behind feature flags to ensure near-zero cost in release builds:

| Feature | Crate | What it gates |
|---------|-------|--------------|
| `inspect` | `byroredux-core` | `serde::Serialize + Deserialize` on components, `serde`/`serde_json`/`glam/serde` deps |
| `debug-server` | `byroredux` (binary) | `byroredux-debug-server` dep, startup code in `main.rs` |

`debug-server` is **on by default** in the binary. Disable with
`--no-default-features` for release builds.

### Per-frame cost when enabled but idle

1. One `Mutex::lock()` + `Vec::is_empty()` check (the command queue)
2. One `AtomicBool::load()` (screenshot request flag)
3. Non-blocking `TcpListener::accept()` on the background thread, sleeping 5 ms
   between polls when there's no pending connection (down from 50 ms in #1173 —
   ~200 wakeups/s of an otherwise-idle thread, negligible CPU, and it cuts
   worst-case connect latency)

Total render-thread cost: sub-microsecond.

## File Layout

```
crates/debug-protocol/
  src/
    lib.rs                  DebugRequest / DebugResponse enums,
                            GameProfile, HierarchyNode, EntityInfo
    wire.rs                 Length-prefixed JSON encode/decode (6 tests)
    registry.rs             ComponentDescriptor, ComponentRegistry

crates/debug-server/
  src/
    lib.rs                  start() entry point; add_exclusive(Stage::Late, …)
    listener.rs             TcpListener, per-client threads, capped CommandQueue
    system.rs               DebugDrainSystem (Late-stage exclusive) + screenshot
    evaluator.rs            Papyrus AST → ECS query evaluation + CommandRegistry
                            dispatch (#518) + Inspect / Metrics / Load* handlers
    registration.rs         register_component::<T>() / register_all (23 types)

tools/byro-dbg/
  src/
    main.rs                 TCP client, REPL loop, shorthand parsing, --tui dispatch
    display.rs              Pretty-print responses
    tui.rs                  ratatui dashboard — Metrics / Entities / Loader / Console
```

## Usage

### Starting the engine with debug server

```bash
cargo run                                   # default port 9876
BYRO_DEBUG_PORT=8080 cargo run              # custom port
cargo run --no-default-features             # disabled (release)
```

### Connecting with the CLI

```bash
cargo run -p byro-dbg                       # REPL, connect to localhost:9876
cargo run -p byro-dbg -- --tui              # ratatui live dashboard
BYRO_DEBUG_PORT=8080 cargo run -p byro-dbg  # custom port
BYRO_DEBUG_HOST=10.0.0.5 cargo run -p byro-dbg  # remote host
```

### Environment switches

Read once at startup and cached unless noted. The first block is meant for
users; the second is diagnostic — an A/B lever for one investigation, not a
shipping rule.

| Variable | Effect |
|---|---|
| `BYRO_DEBUG_SERVER` | `1` binds the debug server in a release build (debug builds bind by default); see the top of this page |
| `BYRO_DEBUG_PORT` / `BYRO_DEBUG_HOST` | Server port (default 9876) / the host `byro-dbg` connects to |
| `BYRO_CACHE_DIR` | Parent of every writable cache (`terrain-height/`, the Vulkan pipeline cache); default the executable's directory. See [exal-terrain-height.md](exal-terrain-height.md) |
| `BYROREDUX_PRESENT_MODE` | `fifo`, `mailbox`, `immediate` or `fifo_relaxed`. Falls back to the default selection (mailbox, else fifo) with a warning if the surface lacks it. Use `immediate` to take the compositor's pacing out of a frame-rate investigation |
| `BYRO_STRINGS_LANG` | String-table language for localized plugins (default `english`; `ptbr`, `zhhans`, `russian`, … are honoured verbatim) |
| `BYROREDUX_LAUNCHER_X11` | `byro-launcher` on Linux: force the X11 backend instead of Wayland |
| `BYRO_RELEASE` / `BYRO_COMMIT` | **Build-time** (`option_env!`), stamped by the release workflow; what `--version` prints. A source build reports itself as one |
| `BYRO_FOG_NEAR` / `BYRO_FOG_FAR` | Override the authored fog ramp, in game units (finite, ≥ 0; logged when active) |
| `BYRO_FOG_POWER` | `off` drops the authored fog power from the fit (linear ramp), for on / off captures (#6776); any other value warns and the power applies |
| `BYRO_HAZE_FLOOR` | Seed the exterior haze floor (VLM-SH-010): `off`, or `<base_per_m>[,<horizon_gain>]` (0–0.05, 0–20); a bad value warns and keeps the engine default. `fog.haze` retunes it live |
| `BYRO_DISABLE_SKY_CLOUDS` | Set to `1` for a diagnostic clear sky: disables the procedural cloud deck and authored cloud layers, including their lighting and shadows. The weather's other properties remain in effect. |
| `BYRO_FOG_HEIGHT_REFERENCE` | Pin the fog reference altitude to a finite value in world units for diagnostics; otherwise it follows the ground below the camera. `env.health` reports the live reference. |
| `BYRO_BENCH_HOLD_FREEZE_SIM` | Set to `1` to pause world systems after a finite benchmark while rendering and debug commands continue; fly movement is also frozen |
| `BYRO_INTERIOR_AMBIENT_SCALE` | Replace the `INTERIOR_AMBIENT_SCALE` constant, for ambient sweeps against a reference capture (finite, ≥ 0) |
| `BYRO_NO_CULL` | Skip the raster frustum test for static meshes (draw everything) |
| `BYRO_RT_FRUSTUM_ONLY` | Exclude every off-frustum ray candidate from the TLAS. Off-frustum geometry can legitimately cast shadows and appear in reflections, so this changes the image; it exists to measure what the exclusion would cost and save |
| `BYRO_DISABLE_OPAQUE_EARLY_TESTS` | Build the opaque pipeline without the early-test shader mode (read at pipeline creation); draw order and batching are unchanged |
| `BYRO_M42_DEBUG` | Per-frame `[m42-tick]` AI-package probe |
| `BYRO_PROFILE_FALLERS` | One-shot dump of awake falling bodies (see `BYRO_PROFILE` for the per-phase physics brackets) |
| `BYRO_COMBUSTION_PROBE` | Add the combustion probe to the `--cornell` scene |
| `BYROREDUX_FIXED_DT` | Fixed frame delta in seconds for non-benchmark tools; finite benches select a named mode instead |

### Fragment-shader bypass / viz bits — `BYROREDUX_RENDER_DEBUG`

Parsed once at engine boot by
[`parse_render_debug_flags_env()`](../../crates/renderer/src/vulkan/context/mod.rs)
and piped into the fragment shader via `GpuCamera.jitter[2]`. Each bit collapses
to a free no-op when the env var is unset (zero-overhead in release builds).
Accepts plain decimal (`8`) or hex (`0x8`). Constants are defined in
`crates/renderer/shaders/include/shader_constants.glsl` (and used in
`triangle.frag`).

| Bit    | Constant (in `shader_constants.glsl`) | Effect |
|--------|---------------------------------|--------|
| `0x1`  | `DBG_BYPASS_POM`                | Skip parallax-occlusion ray-march; `sampleUV = baseUV`. |
| `0x2`  | `DBG_BYPASS_DETAIL`             | Skip detail-map modulation. |
| `0x4`  | `DBG_VIZ_NORMALS`               | Output the post-perturb world-space normal as RGB and exit (also written to G-buffer). |
| `0x8`  | `DBG_VIZ_TANGENT`               | Color fragments by tangent presence: green = authored or synthesized tangent reaches `perturbNormal` Path 1, red = zero tangent → screen-space derivative Path 2 fallback. |
| `0x10` | `DBG_BYPASS_NORMAL_MAP`         | Skip `perturbNormal(...)` entirely; lighting uses the geometric vertex normal. Use to bisect whether an artifact comes from the TBN reconstruction or from downstream specular / ambient code. |
| `0x800000` | `DBG_VIZ_NONFINITE`         | Bisect which shading term first goes non-finite (NaN/Inf): magenta = `indirect` (raw GI bounce), yellow = `indirectLight` (+ambient/AO), red = `directLight` (direct + shadow + emissive), green = all checked terms finite. Added for #2218 (FO3 Megaton exterior geometry saturating to pure white regardless of exposure). |
| `0x8000000` | `DBG_DISABLE_DIRECT_SHADOWS` | Skip primary direct-light shadow queries while retaining unshadowed light accumulation. GI/reflection hit visibility remains active. |
| `0x10000000` | `DBG_DISABLE_GI_RAYS` | Skip bounded diffuse GI rays; retain authored ambient, direct lighting, reflections, and AO. |
| `0x20000000` | `DBG_DISABLE_REFLECTION_GLASS_RAYS` | Skip window portal, fire-refraction, glass IOR, and glossy/metal reflection queries; glass uses its Fresnel fallback. |
| `0x40000000` | `DBG_DISABLE_ALL_MAIN_RAYS` | Skip all `triangle.frag` ray queries. Other ray-query pipelines and TLAS construction remain active. |

(Bits `0x20`–`0x400000` also exist — see `crates/renderer/src/shader_constants_data.rs`'s
`DBG_BITS` catalog, the single source of truth, for the full up-to-date list; this table
covers the oldest bits plus ones with a written diagnostic recipe below.)

The four `DBG_DISABLE_*RAYS` entries are the runtime half of the GPU
decomposition ladder. They preserve the shipping shader's allocation shape and
measure avoided execution. `scripts/rt-decomposition-matrix.sh` pairs each one
with the equivalent `RT_COMPILE_ABLATION_MASK` build, which permits dead-code
and register-pressure reduction. Use the paired script for performance claims;
the runtime bits alone do not estimate specialization value.

Combine bits with bitwise-OR — e.g. `BYROREDUX_RENDER_DEBUG=0x14` runs the
normals visualization *with* the normal-map perturbation skipped, showing pure
geometric N. The startup log line confirms the parsed mask:

```
BYROREDUX_RENDER_DEBUG = 0x10 (POM bypass=false, detail bypass=false,
                               normals viz=false, tangent viz=false,
                               normal-map bypass=true)
```

#### Diagnostic recipe — "chrome posterized" / banded specular / noisy plaster

Standard order, in increasing cost:

1. **`tex.missing`** (via `byro-dbg`) — if the count is non-trivial (>5 unique
   paths or >20 entities), the artifact is almost certainly the magenta-checker
   placeholder × a (correctly loaded) bump map. Diagnose the asset path, not the
   lighting math. Closed the entire "chrome walls" arc in Session 27 (commit
   `b2354a4`); see [HISTORY.md](../../HISTORY.md) for the full path.
2. **`BYROREDUX_RENDER_DEBUG=0x10`** + relaunch. Same camera, same cell. If the
   bypass + baseline screenshots are pixel-identical, `perturbNormal` is
   innocent — investigate specular / ambient / fog.
3. **`BYROREDUX_RENDER_DEBUG=0x4`** — visualize the post-perturb N. Adjacent
   fragments rendering arbitrary directions (yellow next to cyan next to
   lavender) point at TBN discontinuity; smooth gradients point at
   correctly-perturbed normals.
4. **`BYROREDUX_RENDER_DEBUG=0x8`** — confirm tangent presence. Should be
   all-green on Bethesda content (authored `NiBinaryExtraData` blob on
   Skyrim+/FO4 + the `synthesize_tangents` fallback on FO3/FNV/Oblivion both
   feed `vertexTangent.xyz`). Red fragments mean the import path didn't produce
   a tangent for that mesh — investigate the NIF parser for that specific block.

#### Diagnostic recipe — geometry saturates to white regardless of exposure (#2218)

Symptom: crushing exposure by an order of magnitude or more scales sky/authored
content as expected but does not move the affected geometry by a single pixel.
`ACES(Inf) → 1.0` and any `NaN` propagates to white through tone mapping, so a
value immune to exposure is non-finite, not merely bright.

1. **`BYROREDUX_RENDER_DEBUG=0x800000`** (`DBG_VIZ_NONFINITE`) + relaunch on the
   affected cell/camera. Green everywhere means none of the checked terms
   (`indirect`, `indirectLight`, `directLight`) are non-finite at the visible
   fragments — the fault is upstream of these three sums (e.g. a NaN baked into
   an input texture/vertex attribute, or a divide-by-zero feeding one of them
   that this bit doesn't isolate further) or downstream in composite/tone
   mapping; widen the search there. Magenta/yellow/red pinpoints which of the
   three terms goes non-finite first (see the bit's table entry above).
2. Once a term is identified, RenderDoc-capture that specific pass (or add a
   narrower `isnan`/`isinf` check inside it) to find the exact non-finite
   input — a divide with a possibly-zero denominator, an unclamped `pow`/`log`
   on a negative or zero base, or a bad UBO/SSBO read are the usual suspects.
3. Do not patch exposure, ACES, or any downstream term from static reasoning
   alone — fix the actual non-finite producer once identified (see the
   project's standing rule against speculative Vulkan/shader fixes whose
   failure modes are invisible to `cargo test`).

### Headless `--cmd` (no TCP, no window)

```bash
cargo run -- --cmd help                     # execute one command, exit
cargo run -- --cmd stats                    # (fresh empty World — see limitation)
```

The `--cmd` path boots an empty `World`, registers the `CommandRegistry`, runs
one command, and exits without creating a window. Useful for `help` and other
world-agnostic commands. **Does NOT inspect a running engine** — every
world-dependent command (`tex.missing`, `mesh.cache`, `entities`, `mesh.info`)
reports zero because the World was never populated. For live-world inspection
use `byro-dbg` against a running engine instance.

The `--bench-hold` flag is the companion: a `--bench-frames N --bench-hold` run
executes the bench, prints the summary, and then **keeps the engine open** so
`byro-dbg` can attach (port 9876) and drive console commands against the loaded
scene. Without `--bench-hold` the bench exits immediately and the debug server
isn't reachable. A busy port is retried for up to 5 s (an engine that was just
told to exit can hold it while it tears down); if the debug server was asked for
and still cannot bind, a `--bench-hold` run prints `bench-hold-unavailable: …`
and exits with status 2 rather than holding open with nothing to attach to.

### Example session

```
$ cargo run -p byro-dbg
Connecting to ByroRedux at 127.0.0.1:9876...
Connected.

byro> stats
FPS:       60 (avg 60)
Frame:     16.61ms (min 15.90ms, max 19.20ms)
Entities:  1547
...

byro> find("TorchSconce01")
  Entity 142 "TorchSconce01"
(1 entities)

byro> 142.Transform
{
  "translation": [1024.0, 512.0, 128.0],
  "rotation": [0.0, 0.0, 0.0, 1.0],
  "scale": 1.0
}

byro> 142.Transform.translation.x
1024.0

byro> 142.LightSource
{
  "radius": 512.0,
  "color": [1.0, 0.8, 0.6],
  "flags": 0
}

byro> entities(LightSource)
  Entity 10 "CandleFlame"
  Entity 142 "TorchSconce01"
  Entity 305 "FlameBrazier"
(3 entities)

byro> count(Transform)
1547

byro> components
  AnimatedAlpha
  AnimatedAmbientColor
  AnimatedDiffuseColor
  AnimatedEmissiveColor
  AnimatedShaderColor
  AnimatedSpecularColor
  AnimatedVisibility
  AnimationPlayer
  AnimationStack
  BSBound
  BSXFlags
  Billboard
  Camera
  EquipmentSlots
  GlobalTransform
  Inventory
  LightSource
  LocalBound
  Material
  MeshHandle
  TextureHandle
  Transform
  WorldBound
(93 components)

byro> entities Inventory
  Entity 12 "saadia"
  Entity 19 "brenuin"
  Entity 23 "mikael"
(3 entities)

byro> prid 12
selected: entity 12 (saadia)

byro> cam.tp
Camera teleported to look at entity 12 ...

byro> inspect
Entity 12 "saadia":
  Transform:        { ... }
  GlobalTransform:  { ... }
  Inventory:        { "items": [...] }
  EquipmentSlots:   { "occupants": [...] }
(4 components)

byro> near 200
camera at (...) — N entities within 200.0 units (showing nearest 30):
   dist      id  name                          tex/mat path  position
   ...

byro> pick
... ray-cast hits, closest-first ...

byro> mesh.info 12
Entity 12 (saadia):
  Transform.local:   pos (...)
  ...
  pbr metal/rough/gloss: 0.00 / 0.80 / 30

byro> skin.coverage
Skinned BLAS coverage (last frame):
  ...
  coverage: full

byro> tex.missing
... unique missing textures ...

byro> mesh.cache
NIF import cache:
  ...

byro> systems
  [n] fly_camera_system
  ... (illustrative — the live list depends on which gameplay/scripting
       systems build_scheduler registered; debug_drain_system is last) ...

byro> screenshot debug_frame.png
Screenshot saved: screenshots/debug_frame.png

byro> quit
```

> The `systems` list above is illustrative. The engine registers a
> game-dependent set (camera/player controller, weather, animation, particles,
> footsteps, metrics sampling, transform/world-bound propagation, scripting
> dispatch systems, …) in `build_scheduler` (`byroredux/src/boot/schedule/`);
> the debug drain system, added after it by `debug_server::start`, is always the
> last (`Stage::Late` exclusive). Run `systems` against your live session for the
> authoritative order.

### Client-side commands (no network round-trip)

| Command | Action |
|---------|--------|
| `.help` | Print help text |
| `.quit` / `.exit` / `.q` | Exit the CLI |
| `quit` / `exit` / `q` | Exit the CLI (bare forms, post-#518) |

The REPL recognizes a few **shorthands** that map straight to protocol requests
(`tools/byro-dbg/src/main.rs::parse_shorthand`): `ping`, `stats`, `components`,
`systems`, `screenshot [path]`, `entities [Component]`, `skin <id>`
(→ `InspectSkinnedMesh`), and `inspect [<id>]`. Anything else is sent as an
`Eval` expression (which also reaches the dotted `CommandRegistry` commands).

## References

- [ECS](ecs.md) — World, Component, Query, Resource APIs
- [Vulkan Renderer](renderer.md) — draw_frame(), swapchain, composite pass
- [Papyrus Parser](papyrus-parser.md) — expression parser reused as query language
- [Scripting Architecture](scripting.md) — ECS-native scripting that the debugger complements
- [Material Abstraction](material-abstraction.md) — the canonical `translate_material` boundary `mesh.info`'s PBR line reads from
