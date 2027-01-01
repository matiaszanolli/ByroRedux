# Scripting Runtime Audit — 2026-12-30

**HEAD**: 286d4574f · **Baseline**: [AUDIT_SCRIPTING_2026-12-07.md](AUDIT_SCRIPTING_2026-12-07.md) (325a9f05f) · **Audited**: D1–D7 · **Unchanged since baseline (skimmed)**: none

## Executive Summary

**Six findings.** Three HIGH, one MEDIUM and two LOW. No CRITICAL finding. The first fix to coordinate across subsystems is the conflict between alias identities and created references. The first of each gets the same numeric ID. The reset and dialogue findings concern ordering within a single run or conversation, where the existing tests check the operations separately.

| ID | Severity | Finding | Strongest evidence |
|---|---|---|---|
| SCR-2026-12-30-D1-01 | HIGH | A named, empty trigger handler starts and stages its quest | Passing AST-to-ECS fixture demonstrates the action |
| SCR-2026-12-30-D2-01 | HIGH | Alias and created-form allocations overlap | Two independent allocation tests and a static dispatch trace |
| SCR-2026-12-30-D2-02 | HIGH | A restart can preserve stale reads and aggregates | Static trace across the reset boundary |
| SCR-2026-12-30-D5-01 | MEDIUM | Say Once can repeat through a cached offer | Static UI-to-script trace, regression of #5300 |
| SCR-2026-12-30-D5-02 | LOW | A second Oblivion menu build advances random state | Two call sites on the same path |
| SCR-2026-12-30-D7-01 | LOW | Workshop Framework guard misclassifies a valid test result | Failed opt-in test and independent archive preflight |

Shipped paths include selective Papyrus recognition, effect lowering, checked VM handlers, typed provider calls, quest and reference dispatch, scene and dialogue playback and the legacy SCDA interpreter. General Papyrus coverage, arbitrary extender execution and complete legacy command parity remain outside those promises. The published scope is in [the feature matrix](../feature-matrix.md) and [the roadmap](../../ROADMAP.md). This review covers scripting's side of attachment, event delivery, compatibility and persistence.

**Runtime input verdict, limited to the exercised paths.** No decoder panic, out-of-bounds access, allocation failure or arithmetic overflow was observed in the legacy SCDA checks, provider consumer tests, JsonUtil and JContainers tests or MCM JSON and INI profile round trips. The Workshop Framework failure is a test assertion after successful decoding. The SDK manifest parser was outside scope. These were normal functional checks and source review. They do not establish a general guarantee for arbitrary files or callbacks. See [the Papyrus audit](AUDIT_PAPYRUS_2026-12-29.md) for frontend coverage.

