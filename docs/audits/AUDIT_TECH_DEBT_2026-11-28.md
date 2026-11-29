# Tech-Debt Audit — 2026-11-28

**HEAD**: a8ee65d44 · **Baseline**: `docs/audits/AUDIT_TECH_DEBT_2026-11-15.md` (HEAD 995ed089b; 920 commits since) · **Audited**: all 9 dimensions, `--depth deep` · **Unchanged since baseline (skimmed)**: none

Run as an orchestrator with one Sonnet agent per dimension (Dims 5 and 6 shared one), at most three at a time, all reading a detached snapshot of a8ee65d44. No agent ran Cargo or the engine. Dim 8's gate state comes from CI run 46202320472, which covered the same commit; no local Clippy run is included (see "Not verified"). The orchestrator re-read the code behind all five MEDIUM findings. Nothing was committed, filed or edited outside this report.

## Executive Summary

**55 findings: 0 CRITICAL, 0 HIGH, 5 MEDIUM, 50 LOW.** One (TD9-04) belongs on open #6686. TD2-04 and TD3-01 are marked as regressions of #6963 and #7390. The rest are new.

| Dimension | MEDIUM | LOW |
|---|---:|---:|
| 1 Complexity | 0 | 7 |
| 2 Duplication | 3 | 6 |
| 3 Stale docs and comments | 1 | 12 |
| 4 Audit-finding rot | 0 | 6 |
| 5 Stale markers | 0 | 3 |
| 6 Stubs and placeholders | 0 | 3 |
| 7 Magic numbers | 0 | 6 |
| 8 Dead code and compat cruft | 0 | 3 |
| 9 Test hygiene | 1 | 4 |

The MEDIUM findings:
- **TD2-01:** MCM settings, keybinds and script-store files are written by a hand-rolled "atomic" writer with no flush to disk, no read-back and no temp cleanup, although `core::atomic_file` does all three.
- **TD2-02:** the "authored GMST, else default" sanitiser is copied in about 13 files under two rules. `NpcHealthCurve::with_gmst` filters nothing, so a bad plugin value reaches stored NPC Health.
- **TD2-03:** the Oblivion/FO3/FNV furniture-seat yaw uses the opposite front axis to the one fc766e09f set for walkers, so by the code a seated actor faces away from the furniture. **Not checked on screen**; capture a live seat before changing it.
- **TD3-01:** three sites still give `GpuTerrainTile` as 224 B; it is 240 B. The guard added for #7390 does not read them.
- **TD9-01:** the tests that exercise the closed-HIGH #2963 lifecycle-class fix on a two-trait class are `#[ignore]`d, and the real-data pin list has no `ui` lane.

**CI at a8ee65d44:** the blocking Clippy gate, the renderer `unsafe` re-lint and the unused-dependency job are green. The non-blocking `--all-targets` lane is red although the job reports success, and two lints in the `byroredux-spt` library stop it before it reaches the plugin's test targets or the engine package (TD8-01).

## Baseline Snapshot

| Count | 2026-11-15 | 2026-11-28 |
|---|---:|---:|
| markers (TODO/FIXME/HACK/XXX/TBD/WIP/KLUDGE), all false positives today | 40 | 43 |
| `allow(dead_code)` | 46 | 45 |
| `unimplemented!` / `todo!()` | 0 | 0 |
| `#[ignore]` tests | 436 | 520 |
| files over 2000 production lines | 2 | 3 |
| files over 2000 total lines | 95 | 100 |
| functions over 200 code lines (Dim 1 scanner, all / excluding examples) | 108 / 94 | 117 / 98 |
| functions over 300 code lines | 26 | 23 |
| functions over 500 code lines | 1 | 0 |

Over 2000 production lines: `shader_constants_data.rs` (3642, a data table, not filed), `app_events.rs` (2047) and `interaction.rs` (2021, newly crossed). Closest to the line: `texture_registry/upload.rs` at 1993. TD4-06 shows the size helper counts some test-only code as production; no over-2000 count changes today.

## Top 10 Quick Wins

1. **TD2-01** (MEDIUM, trivial): write MCM files through `core::atomic_file`.
2. **TD3-01** (MEDIUM, trivial): correct the three 224 B statements.
3. **TD9-01** (MEDIUM, small): give the #2963 fix a test that runs, or pin a `ui` lane.
4. **TD8-01** (small): fix the two `byroredux-spt` lints so the all-targets lane reaches the engine again.
5. **TD9-02** (trivial): make seven real-data tests fail when data is required and missing.
6. **TD9-05** (trivial): remove the `concat!` spelling that hides a weak source cut from its guard.
7. **TD3-04** (small): stop saying xWMA cannot be decoded and that Skyrim/FO4 music does not play.
8. **TD4-01** (trivial): update `audit-parsers`, which tells auditors the FaceGen `.tri` reader has no consumer.
9. **TD7-02** (trivial): make the mirror debug view trace the production reflection distance.
10. **TD6-03** (trivial): add `ragdolls` to ROADMAP's parsed-but-unused list.

## Top 5 Medium Investments

1. **TD2-02:** one shared `character::gmst` helper, replacing about 13 private closures.
2. **TD3-02 + TD3-03:** move 71 doc blocks back to their items and widen the splice guard. Publish as one issue.
3. **TD1-01 + TD1-02:** split `app_events.rs` (bench and telemetry drivers) and `interaction.rs` (input actions). The source-scan tests listed in each finding move with them.
4. **TD2-05:** one builder for BLAS triangle geometry, shared by the coupled skinned build and refit.
5. **TD9-03 + TD9-04:** give the new real-data gates a lane or pin row, and classify the new source-reading tests under #6686.

## Deferred and publishing notes

