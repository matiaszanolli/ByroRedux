# Game Loop

The game loop lives in the binary crate. `fn main()`
([`byroredux/src/main.rs`](../../byroredux/src/main.rs)) is a thin dispatcher:
it answers `--help` / `--version`, routes the `texture-upscale` subcommand, and
otherwise calls `boot::run()`
([`byroredux/src/boot/mod.rs`](../../byroredux/src/boot/mod.rs)), which reads the
command line, builds the winit `EventLoop` and the `App`, and runs the loop. The
`App` struct and `App::new` are in `main.rs`; its winit `ApplicationHandler` impl
is in [`byroredux/src/app_events.rs`](../../byroredux/src/app_events.rs). CLI
arguments choose between several scene-loading entry points; the default is the
spinning-cube demo. Once a scene is loaded, the per-frame tick runs the same ECS
schedule regardless of how the scene was created.

> **Currency note.** The CLI entry points, startup sequence, schedule stage
> placement and file locations were checked against the tree on 2026-12-14. The
> schedule table's system names are also held by the
> `every_registered_system_is_named_in_the_live_schedule_table` test. The
> per-frame step list and the `App` struct excerpt below are abridged.

## CLI entry points

`boot::run()` rewrites and reads the command line. The two expanders,
`expand_boot_request` (`--boot`) and `expand_game_profile_args` (`--game`), are
in [`byroredux/src/boot/cli.rs`](../../byroredux/src/boot/cli.rs); scene
selection happens in
[`byroredux/src/scene.rs`](../../byroredux/src/scene.rs)'s `setup_scene`. There
is no derive-macro `Args` type: readers scan the expanded argument list. The thin
parser helpers (`parse_string_arg`, `parse_vec3_arg`, `effective_args`,
`set_effective_args`) live in
[`byroredux/src/cli_args.rs`](../../byroredux/src/cli_args.rs).

| Args | Scene loaded |
|---|---|
| (none) | Spinning cube demo |
| `path/to/mesh.nif` | Loose NIF file |
| `path/to/mesh.nif --kf path/to/anim.kf` | NIF + KF animation playback |
| `--bsa path.bsa --mesh meshes\foo.nif` | Single NIF extracted from a BSA |
| `--bsa meshes.bsa --mesh meshes\foo.nif --textures-bsa textures.bsa` | + textures |
| `--bsa meshes.bsa --tree trees\joshua01.spt --textures-bsa textures.bsa` | SpeedTree `.spt` placeholder billboard |
| `--bsa meshes.bsa --tree trees\joshua01.spt --tree-icon JoshuaLeaf.dds --textures-bsa textures.bsa` | The same, grown into real geometry when `render.tree_geometry_preview` is on (settings.toml); the foliage sheet is named by `--tree-icon`, as a loose file has no TREE record |
| `--esm FalloutNV.esm --cell CellID --bsa "Fallout - Meshes.bsa" --textures-bsa "Fallout - Textures.bsa"` | Interior cell from an ESM (vanilla FNV archive names — `--bsa` opens the literal path, there is no bare `Meshes.bsa`; `Fallout - Textures2.bsa` auto-loads as a `<stem>N.bsa` sibling, no third `--textures-bsa` needed) |
| `--master Skyrim.esm --esm Dawnguard.esm --cell ... --bsa ...` | DLC interior (repeatable `--master`) |
| `--esm FalloutNV.esm --grid 0,0 --radius 3 --bsa ...` | Exterior grid (radius clamped 1..=12, default 12) |
| `--swf path/to/menu.swf` | Scaleform SWF menu overlay |
| `--game <key>` | Profile-driven archive/ESM expansion (Phase 20) — **recommended over hand-typing `--esm`/`--bsa`/`--textures-bsa`**: expands to absolute paths from `assets/debug_profiles.toml`, so it is CWD-independent and cannot mistype an archive name, e.g. `--game fnv --cell GSProspectorSaloonInterior` |

Selected modifier / diagnostic flags (all read from `effective_args()`):

