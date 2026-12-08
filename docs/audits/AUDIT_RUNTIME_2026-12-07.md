# Runtime Telemetry Audit — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: [AUDIT_RUNTIME_2026-10-31.md](AUDIT_RUNTIME_2026-10-31.md) (HEAD `670f81917`) · **Audited**: telemetry diff, golden frames, harness contracts, change-selected smoke gates, real-data pins · **Unchanged since baseline (skimmed)**: none

**Tier and window**: core plus change-selected (not `--full`), `--game all`. The window `670f81917..325a9f05f` is 2,374 commits and selects nearly the whole matrix, so this was close to a full run. The `--full`-only items are listed under "Not run".

**How it ran**: release and debug builds from the frozen worktree with rustc 1.100.0 into `/mnt/data/tmp/byro-audit-1207/target`. Every gate ran serially under `env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run`, from a shadow root in `/tmp/audit/byro-1207/runtime/root` whose script copies point at that target. `capture.sh`'s survivor sweep was disabled. No baseline or golden image was updated.

**Environment limits**: RTX 4070 Ti, driver 580.196.07. No audio device. Xvfb presentation holds frame rate at about 25 to 31 fps, including the cube demo, so fps and frame times are not comparable with earlier runs.

## Headline

1. **No gating asset metric regressed.** Missing base-colour textures, failed meshes and skin overflow are unchanged on all five games.
2. **A load can leave the session unable to save** (RT-1, HIGH, FO3/FNV).
3. **A Fallout: New Vegas new game does not get past Doc Mitchell's exam** (RT-2, HIGH).
4. **Many red gates are stale harnesses.** Behaviour changed and the gate was not updated. Where a diagnostic copy could prove that, the finding says so.
5. **All five telemetry baselines and two of three golden frames are stale** (RT-6, RT-7).

## Per-game telemetry

Pose rows match on all five (Oblivion `camera_forward` differs by 0.000001, inside tolerance). `mode=renderer-static`, `upscaler=fsr3/quality` (853x480 to 1280x720), `stats` vs `bench:` entity delta 0. fps is advisory.

| Game / cell | Status | entities | draws cmds / batches / calls | lights pt / spot | skin live | tex base / mesh fail / overflow | fps |
|---|---|---|---|---|---|---|---|
| fnv FreesideAtomicWrangler | drift | 6985 → 8937 | 2069/503/118 → 2069/505/119 | 30/0 same | 106 same | 1 / 0 / 0 same | 141.5 → 29.5 |
| fo3 MegatonPlayerHouse | drift | 3626 → 2953 | 1515/516/62 → 336/109/6 | 11/0 same | 3 same | 0 / 0 / 0 same | 84.3 → 29.6 |
| oblivion ICMarketDistrictTheGildedCarafe | drift | 969 → 2637 | 336/18/2 same | 8/0 same | 10 same | 0 / 0 / 0 same | 171.3 → 30.6 |
| skyrim_se WhiterunDragonsreach | drift | 9809 → 10436 | 2495/643/34 → 2475/637/33 | 28/0 same | 123 → 142 | 0 / 0 / 0 same | 160.2 → 24.4 |
| fo4 InstituteBioScience | drift | 14061 → 10895 | 2471/710/110 → 2328/678/100 | 680/5 → 151/4 | 258 → 95 | 1 / 0 / 0 same | 62.3 → 25.1 |
| starfield | NOT RUN | no baseline | | | | | |

All five cells were also screenshotted and render correctly (`/tmp/audit/byro-1207/runtime/probe/montage.png`). The Fallout 3 house is its unthemed starting state.

## Gate matrix