- **TD6-01** may be planned work under the active UI PRD (#6665); confirm before filing as debt.
- **TD2-03** needs a live capture first, and its behaviour check belongs to `/audit-gameplay`.
- **TD8-02** belongs in the same issue as **TD6-02**.
- TD2-05's new compute-pass teardown copy belongs on open #6371.

## Leads outside this audit (not counted, not filed)

- **VATS key, likely a gameplay bug (confirmed by reading, not run):** `app_events.rs` sends a non-repeat `V` press to the first/third-person toggle and never records it in `keys_held`, while `interaction.rs` binds `V` to VATS. By the code, only keyboard auto-repeat can reach VATS. The VATS tests insert the key directly, so they skip this path.
- **Cell-placed skinned meshes get no `SkinnedMesh`:** found while checking TD5-02; no open tracker turned up. This is a missing feature, not debt.
- `MusicType.Add()` / `.Remove()` still do nothing although a music controller exists; the comment's reason is the stale one in TD3-04.
- `fragment/vm/natives/actor.rs` has a comment block (about lines 244-255) describing natives that live in other files.
- Two DirectInput scancode tables (`interaction.rs`, `native-ui/src/mcm.rs`) were noticed and not compared.
- The `ci.yml` comment saying `cargo test --workspace` leaves `recon` off is no longer true (noted in TD8-01).

## Not verified

- **No local Cargo run.** Another session was taking engine timing measurements. The lint list behind the red `--all-targets` lane (TD8-01) rests on CI logs: the lane stops at the `byroredux-spt` failure, so lints in the plugin tests and the engine package are known only from an older run.
- Nothing was run in the engine or captured on screen. The impact of every finding comes from reading code.
- TD9-01's claim that reverting the fix would leave tests green was not tried.
- Dim 1's function sizes come from its own scanner, not the size-pin tests; its split proposals were not compiled.
- Dim 6's reachability search matches by name, so an unused function sharing a used name would be missed.
- Dim 9 did not fully classify most of the 50 source-reading tests in TD9-04, check the golden images, or check whether the LMC decode table is stale.
- Dim 5's search for comments citing closed issues without a marker word matched only certain phrases.

## Findings

## MEDIUM findings

### TD2-2026-11-28-01: `mcm_files::write_atomically` is a new hand-rolled atomic writer with none of the hardening in `core::atomic_file`

- **Severity**: MEDIUM
- **Dimension**: 2
- **Location**: copy `byroredux/src/mcm_files.rs:73-82` (callers `:53`, `:66`, `JsonFiles::write` at `:159-162`); home `crates/core/src/atomic_file.rs:19` (`atomic_temp_path`), `:58` (`atomic_write`), `:93` (`assert_no_clobber_fallback`)
- **Status**: NEW (searched closed issues for "mcm_files atomic" and "JsonUtil write atomic durable": no hits)
- **Description**: The copy does `create_dir_all`, `fs::write` to `<name>.<ext>.partial`, then `fs::rename`. Against the shared writer it has:
  - no `sync_all` before the rename, and no parent-directory fsync (the #3472 defect, `fs::write` + `fs::rename`);
  - no read-back compare;
  - a fixed temp name, so two engines on one profile share the staging file (the drift #5143 removed);
  - no temp removal on failure (#5163).
  Its doc says "a crash never leaves half a file". Without the fsync that does not hold on power loss.
- **Evidence**:
  ```rust
  let partial = path.with_extension(format!("{extension}.partial"));
  std::fs::write(&partial, text)?;
  std::fs::rename(&partial, path)
  ```
  It is the only production `fs::rename` outside `atomic_file.rs` found by grep over `byroredux/src`, `crates/*/src` and `tools/*/src`. It carries the profile's MCM `<mod>.ini`, `keybinds.json`, and every PapyrusUtil `JsonUtil` and JContainers file (`json_util.rs:462`, `fragment/vm/natives/jcontainers.rs:447`). `JsonUtil` flushes when the game saves (`save_io/commands.rs:399`).
- **Divergent history**: #3472, #5143, #5144, #5163, #5164, #5247, #7192 (2026-11-21) and #7355 hardened or pinned the other durable writers. This one landed two days after #7192 and has none of it.
- **Impact**: a power cut or full disk around a save can leave a zero-length or truncated mod-data or MCM settings file, or a stranded `.partial`.
- **Related**: the guard `assert_no_clobber_fallback` is opted into per writer, so nothing notices a new writer.
- **Suggested Fix**: keep `create_dir_all`, then call `atomic_temp_path` and `atomic_write`; pin with `assert_no_clobber_fallback(include_str!("mcm_files.rs"))`. Add a `workspace_hygiene_tests` scan rejecting production `fs::rename(` outside `core/src/atomic_file.rs`.
- **Age**: e6b3615ad (2026-11-23), temp suffix edited in 7e152fe9b. **Effort**: trivial.

### TD2-2026-11-28-02: the CHARAL "authored GMST, else default" sanitiser is a private closure in about 13 files, under two policies; three November fixes each patched one copy and the NPC health curve is still raw

- **Severity**: MEDIUM
- **Dimension**: 2
- **Location**:
  - finite only: `crates/core/src/combat.rs:123`, `character/bow.rs:171`, `fall.rs:49`, `spell_cast.rs:152`, `disposition.rs:57`, `limb_effects.rs:63`, `fallout.rs:64` (`fn setting`)
  - finite and >= 0: `character/armor.rs:70`, `armor_rating.rs:60`, `block.rs:57`, `regen.rs:125`, `tes.rs:125`, `limb_effects.rs:64`, `vats.rs:240` (and inline chains in `crime.rs:153-178`, `leveling.rs:142-153`)
  - no filter: `character/profile.rs:82-85` (`NpcHealthCurve::with_gmst`), `leveling.rs:118-119`, `:155-159`, `:177-178`
- **Status**: NEW. #7200, #7194 and #7196 are CLOSED and their fixes are in place.
- **Description**: there is no shared reader, so each overlay chooses its own rule and some choose none. #7200's own text says non-finite is rejected by "every other CHARAL overlay"; that was not true of `NpcHealthCurve`.
- **Evidence**:
  ```rust
  endurance_multiplier: gmst("fAVDNPCHealthEnduranceMult").unwrap_or(self.endurance_multiplier),
  level_multiplier: gmst("fAVDNPCHealthLevelMult").unwrap_or(self.level_multiplier),
  offset: gmst("fAVDNPCHealthEnduranceOffset").unwrap_or(self.offset),
  ```
  The call is `crates/plugin/src/esm/records/actor_value_derive.rs:239` with `index.game_setting_float`, which returns the raw `f32` (`records/index.rs:1353-1360`). `evaluate` (`:677`) has no floor or clamp, the result is pushed as the actor's Health, and `ActorValues::set_base` stores it unchecked.
  The unfiltered `leveling.rs` fields have downstream guards (`roll_levels` rejects NaN and <= 0 cost; the skill-use cost falls back to 1), so only the health curve is shown to reach a stored value unguarded.
- **Divergent history**: #7194 (f8120077a) fixed `armor_rating`, #7196 (4e91d26c6) the skill-use arm of `leveling`, #7200 (a3d886fc8) `fallout::setting`.
- **Impact**: a plugin authoring a non-finite `fAVDNPCHealth*` gives every auto-calculated FO3/FNV NPC a non-finite Health. Hostile or corrupt data only. Whether each finite-only overlay should also reject negatives was not checked row by row.
- **Suggested Fix**: add `character::gmst::{finite_or, non_negative_or}(gmst, name, default)` in `byroredux-core`, move all the closures to it, and use `finite_or` in `NpcHealthCurve::with_gmst` and the three unfiltered `leveling` groups. Each call site then states its policy by name.
- **Age**: `profile.rs` lines c71eeed809 (2026-10-04); `leveling.rs:118-119` 1c9b8d7a69 (2026-08-18). **Effort**: small.

### TD2-2026-11-28-03: "yaw an actor's front toward (dx, dz)" is spelled twice under opposite front-axis conventions; fc766e09f fixed the walker copy and the furniture-seat copy still says the front is +Z

- **Severity**: MEDIUM (PLAUSIBLE for the on-screen effect; the code contradiction is verified)
- **Dimension**: 2
- **Location**: home `byroredux/src/systems/script_requests.rs:34-37` (`facing`, "an actor's forward (-Z)"); copy `byroredux/src/systems/sandbox.rs:101-121` (`seat_world_transform`, legacy no-heading arm); tests `sandbox.rs:797-826` assert `rotation * Vec3::Z`
- **Status**: NEW (no issue found for "seat facing" / "chair back to table")
- **Description**: the seat code computes `Quat::from_rotation_y((-seat_local.x).atan2(-seat_local.z))`, which is exactly `facing(seat_local.x, seat_local.z)`: it puts local -Z along the marker's offset, pointing away from the furniture centre. Its doc says the actor "faces from the marker toward the furniture centre" because "the model's forward is `+Z`". fc766e09f states and tests the opposite ("An actor's front is its local -Z ... Turning +Z to the target walks everyone backwards"), moved `step_toward_detailed` onto `facing`, and removed the player body's compensating half turn. `sight.rs:153`, `combat.rs:662` and `head_look.rs:32` also use -Z. The result is written straight to the actor root (`sandbox.rs:216`, `t.rotation = seat.rotation`).
- **Divergent history**: fc766e09f (2026-11-27) fixed one +Z copy; the seat copy and its tests were not touched.
- **Impact**: by the convention now pinned for walkers, Oblivion/FO3/FNV sitters on geometrically derived seats face away from the table. **Not verified live**: the held sit-enter pose may carry its own root yaw that offsets this, and I did not inspect those clips. The heading arm (`from_rotation_y(h)`, Skyrim/FO4) passes the authored angle through and should be checked in the same pass. Route the behaviour check to `/audit-gameplay`.
- **Suggested Fix**: take a live capture of one legacy seat first. Then call `facing(-seat_local.x, -seat_local.z)` if the actor should face the centre (moving `facing` to a neutral home such as `systems/locomotion.rs`), and assert the tests against `Vec3::NEG_Z`. If the sit clip does compensate, say so in the doc and keep a named helper for that case. Separately, `commands/shared.rs:55` repeats `scene::yaw_pitch_from_forward` (`scene.rs:181-184`) for the camera and can call it.
- **Age**: seat expression c5dcad970 (2026-07-12); `facing` 07bd22a6b (2026-10-18). **Effort**: small.

### TD3-2026-11-28-01: Three present-tense sites still give `GpuTerrainTile` as 224 B after #7390 closed

- **Severity**: MEDIUM
- **Dimension**: 3
- **Location**: `crates/renderer/src/vulkan/scene_buffer/gpu_types.rs:90`, `crates/renderer/shaders/include/terrain_sample.glsl:20`, `docs/engine/exal-groundcover.md:1012-1013`
- **Status**: Regression of #7390 (closed; the fix was incomplete)
- **Age**: text from b81a434438 (2026-10-22); stale since d4fcb4c69 (2026-11-23, 224 to 240 B); 3bb8e9bfa (#7390) missed these. **Effort**: trivial
- **Description**: The record is 240 B.
- **Evidence**: Stale: "pads the record to its 224-byte std430 stride" (`gpu_types.rs:90`); "`GpuTerrainTile` (224 B) carries the" (`terrain_sample.glsl:20`); "bringing it to its current 224 B, pinned by `gpu_terrain_tile_is_224_bytes`" (`exal-groundcover.md`). Contradiction: `fn gpu_terrain_tile_is_240_bytes` at `scene_buffer/gpu_instance_layout_tests.rs:424` asserts 240; no 224 test exists. The #7390 guard `comments_name_the_tile_size_test_by_its_live_size` reads only `terrain_tile.glsl` and `upload.rs`, and checks only the test name.
- **Impact**: A reader of the host struct or the shader include learns the wrong stride. No runtime effect.
- **Related**: #7390, #6352, #7271
- **Suggested Fix**: State 240 B and the live test name. Add `gpu_types.rs`, `terrain_sample.glsl` and `exal-groundcover.md` to the guard's list.

### TD9-2026-11-28-01: The only tests that run the closed-HIGH #2963 lifecycle-class fix are `#[ignore]`d, and the pin list has no `ui` lane

- **Severity**: MEDIUM (skill trigger: an `#[ignore]`d test that guards a fix from a closed HIGH issue)
- **Dimension**: 9 (test hygiene)
- **Location**: `crates/ui/src/avm2_host.rs:1674-1699` (`installed_menus_without_destroy_trait_report_the_partial_lifecycle`), `:2027-2084` (`all_installed_fallout4_swfs_round_trip_through_injection`); the fix is the class predicate at `:191-200`; `.github/real-data-pins.txt`; the lane map in `scripts/run-real-data-pins.sh`
- **Status**: NEW (no matching issue in open or closed search; related closed #6999, #6990, #6224)
- **Age**: e35452ad7 (2026-11-15, Fix #6999) turned these from self-skipping plain tests into `#[ignore]`d ones. Before that, they ran in every `cargo test` on a machine with FO4 installed.
- **Effort**: small
- **Description**: #2963 (`high`, closed) was four vanilla FO4 menus failing to load because `inject_host_object_adapter` required the `onCodeObjDestruction` trait. The fix requires only `property` and `on_create`. No non-ignored test sends a two-trait lifecycle class through that predicate:
  - `generated_adapter_omits_destroy_helper_when_class_lacks_the_trait` (`:1529`) calls `build_adapter_abc(.., false)` directly, so it starts after the class has already been found.
  - `marker_without_a_lifecycle_class_degrades_to_not_present` (`:2086`) is the only non-ignored caller of `inject_host_object_adapter`. Its ABC has `instances: Vec::new()`, so it passes with either predicate.
  - The synthetic AVM2 movie in `avm2_host/path_helpers.rs` (`driver_abc`, `start`) calls the installer directly and never runs the finder.
- **Evidence**: a grep for `inject_host_object_adapter(` over `crates/ui` and `byroredux/src` gives the definition, four calls inside ignored tests (`:1688`, `:2044`, `:2262`/`:2276`, `:2322`/`:2341`) and the one `NotPresent` call at `:2112`. `grep -c all_installed_fallout4_swfs .github/real-data-pins.txt` is 0. The script's lanes are `plugin-lib`, `plugin-esm`, `scripting-lib`, `scripting-catalog`, `bin` and `nif-corpus`.
- **Impact**: by reading the code (not by mutation), adding `object.on_destroy` back to the required set would pass `cargo test --workspace` and the pin runner, while DialogueMenu, TerminalMenu, SPECIALMenu and MultiActivateMenu lost their host object. The `parsers` job does run `ui --ignored`, but the workflow is manual-only with no registered runner (#5905).
- **Related**: #2963, #6999, #5905, #6183.
- **Suggested Fix**: add a synthetic default-lane test: an ABC instance with `BGSCodeObj` + `onCodeObjCreate` only, asserting `AdapterInjectedWithoutDestroyHook`. `patch_root_constructor` needs a matching constructor body in the fixture. Alternatively, add a `ui-lib` lane (`-p byroredux-ui --lib`) to the script and pin both tests.

## LOW findings

### TD1-2026-11-28-01: `byroredux/src/app_events.rs` is 2047 production lines; about 840 of them are not winit event translation

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity
- **Location**: `byroredux/src/app_events.rs:38-107`, `:204-749`, `:751-977` (production ends before `:2003`)
- **Status**: NEW (no issue in either dump; closed #7065 covered only the `about_to_wait` function pin). The 11-15 report had it on the watch list at 1994; the audit skill's 11-28 sync already calls it a live finding.
- **Age**: 1994 at 995ed089b. First over at d7fea9bbb (2001, 11-15), back to 1990 at 3ef0a2cb2 (11-16), over for good at ac558feb7 (2003, 11-19). Then dc4754847 2011, c81e6adce 2014, f3c78ac2f 2015, 0ee5a68ac 2045, d3460fa73 2047. 14 commits touched it in the window.
- **Effort**: small to medium (verbatim move; the cost is the source-scan tests)
- **Description**: The module doc (`:1-13`) says the file is the winit translation (`resumed`, `window_event`, `device_event`, `about_to_wait`). It also holds two other jobs:
  - **Harness drivers (about 546 lines, `:204-749`)**: `emit_bench_summary` (`:208`, 217 code lines), `advance_screenshot_request`, `sample_bench_rt_tier`, `advance_mitsuba_export`, `advance_linear_capture`, `advance_frame_sequence_capture`, `report_frame_sequence_capture`.
  - **Telemetry mirroring (about 297 lines, `:38-107` and `:751-977`)**: the `ScratchRow` helpers, `record_about_to_wait_timings`, `refresh_frame_telemetry` (136 code lines).
  The rest is shutdown/quit (`:109-202`), `run_paused_frame`, and the `ApplicationHandler` impl (`:1030-1966`).
- **Evidence**: `prod_loc byroredux/src/app_events.rs` gives 2047. The `impl App` block at `:167-1028` is all harness, telemetry, shutdown and paused-frame code; the trait impl starts at `:1030`. #7065 moved `run_paused_frame` out of `about_to_wait` and the file still grew, because function extraction does not move a file.
- **Impact**: Each new bench token, capture mode or telemetry resource edits the same file as input routing and the frame tick.
- **Suggested Fix**: Split by responsibility into children of `app_events`: `app_events/harness.rs` (`:204-749`) and `app_events/telemetry.rs` (`:38-107`, `:751-977`). The parent drops to about 1200. These scans must move with the code in the same commit:
  - `byroredux/src/main.rs:638-658` (`bench_gpu_tokens`, `cpu_tlas_ms=`) and `byroredux/src/systems/debug.rs:416` (CPU bench tokens) go to harness.
  - `screenshot_timing_tests` (`app_events.rs:2417`) splits on `fn advance_screenshot_request` and on the `about_to_wait` call site, so it needs both sources.
  - `app_scratch_telemetry_coverage_tests` (`:2332`, `tlm.rows.extend([` and `groundcover_collect_scratch_rows`) goes to telemetry.
  - The rest stays on the parent: `scheduler_access_tests.rs:20,1252,1302`, `app_step.rs:2257`, `boot/schedule/mod.rs:705`, `quit_save_wait_tests`, the `atw_bracket` and allocator-teardown tests.
  - Also update the bench-line path cited in `audit-runtime/SKILL.md:96`.
- **Related**: #6143, #7065.

### TD1-2026-11-28-02: `byroredux/src/interaction.rs` crossed 2000 production lines (1782 to 2021); it is two modules in one file

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity
- **Location**: `byroredux/src/interaction.rs:37-908` (input actions) and `:909-2028` (world interaction); tests from `:2030`
- **Status**: NEW
- **Age**: 1782 at 995ed089b, 1930 by 382a5720e, crossed at 7e152fe9b (2021, 11-23, MCM Helper hotkeys, +91 production lines). 16 commits in the window.
- **Effort**: small
- **Description**: The module doc names both jobs: translate physical keys into gameplay actions, and pick a camera-forward target and emit `ActivateEvent`.
  - First half: `InputAction`, `ActionBindings`, the `papyrus_keycode` / `papyrus_mouse_keycode` tables, control settings and key id/label tables, the `InjectedKeyPulse` / `InjectedKeyHold` automation inputs, `ActionState`.
  - Second half: `InteractionKind` / `Target` / `State` / `Trace`, candidate collection, ray and occlusion tests, key unlock, `activate_target`, door activation.
  `refresh_action_state` (`:1053-1097`) sits in the second half but touches only input types.
- **Evidence**: `prod_loc` gives 2021. `sed -n 1,908p byroredux/src/interaction.rs | grep -E 'InteractionState|InteractionTarget|InteractionKind|InteractionCandidate|InteractionTrace|camera_ray|activate_target'` prints nothing, so the first half has no dependency on the second. `papyrus_keycode` (`:346`) is a 102-arm table that has nothing to do with targeting.
- **Impact**: Rebinding, MCM hotkey and Papyrus Input work shares a file with activation, lock and perk-choice work. The newest growth came from the input side.
- **Suggested Fix**: New `byroredux/src/input_actions.rs` with `:37-908` plus `refresh_action_state`; re-export from `interaction` so `crate::interaction::InputAction` callers are unchanged. `interaction.rs` drops to about 1100. Hazards: `boot/schedule/mod.rs:966` follows `(INTERACTION_SRC, "refresh_action_state")` and needs a new source constant; `:1186`, `:1282`, `:1296` stay. `systems/eat_sleep.rs:630` scans `interaction.rs` for a redefinition, so add the new file to that list.
- **Related**: #7181, #7337.

### TD1-2026-11-28-03: `execute_pending_save_loads` grew from 195 to 279 code lines and has no size pin

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity (fn >200)
- **Location**: `byroredux/src/save_io/live_load.rs:684-1161`
- **Status**: NEW (newly over 200; searched open and closed issues)
- **Age**: 195 at 995ed089b. `git log -L:execute_pending_save_loads:byroredux/src/save_io/live_load.rs 995ed089b..HEAD` lists 14 commits, mostly 11-22/23 (LMC profile and stable FormID: d3b208048, 49f58723c, 070e124d2, c50456a03, dfd9bfd5a; fixes #7252, #7341, #7347, #7349, #7350, #7367).
- **Effort**: medium (order-critical; extraction only)
- **Description**: One function runs the whole load in sequence: typed preflight (`:699-724`), live-ledger capture and pre-reload restore (`:782-815`), reload dispatch (`:817-859`), discard of outgoing-session state (`:861-887`), extension restore and post-reload resource restore (`:889-929`), parked-row restore, ScriptPackage pre-seat, re-seat and overlay (`:930-1025`), post-overlay reconciles (`:1027-1098`), validation, pose and session event (`:1100-1160`). A `discard_outgoing_session_requests` helper already exists (`:500`), yet about eight more discard/reset calls stay inline at `:861-887`.
- **Evidence**: scanner 279 code lines (195 at base). No `function_line_count` pin names it.
- **Impact**: This path has a dense ordering-bug history (#3789, #4135, #6081, #6087, #7252, #7341, #7349, #7350, #7367), and each new LMC step lands inline.
- **Suggested Fix**: Keep a driver that shows the order and extract the phases as private functions in `live_load.rs`: first the inline session discards (into or beside the existing helper), then the overlay-and-reconcile arm and the pre-reload restore. Add a pin. Hazard: `save_io/live_reload_tests.rs` pins the order by slicing the source from `pub fn execute_pending_save_loads(` (`:554,610,914,990,1012,1057,1215,1383,1406,1441`; one slice stops at the first `\n}\n`), and `:1415-1425` counts `notify_player` calls. Re-target those scans in the same commit; do not reorder.
- **Related**: #5585, #6239.

### TD1-2026-11-28-04: `App::step_streaming_session` grew from 278 to 327 code lines; the new geometry-pool admission handling is inline

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity (fn >200)
- **Location**: `byroredux/src/app_step.rs:90-532`
- **Status**: NEW (it was over 200 at baseline but not named; it grew by 49 lines and crossed 300 in this window)
- **Age**: mainly 92d72f117 (2026-11-21, #6106 refused-cell retry).
- **Effort**: small
- **Description**: The body marks three phases (`// ── 1.` at `:98`, `2.` at `:376`, `3.` at `:441`), and phase 1 now also carries a separate job at `:170-261`: the LOD starvation re-arm, the refusal retry plan with its Unload and Reload arms, and the actor-tier open/closed edge. The boundary-crossing block is another `if grid_changed` body at `:263-374`.
- **Evidence**: scanner 327 code lines (278 at base). `app_step.rs` is also at 1981 production lines.
- **Impact**: Pool-admission policy, boundary diffing, the apply budget and LOD settle telemetry share one function with one early-return chain, in a file 19 lines under the limit.
- **Suggested Fix**: Extract, in the same order, `service_pool_admission(..)` (`:170-261`), `dispatch_boundary_crossing(..)` (`:263-374`) and `report_lod_settle(..)` (`:483-531`). Put them in `app_step/streaming.rs` so the file also drops away from 2000. Check the `include_str!("app_step.rs")` scans first.
- **Related**: #6092, #6106, #6527.

### TD1-2026-11-28-05: `setup_reference_scene` grew from 232 to 339 code lines, one inline match arm per new Cornell rung

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity (fn >200)
- **Location**: `byroredux/src/cornell/reference.rs:739-1105`
- **Status**: NEW (largest absolute growth of any existing production function, +107)
- **Age**: M-LIGHT Phase 4 entry, 11-18 to 11-23: ea979a6f7, d079fd404, 6d6c56ee8, b7f1268b1, 5f51748d5, e7cea8685.
- **Effort**: small
- **Description**: `match rung` (`:765`) builds each scene inline. The largest arms are `Penumbra*` (`:913-986`) and `LambertBox | ReservoirClamp` (`:847-912`). The file already has the right pattern: `setup_contact_rung` and `setup_contact_sky_rung` (`:610`) back one-line arms at `:1018-1020`.
- **Evidence**: scanner 339 code lines (232 at base). `git show 995ed089b:byroredux/src/cornell/reference.rs` lacks the CalibrationSky, SkyEnvironment, SkyProbe, SkySunPlane, FarSun and MaterialsSpecular arms.
- **Impact**: Each new measured rung grows the function, and an edit to one rung's geometry is reviewed inside the others'.
- **Suggested Fix**: One `setup_<rung>_rung(world, builder, neutral, view) -> (Vec3, Vec3)` per multi-line arm, matching the contact pair; the match becomes a dispatch table. Keep mesh and entity spawn order unchanged so recorded sources and baselines do not move.
- **Related**: #6604, #7387.

### TD1-2026-11-28-06: `Vm::read_actor` grew from 111 to 204 code lines and repeats a redundant PlayerRef branch four times

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity (fn >200)
- **Location**: `crates/scripting/src/fragment/vm/natives/actor.rs:34-284`
- **Status**: NEW
- **Age**: 32dca0c93 (11-23, native wave; first `*actor == PLAYER_REF` hit) through 50e8e7712, d3460fa73, 9f9efec2f, 54d314395, 1ec097d90 (11-23/24, hand equipment).
- **Effort**: small
- **Description**: Each native is implemented inline in a match arm. The hand-equipment arms (`getequippedshield`, and the four-name arm for weapon / item type / spell / drawn) are the bulk of the growth. Four arms (`:60`, `:72`, `:111`, `:155`) write `if *actor == PLAYER_REF { PapyrusPlayerEntity::get(..) } else { self.entity_of(*actor) }`.
- **Evidence**: `entity_of` (`natives/mod.rs:245-247`) calls `condition::resolve_entity_by_global_form_id`, which already returns `PapyrusPlayerEntity::get(world)` for `PLAYER_REFERENCE` (`condition/eval.rs:199-201`). `PLAYER_REF` (`fragment/vm.rs:88`) and `PLAYER_REFERENCE` (`faction_changes.rs:23`) are both `0x14`. Both paths give the same result.
- **Impact**: A new actor read grows the function, and the redundant branch teaches the next author that `entity_of` does not handle the player.
- **Suggested Fix**: Replace the four branches with `self.entity_of(*actor)`, then move the hand-equipment arms into a `read_hands` helper (or `natives/hands.rs`). Both together take the function well under 200.
- **Related**: #4694 (put the PlayerRef case into the resolver), #5800.

### TD1-2026-11-28-07: new `plugin::activation::activate` is a five-phase, deeply nested function with two inline graph walks

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity (nesting >5)
- **Location**: `crates/plugin/src/activation.rs:206` onward (cycle walk in the middle block)
- **Status**: NEW
- **Age**: d497bc3e2 (2026-11-22), extended by bb60c628b (11-23).
- **Effort**: trivial to small
- **Description**: One function does identity and duplicate marking, master resolution, an iterative three-colour cycle walk, a transitive-disable fixed point, and a post-order hoist walk. The cycle block runs bare block, `for start`, `while let`, `if let`, `match`, `Mark::Open` arm, `for member`, `if`: eight control levels inside the function, with a local `enum Mark` declared in the block.
- **Evidence**: scanner 131 code lines, brace depth 10. It is the only new production function with depth 9 or more and over 80 code lines.
- **Impact**: This is the load-order authority. The cycle-reporting logic can only be tested through the whole activation.
- **Suggested Fix**: Extract `mark_master_cycles(&masters, &mut cause)`, `disable_dependents(&masters, &mut cause)` and `hoist_order(&masters, &cause) -> (order, hoists)`. The phases already communicate only through `masters` and `cause`.
- **Related**: #6670 (LMC-ID-003, -010, -011).

### TD2-2026-11-28-04: `terrain_patch.rs` hand-writes two global memory barriers that `descriptors::memory_barrier` exists for

- **Severity**: LOW
- **Dimension**: 2
- **Location**: `crates/renderer/src/vulkan/terrain_patch.rs:761-776` and `:802-822`; home `crates/renderer/src/vulkan/descriptors.rs` `memory_barrier` `:307-338`
- **Status**: Regression of #6963 (new instance; that fix, cc16a2a77 on 2026-11-15, is in place for groundcover and added no guard)
- **Description**: both blocks build one `vk::MemoryBarrier` and call `cmd_pipeline_barrier` with empty buffer and image slices, which is the helper's whole body. The sibling `acceleration/blas_terrain_patch.rs` from the same feature already uses the helper. A grep for `vk::MemoryBarrier::default()` in `crates/renderer/src` finds only these two, the helper, and one test.
- **Divergent history**: none; behaviour is the same.
- **Suggested Fix**: call `memory_barrier` at both sites, keeping the ordering comments, and add a renderer source scan rejecting `vk::MemoryBarrier::default()` outside `descriptors.rs` so a third round cannot happen. `sync.rs:780` and `shader_contract_tests.rs:2338` read this file; check their needles.
- **Age**: 84f04205f (2026-11-21). **Effort**: trivial.

### TD2-2026-11-28-05: the BLAS triangle-geometry description is built four times, and the new patch BLAS also re-spells the AS create sequence

- **Severity**: LOW
- **Dimension**: 2
- **Location**: triangle geometry at `acceleration/blas_static.rs:680-690` (+`:866-871`), `blas_skinned.rs:110-129` (build), `blas_skinned.rs:604-617` (refit), `blas_terrain_patch.rs:620-640` (`patch_geometry`, already a free function). Size query, AS-storage buffer, `create_acceleration_structure`, destroy-buffer-on-error at `blas_static.rs:880-935`, `blas_skinned.rs:143-182`, `blas_terrain_patch.rs:262-300`, plus `tlas.rs:1036-1070`
- **Status**: NEW (the 2026-11-15 watch list noted only the scratch-grow triple; `blas_terrain_patch.rs` adds a fourth scratch grow)
- **Description**: the four geometry blocks are the same (`R32G32B32_SFLOAT`, stride, `max_vertex = count - 1`, `UINT32`, `OPAQUE`, TRIANGLES). The skinned build and refit copies are coupled: an UPDATE must describe the same geometry shape as its BUILD, and nothing but matching text ensures it. The patch set has its own `patch_geometry`, which is the helper the others lack.
- **Divergent history**: none found in the geometry blocks; they agree today.
- **Suggested Fix**: move `patch_geometry` to `acceleration/predicates.rs` (or a new `build.rs`) as `triangle_geometry(vertex_address, index_address, vertex_stride, vertex_count)` and use it at all four sites. Optionally add `create_accel(loader, device, allocator, ty, size) -> (accel, GpuBuffer)` there. Re-check the source scans that read these files (`blas_static_tests.rs`, `scratch_tests.rs`, `predicates_tests.rs:1093`) in the same commit.
- **Age**: patch copy ff339f658; the others older. **Effort**: small.
- Note: `TerrainPatchPass::destroy` (`terrain_patch.rs` near the end of the impl) is another hand-written compute-pass teardown. Existing: #6371 (OPEN); add it to that issue's site list rather than filing.

### TD2-2026-11-28-06: case-insensitive directory lookup is written three times in production, and "plugin/archive files at the top of a directory" three more

- **Severity**: LOW
- **Dimension**: 2
- **Location**: lookup: `crates/plugin/src/load_order_import.rs:379-384` (`find_ci`), `byroredux/src/systems/script_requests.rs:328-344` (`find_case_insensitive`, also used by `game_ini.rs:27` and `video.rs:407`), `crates/plugin/src/esm/strings_table.rs:402-416` and `:432-442`. Test copies: `byroredux/src/commands/plugins.rs:733,784,830,922`, `crates/plugin/src/esm/opaque.rs:312`. Listing: `load_order_import.rs:564-576` (`plugin_files`), `byroredux/src/mod_roots.rs:63-77` (`top_level_files`), `byroredux/src/plugin_activation.rs:243-255` (`list_archives_in`)
- **Status**: NEW
- **Description**: the correct, bounded resolver sits in a script-request system module, which the plugin crate cannot reach, so the crate wrote its own. The copies differ: `find_case_insensitive` and `strings_table` try the exact spelling first (#6797, #4176); `find_ci` takes the first `read_dir` match, so with two case variants the pick depends on the filesystem. `find_case_insensitive` alone refuses `..` and drive prefixes (#7142), which matters only for untrusted input; `find_ci`'s inputs are fixed names. `list_archives_in` accepts any symlink, while the other two require `path.is_file()`.
- **Divergent history**: the exact-first fix (#6797/#4176) and the confinement fix (#7142) each live in some copies only. No reachable defect was shown for the copies without them, so LOW.
- **Suggested Fix**: add `byroredux_core::paths::{find_entry_ci(dir, name), find_path_ci(root, relative), files_with_extensions(dir, exts)}` beside `is_bare_component`; migrate the six production sites and let tests use the first.
- **Age**: `find_ci` 7a1eb8c64 (2026-11-23); `mod_roots` affaa0b8d and `plugin_activation` d497bc3e2 (2026-11-22). **Effort**: small.

### TD2-2026-11-28-07: four INI section walkers, and only one strips a UTF-8 BOM

- **Severity**: LOW
- **Dimension**: 2
- **Location**: `crates/scripting/src/mcm/helper/settings.rs:131-151` (`parse_ini`), `crates/plugin/src/mod_catalog.rs:224-242` (`ini_keys`), `crates/plugin/src/load_order_import.rs:205-216` (inside `mo2_directories`), `byroredux/src/game_ini.rs:41-60` (`ini_value`)
- **Status**: NEW
- **Description**: each re-does trim, `[section]` strip and `split_once('=')`. Their rules differ: `parse_ini` skips `;` and `#` and strips a BOM; `ini_keys` skips both comment marks; `ini_value` skips only `;`; `mo2_directories` skips neither explicitly and matches `[Settings]` case-sensitively.
- **Evidence**: U+FEFF is not Unicode `White_Space`, so `str::trim` keeps it. In a BOM-prefixed plugin-named INI (read at `byroredux/src/preflight.rs:317-318`), the first header fails `strip_prefix('[')` and its keys are reported as `/key` instead of `section/key`. The MCM Helper parser handles that input (test at `settings.rs:321`).
- **Divergent history**: the number guard (#6929) and BOM handling exist in one copy each.
- **Impact**: preflight misclassifies the first section of a BOM'd mod INI. Shipped default INIs and `ModOrganizer.ini` were not checked for a BOM.
- **Suggested Fix**: one `ini_entries(text) -> impl Iterator<Item = (section, key, value)>` in `byroredux-core` (BOM, both comment marks); the four callers keep their own filtering and case rules.
- **Age**: `load_order_import.rs` 7a1eb8c64 (2026-11-23); the others vary. **Effort**: small.

### TD2-2026-11-28-08: `PGRD` pathing added a third A* loop and a third reversed-order heap node

- **Severity**: LOW
- **Dimension**: 2
- **Location**: `byroredux/src/systems/pathgrid_path.rs:54-127` (`Scored`, `astar`); `byroredux/src/systems/navmesh_path.rs:365-487` (`ScoredCrossTileNode`, `astar_cross_tile_path`), `:523-620` (`ScoredNode`, `astar_triangle_path`)
- **Status**: NEW
- **Description**: all three run the same open heap, g-score, came-from, relax, and path reconstruction; only the neighbour source and node position differ. The second navmesh copy records that it was kept separate to avoid touching the tested first one. The new grid copy also differs in bookkeeping: stale-cost skip instead of a closed set, and no node tie-break in `Ord` (the navmesh nodes break ties by node "for deterministic tests").
- **Divergent history**: none found beyond those differences.
- **Suggested Fix**: `astar<N: Copy + Ord + Hash>(start, goal, position: impl Fn(N) -> Option<Vec3>, neighbours: impl FnMut(N, &mut Vec<N>)) -> Option<Vec<N>>` in a new `systems/astar.rs`, with one node type; the three become adapters. The existing route tests in both files cover it.
- **Age**: 0580afe57 (2026-11-18) for the third copy. **Effort**: small.

### TD2-2026-11-28-09: small residues next to existing helpers

- **Severity**: LOW
- **Dimension**: 2
- **Status**: NEW (the first bullet is a leftover of CLOSED #6965 / #6363; the second of CLOSED #5817)
- **Location and fix**:
  - `byroredux/src/interaction.rs:1168-1169` and `:1743-1744` hand-spell `items.iter().any(|s| s.base_form_id == key && s.count > 0)`. Use `Inventory::count_of(key) > 0` or `first_row_of(key).is_some()` (`crates/core/src/ecs/components/inventory.rs:144-157`). Both lines predate #6965 (88c23887b6 2026-09-25, d8255b2e24 2026-09-16), so that sweep missed them.
  - `byroredux/src/commands/plugins.rs:194-197` `parse_form_id` is body-for-body `commands::shared::parse_console_form_id` (`shared.rs:111-117`), whose doc says every FormID-shaped argument goes through it. New in 8846272352 (2026-11-22).
  - `menuxml_message.rs:58-64`, `menuxml_dialogue.rs:76-82` and `menuxml_rest.rs:85-91` repeat "compare signature, store it, `touch()`". Add `MenuDocument::changed(signature) -> bool` in `menuxml_document.rs`.
- **Divergent history**: none.
- **Effort**: trivial.

### TD3-2026-11-28-02: 21 doc blocks were moved onto the wrong item in this window, past the shared guard

- **Severity**: LOW (core review value: this class has recurred as #5809, #6064, #6136, #6268, #6373, #6454, #6585, #7236)
- **Dimension**: 3
- **Location**: table below
- **Status**: NEW (class previously fixed in #6373; these instances are new)
- **Age**: 2026-11-16 to 11-26 (commit per row). The 11-15 report said no spliced block existed among its window's items. **Effort**: small (comment-only moves)
- **Description**: An item inserted between a `///` block and its owner took the block. In each row the original item now has no doc comment at all, and its text sits on the new neighbour (often merged with the neighbour's own doc).
- **Evidence**: Method: for each changed `.rs` file, compare every uniquely named item's doc block at base and HEAD; list items that lost all of it while another item now holds its first line. I then read each pair. A rename (`select_authored_lod_quads`) and a deliberate doc deletion (`AudioWorld::queue_oneshot`) are excluded.

| Orphaned item (HEAD) | Its doc now sits on | Introduced |
|---|---|---|
| `byroredux/src/cli_args.rs:396` `the_equals_form_is_reported_rather_than_silently_dropped` | `a_renderer_option_in_the_equals_form_is_refused` :386 | 40e36a300 |
| `byroredux/src/hud.rs:551` `launch_hud` | `session_menu_assets` :536 | ad7bde431 |
| `byroredux/src/main.rs:1437` `leave_dialogue_page` | `leave_open_dialogue` :1420 | c6145732e |
| `byroredux/src/scaleform_hud.rs:621` `ScaleformHudDriver::tick` | `menu` :615 | 3ef0a2cb2 |
| `byroredux/src/scene.rs:86` `cornell_sun_mode` (12 lines) | `start_intent` :80 | 3244f79df |
| `byroredux/src/systems/script_requests.rs:423` `script_ui_request_system` | `script_menu_report` :409 | 1d003808d |
| `byroredux/src/texture_streamer.rs:360` `compute_wanted` (14 lines) | `material_map_handles` :339 | 0703305f4 |
| `crates/core/src/character/profile.rs:1017` `per_game_rule_rows_are_stated_on_every_profile` | `player_and_stealth_rule_rows_are_stated_on_every_profile` :980 | afaacfba1 |
| `crates/debug-server/src/registration.rs:672` `every_inspectable_component_is_registered` | `every_saved_scripting_and_physics_component_is_registered_or_excused` :601 | 27d9d768e |
| `crates/plugin/src/esm/cell/tests/cell.rs:490` `parse_cell_xcri_pairs_remap_and_keep_their_bake_hash` | `parse_cell_fo76_xcri_reads_its_wide_entries` :450 | 2a311b378 |
| `crates/plugin/src/esm/records/actor/mod.rs:99` `decode_ai_data` | `const OBLIVION_AIDT_LEN` :78 | 2a311b378 |
| `crates/plugin/src/esm/records/items.rs:1290` `parse_alch_for_game` | `const OBLIVION_ENIT_LEN` :1285 | 2a311b378 |
| `crates/plugin/src/esm/records/misc/magic.rs:846` `decode_efit` | `efit_min_len` :842 | 2a311b378 |
| `crates/plugin/src/esm/records/misc/magic.rs:2448` `parse_mgef_associated_item_sentinel_bypasses_the_remap` | `oblivion_mgef_assoc_item_is_remapped_only_when_it_names_a_form` :2409 | 2a311b378 |
| `crates/renderer/src/mesh.rs:2452` `rough_budget_geometry_rows_match_the_pool_caps` | `spaced` :2360 | 97284dbe6 |
| `crates/renderer/src/vulkan/context/build_and_upload_instances.rs:240` `BuildInstancesOutput` | `RigidHistory` :222 | b35f2881e |
| `crates/renderer/src/vulkan/context/resources.rs:1160` `fill_reuses_scratch_capacity_across_dirty_refills` | `a_tile_copy_that_never_reached_the_queue_re_arms_the_dirty_flag` :1082 | 2d691b1da |
| `crates/renderer/src/vulkan/texture.rs:49` `pub struct Texture` | `DdsRecording` :36 | 81e8e7f23 |
| `crates/sfmaterial/src/index.rs:1950` `mutable_chunks` | `at_the_index` :1943 | 91fd8ae70 |
| `crates/ui/src/player.rs:124` `shared_descriptors` (23 lines) | `static SHARED_DESCRIPTORS` :122 | 3ef0a2cb2 |
| `crates/ui/src/player.rs:768` `invoke_callback` | `path_op` :763 | 6b02f75d0 |

- **Impact**: Rustdoc states the wrong contract on both items, and regression-test rationale is attached to the wrong test.
- **Related**: TD3-2026-11-28-03; `no_doc_block_is_spliced_onto_the_wrong_item`. I did not run it. Its two rules (`spliced_doc_blocks`: a block that leads with a sibling's name, or the `fuses_two_docs` shape) are heuristics, so I infer from its being a committed gate that it passes on these.
- **Suggested Fix**: Move each block back, then add a diff-based gate (an item that loses its whole doc while a newly added item holds its first line). That is the check used here and it needs no prose heuristics.

### TD3-2026-11-28-03: 50 older doc blocks are still on the wrong item, including `Material`, `MeshRegistry`, `AudioWorld` and `CellLoadResult`

- **Severity**: LOW
- **Dimension**: 3
- **Location**: tables below (`orphan` <- `item now holding its doc`, HEAD line numbers)
- **Status**: NEW (the same class as TD3-02; these survived #6373, #6585 and the 11-15 sweep)
- **Age**: three introduction ranges below. The oldest range sampled starts 2026-06-01; I did not look earlier. **Effort**: medium (one comment-only commit per file)
- **Description**: Same defect and method as TD3-02. I read every pair; each orphan has no doc comment at HEAD. 50 is a lower bound: items that kept part of their doc, or did not exist at a sampled base, are not detected.
- **Evidence**:

Landed 2026-10-27 to 11-15 (18):
`byroredux/src/app_step.rs:2010` `the_save_drain_publishes_the_transition_flag_before_draining` <- `a_save_load_forgets_the_respawn_step_keys`;
`byroredux/src/cell_loader/lod_bands.rs:132` `tree_load_cells` <- `object_ring_cells`;
`byroredux/src/cell_loader/object_lod.rs:1515` `object_lod_scheme_table` <- `holed_triangles_are_dropped_by_the_cell_their_centroid_is_in`;
`byroredux/src/commands/scene.rs:466` `ExposureCommand` <- `FogHazeCommand`;
`byroredux/src/commands/scene.rs:1077` `ScriptActivateCommand` <- `ActorWhereCommand` (22 lines);
`byroredux/src/save_io/commands.rs:629` `execute_pending_player_save_actions` <- `MAX_SAVE_DEFERRALS`;
`byroredux/src/systems/navmesh_path.rs:238` `triangle_edge_index_pairs` <- `EDGE_LINK_FLAGS`;
`byroredux/src/systems/projectiles.rs:609` `resolve_actor` <- `scripted_hit_target`;
`crates/audio/src/world.rs:203` `AudioWorld` <- `MovieHold`;
`crates/plugin/src/esm/records/index.rs:1853` `batched_info_fold_matches_the_one_at_a_time_fold` <- `the_first_established_weekday_origin_survives_a_merge`;
`crates/renderer/src/mesh.rs:278` `MeshRegistry` <- `uv_texel_density`;
`crates/renderer/src/mesh.rs:1282` `drop_mesh` <- `local_bound`;
`crates/renderer/src/texture_registry/mod.rs:36` `mod lookup` <- `mod budget`;
`crates/renderer/src/vulkan/context/draw.rs:845` `draw_frame_body` <- `draw_source`;
`crates/renderer/src/vulkan/context/frame_params.rs:89` `is_camera_cut` <- `RT_SEED_STRIDE`;
`crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs:8248` `groundcover_affinity_composes_the_base_in_diffuse_loop_order` <- `groundcover_grass_colour_composes_in_splat_lane_order`;
`crates/scripting/src/form_lists.rs:92` `forms_of` <- `base_is_in_list`;
`crates/scripting/src/obscript_quests.rs:1188` `mod host_tests` <- `register_saved`.

Landed 2026-09-01 to 10-27 (16):
`byroredux/src/cell_loader/load.rs:200` `apply_interior_cell_lighting` <- `cell_image_space`;
`byroredux/src/render/lights.rs:818` `collect_lights_sorts_point_lights_brightest_first` <- `light_history_identity_survives_animated_priority_reordering`;
`byroredux/src/systems/particle.rs:937` `apply_emitter_overlays_applies_color_rate_size_and_force_fields` <- `every_overlay_parameter_reaches_the_preset`;
`crates/bsa/src/archive/tests.rs:692` `malicious_bsa_folder_count_u32_max_rejected` <- `declared_file_count_without_folder_records_reserves_nothing`;
`crates/bsa/src/ba2.rs:2608` `malicious_file_count_u32_max_rejected_before_allocation` <- `truncated_record_table_names_the_record_and_declared_count`;
`crates/nif/src/import/mesh/skin.rs:491` `extract_skin_bs_geometry` <- `skin_attach_bone_names`;
`crates/pex/src/decompile/lower.rs:560` `decompile_script` <- `is_auto_state`;
`crates/plugin/src/esm/cell/support.rs:556` `parse_ltex_group` <- `LtexTables`;
`crates/plugin/src/esm/records/index.rs:1624` `merge_from` <- `prune_deleted_records`;
`crates/renderer/src/vulkan/acceleration/blas_skinned.rs:701` `should_rebuild_skinned_blas` <- `reset_skinned_blas_refit_count`;
`crates/renderer/src/vulkan/bloom.rs:128` `BLOOM_MIP_COUNT` <- `BLOOM_BYTES_PER_PIXEL_X1024`;
`crates/renderer/src/vulkan/context/helpers.rs:147` `find_depth_format` <- `DEPTH_BYTES_PER_PIXEL`;
`crates/renderer/src/vulkan/gbuffer.rs:52` `NORMAL_FORMAT` <- `GBUFFER_BYTES_PER_PIXEL`;
`crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs:3198` `normalize_ident` <- `the_specular_aa_filter_is_evaluated_outside_the_per_light_loop`;
`crates/renderer/src/vulkan/skin_compute.rs:1556` `should_evict_keeps_active_slot` <- `live_slots_are_refreshed_and_despawned_slots_age_out`;
`crates/renderer/src/vulkan/taa.rs:87` `HISTORY_FORMAT` <- `TAA_BYTES_PER_PIXEL`.

Landed 2026-06-01 to 09-01 (16; several from the 32ec26bf4 parameter-struct clippy pass):
`byroredux/src/anim_convert.rs:557` `convert_nif_clip` <- `sanitized_clip_frequency`;
`byroredux/src/cell_loader/load.rs:96` `CellLoadResult` <- `CellLoadPhaseTimings`;
`byroredux/src/cell_loader/load.rs:401` `load_cell_with_masters` <- `validate_cell_loadable`;
`byroredux/src/cell_loader/spawn.rs:629` `light_radius_or_default` <- `placement_is_disabled`;
`byroredux/src/cell_loader/spawn.rs:681` `spawn_placed_instances` <- `stamp_attach_components`;
`byroredux/src/systems/character.rs:1212` `toggle_player_mode` <- `snap_character_body_to_camera`;
`byroredux/tests/skinning_e2e.rs:221` `run_skinning_invariant` <- `SKINNING_BIND_POSE_EPSILON`;
`crates/core/src/ecs/components/material.rs:90` `struct Material` <- `DEFAULT_GLASS_REFRACTION_SCALE`;
`crates/nif/src/anim/channel.rs:183` `resolve_color_keys_at` <- `static_color_pose`;
`crates/physics/src/components.rs:191` `HUMAN` <- `MAX_FRAME_DT`;
`crates/plugin/src/esm/records/common.rs:323` `find_sub` <- `remap_fid`;
`crates/renderer/src/vulkan/context/helpers.rs:510` `create_main_framebuffers` <- `GBufferViews`;
`crates/renderer/src/vulkan/pipeline.rs:818` `create_blend_pipeline` <- `BlendPipelineCtx`;
`crates/renderer/src/vulkan/skin_compute.rs:411` `SkinComputePipeline` <- `SkinDispatchBuffers`;
`crates/renderer/src/vulkan/skin_compute.rs:1072` `SkinPaletteComputePipeline` <- `PaletteDispatchBuffers`;
`crates/renderer/src/vulkan/swapchain.rs:38` `create_swapchain` <- `SwapchainSurfaceCtx`.

- **Impact**: Core types (`Material`, `MeshRegistry`, `AudioWorld`, `CellLoadResult`, both skin pipelines) render no doc, and an unrelated helper renders theirs.
- **Related**: TD3-2026-11-28-02
- **Suggested Fix**: Publish together with TD3-02 as one issue with a checklist; move blocks only, one file per commit.

### TD3-2026-11-28-04: Docs and comments still say the engine cannot decode xWMA and Skyrim / FO4 music does not play

- **Severity**: LOW (promotion candidate: `feature-matrix.md` is the status floor)
- **Dimension**: 3
- **Location**: `docs/feature-matrix.md:175`; `crates/scripting/src/fragment/vm/interp.rs:1340-1343`; `docs/engine/scripting.md:2048-2050`; `byroredux/src/systems/combat_anim.rs:39-40`; `docs/engine/p2-combat-anim-sound-fixture.md:73-75`; `crates/plugin/tests/parse_real_esm.rs:738-739`
- **Status**: NEW
- **Age**: matrix row 04a6f84ba5 (2026-11-14); superseded 11-24/25 (659705479, 0ee86586a). **Effort**: small
- **Description**: Decoder and music stack shipped.
- **Evidence**: Stale: "✗ the tracks ship as xWMA (`.xwm`), which the streaming path cannot decode ... nothing plays"; "There is no music player (the music is xWMA, which the engine cannot decode)"; "no decoder, and the gate doesn't need it". Contradiction: `crates/audio/src/cache.rs:38-46` decodes through `byroredux_xwma::Decoder`; ROADMAP's compatibility matrix says "Authored location and battle music plays (xWMA)" for Skyrim SE and FO4; README line 46 agrees; the same matrix's voice row says xWMA decodes in process. The matrix's decode row (`BSA sound decode (WAV, OGG Vorbis, MP3, FLAC)`) also omits it.
- **Impact**: The status floor tells an audit that two games have no music. The `MusicType.Add/Remove` no-op is justified by a reason that is no longer true.
- **Related**: #7411, #7416 (open, remaining music behaviour), #3816
- **Suggested Fix**: Mark the row partial and point at `music.md` and #7416. Rewrite the no-op rationale to the real reason (or file the gap), and drop the "no decoder" clauses.

### TD3-2026-11-28-05: `feature-matrix.md` contradicts itself on MCM, CHARAL leveling and regen, native HUD, and AI procedure count

- **Severity**: LOW (promotion candidate: status floor)
- **Dimension**: 3
- **Location**: `docs/feature-matrix.md:382,422` vs `:220`; `:354-363` vs `:308-309`; `:290` vs `:269`; `:96`
- **Status**: NEW (same class as closed #6374, #6161)
- **Age**: CHARAL prose 801083125 (10-17) and 68f200ec42 (10-26); MCM rows 11-23 (693081ef18, two lines after e01ca71f02 the same day). **Effort**: small
- **Evidence**:
  - MCM: `:382` "the page has no data source yet" and `:422` "the page exists but shows nothing until the model feeds it". `:220` says three front ends are built on one page "fed from `McmHost` by `byroredux/src/mcm_page.rs`"; that file reads `McmHost` at `:25`.
  - Leveling: `:354-355` "Oblivion, FO76 and Starfield still have no live leveling path". `:308` says Oblivion has skill-use leveling; `skill_use_emit::oblivion_level_system` is scheduled at `boot/schedule/late/scripted_combat.rs:95`.
  - Regen: `:359-363` "live for FO3/FNV Action Points only ... the Fatigue/Magicka lanes are inert everywhere". `:309` and the gap table say they are live on Oblivion (#7197); `crates/core/src/character/regen.rs:37` has `build_tes_pool_regen` install them.
  - HUD: `:290` "general HUD bars and quest-objective presentation remain open". `:269` marks P3 closed with "Native HUD bars / crosshair / interaction prompts / notifications / objective text".
  - AI: `:96` "10 of ~17 `PACK` procedures have a runtime", then the same section adds Flee, UseWeapon, UseItemAt, Find, Accompany and Ambush. README says fourteen.
- **Impact**: A reader can quote either answer.
- **Suggested Fix**: Delete the older sentence in each pair; replace the typed procedure count with a pointer to ROADMAP's M42 row.

### TD3-2026-11-28-06: Shipped Find, dialogue and volumetric work is still listed as open, including in `find_package.rs`'s own module doc

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `byroredux/src/systems/find_package.rs:17-19,38-39`; `docs/feature-matrix.md:412,246,53`
- **Status**: NEW
- **Age**: module doc fcd1cce4a5 (10-24), superseded by 80e21e86a (11-08) and 8be22be31 (11-09). **Effort**: trivial to small
- **Evidence**:
  - Module doc: "Only the kinds the item records can classify: Ammo (13), Alchemy (17) and Food (18...)" and "neither are flora, furniture or the other object types". The same file's `item_kind` (`:80-104`) returns Armor, Book, Ingredient, Misc, Weapon, Key, Apparatus, Flora, Furniture and Container.
  - Gap row `:412`: "NPCs cast spells; find flora/furniture targets". ROADMAP M42: Find "seats on furniture, activates flora and hunts actor classes".
  - Dialogue row `:246`: "single-level topic selection ... full tree + dialogue UI open". `docs/engine/dialogue-trees.md` lists linked and blocking branches as modelled and phases G, L, F and V as landed; ROADMAP M48 says Skyrim and New Vegas conversations run on the games' dialogue menus.
  - Volumetrics `:53`: "REGN-driven per-cell density and god-ray light shafts remain open". `docs/prd/volumetric-lighting.md` §3 rows 2 and 10 mark exterior sun in-scatter and region weather tables "Shipped" (VLM-SH-011 met 11-27). What is still open there is different (rows 7 and 16, and the authored god-ray profiles' feed into the medium).
- **Suggested Fix**: Rewrite the Find scope paragraphs from `item_kind`; update the three rows to the open items the PRDs and ROADMAP name.

### TD3-2026-11-28-07: Design-doc status headers say "proposed" or "nothing built" for built work

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `docs/engine/door-runtime.md:3`; `docs/engine/mcm-host.md:3-5`; `docs/engine/xwma-decoding.md:3`; `docs/engine/index.md:21,24,34,72,103,126`
- **Status**: NEW
- **Age**: 2026-08-23 to 11-24 (headers written before the work landed). **Effort**: trivial
- **Evidence**:
  - `door-runtime.md:3` "Nothing here is built yet." Its own §5 marks most Phase 1 rows "built".
  - `mcm-host.md`: "Slices 1 and 2 are built" and, two lines later, "Nothing here is built." `feature-matrix.md:220` records slices through 5. `index.md:103` says only slice 1.
  - `xwma-decoding.md:3` and `index.md:24`: "PROPOSED". The decoder is `crates/xwma`.
  - `index.md:34`: Penumbra-Aware Shadow Filter "PROPOSED"; the doc's line 3 says "IMPLEMENTED (2026-11-05, #6603)".
  - `index.md:126`: Launcher "PROPOSED", with "boot-request, game-detect, byro-launcher (all planned)". All three exist, and `launcher.md:3` records P1 to P3 landed.
  - `index.md:21` and `navmesh-pathfinding.md:3`: "PROPOSED ... No code lands from this document". `systems/navmesh_path.rs:676` has `path_from_resident_tiles`, and `npc-spawn-ai-packages.md` records it as routing the locomotion procedures since 08-23.
  - `index.md:72`: Door Runtime "DESIGN (Phase 0)".
- **Suggested Fix**: Update each header and index row to BUILT or PARTIAL with the open slice named. A small test could require each index status word to match the target's status line.

### TD3-2026-11-28-08: ROADMAP.md: stale M-LIGHT phase, two crates missing from the Crate Map, one item now tracked

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `ROADMAP.md:327`, `:652`, `:760` onward
- **Status**: NEW (the Crate Map part recurs closed #5602)
- **Age**: M-LIGHT row a2f3e9b69f (11-20); `crates/xwma` 04c6eef82 (11-24). **Effort**: trivial
- **Evidence**:
  - `:327` "Phases 0–3 closed." The same file's Lighting fidelity section says "L3 sky IBL S3 (Phase 4 exit, A6 and A17, rev 50)"; README says "Phases 0–4"; the PRD says "Phase 4 closed in rev 50".
  - Crate Map has no row for `byroredux-xwma` or `byroredux-terrain-height` (checked every `crates/*` and the four member tools; only these two are absent). Project Stats counts 35 crates.
  - `:650-652` ends "a disabled actor still waits for a load (*tracked here only*)". #7465 (open) now tracks the enable half.
  - Note: the line-ceiling guard leaves no headroom (799 of 800), so two new rows need a trim.
- **Suggested Fix**: "Phases 0–4"; add the two rows; cite #7465 for the actor half.

### TD3-2026-11-28-09: README still calls weapon selection and the visible player mesh follow-up work

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `README.md:91-92`
- **Status**: NEW
- **Age**: 09682c71b1 (2026-08-15). **Effort**: trivial (README is at its 600-line ceiling; shorten, do not add)
- **Evidence**: "Weapon selection and visible player-mesh attachment remain follow-up work." `crates/native-ui/src/game_menu.rs:716-717` offers "Right hand" and "Left hand" equip actions (`InventoryAction::{ToggleEquip, EquipLeft}`), and `feature-matrix.md:290` records the visible player mesh as shipped.
- **Suggested Fix**: Delete the sentence.

### TD3-2026-11-28-10: `dependencies.md` and `architecture.md` dependency lists disagree with the manifests again

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `docs/engine/dependencies.md:7-12`, external table `:23` onward, `:164`; `docs/engine/architecture.md:239-277`
- **Status**: NEW (follow-on to closed #6969; its guard checks only that a row or tree entry exists)
- **Age**: `video` gained `core` in b08c28ebb (11-21); pin moved to 1.100.0 on 11-14. **Effort**: small
- **Evidence** (compared with every member `Cargo.toml`):
  - Internal table: among runtime edges only `byroredux-video` is wrong ("bink2, binkaudio"; it also depends on `byroredux-core`). The dev-only notes for `spt` (omits menuxml, plugin) and `plugin` (omits spt) are also incomplete.
  - `architecture.md:242` says the edge graph is "verified against each crate's `Cargo.toml`". It has no node for `xwma`, `video`, `bink2`, `binkaudio`, `sdk`, `mod-runtime`, `menuxml`, `terrain-height`, `boot-request`, `game-detect` or `settings-io`; `plugin -> core` omits bsa and sdk; `scripting` omits hkx, sdk and optional save; `audio` omits xwma; `debug-server` omits scripting; `debug-ui` omits sdk; the binary list omits about ten crates.
  - External "Used by" column: `toml` lists byroredux (it does not use it) and omits boot-request, game-detect, settings-io; `flate2` lists plugin (dev only) and omits ui; `anyhow` lists debug-ui (no longer); `winit` omits byro-launcher; `rustc-hash` omits physics and scripting; `ash` lists fsr3-sys and byroredux (both dev only) and omits byro-launcher.
  - Absent from both the external table and the per-crate notes: `symphonia` (audio), `mercs2_bink` (video), `toml_edit`, `eframe`, `rfd`, `nvml-wrapper`.
  - The header says releases "fit the pinned 1.96.0 toolchain"; `rust-toolchain.toml` pins 1.100.0 (the sentence is dated 10-10 but reads as current).
- **Suggested Fix**: Fix the one table row; replace the ASCII edge graph with a link to that table; extend the #6969 guard to compare row contents with the manifests.

### TD3-2026-11-28-11: The Oblivion damage capture and `combat.rs` module doc describe deleted functions and a closed question

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `docs/engine/charal-oblivion-ruleset.md:483-492,532,550`; `crates/core/src/combat.rs:17-28`
- **Status**: NEW
- **Age**: functions removed by 12189f685 (2026-11-22, #7199). **Effort**: trivial
- **Evidence**: The capture says "BUILT ... as `oblivion_weapon_damage_multiplier`", "`combat::oblivion_hand_to_hand_damage(strength, skill, luck)`", "`combat::modified_skill(skill, luck)`" and "no attack-resolution system exists yet to wire it into". Code now has methods on `OblivionDamageSettings` (`combat.rs:152,165,197`), and `byroredux/src/combat.rs` resolves attacks. The module doc calls "the open design question tracked by #2962" unresolved and "zero-caller state"; #2962 is closed.
- **Suggested Fix**: Name the `OblivionDamageSettings` methods; reduce the module doc to who calls what today.

### TD3-2026-11-28-12: Comments name a renamed function, a replaced diagnostic and a closed deferral

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `byroredux/src/cell_loader/references/synth_child.rs:927`; `byroredux/src/boot/schedule/update/interaction_and_crime/container_loot.rs:24`; `byroredux/src/asset_provider/tests/archive_precedence.rs:3`; `byroredux/src/cell_loader/refr.rs:253-255`
- **Status**: NEW
- **Age**: 250a5ba67 (11-20), ae0a768f7 (11-23); the refr.rs text dates from 593ab134bc (08-13). **Effort**: trivial
- **Evidence**:
  - `inventory::theft_owner` (two sites): the function is `foreign_owner` (`inventory/loot.rs`).
  - "`count_shadowed_entries` (the shadow-count diagnostic) is exercised directly": the test of that name calls `ArchiveSet::count_shadowed`.
  - "`.mat` arm (`is_pbr`-only today, pending #2359 Phase 2)": #2359 is closed, and `asset_provider/material/merge.rs:290-387` forwards CDB roughness, metalness and opacity. The surrounding claim that the REFR path lacks the arm was not re-checked.
- **Suggested Fix**: Rename the references; restate the refr.rs parity gap against today's merge arm.

### TD3-2026-11-28-13: History-narrating comments (#6719 rule) are concentrated in two more files

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `byroredux/src/systems/weather.rs`, `crates/nif/src/import/material/mod.rs`
- **Status**: NEW (the #6719 rule; the 11-15 batch, #6974, covered three other files)
- **Age**: older than the window, in files touched during it. **Effort**: small per file, comment-only diffs
- **Evidence**: A narrow phrase match ("Pre-#N", "Pre-fix", "used to" plus a verb, "before #N / the fix", "the first fix", "was replaced") hits 48 comment lines in `weather.rs` and 27 in `material/mod.rs`, test modules included. Examples: `weather.rs:45` "Pre-#1012 the arc was hardcoded", `:97` "This doc used to *assert* the coupling", `:736` "Pre-#463 the breakpoints were hardcoded"; `material/mod.rs:294` "Pre-#441 we tested `flags_1 & 0x1000`".
- **Suggested Fix**: Rewrite per file to the current rule plus the issue number, after checking for tests that pin comment text. No bulk sweep.

### TD4-2026-11-28-01: `audit-parsers` still says FaceGen `.tri` has no consumer and tells auditors to re-file only if that changes; it changed

- **Severity**: LOW
- **Dimension**: 4 (Audit-Finding Rot)
- **Location**: `.claude/commands/audit-parsers/SKILL.md:18` and `:95`
- **Status**: NEW
- **Age**: line 95 dates from a43b19603; falsified by 2df22df96 (2026-11-28 20:31), 23 minutes after the sync 18b998998 (20:08)
- **Effort**: trivial
- **Description**: A "known, do not re-file" statement is now false, and the format table lists neither the new `.lip` reader nor the new `.tri` consumer. Both are decoders of untrusted archive bytes that this audit owns.
- **Evidence**: Line 95: "FaceGen `.egt` / `.tri` have no consumer ... only EGM reaches `apply_morphs`. Re-file only if that claim changes." Line 18: "`crates/facegen/src/` | `.egm` / `.egt` / `.tri` | `byroredux/src/npc_spawn/resumable/runtime.rs` (EGM only)".
  Measured: `byroredux/src/npc_spawn/resumable/runtime.rs:1180` calls `byroredux_facegen::tri::TriSpeech::parse` (`crates/facegen/src/tri.rs:120`); `byroredux/src/systems/dialogue_face.rs:63` calls `FnvLip::parse` (`crates/facegen/src/lip.rs:24`, a zero-run decompressor, new in 2df22df96). `crates/facegen/src/lib.rs` now says "The classic Fallout dialogue path uses the speech difference morphs from `tri::TriSpeech`". `.egt` still has no compositor.
- **Impact**: A parser audit that follows the line treats `.tri` as dead decode and can skip the bounds review of two live readers.
- **Related**: The shared checkout had uncommitted edits to `lip.rs` and `dialogue_face.rs` at conversation start. They were not read; line numbers above are from the snapshot.
- **Suggested Fix**: Narrow line 95 to `.egt`. In the table, add `.lip` and name `TriSpeech::parse` -> `runtime.rs` and `FnvLip::parse` -> `systems/dialogue_face.rs`.

### TD4-2026-11-28-02: `audit-save`'s determinism bullet cites the deleted `PersistentReferenceStates::pair_rows` as emitting hash order; its replacement sorts

- **Severity**: LOW
- **Dimension**: 4
- **Location**: `.claude/commands/audit-save/SKILL.md:186-189`
- **Status**: NEW (closed #4748 is the doc fix that the bullet cites, not this drift)
- **Age**: text from ecd30d6d9 (2026-10-10). Sorted serialization arrived in 278886579 (2026-11-15); `pair_rows` was removed in 01d390583 (2026-11-17)
- **Effort**: trivial
- **Description**: The auditor is told that a type emits hash-iteration order through an adapter that no longer exists.
- **Evidence**: Skill: "`ReferenceLockState` and `PersistentReferenceStates::pair_rows` all emit hash-iteration order". Measured: `git grep pair_rows` finds one hit in code files, a comment at `byroredux/src/save_io/serde_default_guard_tests.rs:1357` saying the types "lost their dead `Serialize` / `Deserialize` derives and the `pair_rows` adapter". `save_parked` (`byroredux/src/cell_loader/reference_state.rs:234-251`) runs `rows.sort_by_key(|(pair, _)| (pair.plugin, pair.local.0))` and the same sort on `scripts`.
- **Impact**: The determinism checklist is wrong for the largest saved resource in the list. A reader could also accept an unsorted regression there as documented behaviour.
- **Suggested Fix**: Drop `pair_rows` from the list. State that the parked store is sorted by `(plugin, local)` in `save_parked`. I checked row order only, not maps nested inside a row, and not the other types in the bullet.

### TD4-2026-11-28-03: `audit-ui` names the removed field `bench_ui_ns`, and the gate's blanket `bench_*` skip hides it

- **Severity**: LOW
- **Dimension**: 4
- **Location**: `.claude/commands/audit-ui/SKILL.md:123`; `.claude/commands/_audit-validate.sh` (symbol filter, the `bench_*` arm)
- **Status**: NEW
- **Age**: 866c935c7 (2026-11-05, closed #6693) renamed the field
- **Effort**: trivial
- **Description**: The skill symbol is stale. The gate cannot report it because it skips every `bench_*` token as a "baseline TSV column".
- **Evidence**: Skill: "Per-frame cost is timed into `bench_ui_ns`". Measured: `git grep bench_ui_ns` matches only this skill line, `.claude/issues/6693/ISSUE.md` and an old report. The live field is `BenchState::ui_ns` (`byroredux/src/bench_state.rs:86`), written as `self.bench.ui_ns +=` at `byroredux/src/app_frame.rs:674`. The filter line is `[[ "$sym" == bench_* || "$sym" == light_count_* ]] && continue   # baseline TSV columns`, although the corpus already includes `*.tsv` and `*.sh`.
- **Impact**: Any renamed `bench_` symbol in a skill passes the "fatal" gate. In my sample the other `bench_*` citations that I traced still resolve (`bench_frame_max_ms` is in `capture.sh`).
- **Suggested Fix**: Write `BenchState::ui_ns`. Replace the `bench_*` pattern with the exact column names that are absent from the corpus, if any remain.

### TD4-2026-11-28-04: `audit-scripting` cites `DeferredEffects::awaits_movie`; the gate never checks qualified `A::b` spans

- **Severity**: LOW
- **Dimension**: 4
- **Location**: `.claude/commands/audit-scripting/SKILL.md:463`; `.claude/commands/_audit-validate.sh` (symbol pass 1/2 and the attribution block)
- **Status**: NEW
- **Age**: text from 922072af8 (2026-11-14)
- **Effort**: trivial for the name; small for the gate
- **Description**: No type is called `DeferredEffects`. The gate let it through because both symbol passes read only a span that is one bare identifier (or `IDENT =`).
- **Evidence**: Skill: "the VM sets `DeferredEffects::awaits_movie`". Measured: the field is `DeferredFragmentEffects::awaits_movie` (`crates/scripting/src/fragment/effects/deferred.rs:62`), and `DeferredEffects` appears in no code file. Pass 1 is ``grep -rhoE '`[A-Za-z][A-Za-z0-9_]{6,}`'``. The attribution block says "An identifier found nowhere is left to the symbol advisory above", but that advisory never sees a `::` span. TD4-02's `PersistentReferenceStates::pair_rows` passed the same way (and its leaf also survives in a comment, which the corpus counts).
- **Impact**: Qualified names, a common citation form in these skills, can rot without any gate signal.
- **Suggested Fix**: Fix the name. Have the gate split `A::b` spans and check each repo-owned segment, with a small allowlist for external ones (`NiKFMTool`, `PscCoder`, `SpatialTrackHandle::set_send`). My one-off scan of such spans, matched against comment-stripped code, flagged few real candidates: these two, plus wildcard test names that do resolve and external or historical names.

### TD4-2026-11-28-05: `audit-speedtree` says the tree-size source question has no tracking issue; #7459 now tracks it

- **Severity**: LOW
- **Dimension**: 4
- **Location**: `.claude/commands/audit-speedtree/SKILL.md:158-162`
- **Status**: NEW
- **Age**: text from ecd30d6d9 (2026-10-10); falsified when #7459 was filed (2026-11-28 22:00 UTC, before the 18b998998 sync)
- **Effort**: trivial
- **Description**: A "no tracking issue" statement missed the issue filed with the SpeedTree geometry PRD.
- **Evidence**: Skill: "whether Oblivion should size from BNAM or MODB is an unanswered format question with no tracking issue (#3740 closed 2026-08-31 for its comment half only...)". Measured: #7459 is OPEN, "SpeedTree geometry: settle which size fixes a tree's world height (TREE-GEN-008)". Its body weighs the definition size, `BNAM`, `OBND` and `MODB`, and reports that Oblivion `MODB` equals a function of `BNAM` in 132 of 142 records. The same skill already cites the PRD and #7445-#7451 at lines 32-35. The precedence it states (`image_framed_size` first, then OBND, BNAM, MODB, default) matches `crates/spt/src/import/mod.rs:307-352`.
- **Impact**: An auditor with new evidence would file a duplicate instead of adding to #7459.
- **Suggested Fix**: Point the sentence at #7459. Keep "a finding needs a source".

### TD4-2026-11-28-06: the Dimension 1 helper `prod_loc.sh` counts several kinds of test-only code as production

- **Severity**: LOW
- **Dimension**: 4 (audit tooling and baseline; the Dim 1 lead, confirmed and widened)
- **Location**: `.claude/commands/audit-tech-debt/prod_loc.sh` (the path `case` and the `cfg` regex); claim at `.claude/commands/audit-tech-debt/SKILL.md:67-69`
- **Status**: NEW
- **Age**: the `any(test, feature = "test-support")` case since 7f4f32c72 (2026-11-15, #6951); the test-directory case since at least bd45caa4c (2026-05-14)
- **Effort**: small
- **Description**: The skill says the helper reports 0 for pure-test files and removes test-gated items. Three shapes escape. (a) The awk matches only `#[cfg(test…` and `#[cfg(all(test…`, so `#[cfg(any(test, feature = "test-support"))]` is counted. (b) The path filter is `*/tests/*|*tests.rs`, so files under `*_tests/` directories whose own names do not end in `tests.rs` are counted. (c) Files gated by their parent (`#[cfg(test)] mod x;`) with other names are counted.
- **Evidence** (measured; self-test prints "ok"):
  - (a) `crates/sfmaterial/src/index.rs`: `prod_loc` = 1784. A scratch copy with only the line-1152 attribute rewritten to `#[cfg(test)]` reads 1152, so the figure is 55% high. The module comment says it "never ships in the library", and the only enabler outside tests is the bin's dev-dependency (`byroredux/Cargo.toml:83`). `sfmaterial/src/lib.rs:76` has the same attribute (small).
  - (b) 16 files under `crates/nif/src/blocks/{dispatch_tests,shader_tests}/` read non-zero, 8,240 "production" lines in total; the largest is `dispatch_tests/nodes.rs` at 1098. Both directories are declared under `#[cfg(test)]`.
  - (c) `byroredux/src/acquisition_scan.rs` reads 633 (`#[cfg(test)] mod acquisition_scan;`, `main.rs:12-13`); `crates/plugin/src/esm/records/test_support.rs` reads 47. The two `source_scan.rs` copies in renderer and physics read 29 and 8.
  - The other `cfg(any(..))` sites, `any(debug_assertions, test)` and `any(test, feature = "debug-server")`, do ship in some builds and are counted correctly.
- **Impact**: No current ">2000" count changes. `sfmaterial/index.rs` sits 16 lines under the 1800 band while shipping about 1150. A test file in these shapes that grows past 2000 would be filed as a production finding.
- **Related**: #6951 (closed) moved the fixtures behind the feature; the helper was not taught the new gate.
- **Suggested Fix**: Match `any(test, feature = "test-support")` explicitly, not every `any(test, ..)`, because the `debug-server` form ships. Add `*_tests/*` to the zero arm. Either list the parent-gated files or state the limit in the header. Add one self-test fixture for each.

### TD5-2026-11-28-01: the variable-stride bone-palette debt still points at shipped M29.5 and closed #1135 / #1794; no open issue owns it

- **Severity**: LOW
- **Dimension**: 5 - Stale Markers
- **Location**: `crates/core/src/ecs/components/skinned_mesh.rs:49-51`; `crates/renderer/src/vulkan/scene_buffer/constants.rs:65-69`; `crates/renderer/src/vulkan/context/mod.rs:51-52`; `crates/renderer/src/vulkan/scene_buffer/upload.rs:336-338`; related log text with no number at `crates/core/src/ecs/resources/skin_slot_pool.rs:180`
- **Status**: NEW (#1794, CLOSED 2026-07-03, raised exactly this and asked for a live issue; its fix c7c1fe1d2 covered only the CPU refill)
- **Age**: 835793c713 (2026-05-17), a3c2836a6e (2026-05-28); both older than 6 months or within days of it. **Effort**: trivial
- **Description**: Three doc comments call variable-stride packing "M29.5" the proper structural fix "until that lands". ROADMAP.md:488 lists M29.5 (GPU bone-palette compute, Session 40) as done, and it did not include packing. `skinned_mesh.rs` also says the waste is "tracked at #1135" (CLOSED). `upload.rs` calls the full-slot copy "the separate #1794 remainder" (CLOSED). #1794's body says "no live tracker owns the packing work", and none was filed.
- **Evidence**: `skinned_mesh.rs:49` "Variable-stride packing (M29.5 GPU palette dispatch) is the proper fix for the per-mesh padding waste tracked at #1135". `gh issue view 1135` and `1794` are both CLOSED. A search of all issue states for "variable-stride bone palette" returns #1794, #1135, #1094 and #1284, all CLOSED.
- **Impact**: A reader assumes the work is scheduled or already shipped. The skinning cap (`MAX_TOTAL_BONES` / `MAX_BONES_PER_MESH`) is the documented limit that has already been raised several times.
- **Related**: #1135, #1794, #1284, #3665.
- **Suggested Fix**: File one open issue for the packing work (or record it as declined) and re-point the four comments at it. Drop the "M29.5" label.

### TD5-2026-11-28-02: `#2440 tracks that gap` names an issue closed by documentation only; the cell-path `SkinnedMesh` gap is still open with no tracker

- **Severity**: LOW
- **Dimension**: 5 - Stale Markers
- **Location**: `byroredux/src/cell_loader/spawn/mesh_instance.rs:1198-1208` (also `:1455-1458`, `:1565-1577`, assert text near `:1604`); `byroredux/src/scene/nif_loader.rs:1437-1442`; `docs/engine/nifal.md:208-248`
- **Status**: NEW
- **Age**: d689e0c04d (2026-09-20), written six weeks after #2440 closed (2026-08-09). **Effort**: trivial for the marker; the gap itself is large
- **Description**: The comment says "This cell path attaches no `SkinnedMesh` (#2440 tracks that gap) ... when #2440 lands a cell-path `SkinnedMesh`, call it there too." #2440 is CLOSED. Its fix (dc4d738e) only documented the gap in nifal.md ("Not fixed inline"). The gap is still real at HEAD: the only production `SkinnedMesh` construction with bones is `scene/nif_loader.rs:1820`. The other `new_with_global` hits in `render/skinned.rs`, `systems/bounds.rs` and `npc_spawn/resumable/runtime.rs:453` are under `#[cfg(test)]`. nifal.md says cell-placed skinned REFRs (Skyrim / FO4 banners, chains, hanging statics) render frozen in bind pose.
- **Evidence**: `grep -rn 'SkinnedMesh::new\|insert(.*SkinnedMesh' byroredux/src`; `git log -1 dc4d738e` ("documented the gap explicitly in nifal.md ... rather than attempting a rushed cell-loader architecture change"); open-issue searches for "SkinnedMesh cell loader" and "bind pose cell-placed skinned" return nothing.
- **Impact**: A visible content gap has no open owner, and the source says it has one.
- **Related**: #2440, #4399, #3231. nifal correctness itself belongs to /audit-nifal.
- **Suggested Fix**: Open a new issue for the cell-path skinning gap and re-point the comments and nifal.md at it.

### TD5-2026-11-28-03: cell-streaming comments still name closed EX-series issues as pending work

- **Severity**: LOW
- **Dimension**: 5 - Stale Markers
- **Location**: `byroredux/src/cell_loader/navm_boundary_soak_tests.rs:11-27`; `crates/plugin/src/esm/records/misc/world/navigation.rs:437-443`; `byroredux/src/cell_loader/transition.rs:33-36`; contradicting doc at `byroredux/src/systems/navmesh_path.rs:15-20`
- **Status**: NEW
- **Age**: 2026-08-22 (transition.rs, e3c956b6ba), 2026-09-07 (soak header, bf3105f6af); the navigation.rs text moved in 11a20095b. **Effort**: small
- **Description**:
  1. The soak-harness header says #3299 "is still open", that actor suspend / resume is "*Not landed*", that `unload_cell_inner` despawns actors with nothing to observe, and that resume-side tests belong in this file "when #3299 lands". #3299 closed 2026-09-09; `StreamStateSnapshots` shipped, with its tests in `cell_loader/stream_snapshot.rs`.
  2. `navigation.rs:441` says the FormID remap is "Latent until #2372 / EX-16 consumes the cross-tile joins". #2372 is CLOSED, and `systems/navmesh_path.rs` now reads `external_connections` in production (`external_links`, called from `CrossTileGraph::build`, line 302). The same module's doc at line 15 still says `external_connections` "is still not walked" (added by 1d4251590, 2026-11-11, without updating the doc).
  3. `transition.rs:36` says "EX-15/#2369 tracks closing that gap". #2369 was closed as "superseded/split" into #3807-#3810, plus #3299 for temporary-ref state; its closing comment names no successor for persistent refs across a worldspace crossing. Whether that gap still exists was not verified.
- **Evidence**: `gh issue view` for 3299, 2372, 2369 (all CLOSED); the quoted lines.
- **Impact**: An auditor reads two shipped behaviours as blocked. Item 2 also understates the remap: it is live, not latent.
- **Related**: #3806, #3802, #3300. navmesh_path.rs:15 is plain doc rot and can merge with Dim 3.
- **Suggested Fix**: Rewrite the soak header to point at the `stream_snapshot.rs` tests; delete "Latent until"; correct navmesh_path.rs's cross-tile paragraph; for transition.rs, check the gap and either file it or delete the sentence.

### TD6-2026-11-28-01: two of the three S4 menu fallbacks are never produced, and the typed `S3:<page>` parser has no caller

- **Severity**: LOW
- **Dimension**: 6 - Stub & Placeholder Implementations
- **Location**: `crates/core/src/ecs/resources/menu_registry/mod.rs:129-136` (`AbsentFallback`), `:255-272` (`NativeMenu::from_page`); `byroredux/src/menu_stack.rs:273`, `:341-346`, `:398-406`; `docs/prd/game-ui-integration.md:118`
- **Status**: NEW
- **Age**: 3ef0a2cb2 (2026-11-16, #6653). **Effort**: small
- **Description**: PRD §3.0 says an absent menu reports `surface=absent fallback=<placeholder|recorded|declined>`. `AbsentFallback::Placeholder` and `::Declined` are never constructed; they appear only in the `Display` match. The one constructor publishes every `MenuRequests::absent` entry as `Recorded`, and the one push to that list is `ui.open` (`menu_stack.rs:344`). Script-opened absent menus report through `script.requests` text instead (ui.md "Script-opened menus"), so `ui.menus` cannot show a placeholder or a decline. Beside it, `NativeMenu::from_page` (doc: "The native page a Phase 0 `S3:<page>` target names") has zero references anywhere, while `open_native_page` matches the page string by hand ("Inventory", "Pause", else error).
- **Evidence**: `grep -rn 'AbsentFallback::' crates byroredux` returns the three `Display` arms and `menu_stack.rs:273` (`Recorded`). `grep -rn 'from_page(' crates byroredux tools` returns only the definition.
- **Impact**: The registry's type promises a distinction the engine does not record, so a `ui.menus` or coverage reader cannot tell "placeholder effect" or "declined" from "recorded".
- **Related**: GUI-EVT-003, #6665 (open, Phase 3). The PRD is ACTIVE, so this may be intended later work; no declared gap for it was found in ui.md.
- **Suggested Fix**: Either carry the effect's fallback class into `MenuRequests::absent` (under #6665), or reduce the enum to what is produced and note the other two in the PRD. Use `from_page` in `open_native_page` or delete it.

### TD6-2026-11-28-02: `pub` library items added in this window have no production caller; several docs name them as the live path

- **Severity**: LOW
- **Dimension**: 6 - Stub & Placeholder Implementations (overlaps Dim 8; merge there if Dim 8 lists the same items)
- **Location**: see the table
- **Status**: NEW (the earlier batches of this class, #6397, #6192, #6189 and #5745, are CLOSED; none of these names existed at 995ed089b)
- **Age**: 2026-11-15 to 2026-11-28. **Effort**: small
- **Description**: These are in library crates, so rustc's dead-code lint does not fire.

| Item | Location | Whole-tree non-definition hits | What production does instead |
|---|---|---|---|
| `JcHeap::is_jdb` | `crates/scripting/src/jcontainers.rs:331` (1caa60008) | none | no caller |
| `ListMergeRecord::took_no_ownership` | `crates/plugin/src/esm/records/list_merge.rs:441` (0b4152b92) | none | `byroredux/src/commands/plugins.rs:248,398-409,521` reads `no_ops` / `unchanged` directly |
| `terrain_patch_blas_stats` | `crates/renderer/src/vulkan/acceleration/blas_terrain_patch.rs:246` (ff339f658) | none | stats flow from the return value of `record_terrain_patch_blas` (`context/dispatch_skin_and_cluster.rs:665`) |
| `reset_external_events` | `crates/scripting/src/fragment/external_events.rs:72` (d18f2e665) | `fragment.rs:94` re-export, `fragment/vm/tests.rs:8150` | `byroredux/src/save_io/live_load.rs:515` calls `reset_resource::<ExternalEventRegistrations>`; the unused function's doc describes that load path |
| `AudioWorld::dialogue_lip_sync` | `crates/audio/src/world.rs:530` (b0ec4389d) | `audio/src/tests.rs` only | the face system uses `dialogue_lip_clip`; `docs/engine/dialogue-trees.md:255` names the unused one as what "exposes the bytes" |
| `fuz::voice_payload` | `crates/audio/src/fuz.rs:57` (cd7988507) | audio tests, `tests/voice_corpus.rs`, `commands/assets.rs:200` (in a test module) | `audio/src/cache.rs` calls `voice_container` |
| `allocate_engine_slot` | `crates/scripting/src/load_order.rs:50` (278886579) | its own tests | `cell_loader/load_order.rs:1175` calls `allocate_engine_slot_avoiding`; `charal-oblivion-ruleset.md:1126` names the unused one |
| `EquipmentSlots::equip_left_hand` | `crates/core/src/ecs/components/inventory.rs:382` (50e8e7712) | tests in five files | `scripting/src/hands.rs:379,383` assigns `left_hand` inside `equip_to_hand`, "the one writer of the hands" |
| `show_message_awaiting` | `crates/scripting/src/messages.rs:528` (b35f2881e5) | test code only (`notifications.rs:181-208`) and a source-scan needle | the VM calls `reserve_papyrus_box` then `show_reserved_box` |
| `paired_archives` | `crates/plugin/src/archive_pairing.rs:60` (1623b64f48) | its own tests | `ArchiveDirectory::paired` |
| `Activation::is_unchanged` | `crates/plugin/src/activation.rs:119` (d497bc3e24) | `activation_tests.rs` | no caller |
| `DetectionSettings::fallout3_defaults` | `crates/core/src/stealth/settings.rs:268` (b05218f5da) | one test in `stealth.rs:704` | `DetectionSettings::resolve` |
| `focused` (MenuXml menu) | `crates/menuxml/src/menu.rs:509` (0acdb5c049) | `menuxml/src/tests.rs` | no caller |

- **Evidence**: `grep -rnw <name> crates byroredux tools --include='*.rs'` for each row, with test-module hits dropped; the reachability walk agrees. For `terrain_patch_blas_stats`, `is_jdb` and `took_no_ownership` the same search over `scripts` and `docs` also finds no caller.
- **Impact**: Each is a second spelling next to the live one. Where a doc or doc comment names the unused one (`dialogue_lip_sync`, `allocate_engine_slot`, `reset_external_events`), a reader follows the wrong path.
- **Related**: #6397, #5745, #6987.
- **Suggested Fix**: Delete the no-caller ones; make the test-only wrappers `#[cfg(test)]` or move the tests to the live function, and re-point the two docs.

### TD6-2026-11-28-03: ROADMAP's parsed-but-unconsumed record list omits `ragdolls` (RGDL)

- **Severity**: LOW
- **Dimension**: 6 - Stub & Placeholder Implementations (record coverage)
- **Location**: `ROADMAP.md:668-691`; `crates/plugin/src/esm/records/index.rs:727`; `crates/plugin/src/esm/records/dispatch_misc_stub.rs:202-206`
- **Status**: NEW (a residue that #6387 and #6979, both CLOSED, did not cover; #6979's own rows, `debris` and `casinos`, are fixed)
- **Age**: the stub arm dates from 7156ce5fd (2026-05-03, #810). **Effort**: trivial
- **Description**: ROADMAP says "Nineteen `EsmIndex` maps built from EDID+FULL-only record types have no reader outside tests/examples" and lists exactly nineteen, split into "owed a consumer" and "candidates to drop". `ragdolls` is a twentieth, in neither group. Its only non-test uses are the insert and `index.rs` bookkeeping. `esm-records.md:471` lists RGDL among the stub arms without saying whether it has a consumer.
- **Evidence**: `grep -rn '\.ragdolls\b' crates byroredux tools` returns `dispatch_misc_stub.rs:204` (insert) and `tests/parse_real_esm.rs:2615` (a count).
- **Impact**: The row that exists to track this per-load allocation is short by one.
- **Related**: #6387, #6805, #6806, #6979.
- **Suggested Fix**: Add `ragdolls` (RGDL) to one of the two groups and change the count to twenty.

### TD7-2026-11-28-01: the `BSLightingShaderType` values the CPU pack and the shader ladder must agree on are bare literals, although named constants exist

- **Severity**: LOW
- **Dimension**: 7 (magic numbers; CPU/GPU lockstep)
- **Location**: `byroredux/src/render/static_meshes.rs:601` (`== 5`), `:620` (`== 6`), `:629` (`== 14`), `:645` (`== 11`); `crates/renderer/shaders/triangle.frag:1718` (`== 5u`), `:1725` (`6u`), `:1731` (`14u`), `:3203` (`1u`), `:5239` (`!= 6u`); `byroredux/src/scene/nif_loader.rs:41` (`const MATERIAL_KIND_FACE_TINT: u32 = 4`)
- **Status**: NEW (class history: closed #2770 made kind 11 a shared constant and named four sites)
- **Age**: shader ladder `048cfaa44` / `7a7c14599` (2026-04/05); CPU gates `19e7115a4` (2026-04-25), moved by `b5726a18b` and `3e6f6b66a`. Not introduced in this window. The `!= 6u` blend exemption sits in a condition this window extended (SMM-OPA-003).
- **Effort**: small
- **Description**: `crates/nif/src/import/material/slot_role.rs:84-95` has `pub mod bs_lighting { FACE_TINT = 4, SKIN_TINT = 5, HAIR_TINT = 6, MULTI_LAYER_PARALLAX = 11, EYE_ENVMAP = 16 }`, the numbering `canonical_shader_type` normalizes every game to. The renderer exports only 11 and 16 (plus the engine kinds 100 and up) to GLSL. `nif_loader.rs` re-declares FaceTint. `static_meshes.rs` gates three payload packs on raw 5, 6 and 14, and still compares `material_kind == 11`, while `pack_eye_fields` in the same file (`:304`) uses `byroredux_renderer::MATERIAL_KIND_EYE_ENVMAP`. SparkleSnow (14) and Envmap (1) have no name anywhere. The #2770 guard, `material_kind_multi_layer_parallax_has_no_raw_literal_call_sites` (`shader_contract_tests.rs:3715`), scans `triangle.frag`, `predicates.rs` and `frame_params.rs` only, so the raw 11 in `static_meshes.rs` passes it.
- **Evidence**: `let hair_tint_rgb = if material_kind == 6 {` (CPU, zeroes the slot otherwise) against `} else if (mat.materialKind == 6u) { ... albedo *= hairTint;` (GPU).
- **Impact**: the CPU gate decides whether the tint or sparkle payload is packed; the GPU ladder decides whether it is read. If the two disagree for HairTint, the shader multiplies albedo by the zeroed slot and hair renders black, the failure #2602 fixed from the fallback side.
- **Suggested Fix**: add `MATERIAL_KIND_{ENVMAP,SKIN_TINT,HAIR_TINT,SPARKLE_SNOW}` to the `shader_constants_data.rs` table (equal to `bs_lighting` by a const assert or test), use them in `triangle.frag` and `static_meshes.rs`, point `nif_loader.rs` at `bs_lighting::FACE_TINT`, and add `static_meshes.rs` to the #2770 guard.

### TD7-2026-11-28-02: the SMM-OBS-007 mirror debug view traces 6000 units where the production reflection it reports on traces `RT_REFLECTION_MAX_DIST` (5000), and two more sky-visibility rays repeat the bare 6000

- **Severity**: LOW
- **Dimension**: 7 (magic numbers; budget bypassing `shader_constants_data.rs`)
- **Location**: `crates/renderer/shaders/triangle.frag:2044` (debug mirror `traceClosestCoveredHit(..., 6000.0, ...)`), `:3382` (RLT-IBL-004 sky-lobe occlusion ray), `:4976` (GI path `rayQueryInitializeEXT` tmax), beside `:4873` (`smoothstep(4000.0, 6000.0, giDist)`, a camera-distance fade, a different quantity)
- **Status**: NEW (class history: closed #3745 moved the reflection and refraction reaches into `shader_constants_data.rs:275-276`)
- **Age**: `:4976` `5f970baef` (2026-08-15); `:3382` `5f51748d5` / `481b84689` (2026-11-22/23); `:2044` `bfc894f89` (2026-11-26)
- **Effort**: trivial
- **Description**: `docs/prd/starfield-material-maps.md` SMM-OBS-007 says a mirror in the roughness/metalness view MUST show the value the traced-hit path sampled "at its reflection hit". The only production environment reflection for such a surface is the `traceReflection` call at `:3310-3313` with `RT_REFLECTION_MAX_DIST` = 5000. The view re-traces with a hand-typed 6000. Separately, the sky-lobe occlusion ray and the GI path ray both use a bare 6000 to decide when a direction has reached the sky; nothing says whether they are meant to match.
- **Evidence**: `mirrorDir, 6000.0, fragInstanceIndex, hit);` against `R, RT_REFLECTION_MAX_DIST, // #3745`.
- **Impact**: for a hit between 5000 and 6000 units the view shows a material value that the rendered mirror never sampled (the production ray misses and takes the sky), so the view overstates traced-hit coverage. For the other two, retuning one reach silently leaves sky occlusion and the GI escape answering "does this direction see sky" at different distances.
- **Suggested Fix**: use `RT_REFLECTION_MAX_DIST` at `:2044`; add one named sky-escape / GI path reach to the constants table for `:3382` and `:4976`, or two if they are deliberately independent. (A third reflection reach, the bare `3000.0` glass reflection at `:2404`, dates from 2026-09-14 and would fit the same table.)

### TD7-2026-11-28-03: the three-value interior sky mode crosses the CPU/GPU boundary as bare floats with thresholds typed in four files

- **Severity**: LOW
- **Dimension**: 7 (magic numbers; CPU/GPU lockstep)
- **Location**: producer `crates/renderer/src/vulkan/context/sky_apertures.rs:68-77` (`0.0` / `1.0` / `2.0`); consumers `sky_apertures.rs:32` (`< 1.5`), `crates/renderer/shaders/composite.frag:1045-1050` (`> 1.5`, `> 0.5 && < 1.5`), `crates/renderer/shaders/include/lighting.glsl:645-646` (`interiorSky.x > 0.5`, `< 1.5`), `crates/renderer/shaders/include/sky.glsl:100` (`<= 0.5`)
- **Status**: NEW
- **Age**: composite thresholds `0572bfd5a` (2026-09-23); `interior_sky_mode`, the GPU camera lane and the GI-escape consumers `84104564e` (2026-11-21)
- **Effort**: trivial
- **Description**: `interior_sky_mode` was added so that "the two cannot disagree" (composite and GI), but only the producer is shared. The meanings (0 none, 1 Show Sky, 2 bounded apertures) live in prose, and no `INTERIOR_SKY_*` constant exists in `shader_constants_data.rs`. This window added the second GPU copy of the decoding.
- **Evidence**: `if (exteriorSkyTint.w > 0.5 && interiorSky.x > 0.5 && (interiorSky.x < 1.5 || pathCrossesSkyAperture(...)))`.
- **Impact**: `interior_sky_mode_matches_the_composite_lanes` pins only the CPU values, and `sky_dome.rs:222` pins one GLSL line (`sky_lower.w <= 0.5`). Inserting or renumbering a mode, with the CPU test updated, leaves the composite, the GI escape and the aperture upload able to classify a room differently: sky leaking into a sealed or bounded interior, or a GI path that disagrees with the painted pixel.
- **Suggested Fix**: add `INTERIOR_SKY_NONE` / `_SHOW_SKY` / `_BOUNDED` to the constants table and compare against named midpoints (or a small shared GLSL predicate) at all consumers.

### TD7-2026-11-28-04: the player reference FormID `0x14` is re-declared or inlined at nine production sites beside `PLAYER_REFERENCE`

- **Severity**: LOW
- **Dimension**: 7 (magic numbers). Outside the three listed paths; found while checking the new FormID literals.
- **Location**: canonical `crates/scripting/src/faction_changes.rs:23` (`pub const PLAYER_REFERENCE: u32 = 0x14`, re-exported at `lib.rs:208`). Local constants: `crates/scripting/src/fragment/vm.rs:88` (`PLAYER_REF`), `byroredux/src/npc_spawn/ai_package/tree.rs:33` (`PLAYER_REFERENCE`). Inline: `byroredux/src/npc_spawn/ai_package.rs:83`, `:643`; `byroredux/src/scene.rs:1259`; `crates/scripting/src/obscript_more/state.rs:439`; `crates/scripting/src/obscript_effects/combat.rs:129`; `crates/scripting/src/fragment/effects/resolve.rs:207`, `:213`
- **Status**: NEW (sibling of closed #7211, which gave the player `NPC_` base id 7 one home; the reference id was not in its scope)
- **Age**: `eb2e2445f` (2026-08-23) to `88c239b35` (2026-11-09); none newer than the previous baseline
- **Effort**: trivial
- **Description**: other modules in the same crate already use `crate::PLAYER_REFERENCE` (`condition/eval.rs:199`, `fragment/effects/placement.rs:70`, `obscript_state.rs:541`). `scene.rs:1259` pairs a bare `0x0000_0014` with the named `PLAYER_NPC_FORM_ID` on the next line.
- **Evidence**: `Some(PackTargetKind::SpecificReference(0x0000_0014)) => true,` and `flag(owner == 0x14 || owner == crate::relationships::PLAYER_BASE)`.
- **Impact**: the player-identity contract (script alias binding, package targets, effect actor resolution) cannot be found by symbol. Missed special cases for `0x14` have caused bugs before (#4694), and a grep for the constant misses these nine sites.
- **Suggested Fix**: hoist `PLAYER_REFERENCE` next to `PLAYER_NPC_FORM_ID` in `byroredux_plugin::esm::records::actor`, re-export it from scripting, and replace the nine sites.

### TD7-2026-11-28-05: the Oblivion MGEF "Use Skill / Use Attribute" bits are typed twice as function-local constants, and the new arm reads a bare offset 8 beside `mgef_data::ASSOCIATED_ITEM`

- **Severity**: LOW
- **Dimension**: 7 (magic numbers)
- **Location**: `crates/plugin/src/esm/records/misc/magic.rs:1234-1241` (`USE_SKILL = 1 << 19`, `USE_ATTRIBUTE = 1 << 20`, `USE_ACTOR_VALUE = 1 << 24`, `read(8)`); `crates/plugin/src/esm/records/index.rs:1278` (`TES4_ITEM_ACTOR_VALUE = (1 << 19) | (1 << 20)`); `magic.rs:1144` (`ASSOCIATED_ITEM: usize = 8`)
- **Status**: NEW (class history: closed #5614, MGEF DATA bare offsets and flag masks in two functions)
- **Age**: `278886579` (2026-11-15)
- **Effort**: trivial
- **Description**: the decoder decides the archetype from these bits, and `EsmIndex::effect_actor_value` decides from the same two bits whether the actor value comes from the effect item (EFIT) or from the base MGEF. Both declare them inside a function body. `mgef_data` is already imported as `d` in the decoder, and its `ASSOCIATED_ITEM` is the same DATA offset 8, used by name at `magic.rs:1297-1299`.
- **Evidence**: `const TES4_ITEM_ACTOR_VALUE: u32 = (1 << 19) | (1 << 20);` against `const USE_SKILL: u32 = 1 << 19; const USE_ATTRIBUTE: u32 = 1 << 20;`.
- **Impact**: a correction to either bit in one place makes an effect classify as a value modifier while resolving its target actor value from the wrong source (or the reverse), with no compile error.
- **Suggested Fix**: declare the three flags once beside `OBLIVION_MGEF_ASSOC_ITEM_IS_FORM` at module scope (`pub(crate)`), use them from `index.rs`, and use `d::ASSOCIATED_ITEM` at `:1240`.

### TD7-2026-11-28-06: `decode_probe.rs` re-declares the record-header "deleted" bit that `reader.rs` was consolidated to hold once

- **Severity**: LOW
- **Dimension**: 7 (magic numbers). Location is `crates/plugin/src/esm/`, one level above the listed `records/` path.
- **Location**: `crates/plugin/src/esm/decode_probe.rs:27` (`const FLAG_DELETED: u32 = 0x20;`); test-side `crates/plugin/src/esm/opaque.rs:329` (`head.flags & 0x20 != 0`); canonical `crates/plugin/src/esm/reader.rs:33`
- **Status**: NEW (class history: #3543, as recorded in the canonical constant's own doc comment)
- **Age**: `55f4f8bee` (2026-11-23, LMC-REC-010)
- **Effort**: trivial
- **Description**: the canonical constant is `pub(crate)` and its doc says it is so "because two independent consumers test this bit and used to declare it twice ... One name, one bit." `decode_probe.rs` already imports `FLAG_COMPRESSED` from the same module (`:25`) and declares its own deleted bit two lines below.
- **Evidence**: `use super::reader::{EsmReader, EsmVariant, FLAG_COMPRESSED};` followed by `const FLAG_DELETED: u32 = 0x20;`.
- **Impact**: the probe builds the "which sub-records do parsers decode" table that opaque retention depends on. Its idea of a deleted record can drift from the reader's, and a grep for users of the canonical constant misses it.
- **Suggested Fix**: import `FLAG_DELETED` from `super::reader` in both places.

### TD8-2026-11-28-01: The `--all-targets` lane is red, and `byroredux-spt` failing as a library now keeps the plugin's test targets and the whole binary from being linted

- **Severity**: LOW (the skill's lower-priority non-blocking bucket; no promotion trigger)
- **Dimension**: 8 - Dead Code & Backwards-Compat Cruft (clippy lane)
- **Location**: `crates/spt/src/recon/mod.rs:100,111`; `crates/plugin/Cargo.toml:34-35`; the sites below
- **Status**: NEW (class of #6986, #6394, #6193, all CLOSED; #5474 had the same one-crate-hides-the-rest shape). No open issue mentions clippy.
- **Age**: the shadow dates from c6950b759 (2026-11-28), which added `byroredux-spt = { features = ["recon"] }` to plugin's dev-dependencies. The `recon` lint sites date from 8b77cb7c2 (2026-05-09), but under this lane the module's non-test library build first compiled with that commit. The other sites date from 2026-11-19 to 11-24.
- **Effort**: small
- **Labels**: tech-debt, test-gap
- **Description**: with all targets, resolver 2 unifies plugin's dev-dependency feature, so the `byroredux-spt` **library** is built with `recon` and fails on two `collapsible_if`. It is a normal dependency of `byroredux` and a dev-dependency of `byroredux-plugin`. `--keep-going` therefore never schedules plugin's test and example targets or any `byroredux` target. The step log has no `Checking byroredux-plugin` and no `Checking byroredux ` line. The blocking gate does not enable `recon`, so it stays green.
- **Evidence**:
  - Printed at a8ee65d44, 12 sites:
    - `spt/src/recon/mod.rs:100,111` (lib, `collapsible_if`) and `:210,:214,:226` (lib test, `needless_range_loop`)
    - `native-ui/src/page_strings_tests.rs:386` (`needless_update`)
    - `nif/examples/kf_root_probe.rs:15` (`needless_borrows_for_generic_args`)
    - `renderer/src/mesh.rs:2364` (`manual_is_multiple_of`), `renderer/src/vulkan/context/resources.rs:1134` (`useless_asref`), `renderer/src/vulkan/scene_buffer/shader_contract_tests.rs:2154` (`collapsible_if`)
    - `scripting/src/jcontainers.rs:744` (`bool_comparison`), `scripting/src/vm_state.rs:283` (`items_after_test_module`)
  - `error: could not compile byroredux-spt (lib) due to 2 previous errors`.
  - **Hidden at HEAD, 16 more.** Run 46162099467 (f03562092, before the shadow in effect) reached the downstream targets and reported these. The cited source lines are still present at a8ee65d44:
    - `byroredux/examples/door_motion_census.rs:113` (`collapsible_if`)
    - `byroredux` bin test: `duplicate_mod` on `crates/xwma/tests/support/fixture.rs` (`#[path]` mounted at `asset_provider/tests/xwma_effects.rs:6`, `systems/dialogue_voice.rs:82`, `commands/assets.rs:163`); `cell_loader/references/synth_child_tests.rs:207,213` (`needless_borrow`); `bow.rs:753` and `inventory/tests.rs:3618` (`field_reassign_with_default`); `commands/depth.rs:448` and `menuxml_rest.rs:401,451` (`chunks_exact_to_as_chunks`)
    - `byroredux-plugin` lib test: `esm/records/items.rs:2963,2964,2965` (two on 2965), `:2981` (`needless_borrows_for_generic_args`); `esm/records/misc/location.rs:391` (`unnecessary_to_owned`); `esm/records/list_merge_tests.rs:92` (`needless_borrow`)
    - The ninth bin-test error of that run, in `cell_loader/references/import_tests.rs`, has since been fixed (50abc1c22 rewrote the line).
  - So at least 28 sites. Plugin and binary targets may hold newer ones that no CI run has reported.
- **Impact**: lints in the two largest test bodies now accumulate with no signal at all, not even a line in the non-blocking log. Fixing only the 12 printed sites would surface at least 16 more.
- **Related**: #6492, #5621. Same commit also made the `ci.yml:188-189` comment false ("`cargo test --workspace` leaves `recon` off"), which is the stated reason for the separate recon test step; that comment is Dim 3 / Dim 9 material and is not filed separately here.
- **Suggested Fix**: fix the two library lints in `recon/mod.rs` first, then re-run the lane and clear what appears (mount the xwma fixture once in the binary and `use` it from the other two). Correct the `ci.yml` comment in the same change.

### TD8-2026-11-28-02: `DebugUiState::crafting_menu_visible` and `barter_menu_visible` lost their only callers to the menu registry

- **Severity**: LOW
- **Dimension**: 8 (belongs with TD6-2026-11-28-02; these two are additional to its table)
- **Location**: `crates/debug-ui/src/lib.rs:328-330`, `:352-354`
- **Status**: NEW (not in TD6-2026-11-28-02, whose scan covered only items new since 995ed089b)
- **Age**: orphaned by 3ef0a2cb2 (2026-11-16, Fix #6653, "one menu registry drives menu mode, pause and input"). **Effort**: trivial
- **Labels**: tech-debt
- **Description**: at 995ed089b `byroredux/src/systems/script_queries.rs:69-70` called both. The registry replaced that code. The sibling `*_menu_visible` accessors (inventory, dialogue, message box, chargen) still have callers; these two have none.
- **Evidence**: `git grep -w` at HEAD finds only the two definitions. At 995ed089b each had one definition and one caller. A whole-tree identifier count over `.rs`, shaders, scripts and manifests agrees.
- **Impact**: two accessors that suggest the app still asks the debug UI which barter or crafting page is up. rustc cannot warn, because they are `pub` in a library crate.
- **Related**: #6653, TD6-2026-11-28-02.
- **Suggested Fix**: delete both.

### TD8-2026-11-28-03: `RENDER_DEBUG_MODES` has had no reader since the shader-header rewrite, and new debug views still add rows to it

- **Severity**: LOW
- **Dimension**: 8
- **Location**: `crates/renderer/src/shader_constants_data.rs:2411-2442`; `crates/renderer/src/shader_constants.rs:1012,1027`
- **Status**: NEW (no issue found by search)
- **Age**: the table dates from 8e7582ed4 (2026-08-16); dead since 3516618b9 (2026-10-06, Fix #5097). **Effort**: trivial
- **Labels**: tech-debt
- **Description**: `build.rs` used to loop over this `(name, value)` catalog to write the GLSL `#define` lines. #5097 replaced the loop with one `shader_define!` row per mode in `SHADER_DEFINES` and left the catalog. The only other mention is its name in the completeness test's exclusion list, with a comment saying its contents are "emitted entry by entry". Nothing checks the catalog against the `shader_define!` rows. Its sibling `DBG_BITS` stays because `shader_constants.rs:80-110` pins it against the declared constants.
- **Evidence**: `grep -rnw RENDER_DEBUG_MODES crates byroredux scripts docs` (outside `docs/audits`) returns the definition, the doc comment and the exclusion-list string. `git grep -n RENDER_DEBUG_MODES 3516618b9^` shows the former loop at `build.rs:1403` (and the pin loop at `shader_constants.rs:1144`). The table holds 28 rows, including modes added in this window (radiance cache, GI eligibility, material opacity, roughness, metalness).
- **Impact**: each new debug view is entered in one more list that has no effect, and the list can drift without any failure. The test comment tells a reader it is load-bearing.
- **Related**: #5097.
- **Suggested Fix**: delete the table, its `NOT_EMITTED` entry and its mention in the comment.

### TD9-2026-11-28-02: Seven new real-data tests pass without data even under `BYROREDUX_REQUIRE_GAME_DATA=1`

- **Severity**: LOW
- **Dimension**: 9 (ignore triage / vacuous pass)
- **Location**:
  - `byroredux/src/asset_provider/tests/archive_precedence.rs:375` (`an_esm_brings_its_paired_archives_to_every_provider`)
  - same file `:393` (`a_paired_archive_outranks_the_listed_archives`)
  - `byroredux/src/asset_provider/tests/loose_override.rs:445`
  - `byroredux/src/hud.rs:1167` and `:1178` (`the_{oblivion,fnv}_hud_hides_and_restores_a_bar`)
  - `byroredux/src/hud.rs:1538` (`a_mod_roots_loose_menu_files_layer_over_the_vanilla_archives`)
  - `crates/scripting/tests/oblivion_ability_real_data.rs:30`
- **Status**: NEW (same class as closed #6184, #6999 and #6993; these tests are newer than or outside those fixes)
- **Age**: 8a99c52d4 and 28e591a26 (2026-11-17), 1623b64f4 (11-22), 943e6fbd2 (11-23)
- **Effort**: trivial
- **Description**: each returns early on missing data without calling `test_paths::require_or_skip` or panicking. The strict switch that `scripts/run-real-data-pins.sh` and the real-data workflow set has no effect on them.
  - The first three and `hud.rs:1538` use a bare `if !path.is_file() { return; }` with no message.
  - `:393` has a second silent `return` when no differing `_oc.nif` collision is found. That passes with data present and nothing asserted.
  - The two bar tests print "skip:" when `hidden_bar_frames` returns `None`. `HudAssets::open_in` uses `.ok()?`, so an archive that exists but fails to open also reads as a skip. The sibling sneak tests (`:1197`, `:1216`) call `require_or_skip` correctly.
  - `oblivion_index()` (`:20-28`) uses `parse_esm(&bytes).ok()?`, so a parser failure on `Oblivion.esm` prints "SKIP: Oblivion.esm not found" and passes.
- **Evidence**: `if !data.join("DeadMoney.esm").is_file() { return; }`; `let Some(frames) = hidden_bar_frames(..) else { eprintln!("skip: FNV HUD archives not found"); return; };`
- **Impact**: a hand run on a partial install, or with a wrong default path, reports these as passed.
- **Related**: `player_cast_real_data.rs` calls `common::require_or_skip` but has the same `.ok()?` around `parse_esm`, so outside strict mode a parse failure is also green there.
- **Suggested Fix**: call `require_or_skip` on every missing-input arm, turn the "no collision found" arm into an `expect`, and `expect` the `parse_esm` / archive-open results once the file exists. For the scripting test, reuse `common::require_or_skip`.

### TD9-2026-11-28-03: New real-data gates for the LMC decode table, `xwma` and `audio` are in no lane

- **Severity**: LOW (no closed CRITICAL/HIGH fix cited)
- **Dimension**: 9 (ignore triage / lanes)
- **Location**: `crates/plugin/tests/decoded_table_real_data.rs:40-75` (6 tests); `crates/xwma/tests/corpus.rs:176` plus `corpus/oracle.rs:271` and `corpus/process.rs:143`, `:205`; `crates/audio/tests/voice_corpus.rs:39`; `crates/audio/tests/support/xwma_stream.rs:219`, `:284`. Also `.github/workflows/real-data-gates.yml` (`for crate in bsa bgsm sfmaterial hkx facegen menuxml spt ui pex video`).
- **Status**: NEW (same class as closed #6993, which added `spt ui pex video`). The audio tests' ignored state is already noted in `audit-audio/SKILL.md`.
- **Age**: 55f4f8bee (2026-11-23, table); 04c6eef82 and 361c9d49d (2026-11-24, xwma and audio)
- **Effort**: small
- **Description**: no workflow job or pin row runs any of these.
  - The decode table is the sharpest case. The test header says a row that no parser decodes any more means the sub-record is "*dropped*: the one failure that loses a mod's data". The six `--ignored` tests are the only freshness check; the default-lane tests in `esm/opaque.rs` cover parsing, round-trip and header of the table, not agreement with the parsers. `data/decoded_subrecords.toml` has one commit (55f4f8bee), and 19 later commits touch `esm/records/` or `esm/cell/`. I did not verify whether the table is stale.
  - `crates/xwma` is new FFmpeg FFI over archive input. Its corpus decode, CPU-flag identity and 1,000 bit-flip termination tests run only by hand. They read `BYROREDUX_SKYRIMSE_DATA` / `BYROREDUX_FO4_DATA`, which the `parsers` job already exports.
- **Impact**: drift in either surface is found only if someone remembers the command. All real-data workflow lanes are manual-only today (#5905), so the practical gap is that no scripted run includes these.
- **Related**: #6670, #7413, #7415, #6993, #5905.
- **Suggested Fix**: add `xwma` to the parsers loop (the oracle test also needs `ffmpeg`/`ffprobe`, so skip it or provide them). Run `--test voice_corpus` and the two vanilla `xwma_stream` tests by name, since the whole `audio` ignored suite needs a sound device. Give the decode table its own step (`-p byroredux-plugin --test decoded_table_real_data`) after checking its peak memory.

### TD9-2026-11-28-04: Source scans added since the last classification pass are in no record; at least two have a runtime form

- **Severity**: LOW
- **Dimension**: 9 (source-scan tests)
- **Location**: `byroredux/src/app_events.rs:2006-2019` (`the_quit_poll_asks_whether_a_save_is_still_queued_before_shutting_down`); `byroredux/src/boot/registries.rs:103-128` (`the_boot_sweep_names_every_temp_file_kind_the_engine_creates`)
- **Status**: Existing: #6686 (open). Add to its record; do not open a new issue.
- **Age**: 0ee5a68ac and d5cd11146 (2026-11-23). The record was last updated in dc775c530 (2026-11-15).
- **Effort**: small for the two tests; medium to classify the rest
- **Description**: a script heuristic finds 50 new test functions that read Rust source and are not named in any of the four `CLASSIFICATION.md` records: 25 binary, 18 renderer, 7 elsewhere. The count excludes the 11 `*_declares_everything_it_acquires` tests, which use the `syn`-based acquisition walk. Some of the 50 are mainly behavioural with a source check appended. Many state a device or wiring reason; I did not classify all of them. Two are replaceable:
  - **Quit poll**: no doc at all. It searches a fixed 400-byte window for `request.0` and `&& !quit_waits_for_a_queued_save(`. `graceful_exit_due(&World) -> bool` is a plain function over a `World`, and `save_io/command_queue_tests.rs:522-548` already drives its callee that way. Only the "poll calls `self.shutdown(`" half needs the event loop.
  - **Boot sweep**: it asserts that `crates/video/src/lib.rs` contains the literal `SOUNDTRACK_TEMP_FILE: (&str, &str) = (SOUNDTRACK_STEM, \"wav\")` and two creator spellings. The constant is `pub` and can be compared by value. The video crate already creates a real soundtrack file in a test, whose name can be checked against the constant. The doc says what it pins, not why no runtime form exists. Only the "boot passes the constant to the sweep" half is a wiring scan.
  - Also undocumented: `combat.rs:4388` (`melee_hit_producers_resolve_resistance_before_the_events_guard`) is a lock-scope scan. The record's second pass accepts that class. The newer `the_actor_body_gather_does_not_close_the_water_lock_cycle` (f038e0622) shows that a unit test can seed edges for the detector, so it is a candidate to reassess, not a claimed replacement.
- **Impact**: formatting or rename edits fail these with no behaviour change, and the #6686 backlog count no longer matches the tree.
- **Related**: #6686, #6685, #7353, #7366.
- **Suggested Fix**: replace the decision half of the quit test with a `World`-driven `graceful_exit_due` assertion and the constant/creator half of the sweep test with value checks. Append a pass to the #6686 record for the scans added after 2026-11-15.

### TD9-2026-11-28-05: A new test builds the forbidden weak `#[cfg(test)]` cut with `concat!`, which the guard cannot see

- **Severity**: LOW
- **Dimension**: 9 (source-scan tests)
- **Location**: `crates/video/src/lib.rs:1128-1129` (`the_soundtrack_temp_file_is_created_exclusively`); the guard is `no_source_scan_cuts_with_the_weak_cfg_test_needle`, `byroredux/src/workspace_hygiene_tests.rs:843-912`
- **Status**: NEW (regrowth of the closed #5469 / #5824 / #6149 class)
- **Age**: b08c28ebb (2026-11-21, Fix #7143)
- **Effort**: trivial
- **Description**: the test slices `include_str!("lib.rs")` at `.find(concat!("#[cfg(", "test)]"))`. That is the bare weak needle, which truncates at any earlier `#[cfg(test)]` item. The guard matches contiguous spellings such as `find("#[cfg(test)]")` line by line, so the split literal passes, and the file is not on its allowlist.
- **Evidence**: `let production = &include_str!("lib.rs")[..include_str!("lib.rs").find(concat!("#[cfg(", "test)]")).unwrap()];`. A grep for `concat!("#[cfg(` over `crates`, `byroredux` and `tools` finds only this line.
- **Impact**: correct today, because the first match is the test module at line 854. Adding a `#[cfg(test)] fn` or `use` above the soundtrack code would silently shrink the scanned text, and the `File::create(` ban would pass vacuously.
- **Related**: #5469, #7143. `video` has no dependency obstacle: it already uses `byroredux_core::atomic_file`.
- **Suggested Fix**: use `byroredux_core::source_scan::production_text(include_str!("lib.rs"))`. Optionally teach the guard to reject a `find`/`split` whose argument is a `concat!` containing `#[cfg(`.

## Checked and clean

### Dimension 1

- `shader_constants_data.rs`: 3642 production lines, 1606 non-blank non-comment, one `const fn`. A data table with the generator split out (#5808); not a split candidate.
- Secondary bucket (total >2000): no other file in `dim1_total.txt` crosses 2000 production lines.
- Size pins: all 34 pins in the renderer (16), physics (1), nif (2) and `scheduler_access_tests` (15) lists are at or above the scanner's count, and so is `merge_bgsm_arm`'s, so none is exceeded. Several have zero headroom (the volumetrics stages, `flush_upload_batch`, composite `build_pipelines`, `advance_runtime_unit`, the seven `register_*` drivers), which is the intended ratchet. In the window `about_to_wait` went 219 to 204 and `build_pipelines_and_finish` 395 to 380; the renderer pin diff only lowers or adds values. `cargo test` was not run.
- `draw_frame` fell from 409 to 329 code lines and `build_and_upload_instances` from 280 to 255.
- Match arms over 50: `ui_input.rs:254` and `:395`, `papyrus/token.rs`, `translate/effects/model.rs:996` (`Effect::kind`), the `hud_feed_paths` example and `condition/eval.rs:550` (enum dispatch) are one-arm-per-variant tables. The two new or newly large hits, `interaction.rs:348` (`papyrus_keycode`) and `native-ui/src/mcm.rs:431` (`scancode`), are key-code lookup tables. None needs a new lookup structure.
- `mod.rs` / `lib.rs` with more than 20 `pub use` lines: `core/character/mod.rs` (26, was 19 at base), `core/ecs/components/mod.rs` (48), `plugin/esm/records/mod.rs` (31), `scripting/lib.rs` (69). All are hubs with no production functions (`character/mod.rs`'s three `fn` lines are doc tests inside its test module).
- `sfmaterial/src/index.rs` reads 1784 by `prod_loc` and `synthetic_cdb_chunks_with` reads 291 code lines, but `:1152-1784` is `test_support` behind `#[cfg(any(test, feature = "test-support"))]`. Neither `prod_loc` nor my scanner matches `cfg(any(test, ..))`. The shipping part is about 1150 lines.
- `cargo +nightly clippy -W clippy::cognitive_complexity`: not run (read-only rules forbid cargo).

### Dimension 2

- **Prior 2026-11-15 Dim 2 items.** Re-checked by grep and consolidated: the LOD load half (`LodLoadGate`, five callers; `keys_with_stale_holes` is also shared since #7431), `invalidate_allocation` (sole `invalidate_mapped_memory_ranges` call), the FSR MAX blend state (sole production `BlendOp::MAX` site), `video::spawn_reader`, `perk_entry_composition_access` (four registrations use it), the SDK declaration builders (one `ScriptFunctionDeclaration` literal left in `sdk/src/compatibility`), and `Inventory::first_row_of` (residue in -09). Not re-read: the Havok packfile (-01), sfmaterial (-04), meshes-prefix (-03) and PlayerEntity (-05) items; all are closed, and the last two have hygiene guards.
- `list_merge.rs`: one generic `ListEntry` / `ListRecord` merge with a macro that destructures each record exhaustively; no per-type copies.
- `raw_record::find_in`, `decode_probe::for_each_record`, `EsmReader::for_each_record`: different jobs (first-match with early exit; an intentionally independent oracle walk; the bounded census walk). Not filed.
- Papyrus event registration modules (`menu_events`, `mod_events`, `input_events`, `external_events`): ownership, persistence and dedup contracts differ per extender; delivery already shares `deliver_to_standing` / `send`.
- `json_util` / `jcontainers` document models and natives: two different upstream contracts. The only overlap seen is a "plugin name for a FormRef source" catalog search (`json_util.rs:960`, `jcontainers.rs:314`), too small to file.
- AVM1 vs AVM2 path adapters: different bytecodes behind one `PathOp` / `decode_reply`.
- `menuxml_message` / `menuxml_dialogue` and the MenuXml vs Scaleform drivers: per-document traits; `MenuDocument` is the shared base.
- `winit` and `egui` DirectInput scancode tables (`interaction.rs` `papyrus_keycode`, `native-ui/src/mcm.rs` `scancode`): distinct input enums; a script compare of all 74 shared keys found no mismatch.
- `terrain_tile.glsl` is correctly the one home for terrain height blending (fragment and compute). The terrain triangle split is expressed in `patch_lattice_indices` (renderer), `land_tile_indices` (bin), `terrain_sample.glsl` `meshHeight` and `terrain_patch.comp` `sampleBase`; small and cross-language, watch only.
- `LayeredSources` (`asset_provider/layered.rs`) walks its tiers separately from `ArchiveSet`, and on a corrupt entry does not fall through, unlike `extract_first` (#4658). Its doc states this, so not filed; the doc compares itself to `extract_or_warn`, which is single-archive, so the owner may want to confirm the policy.
- Starfield `material/opacity.rs` and `material/pbr.rs`: one decision site each, shared by CDB and loose `.mat`.
- Bow vs spell-cast frontends: shared gates (`player_may_fight`), shared projectile flight; input semantics differ (hold/release vs press).
- Five `with_gmst` rule-row installers in `combat.rs` / `bow.rs` / `player_cast.rs` / `armor.rs`: four-line install-or-remove shape, not worth a generic on its own.

### Dimension 3

- Gate: no fatal STALE reference.
- `shader-pipeline.md` Set 0 / Set 1 binding table matches `bindings.glsl`, `env_brdf_lut.glsl` and `triangle.vert` (the 11-15 binding-2 gap is fixed).
- `NAME = number` claims in `docs/engine`, README, CLAUDE.md, ROADMAP and the feature matrix: the only three mismatches are unit conversions.
- External dependency versions in `dependencies.md` match the manifests. The internal table has one wrong runtime row (TD3-10).
- CLI flags in README, CLAUDE.md, game-loop.md, debug-cli.md, testing.md, contributing.md and the smoke README all resolve (remaining hits are cargo, xvfb or script flags). `AGENTS.md` is still a symlink.
- No backticked console command in `docs/engine` that I could classify as a command is unregistered (the leftovers are setting keys, field names or Papyrus members; not exhaustive for plans).
- Deleted-name sweep (182 Rust names gone since `995ed089b`): only the TD3-11 and TD3-12 hits are live-tense. `watal.md`'s `WATER_SCROLL_UV_PER_BU_PER_S` is past tense.
- Files moved in the window (`debug-ui` panels to `native-ui`): `feature-matrix.md` notes the move. `docs/prd/llm-dialogue-plugin.md:155,593` and smoke comments (`p3-hud.sh`, `fixtures/fnv.env`) still name the old paths; fix at the next edit.
- FO4 ambient walking "not wired" in the feature matrix agrees with `scripting.md` ("no FO4 NPC walks by itself yet"); not filed.
- The Gamebryo 2.3 source path in `docs/legacy/` exists on this machine.
- ROADMAP closed-issue refs beside "open/blocked" wording: read as historical or correctly closed apart from TD3-08.
- README and ROADMAP line ceilings: not exceeded (600 and 799 lines).

### Dimension 4

- Gate: exit 0. Its two closed-as-open advisories are false positives: `audit-gameplay:36` says "#7398 closed, #7399 open", and `audit-runtime:44` says "#7152 closed" with #7221 still open. The 782 `docs/engine` symbol advisories belong to Dim 3 and were not triaged.
- Open-issue callouts: a closed-number scan with tight "open" phrasing over skills and agents produced no real hit among the matches I read (nearly all are "open" as a verb, or fix citations). The listed open issues checked individually are OPEN: #3307 #3816 #4137 #5764 #6048 #6065 #6677 #6906 #7415 #7416 #7426 #7455-#7458.
- `audit-tech-debt` Phase 1 snapshot: markers 43 (21 `XXXX`, 18 `HACK`, 3 `FIXME`, 1 `TBD`), `allow(dead_code)` 45, `unimplemented!`/`todo!` 0, production files over 2000 = 3 (3642 / 2047 / 2021; 1606 code lines in the data table), total-LOC bucket 100, every watch-list and just-under figure exact, hub sizes 133-284, listed largest children match. `#[ignore]` reads 520 against 518 at the sync commit.
- Same skill, other claims: 17 of 35 crate dirs unnamed by the 11-15 report; 44 tech-debt reports; dimension yield order holds; README 600 and ROADMAP 799 lines.
- `_audit-common.md`: `cxx-bridge` 26-line `lib.rs` and 9-line C++ stub, `platform` 60 LOC, `detection.rs` 24 lines; the five "no label" names are absent from `gh label list`, and I found no other listed label missing.
- Other skill figures: save `FORMAT_MAJOR` 153; 60 files / 68 `register_saved*` fns / 54 delegate calls into 48 modules / 44 hub rows; scripting 145,104 LOC (~145k); provider layer 8,785 (~8.7k); 161 resources; 43 getters; `apply_effect` 129 lines (~120); 26 character modules; 78 `boot/schedule` files; 9 ignored ragdoll tests; 15 observable input actions; 26 Skyrim placeholders. None is off by more than 20%.
- Constants quoted with a value in skills: 191 name/value pairs compared; each mismatch the script printed that I read is formatting only (units, expressions, separators).
- Dimension cross-references (`/audit-x` Dim N): all targets exist (the script's "BAD" rows are `audit-ecs` / `audit-safety`, which use `### N.` headings and resolve). Titles fit on the ones I read.
- `.agents/skills/` wrappers are thin pointers to the canonical commands; the four that state a dimension count match.
- Old reports (2026-06-07 to 2026-08-29, 387 files): 216 CRITICAL/HIGH findings in the bullet-severity format, 6 with no issue trace; a second pass over heading-severity entries added only repeats of two of them. All 6 are fixed or superseded: SAFE-2026-08-10-01 (allocate-then-swap, #2673, `acceleration/tlas.rs`); ESM-2026-08-20-D5-01 (`apply_fo3nv_tail` exists); ESM D5-02 and LC-D6-01 (#3104 closed; the offset-92 read the findings describe was checked only through that closure and the current assignment sites); ECS-2026-06-23-01 (`fragment/tests.rs` exists); FO3 D7-4 (the ObScript runtime has since shipped, M47.3). Reports in other severity formats may not have been parsed.
- Previous Dim 4 findings: #6976, #6977, #6978 closed and the cited text is gone.
- `.claude/issues/*/ISSUE.md` status drift not flagged, per the skill.

### Dimension 5

- Token grep over `crates byroredux tools` (nifskope excluded): 43 hits. 21 `XXXX` (ESM extended-size tag, its test fixtures and the `--type XXXX` usage text), 18 FO4 `HACK` FourCC, 3 quoted upstream FIXMEs (`bgem.rs`, `bs_geometry.rs`, `world/navigation.rs`), 1 documented `TBD` (`records/items.rs`, WEAP DNAM offset 20). Zero real TODOs.
- Same token grep over `crates/renderer/shaders/`: 0 hits.
- Case-insensitive `todo|fixme|kludge` pass: no lowercase variants in `crates byroredux tools`.
- `git log -G` over 995ed089b..HEAD: the only commit touching a token line is 11a20095b, a file move of the quoted FIXME.
- `triangle.frag` third-party attribution block (GLSL-PathTracer, MIT) is present.
- Not filed here because Dim 3 already has them: `crates/core/src/combat.rs:17-28` (closed #2962, TD3-2026-11-28-11) and `byroredux/src/cell_loader/refr.rs:248-266` ("pending #2359 Phase 2", TD3-2026-11-28-12). Extra evidence for TD3-12, which says the parity claim was not re-checked: `fill_from_bgsm` still has only `.bgsm` / `.bgem` arms, but `spawn/mesh_instance.rs:176-200` re-runs `merge_external_material` (which has the `.mat` CDB arm) on a swapped overlay target. So the comment's "silent no-op ... thence the spawned material" and its predicted divergence should be restated for that path. Not traced for every XATO case, and not run.
- `spatial_units_tests.rs:334` "tracked in #5170" (closed): a pointer to a deferral pin whose owner note is in `spatial_units.rs` and watal.md; left alone.
- Other phrase-scan hits (#456, #939, #2374, #3475, #4424, #4605, #6139, #6444, and the "until #N fixed it" history phrasing) read as history or provenance, not as live markers.

### Dimension 6

- `unimplemented!` / `todo!()`: 0. The 5 `panic!("not ...")` hits are all in test code (`skse_util.rs` below its `cfg(test)` at 223, `fragment/vm/tests.rs`, `music/controller.rs` test module).
- Stub-comment grep and an added-lines grep for stub / interim / no-consumer wording: the survivors read as declared gaps: bow and cast cooldown until an animation exists (BOW-DRW-004, PSC-CST-006), `actor_is_commanded` always false until summons exist, the Oblivion interim player class (OSL-NG-001), the `rtCacheResolved` word waiting on the radiance-cache pass, the `levelup` console command standing in for a Fallout / Skyrim menu, `ActiRecord` sound and radio refs with no consumer, `object_moat_cells` reported but not in the verdict, and Def Pack List (OPEN #4137).
- New crates `native-ui` and `xwma`: both are dependencies of production crates. Every `PageSnapshot` and `PageOutputs` field is referenced by the app. `xwma::next_s16` has only test callers but is decoder-library API; not filed.
- 68 new `Component` / `Resource` types: all are constructed or inserted in production. The five the pattern scan flagged (unit structs `ReferenceSkyOnly`, `ReferenceEnvironment`, `SettledAccumRoot`, `ReleasePackageHold`, `ModelPhantomTrigger`) are inserted and read. Spot checks of new components found readers; `SkillUseClasses` is installed from `scene/scene_runtime.rs:245`.
- New library-crate `*_system` functions (`self_damage`, `menu_open_close_event`, `vm_mod_event`, `quest_script_init`, `mcm_registration`, `skill_use`, `obscript_object_menu_mode`): all are scheduled or called from production.
- New VM native modules with no `module::` path reference (`extender_probes`, `game_utility`, `mcm_helper`) are `impl Vm` / `impl Checker` blocks declared in `natives/mod.rs`, so the dead-code lint covers them.
- New setting ids (arrow trajectory, three terrain-patch settings) are all read.
- Zero-reference candidates dropped as intentional: `HandCatalog::insert_*` (documented test-world builders), `SpellCatalog::insert_canonical`, `spawn_fixed_cuboid_rotated`, `source_scan::strip_comments` (cross-crate test helpers), `plugin::esm::decode_probe` (driven by `examples/inspect.rs` and a real-data test), `spt::recon` and `sfmaterial::first_supplying` / `test_support` (census examples and tests), `note_writer` (fixture entry point).
- `OblivionDamageSettings::condition_factor` has only a test caller; `player-archery.md` BOW-DMG-001 declares weapon condition read as full, so it is a declared gap. Its doc line "The caller multiplies this by ..." describes no current caller.
- EsmIndex maps added in the window (`partial_records`, `opaque_subrecords`, `equip_slots`) and the `oblivion_actor_value_slot` field are not part of the unconsumed-stub class (the last is read through an index accessor). `partial_records` is read by `records/provenance.rs`.
- `ROADMAP.md` compat matrix: only the minimal-record list was cross-checked against `records/`; the per-game cells were not re-measured.

### Dimension 7

- Previous findings spot-checked: TD7-2026-11-15-01 (no production `REGION_CELL_UNITS` / `const CELL = 4096.0` left; the one hit is `crates/plugin/examples/water_fixture_probe.rs:24`), -03 (`LOCAL_FIRE_MAX_*` now derived), -04 (`bindings.glsl` sized by `SKY_SH_COEFFICIENTS`). -02 and -05 are closed (#6981, #6984) and were not re-read.
- All new generated defines (terrain patch set, `TLAS_SBT_TAG_TERRAIN_PATCH`, `MATERIAL_OPACITY_MAP_WORD`, groundcover root angles, `ENV_BRDF_LUT_SIZE`, `MATERIAL_MIN_ROUGHNESS`, `RESTIR_ALPHA_FLOOR_MOVER_TAINTED`, debug modes 20-25) originate in `shader_constants_data.rs`.
- Pins confirmed present: `MATERIAL_MIN_ROUGHNESS` against `PbrMaterial::MIN_ROUGHNESS` (`material_tests.rs:702`); `MATERIAL_KIND_WORD` / `MATERIAL_OPACITY_MAP_WORD` against `offset_of!` (`:2152`); the 2048-float BRDF table against the LUT size (const assert, `scene_buffer/buffers.rs:628`); `TerrainPatchPush` at 80 bytes (`terrain_patch.rs:899`).
- `terrain_patch.comp`: vertex stride and offsets, lattice, readback and mask-shift values all use generated names; the TLAS tag matches in `tlas.rs` and `groundcover_cover.glsl`. The 3x3 neighbour-bit formula `(dr+1)*3+(dc+1)` is typed in GLSL (twice) and in `neighbour_bit`; it is a fixed 3x3 layout and was not filed.
- `far_sun_shadow.comp` takes its workgroup size from the generated header and `composite.rs:1381` dispatches with the same constants. Its march tunables (8000 reach, 48 taps, bias and thickness clamps) have no CPU counterpart.
- `65504.0` clamps are the half-float maximum (format-defined), not filed.
- NIF blocks delta: new gates use `version::bsver::{STARFIELD,FO76}`. A tree-wide scan of `blocks/` for bare `bsver` / `NifVersion` comparisons found only test lines, `bs_geometry.rs:399` (the block's own version field) and `np_ragdoll.rs:331` (Havok packfile version, format-defined).
- ESM records delta: the CTDA FormID sentinels have one home (`condition.rs:676`); the player `NPC_` id is the single `PLAYER_NPC_FORM_ID`. The imagespace 204/208 and water offsets showing as added lines are older lines reformatted by `153f611a7`.
- Not filed: `GBUFFER_BYTES_PER_PIXEL = (5*4 + 1 + 8) * MAX_FRAMES_IN_FLIGHT` is hand-derived from the attachment formats but matches the seven formats declared in `gbuffer.rs` today.

### Dimension 8

- **`allow(dead_code)`**: 45 hits, matching the baseline. The diff against 995ed089b adds only the three reasoned `crates/menuxml/tests/common/mod.rs` allows (plus one reasoned `cfg_attr(not(feature = "debug-server"), allow(unused_variables))`). Spot-checked as still justified: `LootSelection::Stack` (still never constructed, #4464), `InputAction::Pause` (matched, never produced), `VatsMode` (`MenuMode`/`ScanMode`/`Playback` only appear in a display match; VATS #6645-#6648 are open), `INHERIT_MAP`, `QueryRead` / `ComponentRef` guards, `LightHeader.count`, the `build.rs` `Vertex` layout mirror, `VF_*` schema bits, the corpus-test helpers. Note only: the `as_u32` reason on `VatsMode` says "consumed by" a `GetVATSMode` function that does not exist yet.
- **`#[deprecated]`, `// removed:` breadcrumbs, `fn *_unused`**: no hits. "removed" / "retired" comments found describe behaviour or history, not leftover stubs.
- **`_`-prefixed parameters**: a signature scan outside trait and trait-impl blocks, diffed against 995ed089b, found only new ones whose signature is fixed by a scheduler system, a handler or dispatch table, or a save-column codec (`obscript_more`, `commands/mcm.rs`, `save_profile` / `load_profile`, `indicator::oblivion`, the `check_skse_*` checker table, test callbacks). `actor_is_commanded` is a declared gap (Dim 6).
- **Unused dependencies (hand check)**: every `[dependencies]`, `[dev-dependencies]` and `[build-dependencies]` entry of every non-vendored manifest has a reference in its own package; every `[workspace.dependencies]` entry has a consumer. The one normal dependency used only outside production source is `byroredux-nif`'s optional `dhat` (behind `dhat-heap`, used by its allocation tests; an optional dep cannot be a dev-dep). `byroredux-renderer`'s build-dependency on `byroredux-core` is used through `include!`d `shader_constants_data.rs`. This agrees with the green machete job.
- **Features**: each declared feature has a consumer or a CI lane. `recon` is now also on in any all-targets or test build through plugin's dev-dependency (see TD8-01). `scripting/save` is enabled by both of its dependents (known, listed in the skill).
- **Zero-reference `pub` scan** (name count over all tracked `.rs`, comments removed, strings blanked): beyond TD8-02 and the TD6 items, the function-shaped hits are the three bink2 diagnostics already excluded by the last report. The rest are format-vocabulary constants (shader, BSX, scene, worldspace and record-type flags). `RENDER_DEBUG_MODES` was found by the follow-on "definition plus string mentions only" pass.
  - Noted, not filed: `UiManager::load_swf_with_profile` has had no caller since before the window; it is documented in `docs/engine/ui.md` and kept as the negative control of a doc-signature test. `pub type NiTriStrips = NiTriShape` has no user.
- **Compat re-exports**: the `pub(crate) use crate::components::{PickedUp, HiddenFirstPerson, NpcAppearanceHidden, PlayerEntity, ..}` forwards from #6714 are deliberate, commented, and heavily used through the old paths (`systems::PlayerEntity`, `inventory::PickedUp`). Not filed.
- **New test-only `pub` items**: no further ones to add to TD6-2026-11-28-02. A pre-window backlog of `pub` items with only test callers exists (many are test helpers, shader CPU mirrors or documented harness entry points such as `import_nif`); it was not triaged one by one and nothing from it is filed.
- **Placeholders**: `crates/cxx-bridge` and `crates/platform` have the same single consumers (`native_hello` log line; the window module). The only window commit touching them is 153f611a7, a readability refactor.
- **Young crates** (`xwma`, `native-ui`): no zero-reference function. `xwma::next_s16` is already covered by Dim 6.
- `#[allow(clippy::..)]` reason comments: guard-enforced (#5622); not re-swept.

### Dimension 9

- **Prior Dim 9 findings**:
  - TD9-2026-11-15-01: `parse_rate_fo4_esm` is now pinned (#6990).
  - TD9-2026-11-15-03: CI now runs `cargo test -p byroredux-core --no-default-features --lib --tests`.
  - TD9-2026-11-15-04: `spt ui pex video` are now in the parsers loop.
  - TD9-2026-11-15-02: its four scans are in the #6686 record (sixth pass).
- **Closed HIGH/CRITICAL in the window** (closed since 11-14; #7444, #7404, #7315, #7314, #7288, #7153, #7123, #7076): the fix commits add non-ignored tests and no new `#[ignore]`.
  - The #7314 and #7315 guards depend on `BYRO_LOCK_ORDER_CHECK=1`. The `lock-order-check` job runs the workspace including the binary.
  - #7444's GPU-only wiring scan states its reason and uses `production_text`.
  - #6916 and #6917 closed right at the baseline; I found no fix commit by number and did not trace them.
- **Older unpinned ignored tests that cite closed HIGH/CRITICAL issues**: not filed. Examples are `dlccoast_header_classifies_as_fallout4`, the load-order and LOD-descriptor tests (all already judged on 11-15), and the HKX, FaceGen, equip and WATR ones. The NIF parse-rate pair is reached by the corpus job filters.
  - Correction to the 11-15 report: `parse_rate_fnv_esm` and `parse_rate_fo3_esm` do cite closed issues inline (#533, #534, #536 critical; #442, #443, #538, #808, #1538 high). Default-lane synthetic tests for them exist in `records/weather.rs`, `records/tests.rs` and `misc/world/tests.rs`, so this stays below MEDIUM.
  - For #3217, #3408, #4653, #5151, #5659 and #6211 I confirmed default-lane coverage by grep hits only, not by reading each body.
- `vanilla_archives_have_zero_nisequencestreamhelper` (#689) matches no corpus filter, but it pins an audit premise rather than a code fix.
- **Pin list**: the lane map matches the script. The name-validity guard exists.
- **CI**: the last 12 `ci.yml` runs, including a8ee65d44, concluded `success`.
- **Feature lanes**: the window's manifest diff adds plugin `save`, which workspace unification turns on (the binary enables `scripting/save`, which enables it). It also adds two `spt` examples with `required-features = ["recon"]`, which the `--features recon --examples` check covers. Vendored `third_party/ruffle` features were not assessed. The three `dhat-heap` test files are exactly the three the job names. `spt` recon and the three binary feature states keep their lanes.
- **`--exclude byroredux-ui` in the lock-order lane**: its comment is out of date, since the adapter probe it waits for has landed. `byroredux-ui` has no `byroredux-core` dependency, so no ECS lock coverage is lost. Not filed.
- **UI adapter-gated tests**: 15 sites self-skip on hosts with no Vulkan adapter, and so report green in hosted CI. This is the documented #4595 design. Not filed.
- **Assertion-free or vacuous sample over new tests**: names without an inline `assert` delegate to asserting helpers or `expect`-style checks (the ones I opened or whose helper names assert). I found no commented-out assertions or tautologies by script. The load-order timing tests assert a scaling bound. I did not open every helper.
- **Golden frames**: `golden_frames.rs` is still wired in `rt-correctness.yml` (manual-only).
