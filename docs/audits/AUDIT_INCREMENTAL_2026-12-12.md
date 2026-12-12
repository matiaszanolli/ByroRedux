# Incremental audit — 2026-12-12

**HEAD**: c17604a3e · **Baseline**: `b83efe25f` (HEAD of `AUDIT_TECH_DEBT_2026-12-09.md`) · **Audited**: delta only, 78 commits, 357 files · **Unchanged since baseline (skimmed)**: not applicable

The working tree was clean, so the default scope (`git diff HEAD`) was empty. This run covers the commits since the newest HEAD that any audit report recorded. **Not covered:** `325a9f05f..b83efe25f` (213 commits) got tech-debt and performance audits only.

**Verdict:** `main` does not build, and has had no green CI run since `aa8cc32bc` (2026-12-09 14:39 UTC). With the four breaks reverted in a throwaway worktree, all 14,534 tests pass, but several shipped features are wrong and the issue tracker shows unfinished work as done.

## 1. Change summary

| Theme | Main commits |
|---|---|
| Memory residency Phase 6: placed references released and decoded again on demand | 338898256, 52289ea04, 8ac90276d, 1db2190e7, 9e2ee817f |
| Schedule refactor: movement systems into a new `PrePhysics` stage | 8f082597c |
| Gameplay fixes (Oblivion items and water, bed sleep, mod roots) | 385fafc1d to 724642b5e |
| Tech-debt consolidation (hashes, SplitMix64, half floats, SpeedTree) | 69c15ae1f to b2b327d2b |
| Settings, SVGF format, "doc-rot", crafting, issue closures | 3bb9f9f60, d5e77e983, 54d675f7d, 0e778651a, c583041d7, 28c0d70d4, 1859d9ada |

## 2. Routing map

| Area | Paths | Owners applied | Findings |
|---|---|---|---|
| Record release | `crates/plugin/src/esm/`, `byroredux/src/cell_loader/`, `memory_report/` | esm, concurrency, performance, save | 08, 09, 10, 13, 21, 25 |
| Renderer and assets | `crates/renderer/`, `crates/bsa/`, `asset_provider/` | renderer, safety, performance, parsers, nifal | 02, 03, 18 |
| Gameplay, scripting, records | `equip`, `inventory`, `crafting`, `jail`, `oblivion_rest` | gameplay, scripting, esm, save | 04, 07, 20 |
| Schedule and ECS | `boot/schedule/`, `systems/`, `components/`, `crates/core/src/ecs/` | ecs, concurrency, physics | 12, 14–17, 23 |
| Consolidation | `crates/core/src/hash.rs`, `crates/spt/`, `docs/smoke-tests/` | speedtree, tech-debt, runtime | 06, 19, 22 |
| Docs and tracker | `docs/`, `.claude/`, root `*.md` | tech-debt | 05, 11, 24 |
| Unrouted | `DOC_ROT_PLAN.md`, `PLAN_7952_7953.md` | none | 24 |

### What was run

| Check | Result |
|---|---|
| `cargo test --workspace` at HEAD | does not compile |
| Same, in a worktree with four reverts (INC-01, INC-06), lock-order detector off and on | 14,534 passed, 0 failed, 589 ignored, both times |
| `spt` recon lib tests, core without `parallel-scheduler`, renderer unsafe-block gate | pass |
| `spt` recon examples, the three binary feature checks (with the four reverts) | pass |
| `cargo clippy -D warnings` | fails (INC-18) |
| `check-shader-artifacts.sh` | fails: `svgf_temporal.comp.spv` |
| CI's 5-frame validation bench on lavapipe, lock-order detector on (worktree build) | no errors, no panic, RT active; warnings for INC-02 and for five unused vertex outputs |
| Text, doc-owner, PRD, LMC, smoke-contract, byro-dbg and `cargo machete` gates | pass |

Not run: `#[ignore]`d real-data lanes, smoke gates that need game data, any run on real GPU hardware.

## 3. Findings

Severity follows `_audit-severity.md` with the routing risk floor. Where the floor is higher than the impact, both are given.