| Group | Pass | Fail | SKIP / NOT RUN |
|---|---|---|---|
| Core | `capture.sh --self-test`, both contract scripts, baseline schema tests, shaft golden | cube and combustion goldens (RT-7) | |
| P0 / P1 | p0 on five games; p1 simulated-time FNV and Skyrim (FNV passed on its re-run) | | plain p1 needs a display |
| P2 | FO3 with the Block key corrected | FNV, FO3, Skyrim, FO4 as shipped (see "Already tracked") | |
| P3 / P4 / P5 / P6 | p3-hud and p3-player-body (FNV, Skyrim); p4 and p5 quest (both routes); p5-f5-f9 (FNV, FO3); p5-door-transition; p5-door-round-trip (Skyrim, FO3, FO4); p5-soak | p5-save-restart FNV/FO3 (RT-9); p6-loading-model (RT-11) | |
| Water / exterior | w1 (FNV, Skyrim); w2 (FNV); m-exteriors static, boundary, cycle, water on five games plus fo3-wasteland; tsd1; m34; m-trees | | soak is `--full` |
| Renderer | Cornell oracle 12/12; bench determinism; interior-godrays; exterior-shafts; fog-grid-seam; interior-shafts FO3, Oblivion, Skyrim (Skyrim gap row left open) | interior-shafts FNV, FO4 (RT-16); exterior-shafts-content Oblivion view only (#6726, #7429); RCG-COV below its 0.99 target (every row at or above the 11-20 baseline, not a finding) | |
| Actors / combat | m41-equip; m41-ragdoll; VATS (5); loot (3); skyrim block, oil pool, archery; oblivion armor, block, archery, spellcasting, actor values, fall, live load; door-runtime (4); cell-skinned statics (5); m65 (2); perk entry points | fo4-ragdoll (RT-12); m47-2-bleedout, oblivion-ghost, oblivion-level-up (RT-5) | |
| Crafting / M43 | crafting FNV, FO3, FO4, mods; 11 of 13 M43 gates | m43-item-drop, m43-adia-conversations (RT-8) | crafting-starfield exits 77 by design |
| Scripting / AI / quests | m42 eat-sleep, Oblivion packages, Skyrim ambient; m47 triggers, m47-3; xct census (5) and scripted move | sm1 (RT-8); m42-package-procedures (RT-3); fnv-ghost-town-gunfight (RT-4); fnv-new-game (RT-2); fnv-vcg02-route (RT-17) | dt2 SKIP and dt1 voice phases (no audio; dt1 greet phase passed) |
| UI / audio / video | M48 menu load, menu stack, five HUD smokes, FO4 meters and compass; xwma-effects; music-fnv; Bink flags and start sequences | music-fo3 (RT-13); music-oblivion (RT-14); Skyrim HUD meters (RT-15) | xwma-music Skyrim/FO4 (no audio) |
| Mods | lmc-fold-conformance | lmc-activation (RT-10); lmc-profile-change-save (RT-1) | `lmc-conformance.py` (no corpus) |
| Measurements | mot-locomotion, mem-residency recorded; RCG-FLAT report only | | |
| Real-data pins | 73 of 74 | `fo3_dialogue_declined_by_unmodeled_conditions` (already reported as FO3-D2-001) | |

**Not run**: M-LIGHT A15/A16/A18, `fsr-bench-matrix.sh`, `material-provider-matrix.sh`, `m-exteriors soak` (all `--full` only); `m-light-portal-sky.sh` (needs a control binary); `r6a_stale_15_bench.sh` (not a gate); Starfield telemetry. Run with `--full` for the first group.

## Findings

### RT-1: After a load that does not cover every resident actor, saving is refused

- **Severity**: HIGH
- **Dimension**: Smoke gate (mods / save)
- **Location**: `byroredux/src/save_io/live_load.rs` (post-reload `restore_resources`, line 834); `byroredux/src/inventory/mod.rs` (`apply_fallout_condition`)
- **Status**: NEW
- **Game / Cell**: FNV (code path is FO3 and FNV), `GSProspectorSaloonInterior`
- **Baseline / Current**: gate written 11-23 to pass / fails 2 of 2 on a clean build
- **Description**: The cell reload spawns actors first, and a damaged Fallout weapon or armour piece allocates an entry in the live `ItemInstancePool`. The load then replaces the whole pool with the saved one. An actor with no saved inventory row keeps ids that point into the discarded pool. `byroredux-save`'s validator then refuses every save.
- **Evidence**: `lmc-profile-change-save.sh` loads slot 3, made in a cell of a plugin that is no longer loaded, so the player stays in the saloon. The load logs 10 `[ItemInstance] ... not live in ItemInstancePool` warnings (entities 8486, 8510, 8673), and `save 4` answers `save ABORTED: 10 referential-integrity issue(s)`. `648b5935e` (11-30) added the spawn-time allocation, a week after the gate was written.
- **Impact**: The player cannot save after the load. Whether leaving the cell clears it was not tested. By reading the code (not observed): any resident actor or container with no saved row, such as one added by a new mod, takes the same path. If the saved pool does hold an entry at a dangling id, the actor would silently share another item's state and pass validation.
- **Related**: #4135 (the same pool, other direction). Seen once on 11-30 on a build with uncommitted work and not filed; this is the clean-build reproduction.
- **Suggested Fix**: After installing the saved pool, re-allocate (or clear) the instances of resident inventories that the delta overlay will not replace. Pin it with a test that loads a snapshot lacking a spawned actor's row.

### RT-2: A New Vegas new game stalls at VCG01 stage 80

- **Severity**: HIGH
- **Dimension**: Smoke gate (route)
- **Location**: Travel package movement; gate `docs/smoke-tests/fnv-new-game.sh`
- **Status**: NEW
- **Game / Cell**: FNV, `GSDocMitchellHouse`
- **Baseline / Current**: gate expects stage 200 and VCG02 / stalls at stage 80 in 4 of 4 runs
- **Description**: The player sits on the couch and Doc Mitchell never reaches the exam spot, so the quest does not advance.
- **Evidence**: `pack.ambient` shows `VCG01DocMitchellTravelToExamSpot` (001055BD), kept as must-complete, with `walk: straight line (no resident-tile path for the goal), 0 cached waypoints`. `actor.where 0x00104c0f` reads (1704, 7364, -1971) in two samples 5 s apart. No menu or dialogue is open.
- **Impact**: The documented new-game route of the reference title does not complete. Only run headless at about 30 fps; not tried on a display.
- **Related**: RT-3, RT-4, RT-17 (other NPC movement that does not complete; no shared cause established). The gate was last extended in `51b689545` (11-17). Not bisected.
- **Suggested Fix**: Find why no resident navmesh path exists to the exam-spot marker, and why the straight-line fallback stops. Bisect with the gate.

### RT-3: One of three Atomic Wrangler gamblers never reaches its seat

- **Severity**: MEDIUM
- **Dimension**: Smoke gate (AI)
- **Location**: `byroredux/src/systems/find_package.rs` and the walk it drives
- **Status**: NEW
- **Game / Cell**: FNV, `FreesideAtomicWrangler`
- **Baseline / Current**: 3 of 3 seated, "passed twice" (`f5746dd57`, 11-28) / 2 of 3 in 3 runs
- **Description**: Gambler REFR 0011F957 keeps `FindProgress { target: 38, done: false }` and never logs `sat down`.
- **Evidence**: Still true after a 40 s wait in a diagnostic copy. `pack.ambient` shows a navmesh path with 11 cached waypoints, and the actor sits near (2520, 13916, -2765).
- **Impact**: A furniture Find can walk indefinitely.
- **Related**: RT-2. Range `f5746dd57..325a9f05f`, not bisected.
- **Suggested Fix**: Trace the walk of that actor to furniture 38; check for a blocked-without-progress state.

### RT-4: Sunny Smiles never force-greets at Ghost Town Gunfight stage 65

- **Severity**: MEDIUM
- **Dimension**: Smoke gate (quest route)
- **Location**: cross-cell travel / force-greet; gate `docs/smoke-tests/fnv-ghost-town-gunfight.sh`
- **Status**: NEW
- **Game / Cell**: FNV, `GSGasStation`
- **Baseline / Current**: route to stage 100 (`1ffe8a959`, 11-30) / waits 60 s for topic 0x105CFF, 3 of 3
- **Description**: With "Join up with Sunny" shown, no NPC offers the topic.
- **Evidence**: The log shows `actor 00104E85 -> Interior GSGasStation`; `actor.where` then reports her offscreen, travelling back to the saloon, where she arrives 90 s later.
- **Impact**: The quest cannot be continued by the gate's route.
- **Related**: Candidate, not proven: `bd301fadd` (#7688, a relocated actor travels home), one of several 12-01 AI changes. Not bisected.
- **Suggested Fix**: Check which package she selects on arrival at the gas station.

### RT-5: Three more gates fail because a struck NPC now fights back

- **Severity**: MEDIUM
- **Dimension**: Harness (combat)
- **Location**: `docs/smoke-tests/m47-2-bleedout.sh`, `oblivion-ghost.sh`, `oblivion-level-up.sh`
- **Status**: NEW (siblings of #7801, which covers `p2-melee-core` only)
- **Game / Cell**: Skyrim, Oblivion
- **Baseline / Current**: written before `36f96b474` (#7678, 12-01, "no smoke gate run") / fail
- **Description**: Each gate assumes the player is the only attacker or takes no damage.
- **Evidence**: bleedout: after 11 swings the player (entity 4521) is dead, `GetDead` = 1. Ghost: `combat.status` `last_target` is the player. Level-up: current Health is 58 where the gate expects 86; a copy reading `GetBaseAV Health` passes.
- **Impact**: Essential bleedout and Resist Normal Weapons are not verified live.
- **Related**: #7801. Its note that other games were not run: FNV and Skyrim `p2-melee-core` also fail this way here (player killed).
- **Suggested Fix**: Take #7801's per-aggressor trace, keep the player alive in these gates, and read base Health.

### RT-6: All five telemetry baselines predate intended behaviour changes

- **Severity**: MEDIUM
- **Dimension**: Telemetry baseline
- **Location**: `.claude/audit-baselines/runtime/`
- **Status**: NEW
- **Game / Cell**: all five, baseline cells
- **Baseline / Current**: regenerated 10-28 / table above
- **Description**: `entities_total` is outside ±2% on every game; FO3 and FO4 draws and FO4 lights fell sharply.
- **Evidence**: `entities_total` = "Scene ready" count plus the XCT-LOC-005 logical identities (`7af55a0df`), residual 0 on all five: 6923+2014, 1727+1226, 967+1670, 9336+1100, 10389+506. FO3 and FO4 drops: `bf0c70bfb` applies the enable-parent table before interior expansion (737 and 561 references withheld). Skyrim `skin_copy_bytes` 156672 to 7936: #7675. Skyrim's scene count also moved 9775 (10-31) to 9336, which is **not attributed**.
- **Impact**: The telemetry diff cannot detect a new regression until regenerated. Logical identities (up to 63% of the Oblivion total) also dilute the ±2% band.
- **Related**: none
- **Suggested Fix**: Attribute the Skyrim delta, then regenerate. Gate scene entities and logical identities as separate rows.

### RT-7: Cube and combustion golden frames no longer match

- **Severity**: MEDIUM
- **Dimension**: Golden frames
- **Location**: `byroredux/tests/golden_frames.rs` baselines
- **Status**: NEW
- **Game / Cell**: synthetic labs
- **Baseline / Current**: combustion captured `cc9bc7338` (10-22), cube `7cdc0c7ff` (09-21) / 90.55% of pixels differ (max 86); 0.12% differ (max 76)
- **Description**: Combustion is a whole-frame tone shift. Cube differs on silhouette edges only; it passed on 10-31.
- **Evidence**: `/tmp/audit/byro-1207/runtime/golden/`. The shaft lab passes.
- **Impact**: Two of three golden cases are permanently red. Which commit moved each was not established.
- **Related**: #5854 (closed; same pattern for the combustion golden).
- **Suggested Fix**: Review the two images, then re-bless. The CI lane is manual dispatch only, so run it with renderer changes.

### RT-8: Three Story Manager gates wait for a log line their filter suppresses

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/m43-item-drop.sh`, `m43-adia-conversations.sh`, `sm1-story-manager.sh`
- **Status**: NEW
- **Game / Cell**: Skyrim
- **Baseline / Current**: pass / time out
- **Description**: `6413d542b` (#6716, 11-06) moved `Installed Story Manager tree` to `byroredux::scene::scene_runtime`. `RUST_LOG` in these three does not include it; `m43-crafting.sh` was updated.
- **Evidence**: All three pass with `byroredux::scene::scene_runtime=info` added.
- **Impact**: Three feature gates dead for a month. The contract check cannot see this.
- **Related**: #6613 (same class)
- **Suggested Fix**: Add the target to the three filters.

### RT-9: p5-save-restart rejects the second pose-restore line

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/p5-save-restart.sh` (loading-cover `awk` check)
- **Status**: NEW
- **Game / Cell**: FNV, FO3
- **Baseline / Current**: pass / "save loading cover lifecycle out of order"
- **Description**: `0cd2257ce` (#7694) calls `restore_loaded_pose` twice, so the line is logged twice.
- **Evidence**: A copy accepting a repeated line passes both games, including the later pose and re-save checks.
- **Impact**: The restart gate never reaches its pose and re-save checks.
- **Related**: #7694
- **Suggested Fix**: Accept a repeat, or log only the final restore.

### RT-10: lmc-activation expects fixed load-order indices

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/lmc-activation.sh` (leg 8: `1  ModA.esp`, `2  ModB.esp`)
- **Status**: NEW
- **Game / Cell**: FNV with DLC
- **Baseline / Current**: ModA at index 1 / index 10
- **Description**: `2ad593586` (#7598) places masters ahead of plugins. DLC masters activated by their `.nam` files now come first.
- **Evidence**: A copy matching names without indices passes.
- **Impact**: Red on any install with the DLCs.
- **Related**: #7598
- **Suggested Fix**: Assert relative order.

### RT-11: p6-loading-model checks a line before it can be written

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/p6-loading-model.sh` (leg 2)
- **Status**: NEW
- **Game / Cell**: Skyrim
- **Baseline / Current**: pass / fail 2 of 2
- **Description**: It waits for `model stage`, then immediately greps `presented before scene teardown`.
- **Evidence**: The line is in the kept engine log, up to 1 s later. All other checks pass.
- **Impact**: A false failure.
- **Related**: none
- **Suggested Fix**: Wait for the later line.

### RT-12: fo4-ragdoll targets a reference that is correctly not spawned

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/fo4-ragdoll.sh`
- **Status**: NEW (same stale reference #7801 notes for the P2 fixture)
- **Game / Cell**: FO4, `MedTekResearch01`
- **Baseline / Current**: pass / `lvlferalghoul 0x084CEC not found`
- **Description**: ACHR 00084CEC has enable parent 00100D0A, which is Initially Disabled, so `bf0c70bfb` withholds it.
- **Evidence**: Read from the master's record headers and XESP.
- **Impact**: The FO4 ragdoll chain is not verified.
- **Related**: #7801
- **Suggested Fix**: Pick a reference without a disabled parent (000860BE has none).

### RT-13: The Fallout level-up sting waits for the level-up menu to close

- **Severity**: LOW
- **Dimension**: Smoke gate (audio)
- **Location**: `byroredux/src/music/mod.rs` (`music_system`, `Stage::Update`); `docs/smoke-tests/music-fo3.sh`
- **Status**: NEW
- **Game / Cell**: FO3 (shared with FNV), `MegatonCratersideSupply`
- **Baseline / Current**: sting immediately / `Sting: none` while `LevelUpMenu` is open
- **Description**: Since `e6900ece9` (11-30) a level-up opens a pausing menu. Paused frames do not run the scheduler, so the queued sting is not consumed.
- **Evidence**: Level 1 to 5, `ui.menus` shows `LevelUpMenu ... paused=yes`, `music.status` shows no sting.
- **Impact**: The sting is late (MUS-STG-002), and the gate is red. Its death-sting step after this was not reached.
- **Related**: RT-14
- **Suggested Fix**: Consume queued stings on paused frames, or decide that the delay is intended and close the menu in the gate.

### RT-14: music-oblivion expects the old status wording for a death sting

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/music-oblivion.sh:129`; `byroredux/src/music/controller.rs` (`mix_for`)
- **Status**: NEW (seen 12-05, not filed)
- **Game / Cell**: Oblivion
- **Baseline / Current**: `a sting's silence` / `Playing (paused under Sting)`
- **Description**: `0ee86586a` moved the audible-sting arm ahead of the silence arm. The music is stopped either way.
- **Evidence**: Every earlier step passes.
- **Impact**: A permanent false failure on the last step.
- **Related**: RT-13
- **Suggested Fix**: Accept either label while the sting plays.

### RT-15: The Skyrim HUD meter control band changes between captures

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/m48-skyrim-hud-meters.sh` (stamina band)
- **Status**: NEW (known as intermittent since 11-17)
- **Game / Cell**: Skyrim, `BleakFallsBarrow01`
- **Baseline / Current**: 0 px / 1331, 1232, 1359 px in 3 runs
- **Description**: The full stamina bar is dimmer in the second capture; it appears to be fading.
- **Evidence**: `/tmp/audit/byro-1207/runtime/hudmeter_crop.png`. The health bar responds correctly.
- **Impact**: Now fails consistently on this host.
- **Related**: none
- **Suggested Fix**: Pin stamina below full for the control.

### RT-16: Sealed-interior shaft controls fail on animated geometry

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/interior-shafts-content.sh` (`sealed` rows)
- **Status**: NEW for `Vault111Cryo`; `NCRPrisonBlockB` is recorded in `M55_LIGHTING_GATES_2026-11-15.md`
- **Game / Cell**: FO4 `Vault111Cryo`, FNV `NCRPrisonBlockB`
- **Baseline / Current**: Vault 0.0000 to 0.0010% / 0.44%, 0.48%; NCR 0.40%
- **Description**: A foreground object is in a different position in the midnight capture than in the two noon captures.
- **Evidence**: Cropped captures of the Vault pose; with `BYRO_BENCH_HOLD_FREEZE_SIM=1` it passes at 0.01%. The NCR cell was not re-run here.
- **Impact**: False light-leak failures. `TrinityTower01` also failed once and passed on re-run.
- **Related**: none
- **Suggested Fix**: Freeze the simulation for sealed rows.

### RT-17: Sunny does not route through the saloon door on the VCG02 route

- **Severity**: LOW
- **Dimension**: Smoke gate (route)
- **Location**: `docs/smoke-tests/fnv-vcg02-route.sh`
- **Status**: NEW (seen 11-28, not filed)
- **Game / Cell**: FNV, `GSProspectorSaloonInterior`
- **Baseline / Current**: reaches the range / stays at (461, 3460, -337), 2 of 2
- **Description**: Fails after "Sunny agreed to teach the player".
- **Evidence**: The 11-28 observation traced part of it to the script never recording the meeting, and found a second stop at a door after fixing that. Not re-verified here.
- **Impact**: The outdoor half of the route is ungated.
- **Related**: RT-2, RT-3, RT-4
- **Suggested Fix**: Record the meeting in the script as `p5-fnv-quest-persistence.sh` does, then trace the door stop.

## Already tracked, not re-filed

- `p2-melee-core` expects Block on `C` (now `X`, `9feaee8c5`) and the FO4 fixture names a withheld ghoul. #7801 says both are being fixed separately.
- `p2-melee-core` FNV and Skyrim: player killed by retaliation (#7801).
- `exterior-shafts-content` Oblivion view (#6726, #7429).
- FO3 declined-dialogue pin (FO3-D2-001 in this suite).

## Next step

`/audit-publish docs/audits/AUDIT_RUNTIME_2026-12-07.md`

Logs and captures: `/tmp/audit/byro-1207/runtime/` (`results.tsv`, `gates/`, `tmp/`, `capture/`).