| Flag | Effect |
|---|---|
| `--debug` | Force `RUST_LOG=debug` + per-frame stats in the window title |
| `--cmd "console command"` | Headless: build an empty `World`, run one console command, exit (rejects cell/asset flags — #637) |
| `--bench-frames N` | Run N frames, print one `bench:` summary line, exit |
| `--bench-mode MODE` | Complete clock/camera contract: `renderer-static`, `renderer-stepped`, or `system-live` |
| `--bench-camera PATH` | Non-static frame-indexed path required by `renderer-stepped` (`pan`, `orbit`, `dolly`, `grid-cross`, `cut`) |
| `--bench-hold` | Keep running after the bench summary so `byro-dbg` can attach |
| `--screenshot PATH` | Capture a PNG on the bench-exit frame. Requires `--bench-frames` (the engine refuses to start without it), and the engine exits with an error if the PNG is not written; under `--bench-hold` that status arrives when the held engine quits |
| `--linear-capture PATH` | Write the bench-exit frame's scene-linear EXR ([renderer evaluation](renderer-evaluation.md)). Same rules as `--screenshot`: requires `--bench-frames`, and the engine exits with an error unless every requested file is written |
| `--bench-capture-every N` / `--bench-capture-dir DIR` | Write `DIR/frame_NNNNN.png` for every Nth rendered frame (N ≥ 3; needs `--bench-frames`; the last 3 frames are left to `--screenshot`). Byte-identical across runs under `renderer-stepped`. A capture mode: screenshots stall their frame, so take `bench:` timings from a separate run |
| `--render-debug-mode MODE` | Seed a named renderer correctness view before the first frame |
| `--camera-pos x,y,z` / `--camera-forward x,y,z` | Override the auto-framed initial camera pose |
| `--fly` / `--player` | Start in fly-camera vs kinematic-character mode (M28.5) |
| `--sounds-bsa PATH` | Sound archive for footstep/splash defaults + REGN ambient dispatch (M44). Repeatable — later archives override earlier ones: last-listed wins, so list overrides AFTER the vanilla one (#3776 wording; #3917 flipped the lookup; `--scripts-bsa` is the first-wins exception) |
| `--materials-ba2 PATH` | BGSM/BGEM material archive (FO4+; usually synthesized by `--game`) |
| `--sf-smoke <CELL_EDID>` | Headless Starfield ESM resolve-rate smoke test (requires `--esm`) |
| `--rotation-mode 0..=3` | Diagnostic switch for the REFR Euler→Y-up conversion |
| `--games-root PATH` | Base directory for `--game` profile expansion |

The command line is rewritten **before** any scene or diagnostic flag is read
(only the logger install, which looks for `--debug`, comes first):
`expand_boot_request` turns `--boot <path>` into the equivalent flags,
`expand_game_profile_args` turns `--game <key>` into the underlying
`--esm` / `--bsa` / `--textures-bsa` / `--materials-ba2` set, and
`plugin_activation::activate_plugin_args` puts the `--master` list into load
order. The result is then frozen into a process-wide
`effective_args()` singleton (`cli_args::set_effective_args`) so every
downstream reader (scene setup, the NIF loader, debug-server loads,
cell-transition rebuilds) sees the rewritten flags instead of
re-reading raw `std::env::args()`.

Each entry point lives in a small module
([`scene.rs`](../../byroredux/src/scene.rs) / its
[`scene/`](../../byroredux/src/scene) submodules,
[`cell_loader.rs`](../../byroredux/src/cell_loader.rs) / its
[`cell_loader/`](../../byroredux/src/cell_loader) submodules) that builds
the ECS world. Note that GPU-touching scene setup (`setup_scene`) needs the
renderer, so it runs in `resumed` — not at startup — once `VulkanContext`
exists.

## Startup Sequence

This is `boot::run()` in
[`byroredux/src/boot/mod.rs`](../../byroredux/src/boot/mod.rs):

```
1. init_logging: env_logger from RUST_LOG (--debug forces "debug"), then init_tracing()
2. expand_boot_request → expand_game_profile_args   (boot/cli.rs)
     → activate_plugin_args → set_effective_args    (effective_args() singleton seeded)
3. Parse the bench / capture / camera flags and the renderer config
4. Verify the C++ bridge (byroredux_cxx_bridge::ffi::native_hello())
5. Headless early exits: --sf-smoke, --list-cells, --import-load-order, --preflight,
     --plugin-report, --cmd (rejects cell/asset flags)
6. EventLoop::new()
7. App::new(debug_mode, &args, renderer_config)      (main.rs):
     - boot::build_world      (boot/world.rs): World, built-in resources,
       component storages, an empty ScriptRegistry
     - install the settings registry, load requested extensions
     - boot::build_scheduler  (boot/schedule/mod.rs): the M27 declared-access
       schedule, see below
     - start the debug server (feature "debug-server"; debug builds or
       BYRO_DEBUG_SERVER=1; port 9876 / BYRO_DEBUG_PORT)
     - boot::install_runtime_registries (boot/registries.rs): access-report
       assertions, SystemList, SchedulerAccessReport, console CommandRegistry,
       save registry
8. Stash the bench / capture / camera options onto the App
9. event_loop.run_app(&mut app)  → winit's ApplicationHandler (app_events.rs)
```

`boot::build_world`
([`byroredux/src/boot/world.rs`](../../byroredux/src/boot/world.rs)) inserts a
large built-in resource set into the `World`,
including (non-exhaustive): `DeltaTime(0.0)`, `TotalTime(0.0)`,
`EngineConfig`, `DebugStats`, `ScratchTelemetry`, `SkinCoverageStats`,
`CpuFrameTimings`, `SchedulerSystemTimings`, `MetricsState` +
`MetricsSnapshot` (debug-UI sampling), `PendingDebugLoadSlot`,
`SelectedRef`, `InputState`, `StringPool`, `FormIdPool`,
`AnimationClipRegistry`, `NameIndex`, `SubtreeCache`, `CellRootIndex`,
`PhysicsWorld`, `ContactConfig`, `AudioWorld`, `FootstepConfig` +
`FootstepScratch`, the parsed-NIF / scene-import caches, the
`game_profiles` registry, and the `ScriptRegistry`. The `World`, the
`Scheduler` and the console `CommandRegistry` are all constructed inside
`App::new`, before the event loop runs and before the renderer exists.

## The system schedule (M27 declared-access)

Systems are grouped into **stages** that run sequentially in a fixed
order, defined by the `Stage` enum in
[`crates/core/src/ecs/scheduler.rs`](../../crates/core/src/ecs/scheduler.rs):

```
Early = 0  →  Update = 1  →  PostUpdate = 2  →  PrePhysics = 3  →  Physics = 4  →  Late = 5
```

Within a stage, non-exclusive systems run in **parallel** (rayon), and
**exclusive** systems (`add_exclusive`) run alone *after* the stage's
parallel batch. Parallel systems can declare their data access via
`add_to_with_access(stage, system, Access::new()...)`; the scheduler's
analyzer pairs declared systems and reports any read/write or write/write
conflicts (surfaced to the operator via the `sys.accesses` console
command, snapshotted into the `SchedulerAccessReport` resource at build
time). M27 Phase 3 reached **0 unknown / 0 conflicts** by either
declaring access on parallel systems or demoting genuinely
serial-but-disjoint systems (e.g. `spin_system`, `animate_lights_system`,
`audio_system`) to exclusive.

The live schedule is built by `boot::build_scheduler`
([`byroredux/src/boot/schedule/mod.rs`](../../byroredux/src/boot/schedule/mod.rs)),
with registrations split by stage into `early.rs`, `update/`, `post_update.rs`,
`pre_physics.rs`, `physics.rs` and `late.rs` beside it:

| Stage | System | Mode | Notes |
|---|---|---|---|
| `Early` | `weather_system` | exclusive + declared | Weather/TOD/sky/cloud sim; exclusive so `WindField` has one stable writer/reader order |
| `Early` | `timer_tick_system` | declared | Advances `ScriptTimer`, fires `TimerExpired` — dormant: no producer starts a timer today (#5608); the M47.2 update registrations tick in `script_update_system` |
| `Early` | `refresh_action_state_system` | exclusive + declared | #8041: publishes the physical-input → gameplay-action snapshot (`ActionState`, draining the injected-key pulse/hold) once per update, as the first Early exclusive, so every consumer — VATS and sneak below, the Update gameplay systems, and `player_controller_system` in PrePhysics — sees this frame's edges. It used to run inside `player_controller_system`, which ran after all of them (a frame of added latency) |
| `Early` | `vats_mode_system` | exclusive + declared | VATS enter/exit on the `V` key edge (#6350); exclusive because the `VatsState` mode is the freeze switch the whole frame reads and `player_controller_system`'s VATS suppression gates read it too. Runs after `refresh_action_state_system` so this frame's `ActionState` edges exist |
| `Early` | `vats_playback_system` | exclusive + declared | VATS playback (#6647): lands a confirmed queue one attack at a time on `VatsClock` (the un-scaled frame time), raising each landing's `HitEvent` for this frame's damage funnel and holding each attack for its animation, then returns the mode to `None`. After `vats_mode_system`, the other `VatsState` writer |
| `Early` | `vats_attack_anim_system` | exclusive + declared | VATS-PLAY-010: gives the player's body to the landed attack's clip and back when playback ends, and writes `ActorTimeOverrides`: the player animates while the world is slowed or stopped, and the player and target run at the shot's own rates (animation, movers, attack cooldown). After `vats_playback_system` |
| `Early` | `sneak_stance_system` | exclusive + declared | M65 (SNK-STN-001): the sneak stance toggles on the Sneak key's press edge (Left Ctrl) through `set_player_sneaking`. After `refresh_action_state_system`, beside VATS, so this frame's `ActionState` edges exist; the controller (PrePhysics) reads the stance on the same frame |
| `Update` | `detection_tick_system` | exclusive + declared | M65 (SNK-DET-001): the first Update exclusive (`byroredux/src/boot/schedule/update/interaction_and_crime/detection.rs`). Each detector in range of the player is re-evaluated on its own timer (`fDetectionTimerSetting`): the value by the load order's formula row, the level toward the player, the alert state, and `PlayerDetection`. Every later consumer (witnesses, the strike's sneak flag, hostility, guard rush, dead-body discovery, flee) reads this frame's levels |
| `Update` | vitals upkeep (`restoration_system`, `bleedout_system`, `encumbrance_system`) | exclusive + declared | First Update exclusives (`update/interaction_and_crime.rs`): `TimedRestorations` onto `ActorValues`, essential actors back up when their bleedout runs out (M47.2), the player's carried weight against Carry Weight (the movement effect reads it next frame) |
| `Update` | activation producers (`interaction_system`, `fragment_activation_flush_system`, `door_activation_system`, `container_loot_system`) | exclusive | Emits canonical activation/loot state before scripting consumers; the flush delivers fragment-queued `Activate` targets the following frame (#2654), ahead of the loot consumer (#4712); a scripted or relayed activation of a load door opens it (#5868) |
| `Update` | beds, jail and seats (`bed_use_system`, `jail_bed_system`, `player_seat_system`) | exclusive, jail/seats declared | After the activation flush, an ordinary usable Oblivion bed opens the rest picker. A jail bed ends the sentence. An activated seat seats the player (`Seated`, read by `IsCurrentFurnitureRef`) until they move |
| `Update` | combat chain (`combat_input_system` → `player_cast_system` → `player_bow_system` → `make_faction_hostility_system` → `make_guard_rush_system` → `make_npc_combat_ai_system`) | exclusive + declared | `update/combat.rs`: player attack input, the player's cast action (`player_cast_system`, the one system that owns the Magicka and Fatigue spend; PSC-CST-009), the player's bow (`player_bow_system`, the one owner of the draw, the release and the arrow's spend; BOW-DRW-005; a wielded bow never swings), ambient faction hostility (#4414), guards who see a wanted player stamp the force-greet directive (before the force-greet system), then NPC combat-AI chase/strike. These are `HitEvent` producers; `combat_damage_system` resolves them at the head of the player/animation segment below |
| `Update` | Papyrus-demo and trigger dispatchers (`rumble_on_activate_dispatch`, `rumble_tick_system`, `trigger_detection_dispatch`, `make_scene_trigger_actor_approach_system`, `quest_advance_dispatch`) | exclusive | `update/quest_scene.rs`: the M47.0 R5 demo dispatchers (event-driven, idle without scripted activity) and trigger detection, ahead of `quest_advance_dispatch` so an `OnTriggerEnter` raised this frame (offscreen scene actors included) is consumed this frame |
| `Update` | quest start and the Story Manager (`quest_startup_system`, `story_change_location_dispatch`, the story producers below, `story_manager_dispatch`) | exclusive | Start Game Enabled quests bootstrap, `CLOC` is raised on a location change, and the dispatch walks every raised event the same frame, before the alias refresh, so an SM-started quest looks like a Start Game Enabled one downstream (#5366) |
| `Update` | M43 story producers (`dropped_item_story_event_system`, `dead_body_discovery_system`, `iron_sights_system`, `mine_system`, `attraction_system`, `random_conversation_system`, `make_conversation_hold_system`) | exclusive | Raise `REMP`, `DEAD`, `IRON`, `TMEE`, `AOBJ` and `ADIA` between the `CLOC` producer and `story_manager_dispatch`, so each is walked the frame it is raised; each idles without its SM root. `BYRO_NO_RANDOM_CONVERSATIONS=1` leaves the two conversation systems out, and the hold honours `BYRO_NO_AI_LOCOMOTION`. `mine_system` is also a `HitEvent` producer |
| `Update` | aliases and scenes (`quest_alias_refresh_system`, `quest_alias_readiness_stage_system`, `scene_playback_system`, `scene_fragment_dispatch_system`) | exclusive | Alias refresh after startup and cell-candidate changes; SCEN playback observes the quest-start batch before its begin/end/phase fragments run |
| `Update` | packages and their fragments (`ambient_ai_package_system`, `package_fragment_system`, `perk_body_system`, `perk_fragment_system`, `terminal_fragment_system`) | exclusive | M42 ambient package evaluation (time checks bounded to one pass per in-game minute), then the `PF_` / `PRKF_` / `TERM_` fragments of the transitions the host reported (M47.2); `perk_body_system` keeps each perk holder's Ability spells and the player's Quest entries in line with its `Perks` (PERK-BODY) |
| `Update` | force-greet (`scripted_conversation_system`, `make_forcegreet_system`) | exclusive | `StartConversation` requests become directives; Dialogue-procedure packages walk their NPCs to the player and open the conversation (#5367; the approach honours `BYRO_NO_AI_LOCOMOTION`) |
| `Update` | ObScript quests (`obscript_stage_results_before_quest_ticks`, `obscript_quest_tick_system`, `obscript_quest_menu_mode_system`, `obscript_stage_result_system`) | exclusive | M47.3: first the result scripts of stages set after last frame's pass (the same stage-result system as the last one here, under its own name, #7558); running legacy quest scripts' `GameMode` blocks on the vanilla 5 s cadence, their `Begin MenuMode [code]` blocks on the frames a matching menu is open (GUI-EVT-006; the paused frames of a native page run this one and the stage results by hand), then the result scripts of the stages set since the last run |
| `Update` | scene packages, doors and dialogue (`scene_package_system`, `door_motion_system`, `two_state_activator_system`, `scene_dialogue_system`) | exclusive | PACK actions resolve and move actors and queue Done completions; the two-state activator consumes the flushed `OnActivate` (#3936); dialogue consumes the ActionStarted batch and exposes INFO subtitle state for the rest of the frame |
| `Update` | ObScript objects and speech (`mark_cell_reset`, `obscript_object_system`, `obscript_object_menu_mode_system`, `scripted_line_voice_system`, `obscript_speech_system`) | exclusive | M47.3: `OnReset` for a cell that reset on entry, the placed references' `SCRI` `GameMode` / `OnLoad` / `OnDeath` blocks (before `reference_script_event_system` drains `OnDeathEvent`), then `Say` / `SayTo` voice and their `SayToDone` blocks |
| `Update` | reference and alias scripts (`check_quest_scripts_dispatch`, `quest_script_init_system`, `mcm_registration_system`, `mcm_hotkey_system`, `extender_input_system`, `vm_mod_event_system`, `check_alias_scripts_dispatch`, `alias_script_event_system`, `reference_script_event_system`, `activate_parent_relay_system`, `animation_event_system`, `menu_open_close_event_system`, `scripted_sound_system`) | exclusive | `update/script_runtime.rs`, M47.2: a quest's own scripts receive `OnInit` once per save (CK *OnInit*: "on game startup"), checked a few per frame, and a Mod Configuration Menu script whose `OnInit` ran in an earlier session registers again (`OnGameReload`, LMC-UI-002); alias scripts start once their aliases fill and stop with their quest; reference and alias scripts receive this frame's events; activate parents relay to their children; object-graph events reach `OnAnimationEvent`; the menu registry's openings and closings reach `OnMenuOpenCloseEvent` (M48 GUI-EVT-001) and SKSE's `OnMenuOpen` / `OnMenuClose`; the held keys reach the script extenders' `OnKeyDown` / `OnKeyUp` / `OnControlDown` / `OnControlUp` and `Input` reads, and the bus's SKSE mod events reach `RegisterForModEvent` callbacks (LMC-SCR-004); `Sound.Play` requests play |
| `Update` | quest fragments and latent clocks (`quest_fragment_dispatch`, `quest_terminal_stage_system`, `fragment_continuation_system`, `script_update_dispatch`, `distance_event_system`) | exclusive | Quest fragments right after the advance that emits `QuestStageAdvanced` (before cleanup drains it), then QSDT complete/fail flags and successor quests; `Utility.Wait` tails resume; `OnUpdate` / `OnUpdateGameTime`; distance events |
| `Update` | idles and scripted motion (`idle_clip_playback_system`, `idle_resume_system`, `pick_idle_system`, `scripted_motion_type_system`, `scripted_havok_impulse_system`, `archetype_idle_system`) | exclusive | `PlayIdle` requests become decoded HKX players (the animation batch sees them no later than next frame), a finished one-shot idle hands back the earlier animation, `PickIdle`; `SetMotionType` then `ApplyHavokImpulse` before Physics; Fallout 4 archetype idles |
| `Update` | the last hit producers, then the script hit consumers (`trap_contact_system`, `projectile_launch_system`, `projectile_flight_system`, `pending_trap_hit_flush_system`, `reference_script_hit_system`, `hit_event_system`, `obscript_hit_system`, `obscript_combat_system`) | exclusive | Trap contact, `Weapon.Fire` projectiles and the `ProcessTrapHit` flush (#5872) land their `HitEvent`s, then reference/alias `OnHit` (#5991), `RegisterForHitEvent`, and the ObScript `OnHit` / `OnHitWith` blocks and combat transitions read them. Pinned by `hit_event_consumers_run_after_every_producer` |
| `Update` | magic, destruction and revival (`magic_effect_system`, `magic_hit_system`, `magic_shader_clock_system`, `magic_shader_tint_system`, `self_damage_system`, `obscript_destruction_system`, `revive_system`) | exclusive | M47.3: magic effects (`ScriptEffectStart` / `Update` / `Finish`, `OnMagicEffectHit`) after the ObScript `Cast` that starts them. Shader clocks feed surface tint. Authored self-damage advances before `OnDestructionStageChange` and `Resurrect`. |
| `Update` | script requests (`push_actor_system`, `get_up_system`, `flee_system`, `use_weapon_package_system` → `use_weapon_system`, `reset_inventory_system`, `sleep_system`, `music_system`, `reload_system`, `chargen_catch_up_system`, `script_ui_request_system`, `actor_alpha_system`, `door_fade_system`, `challenge_system`) | exclusive | The app's half of the commands that raise a request: `PushActorAway` knockdown and get-up, `ForceFlee` (bare: runs from a threat; `<cell>, <marker>`: walks to the resident marker, and declines when none is loaded, #7704), `UseWeapon` (the M42 UseWeapon PACK procedure raises its request first, so the volley starts the same frame), `ResetInventory`, `SetPCSleepHours`, `PlayMusic`, `EssentialDeathReload`, chargen catch-up, script UI requests and actor alpha, and the load-door fade of a traveling actor (XCT-ROUTE-008); then New Vegas challenges complete |
| `Update` | `combat_damage_system`, `vats_camera_select_system`, `vats_sequence_end_system`, `provocation_system` | exclusive + declared / exclusive / exclusive / exclusive | `update/player_animation.rs`: resolves every `HitEvent` into health and death, after every producer above (the consumer end of the hit contract); then the VATS attack that landed this frame gets its camera path, whose *Is Fatal* condition reads the outcome (VATS-PERK-002); then a confirmed VATS sequence is settled — a kill restores the Player Kill AP Reward (PERK-HOOK-004); then the struck actors answer the hits (#7678): a victim that can fight turns on its attacker as an ambient engagement, a Cowardly one runs. After the damage pass on purpose: it judges a strike's crime before the victim is fighting back |
| `Update` | graphs, vehicles and the recurring tick (`object_graph_step_system`, `cinematic_horse_route_system`, `vehicle_attachment_system`, `dlc2_ttr4a_on_init_dispatch`, `recurring_update_tick_system`) | exclusive | Animated props' behavior graphs step; cart tethers follow the horse's `XLKR` chain, then horse → cart → rider poses resolve before PostUpdate propagation. The demo dispatchers and the `RecurringUpdate` tick do nothing in production; they stay wired so the demos' fixture tests drive the real schedule (#5842) |
| `Update` | `player_identity_sync_system` + `player_derived_stats_system` + `pool_regen_tick_system` | exclusive + declared | Puts the race chosen in character creation (`CharacterIdentity`) back on the player's `Background`, refreshes the player's stamped PlayerOnly pools (#5039), then fixed-step character-pool regeneration when the per-game ruleset enables it |
| `Update` | demo dispatchers (`dlc2_ttr4a_on_update_dispatch`, `mg07_on_load_dispatch`, `mg07_on_activate_dispatch`, `mg07_tick_system`) | exclusive | R5 demo surface, idle in production (#5842) |
| `Update` | `make_animation_system` | declared | Advances `AnimationPlayer`/`AnimationStack`, writes `Transform` + all animated-channel storages |
| `Update` | cinematics (`cinematic_root_motion_system`, `graph_root_motion_system`, `cinematic_animation_event_system`, `image_space_modifier_system`) | exclusive (+ declared) | Clip text keys become behavior/Papyrus completion notifications before Late drains them; a graph-driven actor is carried by its clips' root motion; the player's cinematic animation events; freshly delivered `ImageSpaceModifier.Apply` callbacks sample in this rendered frame |
| `Update` | `spin_system` + `animate_lights_system` | exclusive | Demo cube spin; procedural candle/chandelier flicker (Phase 17) |
| `Update` | `loading_model_turntable_system` | exclusive | Creation-era loading-screen turntable: spins the `LoadingModelStage` entity at `LOADING_TURNTABLE_RAD_PER_S` unless it opts out via `no_rotation` (e60911864); reads the `LoadingCoverClock` resource, not scheduler `dt` — the cover pins `dt` to 0.0 for exactly the frames the stage exists (#5306); same marker-gated single-entity shape as `spin_system`, sequenced after the Update batch |
| `Update` | `head_look_system` + `pending_group_swap_dispatch` | exclusive | M47.3 ObScript `Look` turns head bones on top of the animated pose; `PlayGroup <group> 0` starts the held sequence at the cycle boundary the animation batch just crossed (#4128) |
| `Update` | `player_body_facing_system` | exclusive + declared | Third-person body facing from the shared yaw accumulator (#4995); Update placement so PostUpdate propagation resolves it same-frame |
| `PostUpdate` | `make_transform_propagation_system()` | declared | Parent→child `GlobalTransform` (BFS) |
| `PostUpdate` | `particle_system` | exclusive + declared | Needs final emitter world origin (#401); consumes `ParticleEmitter::rate` one frame after Late's submersion write (#3653) |
| `PostUpdate` | `make_sandbox_seat_system()` | exclusive | Seat placement and sit clip for Sandbox actors, after transform propagation. Behind the `BYRO_NO_AI_LOCOMOTION=1` kill-switch like the `PrePhysics` movers |
| `PostUpdate` | `make_world_bound_propagation_system()` | exclusive + declared | Runs last so it sees final PostUpdate world transforms (#217); billboard rotations moved to Late (#3652) |
| `PrePhysics` | `push_kinematic_blocking` | declared | MOT-SIM-007: pushes kinematic bone colliders to the layer-2 animation pose before character controllers and NPC movers run, so blocking colliders are at the sampled pose |
| `PrePhysics` | `player_controller_system` | declared | Dispatches to `fly_camera_system` **or** `character_controller_system` by `PlayerMode`; moved from Early to run after animation sampling so it sees the layer-2 pose; access is the union of both inner systems (M28.5 + M27 Phase 3). Only reads `ActionState`: the refresh is `refresh_action_state_system`'s (#8041) |
| `PrePhysics` | AI procedures (`make_wander_system()`, `make_travel_system()`, `make_follow_system()`, `make_escort_system()`, `make_guard_system()`, `make_patrol_system()`, `make_flee_package_system()`, `make_find_package_system()`), then `make_eat_sleep_system()` | exclusive | **Default-on since M42.10** — `BYRO_NO_AI_LOCOMOTION=1` is the single kill-switch. Moved from PostUpdate to run before walk animation so gait selection sees post-movement speed |
| `PrePhysics` | `gait_selection_system` | exclusive | MOT-GAIT-001/002: selects gait clip (Walk/Run/Sprint/Sneak) by speed with 15% hysteresis; runs after NPC locomotion, before walk animation |
| `PrePhysics` | `make_npc_walk_animation_system()` | exclusive | Walk playback registers after AI procedures; classifies motion from this frame's final position |
| `PrePhysics` | `transition_system` | exclusive | MOT-TRN-001..005: handles clip switches with phase matching, velocity carryover, authored durations, "no blend" pairs |
| `PrePhysics` | `console_walk_system`, `graph_locomotion_system` | exclusive | Fallout 4 behavior-graph locomotion follows walk animation for actors it does not drive |
| `PrePhysics` | `make_combat_feedback_system()` | exclusive | Attack/hit/death clip takes + combat sounds; deliberately outside the kill-switch (#4709). After walk playback, whose take and release-restore would otherwise overwrite a same-frame stagger (#8043). Pinned by `combat_feedback_registers_after_walk_animation` |
| `PrePhysics` | `pre_physics_transform_propagation_system` | exclusive + declared | #8042: a second instance of `make_transform_propagation_system()`, registered last so it follows every mover. `PostUpdate`'s pass runs before this stage (the blocking colliders need the animation pose propagated first), so the controller's and the NPC movers' `Transform` writes had no pass left: `camera_follow_system`, the audio listener, the body mesh, the hit colliders and the renderer read them a frame late. It walks only what was written since the first pass drained the dirty set. `WorldBound`s still fold in `PostUpdate` and trail the moved bodies by a frame |
| `Physics` | `physics_sync_system` | declared | Rapier step → `Transform` writeback |
| `Late` | `camera_follow_system` | declared | M28.5 — runs after physics settle |
| `Late` | `make_billboard_system()` | exclusive + declared | Overwrites computed world rotation (#225); moved from PostUpdate (#3652) to read this frame's camera pose |
| `Late` | `footstep_system` + `impact_audio_system` | exclusive + declared | Fires stride-crossing footsteps from each emitter's propagated `GlobalTransform` (#848); since #5146 the character-mode emitter rides the player body, while the FlyCam camera emitter keeps the original mover role; moved from PostUpdate (#3652) for the same pose-staleness reason. Clutter impact sounds from the contact-force crossings Physics collected run right after, so the two audio consumers never interleave |
| `Late` | ragdoll, submersion, water and the death reconciler (`ragdoll_writeback_system`, `submersion_system`, `water_damage_system`, `scripted_experience_system`, `scripted_skill_system`, `stance_use_system`, `skill_use_system`, `oblivion_level_system`, `scripted_kill_system`, `reconcile_pending_dead_actors_system`, `make_water_interaction_system()`, `water_audio_system`) | exclusive (+ declared) | Applies the final physics pose and bridges water contacts into gameplay/presentation events; script XP grants, `AdvanceSkill` and `Kill` requests (M47.2) and Oblivion's queued skill uses (`skill_use_system`, #7050) land before the shared dead-actor reconciler that combat and save-load also use (#3119) |
| `Late` | `reverb_zone_system` | declared | Cell-acoustics → audio reverb send (M44 Phase 6) |
| `Late` | `audio_system` → `dialogue_face_system` | exclusive | Update the listener and emitters, then sample the speaker's lip curves at the audio playhead for the next skinned draw |
| `Late` | `log_stats_system` + `metrics_sample_system` | declared | Periodic stats log; ~2 Hz CPU/RAM/VRAM/GPU snapshot for the debug UI |
| `Late` | extension sync and load-order handlers (`extension_engine_settings_sync_system`, `extension_content_catalog_sync_system`, `extension_input_bindings_sync_system`, `extension_player_entity_sync_system`, `legacy_obscript_load_order_system`) | exclusive + declared | Settings/catalog/input/player-entity sync, translated load-order ObScript |
| `Late` | `make_npc_dialogue_selection_system()` | exclusive | P4 NPC activation → topic selection + INFO-fragment dispatch (#5152); its fragments can equip, so it runs ahead of every reader of the equipment batch (#7481) |
| `Late` | `obscript_item_system` | exclusive | M47.3: the scripts of inventory items hear this frame's item and equipment batches (`OnAdd` / `OnDrop` / `OnEquip` / `OnUnequip`), including what their own blocks raise (up to four rounds), ahead of the other readers of those batches (#7732) |
| `Late` | script provider, first dispatchers (`papyrus_provider_system`, `extension_custom_event_dispatch_system`, `extension_activation_dispatch_system`, `extension_cell_load_dispatch_system`) | exclusive + declared | Manifest Papyrus provider, custom-event/activation/cell-load delivery |
| `Late` | `equipment_appearance_system` | exclusive | P3 re-equip reconcile |
| `Late` | remaining extension dispatchers (`extension_equipment_dispatch_system`, `extension_input_dispatch_system`, `extension_session_dispatch_system`, `extension_hit_dispatch_system`, `extension_update_dispatch_system`, `extension_setting_write_apply_system`) | exclusive | The rest of the `ExtensionHostSlot` dispatch family |
| `Late` | `event_cleanup_system` | exclusive | Drops transient marker components |

The debug server (feature-gated) may register additional systems via
`byroredux_debug_server::start(&mut scheduler, port)`.

The schedule is identical whether the scene is a single sweetroll or a
full FNV interior — it isn't customised per entry point. Systems whose
work is scene-dependent (animation with no clips, streaming, footsteps
with no emitters) early-return cheaply.

There is **no standalone *input_system***: raw input is captured directly
in `window_event` / `device_event` into the `InputState` resource, which
`fly_camera_system` (inside `player_controller_system`) consumes the next
frame.

## The projectile path (the gun, a script and the player's bow)

One flight and one damage path serve every projectile (BOW-G-004, BOW-FLT-005). `Projectile` and
`ActiveProjectiles` (`byroredux/src/systems/projectiles.rs`) are plain data in a resource, never entities
and never saved; `projectile_launch_system` turns a script's `Weapon.Fire` request into one and
`projectile_flight_system` advances every one in the `Update` hit-producer row above. A projectile ends on
the first solid or actor, at its range or at its lifetime. A hit on a living actor queues a `HitEvent`, and
`combat_damage_system` resolves it into health and death, so armor, Damage Threshold, ghosts, `OnHit` and
the story events all follow. The damage is fixed at launch (`Projectile::damage`), so a launcher computes
its damage terms before it builds the projectile.

Three launchers build a `Projectile` today:

| Launcher | Shooter | Speed, range and damage come from | Gates, spends and feeds |
|---|---|---|---|
| `Weapon.Fire` (`projectile_launch_system`) | any reference | the ammunition's `PROJ`; the weapon's damage plus the ammunition's | nothing |
| `player_shot` (the gun, `fire_player_gun`) | the player | the same `PROJ`, from the camera's aim | spends a round of the first accepted ammunition the player carries (`player_ammo_for`) |
| `spell_shot` (the player's Target spell) | the player | the `MGEF` speed and `fMagicProjectileMaxDistance`, no `PROJ` | the cast gate and cost of `player_cast_system` |

The player's bow is a fourth launcher on this table, not a fourth flight (Player archery PRD). It gates
(a readied bow, an equipped arrow, the interval), spends one arrow of the equipped type at the release
(BOW-AMM-003) and builds its `Projectile` from the per-game `BowModel` row; Oblivion has no `PROJ`, so like
`spell_shot` it gives its own speed and range. The skill feed is not in the flight either: `on_landed_hit` runs from `combat_damage_system`. A projectile carries
its provenance (`Projectile::arrow`, set only by `arrow_shot`) onto the `TrapHit` and the landed `HitEvent::arrow`,
and the emitter feeds the bow's skill from that flag (BOW-USE-005), not from the weapon the player wields: a script's
projectile, the gun's shot and a spell feed nothing even with a bow in hand, and an arrow that dealt nothing is no hit.

Gravity: the flight refuses a non-hitscan projectile whose `PROJ` gravity is non-zero ("the gravity unit is
unspecified", `projectile_flight`'s launch check). A straight arrow therefore builds its `Projectile` without
reading the `PROJ` gravity field (BOW-FLT-004). The ballistic branch is added to this one flight when a
documented gravity rule exists, so every launcher gains it at once.

## Event Flow

The `App` struct implements `winit::application::ApplicationHandler`
([`app_events.rs`](../../byroredux/src/app_events.rs)), so each event lands on a
method. `render_one_frame` is in
[`app_frame.rs`](../../byroredux/src/app_frame.rs) and the `step_*` methods are
in [`app_step.rs`](../../byroredux/src/app_step.rs).

### `resumed` (once, on first window creation)

```
1. Create the winit Window (via byroredux_platform::window::create_window)
2. Get raw display + window handles
3. VulkanContext::new(display, window_handle, [w, h])  (full init chain — see renderer.md)
4. Insert renderer-derived resources: ScreenshotBridge, AllocatorResource,
   GpuMemoryBudget
5. ctx.init_egui(...) + DebugUiState::new(...)  (debug-UI overlay)
6. setup_scene()  ← cell loader / NIF demo / SWF menu hook in here
7. scheduler.run(&world, 0.0)  ← prime transform/bound state before frame 0
8. last_frame = Instant::now()
```

Vulkan needs the window handles, so context creation has to wait until
`resumed`. Mesh and texture uploads also need the device, so any "load
this NIF and upload it to the GPU" work runs through `setup_scene` here,
not at startup. The ECS world itself is built in `App::new` before the
renderer exists, so non-GPU state is ready immediately. A single
`scheduler.run(&world, 0.0)` is fired at the end of `resumed` to prime
transform/bound propagation before the first rendered frame
(M41.0 Phase 1b.x).

### `about_to_wait` (every frame — the per-frame tick)

This is the heart of the game loop. Since Phase 14, **rendering is driven
from here**, not from `RedrawRequested` (on Wayland + winit 0.30 the
`request_redraw()` → compositor frame-callback → `RedrawRequested`
round-trip gated the loop at the compositor's pace; driving the draw from
`about_to_wait` uncaps it while MAILBOX present mode still vsyncs the
actual presentation).

```
1. now = Instant::now(); dt = selected bench mode (or wall-clock outside a bench)
     renderer-static=0; renderer-stepped=1/60; system-live=now-last_frame
2. world_resource_set::<DeltaTime>  / ::<TotalTime>   (interior mutability)
3. Refresh DebugStats (frame time, entity count, meshes/textures in use,
     registry counts, SkinSlotPool telemetry), ScratchTelemetry,
     SkinCoverageStats
4. step_bench_camera()              ← select the deterministic pose before systems
5. scheduler.run(&world, dt)        ← all ECS systems execute here unless simulation is paused
6. restore_bench_camera_pose()      ← undo character-camera replacement for deterministic benches
7. step_streaming()                 ← M40 exterior cell stream (no-op otherwise)
8. step_debug_loads()               ← drain debug-UI / debug-server load queue
9. step_upscaler_switch()           ← apply a queued TAA/FSR change at the frame boundary
10. capture_player_pose(); step_save_loads()
                                    ← snapshot current pose, then drain one queued live save/load
11. step_cell_transition()          ← drain door.teleport interior↔exterior swap
12. Update the window title (~4×/sec) if EngineConfig.debug_logging
13. render_one_frame(event_loop)    ← build render data + draw + present
14. --bench-frames: on the target frame, hash renderer-facing scene state,
      print the named-mode bench summary
      (and screenshot if requested), then exit unless --bench-hold
```

### `render_one_frame` (called from `about_to_wait`, Phase 14)

This is the former `RedrawRequested` body, pulled out as an inherent
method on `App` and bracketed into three phases (Phase 15) for the
debug-UI Metrics panel:

```
1. Build the debug-UI snapshot + run egui → PanelOutputs; apply outputs
2. ctx.submit_egui_frame(...) if the overlay produced a frame
3. build_render_data(&world, ...) — collect draw + water commands, lights,
     bone-world matrices, skin offsets, material table
4. Mirror material-table telemetry into ScratchTelemetry
5. Rebuild the geometry SSBO if dirty
6. Tick + render the UI overlay (Ruffle SWF player), upload its texture
7. ctx.draw_frame(...) — record + submit + present; capture FrameTimings
8. Feed CpuFrameTimings back into the World (fence wait / submit-present /
     between-frames)
```

`build_render_data` lives in [`byroredux/src/render/`](../../byroredux/src/render)
(the `render.rs` file was split into a `render/` module tree:
`static_meshes.rs`, `skinned.rs`, `particles.rs`, `lights.rs`, `water.rs`,
`sky.rs`, `camera.rs`, plus `mod.rs`). It walks the ECS once per frame to
collect visible meshes, their `MeshHandle`s, world transforms, materials,
lights, decal flags, water planes, and skinned-mesh bone data. The output
is plain owned data (`Vec<DrawCommand>`, `Vec<WaterDrawCommand>`,
`Vec<GpuLight>`, the bone-world matrix scratch, the `MaterialTable`), so
the renderer can chew on it without holding any ECS locks during command
recording. Those scratch buffers are owned on `App` and reused frame to
frame so their allocations persist (#243 / #253 / #509).

### `WindowEvent::RedrawRequested`

```
(empty — Phase 14)
```

The OS still fires this on window expose / resize / first paint, but the
body is intentionally bare: the next `about_to_wait` tick does the render
work. The arm is kept (not removed) only to keep the match exhaustive.

### `WindowEvent::Resized`

```
1. ctx.recreate_swapchain([w, h])
2. Update the active camera's aspect ratio
```

See [Vulkan Renderer — Resize](renderer.md#resize) for the atomic-handoff
details.

### `WindowEvent::CloseRequested`

```
1. Unload every streamed cell (cell_loader::unload_cell) + flush_pending_destroys
     (M40 — releases per-cell BLAS/mesh/texture refs before ctx teardown)
2. streaming.shutdown(1s timeout)  — joins the worker thread cleanly
3. Drop the VulkanContext (waits for device idle, tears down in reverse)
4. Drop the window
5. event_loop.exit()
```

The streaming-shutdown sweep is load-bearing: every streamed cell owns GPU
resources released only via `unload_cell`, and skipping it makes the
allocator find dangling refs at context destruction and SIGSEGV as the
orphaned device handles get reaped (#732 / #856).

### Input events

`KeyboardInput` arrives via `window_event`; `MouseMotion` arrives via
`device_event`. Both are forwarded into the `InputState` resource, which
`fly_camera_system` (gated behind `player_controller_system`) consumes on
the next frame. Mouse motion is only applied while the cursor is grabbed.
Notable keybinds handled in `window_event`:

- **Escape** — toggle mouse capture (cursor grab + hide).
- **F** — toggle Walk ↔ Fly player mode (`toggle_player_mode`, M28.5).
- **F3** — toggle the egui debug overlay (`DebugUiState::toggle`).

When the debug overlay is visible and egui consumes an event (e.g. a click
inside an egui window), the rest of the input dispatch is skipped so the
fly camera doesn't fight an egui slider drag — except `CloseRequested` /
`Resized`, which always run.

## Resource update pattern

`about_to_wait` only has `&mut self` on `App`, but `World` queries use
`&self`. The two-line helper in
[`byroredux/src/helpers.rs`](../../byroredux/src/helpers.rs) threads the
mutation through interior mutability:

```rust
pub(crate) fn world_resource_set<R: Resource>(world: &World, f: impl FnOnce(&mut R)) {
    let mut guard = world.resource_mut::<R>();
    f(&mut guard);
}

// Usage:
world_resource_set::<DeltaTime>(&self.world, |r| r.0 = dt);
world_resource_set::<TotalTime>(&self.world, |r| r.0 += dt);
```

## App Struct

The `App` struct ([`main.rs`](../../byroredux/src/main.rs)) has grown well past
the four-field sketch the earlier version of this doc carried. The structurally
important fields:

```rust
struct App {
    window: Option<Window>,
    renderer: Option<VulkanContext>,
    world: World,
    scheduler: Scheduler,
    last_frame: Instant,
    ui: UiState,                            // Ruffle movie stack (each layer owns its texture), HUD drivers
    draw_commands: Vec<DrawCommand>,         // reused per-frame scratch
    water_commands: Vec<WaterDrawCommand>,   // reused per-frame scratch
    gpu_lights: Vec<GpuLight>,               // reused per-frame scratch
    bone_world: Vec<[[f32; 4]; 4]>,          // M29.5/M29.6 skinning palette
    skin_slot_pool: SkinSlotPool,            // persistent per-entity bone slots
    skin_offsets: FxHashMap<EntityId, u32>,  // hot path: Fx-hashed (#2985)
    material_table: MaterialTable,           // R1 deduplicated material SSBO
    streaming: Option<WorldStreamingState>,  // M40 exterior cell streaming
    bench: BenchState,                       // --bench-frames / --bench-hold plumbing
    capture: CaptureState,                   // --screenshot, camera pose overrides
    #[cfg(feature = "debug-server")] debug_server: Option<DebugServerHandle>,
    debug_ui: Option<DebugUiState>,          // egui overlay state
    debug_ui_refresh_entities: bool,
    last_redraw_end: Option<Instant>,        // between-frames timing
    // ... bench accumulators, screenshot deadline counters, etc.
}
```

`window` and `renderer` are `Option` because they're created in `resumed`
(winit requires the event loop to be running before window creation).
`world`, `scheduler`, and the scratch buffers are constructed in
`App::new` before the event loop starts. Scene setup is no longer a
deferred closure stored on `App` — `resumed` calls `App::setup_scene`,
which delegates to `scene::setup_scene(&mut world, ctx, ...)` once the
renderer is up; that's where the cell loader, the NIF demo, and the SWF
menu loader all hook in.

The per-frame work split across helper methods on `App`:

- `render_one_frame` — build render data, run egui, draw + present.
- `step_streaming` — M40 exterior cell streaming: drain worker payloads,
  diff the loaded cell set against the player's grid, dispatch load/unload.
- `step_debug_loads` — drain the `PendingDebugLoadSlot` populated by the
  debug-server's `LoadNif` / `LoadInteriorCell` / `LoadExteriorCell`
  handlers.
- `step_cell_transition` — drain a queued `PendingCellTransition` (posted
  by the `door.teleport` console command) and run the interior↔exterior
  swap orchestrator (M40 Phase 2 Stage 3).

## Per-frame timing reference

Bench-of-record native-TAA numbers (RTX 4070 Ti, Ryzen 9 7950X), from the
75-run stepped-camera refresh at commit `d9a201c71` (2026-10-22). See
[ROADMAP.md](../../ROADMAP.md) for the authoritative, continuously
refreshed bench table:

| Cell | Entities | FPS | Frame | Fence | Draws |
|---|---|---|---|---|---|
| FNV Prospector Saloon (interior) | 2359 | 83.8 | 11.93 ms | 9.30 ms | 814 |
| Skyrim SE Whiterun Bannered Mare (interior) | 5853 | 83.7 | 11.94 ms | 9.17 ms | 1289 |
| FO4 MedTekResearch01 (interior) | 24923 | 35.4 | 28.22 ms | 17.54 ms | 8062 |
| FO4 Dugout Inn (interior) | 9254 | 66.1 | 15.12 ms | 12.30 ms | 1401 |

These are medians of three 300-frame repetitions under
`renderer-stepped/orbit`; the full record also covers Cornell plus all four
FSR presets. Every repetition passed the entity/TLAS/state fingerprint gate.
The refresh was run against a same-machine control of the previous record
(`a3a7a43b0`), which found HEAD 1–9% slower on every scene (ROADMAP's
R6a-regress-23); absolute figures here move with scene populations, so compare
across records only through such a control.

The CPU game-loop work itself (scheduler.run + build_render_data) stays
well under the GPU path. The debug-UI Metrics panel breaks the per-frame
wall time into `atw_pre` / `atw_scheduler` / `atw_post` and the
`render_one_frame` pre-draw / draw-call / post-draw brackets, with
per-system scheduler timings (`SchedulerSystemTimings`) and CPU frame
timings (`CpuFrameTimings`, including the GPU fence wait) for finding which
phase dominates a given frame.