### INC-01: `main` does not compile
- **Severity**: CRITICAL
- **Dimension**: build
- **Location**: `byroredux/src/save_io/live_load.rs:787`, `byroredux/src/ragdoll_pose_tests.rs:29-99`, `byroredux/src/ragdoll_pose.rs:601`
- **Status**: NEW
- **Changed in**: 28c0d70d4 (titled "Add plan…"), 1859d9ada
- **Description**: three separate errors in `byroredux`. A log statement was collapsed into one comment line, which swallows the block it opens and leaves a delimiter unclosed. A doc block and two new test functions were pasted between a test's signature and its body. `AccumRootBind` lost `#[derive(Debug, Clone, Copy)]`.
- **Evidence**: `this file contains an unclosed delimiter`; ``expected one of `->`, `where`, or `{` ``; `E0507` at `ragdoll_pose.rs:982`.
- **Impact**: the engine cannot be built from `origin/main`. CI's test, clippy and Vulkan validation lanes cannot reach the code. Failures that appeared behind it (INC-02, INC-06, INC-18) went unnoticed.
- **Suggested Fix**: restore the closing `};` and put the log statement on real lines; restore the test signature and drop both placeholder tests (one takes arguments, so it cannot be a `#[test]`); restore the derive.

### INC-02: SVGF writes indirect light through mismatched image formats
- **Severity**: HIGH
- **Dimension**: renderer
- **Location**: `crates/renderer/shaders/svgf_temporal.comp.spv`, `crates/renderer/shaders/svgf_atrous.comp:53`, `crates/renderer/src/vulkan/svgf.rs:131-149`
- **Status**: NEW; #8014 (open) is not fixed by these commits
- **Changed in**: 3bb9f9f60, d5e77e983
- **Description**: `INDIRECT_HIST_FORMAT` became `R16G16B16A16_SFLOAT`. The temporal GLSL was edited but its SPIR-V was not rebuilt. `svgf_atrous.comp` was not edited, and its ping-pong images are created with the same constant.
- **Evidence**: `spirv-dis` shows `R11fG11fB10f` in the committed temporal module; `svgf_atrous.comp:53` declares `r11f_g11f_b10f`. A lavapipe run with the validation layer (worktree build) reports the mismatch at `vkCmdDispatch` for both `outIndirect` (binding 6) and `outColor` (binding 4): "will produce undefined values to the whole image". It is a warning, so CI's error-only filter would not fail on it.
- **Impact**: both passes write storage images whose SPIR-V format does not match the view, so the written values are undefined by the Vulkan spec. The claimed ~17% darkening fix never reaches the GPU. `SVGF_BYTES_PER_PIXEL` still bills the à-trous images at 4 B (they are 8 B), so the VRAM budget is 16 B/px low (33 MB at 1080p, 133 MB at 4K), and `memory-budget.md:974` and the `svgf.rs` module doc still name the old format.
- **Suggested Fix**: either revert the format and solve #8014 again, or declare `rgba16f` in both shaders, rebuild both `.spv`, and correct the byte count and docs.

### INC-03: anisotropic filtering is off for all material textures
- **Severity**: HIGH
- **Dimension**: renderer
- **Location**: `byroredux/src/cli_args.rs:320`, `crates/renderer/src/vulkan/context/init.rs:386`, `crates/renderer/src/texture_registry/mod.rs:596`
- **Status**: NEW
- **Changed in**: d5e77e983
- **Description**: the texture registry used to receive the device maximum (capped at 16). It now receives `renderer_config.anisotropic_level`, hardcoded to 1.0, and the sampler enables anisotropy only above 1.0.
- **Evidence**: nothing reads `render.anisotropic_level`. `render.shader_cache`, `BYROREDUX_SHADER_CACHE` and `shader_cache_enabled` have no consumer, and no shader cache exists.
- **Impact**: every game's ground and walls blur at grazing angles; two settings in the UI do nothing. Wiring the setting through as written would also skip the device's feature and limit.
- **Suggested Fix**: default to the device maximum, clamp the setting against `device_caps`, and remove the shader-cache setting until a cache exists.

### INC-04: New Vegas breakdown recipes grant too many of their first output
- **Severity**: HIGH
- **Dimension**: gameplay
- **Location**: `byroredux/src/crafting.rs:304-327`
- **Status**: NEW
- **Changed in**: 54d675f7d
- **Description**: the first output's count became the sum of every output's count, and the other outputs are still granted.
- **Evidence**: 14 of the 105 `RCPE` records in `FalloutNV.esm` have several outputs. `RecipeBreakdown127mm` gives 40 cases instead of 1; `RecipeBreakdown50MG` gives 86 of its first output instead of 20. The test expectation was edited from `1` to `40`.
- **Impact**: items are duplicated and saved. Breaks CRFT-DATA-002.
- **Suggested Fix**: restore the first output's own count and the old expectation.