**Existing work.** The shared snapshot already tracks VM suspension limits (#5764), door behavior (#7059), leveled marker scripts (#7937), rootless JsonUtil paths (#8056), CTDA 53 (#8130) and Unicode load-order matching (#8136). These are excluded from the six findings. Checked 208 open titles, relevant earlier reports, closed issue searches and the shared suite list. No issue was created.

## Decline-Invariant Audit

The relevant question is whether missing semantics prevent the entire affected behavior from attaching. “Held” below describes the inspected branches and guards. It is not an exhaustive proof over every script signature.

| Decision | Result and evidence |
|---|---|
| PEX parse, decompile and complete miss | **Held.** `translate/mod.rs:49–78,202–253` takes the first match. Decompile error and panic tests return a clean miss. The installed unrecognized PEX missed silently. `attach.rs:924–990` leaves the VM path available on a miss. |
| `two_state_activator` | **Assumes the named implementation.** Placement, already-seeded door and script defaults have distinct priority. The state test passed. Name and properties do not establish a replacement's behavior. See D1-01. |
| `rumble` | **Assumes the named implementation.** Literal property extraction and the installed default PEX pass. A replacement body is not compared with the expected behavior. See D1-01. |
| Named `quest_stage_gate` variants | **Incorrect acceptance.** Both trigger shortcuts can synthesize actions without verifying the event body. D1-01 includes an executed case. |
| Generic gate and composition | **Held in sample.** Boot-state selection, conflicting quest tests and both DA10 fidelity checks passed. `translate/compose.rs:194–206` splits conjunctions. The generic gate propagates an unknown atom at `recognizers/quest_stage_gate.rs:533`. |
| Conditional branches and statements | **Held in sample.** `translate/effects/guards.rs:271–353` checks operands, and `lower.rs:421–547,591` rejects unsupported statements, incompatible returns and a branch rebinding an outer local. Tests cover nested arms, unmodeled loops, side-effecting bindings, depth, latent speaker tails and unresolved conditional receivers. |
| Primitive signatures and receivers | **Held in sample.** `translate/effects/prims/mod.rs:59–71` tries canonical operations first. The arity guard excludes its tests (`effects/tests.rs:5096`). Checked extra arguments, alternate Lock arities, player-only restrictions, property and alias resolution. A missing receiver must stay absent. D2-01 affects lookup of an already allocated owner. |
| Provider and VM handoff | **Held subject to D1-01.** A catalog without a callback is not servable. A mixed provider-only subset is discarded when there is no whole recognizer. Wrong types, over-budget barriers and failed host-call tails have decline guards. The barrier limit is 64 (`fragment/state.rs:915`). Checked VM entry remains separate from recognizing a complete script. |
| Placeholder accounting | **Declared gaps.** `translate/effects/model.rs:1125–1162` counts ShowAppearanceMenu, RequestSave, SetHudCartMode and AddAchievement separately, including nested arms and quest scopes. Both placeholder controls passed. These do not count as complete game behavior. |

Short paths refer to `crates/scripting/src/` and its named submodules unless a different crate or the binary is identified.

## Runtime Lifecycle Matrix

| System or handoff | Observed contract and evidence |
|---|---|
| D3 · Shared transient markers (A) | `cleanup.rs` has 23 production drain calls covering activation, hits and their metadata, water effects, timer/update, animation, quest and scene batches, presentation, trigger, cell, initialization, equipment and item events. The last Late exclusive also renews the VM budget. Both cleanup tests and the contract guards passed. |
| D3 · Single-consumer markers (B) | Scene start/stop/completions, dialogue presentation/completions, package events/completions, StoryEvent, two-state transitions, death and reset belong to their consumers. Package evaluation takes the set seen by ambient AI, preserving late arrivals. The engine tests exercised release, impulse, motion, idle, flee, push, revive, weapon and inventory drains. `every_pattern_b_table_row_has_a_drain_test` passed. The tables alone cannot prove a new marker was registered. |
| D2/D3 · Frame order | The built schedule passed activation flush before consumers, dialogue and equipment before cleanup, hit consumers after producers, trap flush after producers, second propagation after PrePhysics movers, extension dispatch before cleanup and the console producer's next-frame handoff. The scheduler reported zero access conflicts. |
| D3 · Timers and updates | `timer.rs:58` and `recurring_update.rs:175` release the writer before inserting events. Zero-dt, overshoot, re-arm and in-handler unsubscribe tests passed. VM updates use owner standing and properties, subject to D2-01. |
| D3/D5 · Occupancy and quest advances | `trigger.rs:189–211,243–268,417–456` takes the buffers out, observes crossings, restores state and emits separately. First player observation inside seeds silently. A tethered horse can signal on readiness. Multi-entry, leave and despawn tests passed. `quest_advance.rs:356–364,429,440` deduplicates the winning advance without losing triggerers. |
| D3 · Conditions | OR binds inside AND. The swap and short-circuit tests cover `A AND (B OR C) AND D`. Checked the 125-row catalog, remap mirror, game gates, Run-On and linked refs, weapon 108/399, HasMagicEffect and 507/874. The modeled-only gate declines unread terms. CTDA 660's name-only lookup remains a documented limitation (`condition/eval/global.rs:143–150`). |
| D2 · Guard and effect execution | `fragment/effects/deferred.rs:1314–1338` acquires stages/objectives together and releases both before applying deferred work. Effect evaluation uses an explicit stack. Sampled inventory removal, acquisition notices, held-stage reads, OnHit weapon removal and provider barrier resumption. Reset ordering is incomplete at D2-02. |
| D2 · Fragment journal | Retention is 16,384 events (`quest_stages.rs:725`). `fragment/systems.rs:375–455` leaves the cursor alone with no fragments, counts legacy mirrors as a multiset, skips starts without a stage and processes FIFO. Only fragment-generated advances count toward 64. Post-run polling uses the same cursor (`effects/deferred.rs:1343`). Gated stage chains and bootstrap beyond 64 passed. VMAD v6+ log-entry gating remains limited. |
| D2/D5/D6 · Other journal readers | Scene playback collects distinct quest starts and merges the mirror (`scene/playback.rs:581`). Terminal handling drops the stage guard before reading definitions (`quest_stages.rs:1413`). ObScript snapshots result items before evaluation and permits 16 rounds (`obscript_results.rs:46,162–228`). Each has its own cursor. Readers report missed retention. No complete reconstruction of lost edge effects was established. |
| D4 · Attach and storage | The binary's `cell_loader/references/attach.rs:150–178,253–293,924–990` uses scaled absolute x,z,y half-extents, unknown initial occupancy and restore before load notification. Disabled and built actors carry the template script base. Checked scene, persistent, relocated, enabled and synthetic-child paths, including the explicit attach after a bare stub. Placement facts retain primitive VMADs after release. See D1-01 and D2-01. |
| D5 · Scene, dialogue and packages | Scene phase and trigger routing share eligibility checks (`cinematic.rs:1196,1318`, `trigger.rs:590,626`). Checked player-subtree collection outside readoption guards, retained victims, seat pause, root motion, tether and force-greet. Story Manager snapshots required slots and bounds the walk to 64. Alias package re-seating and one-time item creation passed. D5-01/02 concern menu construction after selection. |
| D6 · Legacy scripts | Quest ticks snapshot due work and release the table (`obscript_quests.rs:1161–1209`). Object and quest GameMode use the same menu/box hold. Guards cover delayed resets, unloaded stubs, activation, invalid callers, declined conditions, duplicate commands per game, dispel, sleep and media requests. `obscript_schematics.rs:377,502` shares the interpreter's 32-level limit. Checked AddTopic's Oblivion gate, reputation subtraction and the dialect-specific load-order bridge. |
| D7 · Providers and events | `papyrus_provider/execute.rs:60–102,931–1106` requires the callback before taking work, prunes stale registrations, groups by entity and runs an explicit statement stack. Checked typed SendModEvent arguments at lowering, restore and use. The host collects under the mutex and queues both consumers after release (`byroredux/src/extensions/systems.rs:297–319`). Direct delivery is the no-host path. The VM inbox caps at 256 (`fragment/mod_events.rs:32,101`). Tests cover provider delivery carryover, restored route validation and dropping entity-bound continuation locals including arrays. |
| D7 · Files and UI | Checked JsonUtil limits before mutation, cumulative padding and successful-save error clearing (`json_util.rs:325–338,505–539`), iterative JContainers copying, export depth and array limits. Profile-only settings, replacement failure, repeated cell loads preserving JSON, hotkeys and the open MCM page passed. The coverage-count guard passed. D7-01 affects the opt-in integration test. |

## Findings

### SCR-2026-12-30-D1-01: Replacing a named trigger with an empty handler still starts and advances its quest

- **Severity**: HIGH
- **Dimension**: 1 — Recognizer Chain
- **Location**: `crates/scripting/src/translate/recognizers/quest_stage_gate.rs:68-86,166-183,228-305`, `byroredux/src/cell_loader/references/attach.rs:924-990`
- **Status**: NEW, pre-existing at the baseline
- **Untrusted-Input**: Yes, decompiled Papyrus from the winning script file
- **Description**: Two script names bypass the generic stage gate's body check. For `defaultSetStageTrigScript` and `defaultSetStageTRIGSpecificActor`, the recognizer checks the event name and properties, then constructs the vanilla action regardless of what the handler does. A replacement that adds a condition or removes the stage change still gets the vanilla behavior implied by those properties.
- **Evidence**: The passing test `the_player_set_stage_trigger_starts_and_advances_its_quest` uses `PLAYER_TRIGGER_SRC`. Its `OnTriggerEnter` has **no statements** (lines 760–771). The test parses it, attaches the result, raises the event and asserts quest `0001F251` is running at stage 10 (887–920). The engine can select a loose override ahead of an archive (`byroredux/src/asset_provider/script.rs:132-143,1279-1327`). `translate_decompiled_with_providers` passes the AST to the same recognizer and a successful match suppresses VM attachment. The fingerprint is recorded, with no check against a known implementation (`translate/mod.rs:202-253`).
- **Impact**: A Skyrim override retaining the original name, event and VMAD can start the quest, alter its stage or disable the trigger when the author intended none of those actions. Other name-based shortcuts in `two_state_activator.rs:12-49` and `rumble.rs:25-73` likewise assume the original behavior from the name and properties.
- **Confidence**: High for the demonstrated AST-to-ECS behavior and static attach path. No installed override was played. The two sibling activators were checked statically.
- **Related**: #5969 and #7306 cover property defaults and seeded door state. Neither verifies the handler body.
- **Suggested Fix**: Require a verified handler shape or a known matching implementation before applying a script-specific shortcut. Let other copies go through whole-script checking. Keep a positive vanilla fixture and use the empty and extra-guard versions as negative controls.

### SCR-2026-12-30-D2-01: Alias owners and created references share the same Papyrus identity

- **Severity**: HIGH
- **Dimension**: 2 — Fragment Dispatch & Locks
- **Location**: `crates/scripting/src/fragment/alias_scripts.rs:26-29,210-221,254-276`, `crates/scripting/src/created_references.rs:30-35,161-185`, `crates/scripting/src/fragment/owners.rs:45-94`
- **Status**: NEW, introduced by `e7ae0d915`
- **Untrusted-Input**: No, the collision is between engine allocations
- **Description**: The new alias-owner base and the created-object base are both `0xFF00_0000`. Two independent counters start at zero. The alias classifier also claims the whole high byte, including scripted creations starting at `0xFF80_0000`. The comment that created references use `0xFE` contradicts their allocator.
- **Evidence**: Both allocation tests passed independently. `owners_are_allocated_once_per_alias_and_round_trip_their_inverse` asserts the first two owners are the base and base + 1. `created_form_ids_live_in_the_0xff_slot_and_records_follow_their_quest` asserts the same two numbers for created references. Created placements go through the ordinary loader (`byroredux/src/cell_loader/created.rs:274-288,347-382`). Reference event delivery uses the entity FormID (`fragment/reference.rs:850-875`). With a matching alias allocation, `Vm::self_value` returns that alias instead of the reference (`fragment/vm/interp.rs:851-857`). Even without a matching allocation, `ScriptOwners::vmad` exits through the alias branch before reference lookup. `updates.rs:349-365,393-427` uses this standing, kind and property data for due updates.
- **Impact**: A created reference's handler can see a different `Self`, miss its own properties, or lose an update when an unrelated alias's quest stops. Numeric and object state keyed by the owner can also collide. No large plugin list is required.
- **Confidence**: High for the overlapping IDs and routing. The two allocators ran in separate tests. No combined in-game playback or save migration was tested.
- **Related**: #5988 covered a regular plugin at `0xFC`. #8135 concerned the preflight catalog. The suite's ESM-2026-12-30-D3-01 concerns regular plugin 254. The collision here uses two engine allocations and requires no plugin at that slot.
- **Suggested Fix**: Distinguish alias owners explicitly from form-backed owners across lookups, registrations and saved state. Add a combined test allocating both kinds, dispatching to each and restoring them. Coordinate any persisted identity change with the save owner.

### SCR-2026-12-30-D2-02: A quest reset leaves pre-start values visible during the same fragment

- **Severity**: HIGH
- **Dimension**: 2 — Fragment Dispatch & Locks
- **Location**: `crates/scripting/src/fragment/effects/deferred.rs:1181-1234`, `crates/scripting/src/fragment/vm/interp.rs:146-147,643-711,864-905,1510-1533`, `crates/scripting/src/fragment/effects/quest_vars.rs:67-99`
- **Status**: NEW, incomplete coverage of #7820 in `338c6dc5e`
- **Untrusted-Input**: No, ordinary quest execution
- **Description**: The reset records the lengths of two deferred write lists at a successful start. Only the final flush observes those positions. A later read in the same run still searches all earlier writes and the old store. Arrays and structs touched before the start remain in the VM cache and are appended at run end, on the surviving side of the reset.
- **Evidence**: For a resettable quest with a numeric default of zero, consider writing 3, starting it and then adding 1 to the same variable. `note_quest_started` records position 1. `ModQuestVariable` searches the entire list backwards and appends 4. The flush clears the first write and then stores 4, although starting from the default gives 1. `fragment/effects/evaluate.rs:72-84` and VM member reads use the same unrestricted lookup. For objects, `written_object` caches even a read of a stored array, `flush_aggregates` queues that cache after the start, and `reset_started_quests` skips a second wipe (`reference.rs:1035-1055`).
- **Impact**: A restarted quest can branch on stale state or carry old values into the new run. Subsequent writes derived from that state persist after dispatch.
- **Confidence**: High from static ordering. The passing #7820 test in `fragment/vm/tests.rs:1182-1226` writes two different scalar keys and inspects them after dispatch. It does not read across the reset or exercise an aggregate. The sequence above was traced without running that example.
- **Related**: #7820 fixed the lost post-start write from the previous report. Run Once quests and quests without Papyrus instances are excluded by `quest_script_reset_owners`.
- **Suggested Fix**: Give reads and the VM aggregate cache the same reset boundary as writes. Resolve from post-start writes and authored defaults for the affected owners, and invalidate pre-start aggregate bindings. Test read-modify-write and array reads on both sides of a start.

### SCR-2026-12-30-D5-01: A cached dialogue offer can replay a Say Once line and its script

- **Severity**: MEDIUM
- **Dimension**: 5 — Scene/Package/Cinematic
- **Location**: `byroredux/src/systems/npc_dialogue.rs:251-262,332-355,536-578,1152-1194`, `crates/scripting/src/dialogue.rs:442-456`
- **Status**: Regression of #5300 on the cached selection path. #7844 extends the path to Oblivion.
- **Untrusted-Input**: No, dialogue selection after record decoding
- **Description**: The menu for the next choice can retain the exact INFO the actor is about to say. It is built before `note_info_spoken` and reuses the selected INFO for the same topic. A subsequent click trusts that cached INFO without testing Say Once. When links and fallback entries are both empty, the single-line fallback can reinsert it too.
- **Evidence**: Take a known Oblivion topic with a passing, non-Goodbye Say Once INFO and no links. The first click rebuilds its menu with `Some((record, info))` (341–346), stores the topic, marks the INFO spoken and runs Begin. The Oblivion UI keeps a binding even for a greyed row (`byroredux/src/oblivion_dialogue_ui.rs:121-132`, `byroredux/src/menu_drivers.rs:173-176`). After speech ends, another click uses `offered.or_else(...)` (1177), bypassing the per-speaker rejection in `select_info`. `apply_selection` ends the outgoing line and calls Begin again (492–494,569–578,600–606). There is no separate Say Once check at the result-script call (654–681).
- **Impact**: In one conversation the player can repeat a one-shot response, including a bound result script, or miss the next eligible INFO. Closing and reopening forces a fresh selection.
- **Confidence**: High by source trace. Separate tests passed for disqualification on a fresh lookup, caching an offered line and listing known topics. No combined two-click playback was run.
- **Related**: #6007 preserves stochastic choices on click. The offer becomes stale specifically because its line was spoken.
- **Suggested Fix**: Exclude the just-consumed Say Once INFO from the next menu, including single-line fallback. Resolve another eligible line for that topic or omit the entry. Test two clicks on the same topic with a counted Begin effect.

### SCR-2026-12-30-D5-02: Oblivion builds the known-topic list twice and consumes extra random draws

- **Severity**: LOW
- **Dimension**: 5 — Scene/Package/Cinematic
- **Location**: `byroredux/src/systems/npc_dialogue.rs:250-263,339-349,435-443,766-770,1183-1184`
- **Status**: NEW in `750320862`
- **Untrusted-Input**: No
- **Description**: Opening, force-greeting and selecting a topic all eagerly evaluate a fallback list. On Oblivion, when the line has no passing links, `select_on_topic` discards that list and builds it again to include the line's newly taught topics. It does so even if the line adds none.
- **Evidence**: On a greeting with no links, a previously known other topic passes through `select_first_info` at line 260 from both lines 435 and 345. An eligible INFO with a function-77 condition consumes a `StoryManagerRng` draw each time (`crates/scripting/src/condition/eval/global.rs:40-50`). A Random stack similarly advances `DialogueRandomState` (`dialogue.rs:495-522`). The selected line itself remains cached.
- **Impact**: Extra work across running quests and unnecessary changes to subsequent seeded choices. The first list is discarded before presentation. No failed click was demonstrated.
- **Confidence**: High for the duplicate evaluations by inspection. No frequency or timing estimate.
- **Related**: #5682 and #6007 fixed re-evaluation of the chosen INFO. The duplicate here concerns other entries in a single menu build.
- **Suggested Fix**: Build the fallback lazily once the chosen line and its links are known. Test the RNG state after an Oblivion greeting with one other known, random-gated topic.

### SCR-2026-12-30-D7-01: The Workshop Framework guard rejects valid native calls alongside the F4SE probes

- **Severity**: LOW
- **Dimension**: 7 — Provider/Extender Layer
- **Location**: `crates/scripting/tests/extender_compat_e2e.rs:33-70`, `crates/scripting/examples/extender_preflight.rs:188-211`
- **Status**: NEW, unchanged test since baseline
- **Untrusted-Input**: Yes, the test reads mod PEX from a BA2
- **Description**: The test expects every finding from the manager to be a mapped F4SE call. The same compatibility report now also includes native Game calls. The aggregate counts pass before the assertion at line 46 fails.
- **Evidence**: Reproduced with `cargo test -p byroredux-scripting --test extender_compat_e2e -- --ignored --nocapture --test-threads=1` against the installed Workshop Framework archive. The repository's `extender_preflight` example found five mapped version queries with source lines 111, 111, 113, 114 and 115 in `f4semanager.pex`, **plus** native `Game.GetPlayer` at 405 and `Game.GetFormFromFile` at 254 and 266. The whole archive yielded 603 native, 15 mapped, one unsupported, zero malformed and zero input errors. The one unsupported call was the expected `UI.IsMenuRegistered` in `wsfw_utility.pex`, which also had native `Input.GetMappedKey`.
- **Impact**: The opt-in check fails on this installation before exercising the utility assertions. The failure is in the test's selection of findings. The five F4SE calls had the expected classification.
- **Confidence**: High for this archive. The test does not pin its version. No claim about other versions or the revision at which the test first failed.
- **Related**: No matching issue was found.
- **Suggested Fix**: Check the five mapped probes as a group, keeping the source-line, provider, malformed and unsupported assertions. Validate native calls separately. Keep the utility checks independently runnable.

## Future-Phase Readiness

- **ObScript phase 2.** Object scripts already execute. Preserve the game-specific opcode table, explicit-caller decline, SCRO remapping, local state, default activation fallback, GameMode hold, OnReset delivery and the independent result-script cursor when adding commands. Keep the workbench takeover conditional on complete recognition. Structural SCDA success alone says little about command coverage.
- **Aliases and saves.** Resolve D2-01 before expanding owner-based registration. A useful joint guard would combine quest, alias, created reference and scripted creation, then exercise property lookup, update, stop, save and restore. Include entity-array continuation pruning and avoid double-granting injected items. Address D2-02 in both the effect and VM read paths.
- **Dialogue and extension coverage.** Preserve the INFO chosen for a displayed choice. Invalidate it when consumed and prepare the following menu once. Keep compatibility classification, native delivery, SDK mappings and runtime availability as separate checks.

## Verification Notes

Compared the date logs from 2026-12-07 with `325a9f05f..286d4574f`. The exact range touches 78 files under `crates/scripting` across 70 commits. The counts below include related engine and loader paths and overlap. Each dimension had changes. Graph lookups guided discovery, followed by source and diff checks. The seven dimension notes and raw logs are retained under `/tmp/audit/scripting/` as requested.

`cargo test -p byroredux-scripting` passed 1,664 library tests with 12 ignored, plus 46 ignored integration tests. The first binary schedule run passed 54 tests and failed one because the sandbox denied a loopback bind. The permitted retry passed **55/55**. With `BYRO_LOCK_ORDER_CHECK=1` and one test thread, the fragment, quest-stage and cinematic library filters passed **372** with one benchmark ignored. The binary cinematic, strip, tether, dialogue, force-greet and door-fade filters passed **94**. These are overlapping selections. No total is inferred by adding rows.

| Dimension | Range commits | Focused checks and outcomes |
|---|---:|---|
| D1 | 2 | `translate::` 222 passed. All four Skyrim PEX tests passed, including the DA10 byte comparison. The delta includes shared fingerprint hashing and saved identity handling. The named-trigger behavior predates it. |
| D2 | 51 | `fragment:: quest_stages::` 364 passed, one timing test ignored. Checked the reset, finite-value, alias, journal and scheduler guards. The access-report result concerns declared scheduler access. |
| D3 | 32 | Cleanup, conditions, triggers, recurring updates and quest advance 159 passed, two ignored. Both ignored checks then passed, plus five condition integrations, 11 binary drain and hit tests, and all 25 perk tests in two disjoint selections. |
| D4 | 52 | References and enable gates 92 passed, three ignored. Additional loader, stub and provider filters passed 18. The three installed-data guards passed separately, covering Skyrim template scripts, 3,337 FNV enable-parent children and the SCDA check counted under D6. Two Skyrim location and alias tests also passed. |
| D5 | 29 | Scene, package, dialogue, cinematic and Story Manager 111 passed, three ignored. All three passed separately against Skyrim and FO4 data. The engine filters passed 93. |
| D6 | 43 | `obscript` 302 passed, five ignored. All five passed against installed data. The requested `attach::tests` matched **zero**. The current `cell_loader::references::attach::` filter passed 23 with two ignored, both accounted for under D4. Media, request, box and sleep filters passed 27. Installed SCDA structure and the seven-branch FO3 schematic check passed. |
| D7 | 10 | Provider, compatibility, catalog, JSON, JContainers, MCM and VM filters passed 285 with one timing test ignored. Schedule access declarations passed 29 and binary file/input controls passed 17. **One opt-in integration failure**, D7-01. The independent archive preflight exited 2 for the expected unsupported call. |

**What the data guards measure.** Declined INFO counts were 1,002/22,327 in FO3, 605/23,247 in FNV and 2,637/19,278 in Oblivion. The narrower Oblivion quest-level census declined one quest affecting nine INFOs (function 313). FNV actor-value code 71 remained unresolved in five reads. The Skyrim alias fixture filled 162/162 forced and 28/136 find-matching aliases, with no event or script-filled aliases in that fixture. The legacy sweep read 2,031 Oblivion, 1,118 FO3 and 2,106 FNV object scripts and found zero trigger-parameter mismatches across 187, 349 and 922 headers respectively. The forced-true activation walk does not establish in-game branch reachability.

**Limits.** Used the repository target only, two build jobs at most and serialized real-data tests. No engine or GPU session, interactive dialogue, MQ101 playback, live extension host, full save/load replay, performance census or exhaustive lock proof. Selected ignored tests ran in addition to the default suite. The static cases above were traced without modifying code or adding reproduction fixtures. No publishing or Git changes were performed.