### INC-05: issues were closed without their work
- **Severity**: HIGH
- **Dimension**: tracker
- **Location**: GitHub; closing documents under `docs/audits/`
- **Status**: NEW
- **Changed in**: closed by hand on 2026-12-12, no closing commit
- **Description**:

| Issue | What is missing |
|---|---|
| #7760, #7761, #7762, #7763 | No retail trace. #7761's own comment says the interim rule is wrong. |
| #7661, #7662, #7664 | No retail trace; last comments say unsettled or half settled. |
| #7659 | No Starfield research code exists. |
| #7952 | `absent_fields` is written, never read, and holds empty strings; the log code is what broke the build. |
| #7953 | The commit says option 1 (refuse the load) was chosen. No code refuses, and LMC-SAV-002 still says the load MUST NOT be refused. |
| #7458 | Needs evidence; got a comment and two placeholder tests that do not compile. |
| #7428 | The closing document says its criteria are "not yet met". |
| #8015 | Its child issues #8016 to #8022 are all open. |
| #7995 | Neither suggested fix was made; only wording changed. |

- **Evidence**: issue timelines show no closing commit; the criteria are unticked. `d5e77e983` also cites #7760, #7761 and #7762 for unrelated settings work.
- **Impact**: open obligations, one of them about save safety, drop out of the backlog.
- **Suggested Fix**: reopen them. #7656 was also closed with a "Still open" list in its last comment; later slices may cover it, which I did not verify.

### INC-06: the SpeedTree review module was rewritten, not consolidated
- **Severity**: HIGH
- **Dimension**: speedtree
- **Location**: `crates/spt/src/review.rs`, `crates/spt/examples/spt_review.rs:37`
- **Status**: NEW (#7973 is still open)
- **Changed in**: b2b327d2b
- **Description**: the commit deleted `Ledger`, `Manifest`, `Original`, `Status`, `Tally`, `Verdict` and `mod tests;`. The surviving hashes compute something new: `fingerprint` no longer hashes `cnam`, `obnd`, `bnam` or `modb`, length prefixes and None/Some tags are gone, and `usize::to_le_bytes` ties the result to pointer width.
- **Evidence**: `E0432` in `spt_review`; 12 tests in `review/tests.rs` are orphaned. `original-manifest.tsv` holds fingerprints and `held-out-scores.tsv` a generator version made by the old code.
- **Impact**: `cargo test --workspace` and CI's recon check fail; the held-out review tool is gone; an edited tree can fingerprint as the original.
- **Suggested Fix**: restore `review.rs` from `b2b327d2b^`; `Fnv1a` can delegate to `core::hash::fnv1a_64_extend`.

### INC-07: quest scripts almost never see a bed sleep
- **Severity**: HIGH
- **Dimension**: scripting
- **Location**: `crates/scripting/src/obscript_quests.rs:396-410`, `byroredux/src/menu_stack.rs:187-192`
- **Status**: NEW (the #7834 fix is incomplete; not a regression)
- **Changed in**: 9f403bc19
- **Description**: the pending sleep lasts one paused frame. Quest `MenuMode` blocks run only when their cadence timer is due, and the timer is not reset at Confirm.
- **Evidence**: `is_pc_sleeping` reads `PendingSleep`, which `step_request` consumes in the same frame; `menu_mode_elapsed` has no other writer. The test passes `dt = 10.0` with no earlier paused frame.
- **Impact**: at a 16 ms frame the chance of being due is about frame time over cadence, so about 1 in 300 for Oblivion's 5 s default (`VampireScript`, `MS02Script` and others) and 1 in 6 for FO3's `MS10QuestScript`. Arithmetic, not measured or reproduced live.
- **Suggested Fix**: clear `menu_mode_elapsed` when a bed sleep is confirmed; test with ordinary 1/60 s frames.

### INC-08: a released cell would load empty (latent)
- **Severity**: HIGH (floor; unreachable while INC-13 stands)
- **Dimension**: esm
- **Location**: `crates/plugin/src/esm/cell/index.rs:1400-1427`
- **Status**: NEW
- **Changed in**: 338898256, 8ac90276d
- **Description**: release sets `references = Vec::new()`, persistent references included. No load path decodes them again.
- **Evidence**: `cell.references` is read directly at `load.rs:630`, `exterior/apply_job.rs:362`, `exterior/persistent.rs:442`, `streaming/pre_parse.rs:735`; only `locate_refr` and `heap_bytes.rs` consult `references_released`.
- **Impact**: once release works, revisiting a cell spawns none of its objects. Door graph, audio markers, mines and saved corpse state would miss entries too.
- **Suggested Fix**: restore references through the decoder before any load reads them, keep persistent ones, and log a decode mismatch.

### INC-09: release by FormID can empty the wrong interior (latent)
- **Severity**: HIGH (floor; unreachable while INC-13 stands)
- **Dimension**: esm
- **Location**: `crates/plugin/src/esm/cell/index.rs:884-890`
- **Status**: NEW
- **Changed in**: 8ac90276d
- **Description**: the lookup finds the right key, converts it to `editor_id`, and looks up by name. Two interiors sharing a name resolve to the first.
- **Evidence**: `locate_refr` handles this case (#7829); the release does not.
- **Impact**: a possibly loaded cell is emptied and the unloaded one stays held.
- **Suggested Fix**: release through `self.cells.get_mut(&key)`.

### INC-10: every cell load now does locator lookups over the whole load order
- **Severity**: HIGH (floor; by impact MEDIUM, cost not measured)
- **Dimension**: performance
- **Location**: `crates/plugin/src/esm/cell/index.rs:1340-1392`, `byroredux/src/asset_provider/script.rs:1190`
- **Status**: NEW
- **Changed in**: 52289ea04
- **Description**: walkers that iterated vectors now call `locate_refr` per reference, which allocates two strings for each interior one. Several run on every interior load.
- **Evidence**: up to about ten full passes per door; FO4 has 1.25M references. Activate-parent child order also became random per run.
- **Impact**: likely load-time stall on the frame thread.
- **Suggested Fix**: walk resident `cell.references` once, decoding only released cells; measure with the locator timing mode.

### INC-11: the "doc-rot" edits made comments state old bugs as current
- **Severity**: HIGH (floor; by impact LOW, comments and docs only)
- **Dimension**: tech-debt
- **Location**: `records/misc/water.rs`, `records/weather.rs`, `crates/nif/src/blocks/dispatch.rs`, `crates/renderer/src/mesh/geometry_ssbo.rs`, `docs/engine/scripting.md:2306-2312`
- **Status**: NEW
- **Changed in**: 54d675f7d, 0e778651a
- **Description**: "Pre-fix" and "used to" were removed from history notes without rewriting them.
- **Evidence**: "Every Starfield mesh now falls into NiUnknown"; "The FNAM arm body is empty as a fallback"; "The parser reads byte 13 — a padding byte". `scripting.md` has a paragraph spliced into itself.
- **Impact**: a reader could reintroduce the bugs these describe.
- **Suggested Fix**: revert these hunks and redo #7990 file by file, as its own text asks.

### INC-12: the newly registered gait system would panic once it had data (latent)
- **Severity**: HIGH (deadlock rule; unreachable at HEAD)
- **Dimension**: ecs
- **Location**: `byroredux/src/systems/gait.rs:54-66`
- **Status**: NEW; noted in `AUDIT_PERFORMANCE_2026-12-09.md`
- **Changed in**: 8f082597c
- **Description**: it takes `query_mut::<WalkAnimation>()` while holding a read query on the same component, and compares per-tick displacement with per-second thresholds.
- **Evidence**: nothing inserts `LocomotionSet` today (`resolve_locomotion_set` has no caller).
- **Impact**: the lock tracker panics the first time the movement work wires it up.
- **Suggested Fix**: collect, drop the read, then write; divide by `dt`; or leave it unregistered until wired.

### INC-13: placed references are never released
- **Severity**: MEDIUM
- **Dimension**: memory residency
- **Location**: `byroredux/src/cell_loader/unload.rs:417-425`, `byroredux/src/cell_loader/load_order.rs:959-975`
- **Status**: NEW (#7722 is open)
- **Changed in**: 8ac90276d, 1db2190e7, 9e2ee817f
- **Description**: unload releases only through `Arc::get_mut`, but `SHARED_PARSE` keeps a clone for the whole session.
- **Evidence**: the slot is set on every parse and never cleared. `session_index_holds_no_unloaded_cells_references` releases from an index it owns, so it cannot see this.
- **Impact**: MRS-IDX-006 and MRS-G-007 are not delivered, memory went up (locator 12–89 MiB, larger `PlacedRef`), and every unload logs a warning.
- **Suggested Fix**: fix INC-08 and INC-09 first, then give release a way to mutate the shared index.

### INC-14: the input snapshot is refreshed after its consumers
- **Severity**: MEDIUM
- **Dimension**: ecs
- **Location**: `byroredux/src/boot/schedule/pre_physics.rs:49`, `byroredux/src/systems/character.rs:74`
- **Status**: NEW
- **Changed in**: 8f082597c
- **Description**: `player_controller_system` is the only production caller of `refresh_action_state`, and it moved from `Early` to `PrePhysics`.
- **Evidence**: `vats`, `sneak`, `seat`, `interaction`, combat, bow and cast run earlier in the frame.
- **Impact**: one frame of added latency on non-movement actions.
- **Suggested Fix**: refresh in an `Early` exclusive system.

### INC-15: camera and player body trail the controller by a frame
- **Severity**: MEDIUM
- **Dimension**: ecs
- **Location**: `byroredux/src/systems/character.rs:735-746, 876-887`
- **Status**: NEW
- **Changed in**: 8f082597c
- **Description**: the controller writes `Transform` after `PostUpdate` propagation; `camera_follow_system` reads `GlobalTransform`.
- **Evidence**: `Stage::PrePhysics` follows `Stage::PostUpdate`, and nothing propagates again that frame.
- **Impact**: one extra frame of movement latency in character mode for camera, listener, body and colliders.
- **Suggested Fix**: run the movement stage before propagation.

### INC-16: combat feedback now runs before walk animation
- **Severity**: MEDIUM
- **Dimension**: ecs
- **Location**: `byroredux/src/boot/schedule/post_update/combat_feedback.rs`, `pre_physics.rs:171`
- **Status**: NEW
- **Changed in**: 8f082597c
- **Description**: the documented order is inverted, and the ordering assertion was replaced with a file-contains check.
- **Evidence**: `combat_anim.rs:527-531` states the contract.
- **Impact**: a hit on the frame of a walk decision can have its animation overwritten.
- **Suggested Fix**: register combat feedback after the walk system and restore the assertion.

### INC-17: the blocking-collider push does not move colliders
- **Severity**: MEDIUM
- **Dimension**: physics
- **Location**: `byroredux/src/boot/schedule/pre_physics.rs:37`, `crates/physics/src/sync.rs`
- **Status**: NEW
- **Changed in**: 8f082597c
- **Description**: it only sets the next kinematic position, which Rapier applies at `step()`, later in the frame.
- **Evidence**: rapier 0.36.1 `set_next_kinematic_position`.
- **Impact**: MOT-SIM-007 is not met; refused targets are counted twice.
- **Suggested Fix**: move the collider poses and refresh queries, or remove it and record the requirement as open.

### INC-18: the clippy gate fails apart from the compile errors
- **Severity**: MEDIUM
- **Dimension**: build
- **Location**: `texture_registry/mod.rs:596`; 29 errors in `byroredux`
- **Status**: NEW
- **Changed in**: d5e77e983, 54d675f7d, 8f082597c, and 7d3f5d179 (before this window)
- **Description**: the renderer lint stops clippy before it reaches the binary. Behind it, 13 errors come from this window and 16 (`transition.rs`, `gait.rs` and related) from 12-08.
- **Evidence**: clippy run in the worktree with the renderer line patched.
- **Impact**: the blocking lane stays red after INC-01 is fixed.
- **Suggested Fix**: fix or remove the unused stubs along with the lints.

### INC-19: `lmc-activation.sh` can no longer pass
- **Severity**: MEDIUM
- **Dimension**: runtime
- **Location**: `docs/smoke-tests/lmc-activation.sh:225`
- **Status**: NEW (#7897 is open)
- **Changed in**: 490c53caf
- **Description**: the mod root's index was changed from `3` to `10`, but there are four roots. #7897 is about the plugin indices, which did not change.
- **Evidence**: `plugins.rs` prints `{position:3}` from `enumerate()`.
- **Impact**: the gate stops in leg 6; legs 7 and 8 never run.
- **Suggested Fix**: restore `3` and assert relative plugin order at the #7897 lines.

### INC-20: FNV `IMOD` items never read the Quest Item flag
- **Severity**: LOW (no vanilla `IMOD` sets it)
- **Dimension**: esm
- **Location**: `crates/plugin/src/esm/records/dispatch_misc_gameplay_b.rs:123-129`
- **Status**: NEW · **Changed in**: d0936aaf0
- **Description**: the arm uses a walker that drops record flags. **Impact**: a mod's quest weapon mod could be dropped or sold.
- **Suggested Fix**: use the flags walker and `header_quest_item`.

### INC-21: the `mem:` line cannot report released references or the locator
- **Severity**: LOW
- **Dimension**: memory residency
- **Location**: `crates/plugin/src/esm/heap_bytes.rs:155-170`
- **Status**: NEW · **Changed in**: 7c4d19d6e, 338898256
- **Description**: `placed_refs_released` is always 0 (the vector is empty), and `locator_heap_bytes` reaches only an example.
- **Suggested Fix**: add a locator row and drop or redefine the released row.

### INC-22: a live regression test was deleted with dead code
- **Severity**: LOW
- **Dimension**: tech-debt
- **Location**: `crates/core/src/combat.rs` tests
- **Status**: NEW · **Changed in**: 5044fd74c
- **Description**: `the_damage_settings_follow_the_load_order` (#7199) went because one assertion used the removed `hand_to_hand`.
- **Suggested Fix**: restore it without that assertion.

### INC-23: schedule docs and leftovers from the refactor
- **Severity**: LOW
- **Dimension**: ecs
- **Location**: `docs/engine/game-loop.md:142-189`, `early.rs`, `input_actions.rs:1038`, `pre_physics.rs:28`, `systems/wander.rs:531`
- **Status**: NEW · **Changed in**: 8f082597c
- **Description**: comments still describe the old stages; `ai_locomotion_enabled` is duplicated; `WanderSystem` is never constructed.

### INC-24: backup files and plan notes are committed
- **Severity**: LOW
- **Dimension**: tech-debt
- **Location**: `byroredux/src/crafting.rs.bak` (2,377 lines), `.claude/commands/audit-speedtree/SKILL.md.bak`, `DOC_ROT_PLAN.md`, `PLAN_7952_7953.md`
- **Status**: NEW · **Changed in**: 54d675f7d, 28c0d70d4
- **Description**: the two root notes also have no row in `_audit-owners.md`.
- **Suggested Fix**: delete them.

### INC-25: `memmap2` was added without a recorded approval
- **Severity**: LOW
- **Dimension**: dependencies
- **Location**: `Cargo.toml:186`, `docs/prd/memory-residency.md:680-681`
- **Status**: NEW · **Changed in**: 8f082597c (titled as an ECS refactor)
- **Description**: the PRD says MRS-IDX-008 "waits for the owner's call on a memory-mapping dependency". Approval may exist outside the repository.
- **Suggested Fix**: record the decision, or remove the dependency.

### Already tracked (no new finding)
- #7896: the `p5-save-restart` edit only adds a sleep; the gate still rejects the second line.
- #7898, #7899, #7900: `490c53caf` calls them already passing or fixed; the first two scripts are unchanged and still wrong.
- #7977: the new noise helper's doc says the cloud generator calls it; it does not.

## 4. Missing tests

- Cell release through `unload_cell` with the shared parse cache; reloading a released cell; releasing persistent references; `release_cell_references_by_form_id` at all.
- Same-frame order of input refresh, controller writeback, propagation and camera. The replay test in `fixed_simulation.rs` still registers the old stages.
- A quest script seeing a bed sleep at a real frame time.
- The sampler's anisotropy level, and SPIR-V image formats against host formats.
- Multi-region `copy_ranges_from`; the BSA floor read for DXGI 10, 11, 31, 56 and 61.

## 5. Not covered

- `325a9f05f..b83efe25f` (see the top).
- No real-GPU run and no game-data smoke gates, so INC-14, 15 and 16 rest on reading the code.
- The ReSTIR 48 B/px figure against its shader struct; `transition.rs` internals; quest-flagged recipe ingredients; the `LVLG` decode rows and `SGST` layout.
