---
description: "Deep audit of the M30/M47 scripting runtime — AST→ECS recognizer chain (decline-on-unmodeled), the M47.2 Papyrus VM that runs what the lowering declines (budget, reference/alias scripts, update/event registrations), fragment/quest-stage dispatch, ECS event/timer/condition/trigger systems, cell-loader script attach, scene/package/cinematic playback, legacy ObScript quest execution (M47.3), extender-compat provider layer. Compiler frontends (.pex decompiler, .psc parser) are /audit-papyrus"
argument-hint: "--focus <dimensions> --depth shallow|deep"
---

# Scripting Runtime Audit (M30 / M47.0–M47.3)

Read `.claude/commands/_audit-common.md` and `.claude/commands/_audit-severity.md` for shared protocol.

Audit `crates/scripting/` and its engine-side wiring: the AST→ECS **recognizer chain** whose load-bearing
invariant is *decline-on-any-unmodeled-term*, the **Papyrus VM** (`fragment/vm/`, M47.2) that interprets the
fragments / reference / alias / quest scripts the lowering declines (and serves the script-extender libraries) — its own contract is *check ahead of time, run whole
or not at all* (`check_function` / `check_reference_script`; a native that declines its actual values stops the
run, it never guesses) — fragment / quest-stage dispatch, the ECS event runtime, the cell-loader attach path,
scene/package/cinematic playback, and the two legacy/compat execution layers (compiled ObScript, Papyrus
provider calls). **A partial or approximate lowering is worse than none**: an inert unrecognized script is safe;
a wrongly-lowered one corrupts game state with no fallback (the scripting analogue of NIFAL's no-fabrication rule).
Both fragment paths (lowered `Effect` list, VM `Effect::Interpret`) end in the same `apply_effects` runtime, so
Dim 2's lock rules cover both.

**Split**: the `.pex` reader/decompiler (`crates/pex`) and the `.psc` lexer/parser (`crates/papyrus`) are
`/audit-papyrus` (untrusted-input bounds, decompiler soundness, depth caps). `crates/hkx` parsing →
`/audit-parsers` (this skill keeps only cinematic *playback* of decoded clips, Dim 5). `crates/sdk` →
`/audit-tooling` (this skill keeps the provider/extension *seam*, Dim 7). AI-package procedure runtimes and
`systems/combat_ai.rs` → `/audit-ai`; scheduler/lock shape in general → `/audit-ecs`,
`/audit-concurrency`.

**Architecture**: Orchestrator; each dimension is a Task agent (max 3 concurrent).

## Scope

`crates/scripting/src/` (~150k LOC incl. tests; re-measure with `find crates/scripting/src -name '*.rs' | xargs wc -l`): `translate/` (`mod`, `source`, `archetype`, `compose`, `effects`, `tables`,
`recognizers/{quest_stage_gate,rumble,two_state_activator}`); `fragment.rs` + `fragment/{effects,populate,
state,systems}.rs` with the per-family appliers in `fragment/effects/{resolve,deferred,inventory,placement,scene,lock,
player_control,vehicle_cinematic,ai_combat,quest_scoped,evaluate,guards,quest_vars,actor_values,actor_lists,
location_alias,reference_state,player_stats,messages}.rs` (#5468 split; #6142 `b269744f2` moved the older inline
`apply_effect` arms into the last seven and `evaluate_guard`'s into `guards.rs`); the **Papyrus VM family**
(M47.2): `fragment/vm/` (`interp.rs` the interpreter, `checker.rs` the ahead-of-time check, `natives/` one file per API family holding both the run's read arm and its check arm, `registrations.rs`, `script_model.rs`, `value.rs`; `vm.rs` is a ~138-LOC hub), `fragment/budget.rs` (per-frame
statement budget, #5763), `fragment/dispatch.rs` (`run_papyrus_call` / `flush_advances`, the one budget→defer→apply
tail every Papyrus-call system shares, #5797 `e27c93a97`), `fragment/{reference,alias_scripts,quest_scripts,owners}.rs` (reference / alias / quest script instances and
event delivery), `fragment/{updates,distance,events,hits,anim_events,menu_events}.rs` (registration families; `menu_events.rs` is FO4's `RegisterForMenuOpenCloseEvent` / `OnMenuOpenCloseEvent`, GUI-EVT-001/002, drained from the menu registry by `menu_open_close_event_system`; the extender families
`fragment/{input_events,mod_events,external_events}.rs` are Dim 7's),
`fragment/{package,perk,terminal}.rs` (PACK/PERK/TERM fragments); `quest_stages.rs`, `globals.rs`, `vm_state.rs`,
`events.rs`, `cleanup.rs`, `timer.rs`, `recurring_update.rs`, `condition/`, `vats_context.rs` (the unsaved per-attack context VATS camera-path conditions read, Dim 3; the VATS runtime that writes it is `byroredux/src/systems/vats.rs`, `/audit-gameplay`), `trigger.rs`, `player_control.rs`,
`equipment.rs`, `hands.rs` (Hand Equipment: what each of a Skyrim actor's hands holds, in `EquipmentSlots`; `equip_to_hand` is the one writer for the menu, console and script equips, and a dual-held stack taken below two keeps the right hand only, `EquipmentSlots::settle_hands_for_count`, #7405 `41ede0c35`; the rules are `/audit-gameplay`'s), `registry.rs`; the extender-library and MCM family (Dim 7): `mcm.rs` + `mcm/` (with the engine's own `.psc` scripts), `json_util.rs`, `jcontainers.rs`, `extender_catalog.rs`, `form_facts.rs`, `script_sources.rs`; `scene.rs` + `scene/{playback,quest_alias}.rs`, `package.rs`, `dialogue.rs`
(incl. `DialogueSurfaceState`, `DialogueQuestConditions`), `cinematic.rs`, `combat.rs`
(`FactionRelations`, `AiCombatState`), `magic.rs` (`SpellCatalog`/`SpellList`/`RaceSpells`, #4415; `CanonicalSpell::cast` is the Oblivion-only `SpellCastData` — every authored effect with its range, cost inputs and the Manual Spell Cost header), `player_cast.rs` (the player's cast: `ReadiedSpell` saved after `SpellList`, the gate `CastRefusal`, `settle` spending Magicka/Fatigue, `land_target`; Self/Touch/Target by `EffectRange`, Touch along the activation ray `SpellCastModel::touch_pick_length` = `iActivatePickLength`, #7082 `c343c141f`, an effect with an area reported ignored — the rules are `byroredux_core::character::SpellCastModel`'s; frontend `byroredux/src/player_cast.rs` + `commands/spell.rs`; started effects go through `magic_effects::{start_spell_effects,raise_cast_event}`, and the console `magic.cast`, ObScript `Cast` and a perk's activate choice still call `cast_spell` ungated, PSC-CST-007; #7079-#7081 `9feaee8c5`/`78178a558`/`e287dc77f`, pinned by `tests/player_cast_real_data.rs`), `story_manager.rs` (#5366 SM dispatch: `SmTree`, `StoryEvent`, `story_manager_dispatch_system`), `load_order.rs`
(`LoadOrderIdentity`, slot↔`PluginId` bridge, also the save-time `FormIdTranslator` — every FormID these saved stores hold is written as its stable (plugin, object) identity through `byroredux_core::stable_form_id`'s serde adapters, so a save follows its plugins across a changed load order; a new saved FormID column without the adapter is the regression, `every_saved_column_is_classified_for_stable_form_ids`, `49f58723c`/`070e124d2`/`c50456a03`, format v144-v147; the verdicts are `/audit-save`'s); `animation_graph.rs` (placed-object behavior graphs); `music_requests.rs` (Papyrus `MusicType.Add` / `Remove`, Dim 6); the M47.2
**native-state stores** the VM's primitives write and conditions read — one small saved module each (CK page quoted
in its module doc; each is a `FORMAT_MAJOR` question for `/audit-save`): `quest_variables.rs`, `location.rs`,
`bleedout.rs`, `messages.rs`, `keywords.rs`, `relationships.rs`, `faction_changes.rs`, `alias_overrides.rs`,
`alias_collections.rs`, `created_references.rs` (the Created Object ledger **and** the XCT actor-travel ledger the engine's `cell_loader/relocated.rs` drives: `ActorRelocations`/`Journey` saved; `PendingRelocations`, `PendingActorMoves`/`ActorMoveRequest` + `queue_actor_move`, `is_logical_stub` unsaved — Dim 4), `perk_entry_points{,/{activate,bodies,catalog,gates}}.rs` (the hook catalog + gate + body split of #6654; `activate.rs` is PERK-HOOK-007/012's Activate choices, the engine side `byroredux/src/perk_activate.rs`), `destruction.rs` and the sibling
`activate_parents`/`crime_*`/`jail`/`guards`/`followers`/`map_markers`/`menus`/`ownership`/`scanning`/`skills`/`oblivion_skill_use`/`speechcraft`/
`*_requests`/`tempering`/`modded_item`/`words_of_power` files (`research.rs` is Starfield's saved research progress, `ResearchState` — the crafting transaction is its only writer, `byroredux/src/crafting/research.rs` (`/audit-gameplay`), and CTDA 874 reads it, Dim 3; `FORMAT_MAJOR` 163, `5cec0432c`. `tempering.rs` / `modded_item.rs` are unsaved per-evaluation contexts the crafting transaction lends the condition evaluator; subsystems migrated by #5802 export their own `install(world)` + `register_saved(registry)`; `oblivion_skill_use.rs` is Oblivion's skill-use leveling entry point — `bank_skill_use` / `raise_skill_ranks` (ObScript `AdvancePCSkill`/`ModPCSkill`, `obscript_more/state.rs`; `Amount` is ranks and both commands clear the skill's banked experience to 0.0 even when no rank rises — there is no *keep_surplus* carry, #7310 `bc67d1c2f`, `the_script_calls_raise_ranks`), `PendingSkillUse` drained by the host's `skill_use_system` (`byroredux/src/combat/experience.rs`; the host combat module split into `byroredux/src/combat/`, `d902bfcbf`), emitters in `byroredux/src/skill_use_emit.rs`, sleep-completed level-up (`SleepCompleted` carries a `SleepSource`, `Scripted` or `Bed`: a bed's menu confirms its own attribute picks through `apply_level_menu_picks`, `250a5ba67`; `FED_SKILLS` is 16 of 21 — Block, Marksman and the six schools joined, #7053-#7055; the "at 100" banking gate reads the skill's current value, Fortify included, #7210 `723c5281c`; the level-up reads `iLevelUpSkillCount`, the `iLevelUpXXMult` bands and `fStatsHealthLevelMult` through the `CharacterRuleset` leveling model, #7196 `4e91d26c6`; `install_skill_use_classes` keys on a decoded `CLAS` specialization, not the game, #7212 `188bb4535`; the player's `NPC_` is `byroredux_plugin::esm::records::actor::player_npc_form_id`, and `relationships::PLAYER_BASE` aliases the plugin constant, #7211 `3fd30c4f1`); the rules are `/audit-character`'s (each cites a CS/UESP page or is declared an engine choice — no decoded-executable source, #7331 `c196ea037`; a load order's `GMST`s overlay the five cost settings through `LevelingModel::with_gmst`; `Game.AdvanceSkill`'s `fSkillUseCurve` is the load order's too — `skills.rs::SkillScaling::use_curve`, LMC-SET-002 `c4425799a`), this skill keeps the ObScript door and the install/save seam (#7049-#7052; `docs/engine/skill-use.md`);
`build_save_registry` calls each at its old row position — the schema fingerprint is order-sensitive); the M47.3 ObScript family
`obscript{,_runtime,_vm,_quests,_results,_objects,_cmd,_actions,_actor_values,_anim,_speech,_state,_ledger,_more,_schematics}.rs`
+ `obscript_schematics/` (`takeover.rs`; `fixture.rs` is test-support) + `obscript_effects/` (`mod.rs` the effect table + shared helpers; `getters`/`inventory`/`combat`/`actor_state`/`world_state`/`presentation`, #6355 `aa29774ec`) + `obscript_more/` with its sibling runtimes `magic_effects.rs`
(caster runtime), `magic_shaders.rs`, `script_packages.rs`, `challenges.rs` (Dim 6); `registration.rs` (the crate's
`register`, #5806 — per-subsystem `install(world)` calls since #6706 `70e58334f`, plus three direct MCM `init_resource` calls; pinned by
`register_installs_the_same_resource_set`, 164 resources); `papyrus_provider/`,
`compatibility.rs`; `papyrus_demo/` (reference scripts/test fixtures; `ScriptRegistry` is the pre-Skyrim
`SCRI`→`SCPT` extension point — boot no longer seeds it). Engine side: `byroredux/src/cell_loader/references/
{attach,synth_child}.rs`, `cell_loader/{spawn,exterior,unload,created,graph_nodes,enabled,relocated}.rs` + `cell_loader/exterior/{persistent,apply_job}.rs` (#6271 split of the exterior hub; `created.rs` places/spawns
Created Object "At" references; `graph_nodes.rs` keeps the NiNode tree of graph-animated props; `enabled.rs` realizes a scripted `Enable()`'s withheld content into the same root — objects (#5065), disabled actors (#7465) and primitive triggers; `relocated.rs` is cross-cell actor travel, XCT, #6852-#6854), `asset_provider/script.rs`
(`attach_vm_reference_script`, `check_running_quest_alias_scripts`, `check_quest_own_scripts`, `install_extender_probes`, `ProviderScriptLibrary`, `DecompiledPexCache`,
`ensure_obscript_tables`; `build_script_provider` layers each loose `scripts\` root ahead of every script archive, highest-priority root first, its directory name as the principal, so a mod's loose `.pex` overrides a vanilla script, LMC-AST-005 `9726ce791`; a game profile's Creation Club script archives sit ahead of the listed script archives, #7591 `44b9aa0ac`), `scene/scene_runtime.rs` (`populate_scene_runtime` — the ObScript quest/object/item installs, ambient
packages and the quest-fragment walk — and `materialize_scene_actor_alias_stubs`; both left `asset_provider/script.rs` in #6716 `6413d542b`; the new-game chargen quest comes from the game's INI, else `chargen_quest_default(game, rules)` — Fallout 3's profile gets `CG00` 0x1F388, New Vegas `VCG00`, #7359 `422c97842`),
`asset_provider/{object_graph,actor_graph}.rs`, the MCM / extender host seams `byroredux/src/{mcm_files,mcm_hotkeys}.rs` and `commands/mcm.rs` (`mcm_page.rs`, the page itself, is shared with `/audit-ui`),
`systems/{cinematic,npc_dialogue,forcegreet,story_events,scripted_sound,trap_hits,projectiles,archetype_idle}.rs`
(consumers of the VM's request markers), the M43 Story Manager producers `systems/{random_conversation,attraction,mines,dead_body,iron_sights}.rs` (registered in `boot/schedule/update/quest_scene/story_manager.rs`) and `commands/story_actions.rs` (their console doors) and the M47.3 ObScript request consumers
`systems/{script_requests,script_queries,revive,knockdown,flee,magic_shader,head_look}.rs` (`script_ui_request_system` logs `PendingMenus` except the chargen screens, which `chargen.rs` takes, and a bench's recipe menu, which `crafting.rs` takes; `PlayBink` and `PlayMusic` left it — below), the app's movie player `byroredux/src/video.rs` (drains `PendingVideos`; `commands/video.rs` its console) and the music controller `byroredux/src/music/` (drains `PendingMusic`/`PendingStreamMusic`, reads `CellMusicTypes`), `commands/quest.rs` (`sm.event`, `dialogue.forcegreet`), `boot/schedule/` (one `register_*` file per subsystem under `update/<domain>/`, `late/` and `post_update/`, #6703/#6704 `22e0f71fc`/`49aa54e36`; a cross-subsystem order the old file position stood for is a named `run_after`/`run_before` constraint beside the later system, #6702 `065aac9c4`; `Access::with` lets a subsystem export its own declarations, #6701 `c22a9d410`; `boot/schedule/pre_physics.rs` registers `Stage::PrePhysics`, between PostUpdate and Physics, where `player_controller_system` and the NPC movement procedures run since `8f082597c` — after every Update consumer, so there they queue (`PendingFragmentActivations`) or raise Pattern-B markers; a Pattern-A marker is drained by `event_cleanup_system` before any Update consumer sees it), plus `crates/plugin/src/esm/records/{index,
script_instance}.rs` (VMAD retention; decode is `/audit-esm`).

Ground truth: `docs/engine/scripting.md` (the M47.2 sections — "The Papyrus VM", "The frame budget", "Reference
scripts on the VM", the registration families — carry each primitive's CK-page contract and its "Not modelled"
list; those lists are documented gaps, not findings), `mcm-host.md`, `extender-catalog.md`, `json-util.md`,
`jcontainers.md`, `hand-equipment.md` (all under `docs/engine/`), `story-manager.md`, `m47-0-design.md`, `m47-2-design.md` (recognizer + "no opcode
semantics guessed"), `m47-2-recognizer-scaling.md` (corpus: handler vs fragment populations, decline-the-tail),
`m47-3-quest-alias-design.md` (its "Remaining subsystem boundary" predates M47.2: Created Object "At"/"In"
fills, the `LCTN` runtime + location aliases, `FromEvent` fills and script-filled `RefCollectionAlias`es have
since shipped; still real gaps — world-query search across unloaded data, condition/fill-type collection fills,
injected packages/spells/keywords/names/voice-type/combat overlays — don't re-file as discoveries), crate docstrings
(`translate/mod.rs`, `fragment.rs`, `fragment/vm/`, `fragment/budget.rs`, `cleanup.rs` marker house rules).

**Known-open — cite, don't re-file** (re-verified 2026-12-26 with `gh issue view`; #5764, #7059 and #7937 are the cited ones still open; #7403 closed 2026-11-29 with the hand-equipment PRD's SHIPPED move —
its native, `Actor.HasMagicEffectWithKeyword`, is `54d314395`, `has_magic_effect_with_keyword_reads_only_applied_effects`; #6657 — M24.2 Phase 3, condition subjects and the FO3/FNV/Skyrim hooks — closed in `f1c0117b8` after collecting the `Refs #6657` getter commits; #6667 — M48 Phase 5 race/sex menu — closed in `41ee421da`): #5764 (interpreter deferral ~0.8 µs a delivery; a value-called function or an
array/struct-holding frame cannot suspend — the budget-split residual; its idle-walk half shipped as `11685934d`,
Dim 2), #7937 (an Oblivion `LVLC` marker's `SCRI` reaches `ActorSpawn::marker_script` but nothing runs it — `c2870b6f5`
parses and carries it despite its *Fix* subject),
Closed since the 2026-12-07 sync (details in the Dims named): #7661 (Dim 6), #7802 (Dim 2), #7820 (Dim 2), #7858 (Dim 2), #7824 (Dim 4), #7821 / #7822 / #7751 / #7932 / #7748 (Dim 7), #7823 (Dim 6), #7923 / #7927 / #7928 (Dim 3 / Dim 1) and #7878 (`RemoveReputation` 0x123a is hosted beside `AddReputation` by `bump_reputation` over `remove_standing`, flooring each axis at 0, `f1b993519`, Dim 6). Closed since the 2026-11-30 sync: #7714 (bound stage fragments gate on their log entry, `c1253300e`, Dim 2),
#7621 (ObScript load-order queries, `801fa653d`, Dims 6/7), #7624 (VM declines logged, `d806620bf`, Dim 4), #7589 (jail
confiscation, `e37234f40`, Dim 2), #7558 (`6b7b68a44`, Dim 6) and #4137 (retitled to the `DPLT` default package list,
`6805b264b`, `/audit-ai`; its Use Script half is Dim 4). Closed since the 2026-11-14 sync: #6854 (XCT Phase 3 — offscreen arrival, multi-hop, followers, census; `4b71155ca`/`52e514b62`, Dim 4), #6899 (`PlayMusic` replaces the
cell's music instead of mixing over it, `d8654678f`, Dim 6) and #6905 (ObScript `~` is unary minus, `ce438eb1a`, `a_tilde_negates_its_operand`, Dim 6); the Oblivion/skill-use arcs #7049-#7052 and #7053-#7056 (player spellcasting Phases 0-3 #7078-#7081, the block guard, the bow, fall damage) and the Message.Show / player-MoveTo
work are folded into Scope and Dims 4/6 below. Closed since the 2026-11-06 sync: #5802 (closed 2026-11-07; hub-file growth — every subsystem migrated to its own
`install` + `register_saved` + `register_*_systems` file, `bde3478db`/`e619dbbaf`, `93bcda9bc`, and the Part-of commits #6701-#6707
`c22a9d410`..`5c983ecd0`: `register_late_systems` is a flat list of one call per subsystem (13 at HEAD), the Update domains and `register_post_update_systems` are flat
call lists into one file per subsystem, `Scheduler::run_before`/`run_after` replace file position as the order carrier). Closed since the
2026-10-31 sync: #5586 (the `mq101_conformance` example's oversized `run` — fixed
`d7c47d741` (`run` 44 lines, one `check_*` per stage), then #6360 `01f48c929` split the file into
`crates/scripting/examples/mq101_conformance/{main,ast_probe,scenes,packages,scripts,fragments,report}.rs`; longest
function ~165 lines, `scenes.rs::check_scene_runtime`; the issue was closed 2026-11-03), #6688 (the scripting crate's Pattern-B
marker scans became runs of the consumers — `every_documented_pattern_b_marker_drains_in_its_named_consumer`,
`pattern_b_markers_survive_event_cleanup`, `byroredux/src/systems/request_drain_tests.rs`, `58caf1799`; Dim 3), #6684/#6685
(the schedule-order guards read the built schedule — `build_scheduler()` / `access_report()`, `2a02c5446` — and
`system_access_declaration_tests` reads acquisitions from a `syn` tree in `byroredux/src/acquisition_scan.rs`, depth 3
same-file callees, `c98a4552f`; Dim 2), #6554/#6558/#6545 (CTDA getters the ObScript VM already answered
catalogued — `CATALOG` 88 → 102 with #6657's `IsWeaponSkillType` (103 with #6654's `GetPermanentActorValue`, 106 with #6657's activate-perk getters `GetSleeping` 49, `GetUnconscious` 242, `GetIsCreatureType` 438, `b73899734`), Oblivion's four `OBLIVION_CONDITION_GETTERS`,
`6dec5c4a9`/`612f876f9`/`d3db6fd58`; Dim 3), #6570 (CTDA 659 foreign on Fallout 4, `57a49a4d4`), #6571
(`tempering_multiplier` takes back the `SceneAliasCandidate` it lends, `9e033a595`), #6572 (`CHRR` queues on
`DeferredFragmentEffects::relationship_events` and raises at the flush, not under the quest guards, `076de275e`), #6573
(`SendPlayerToJail` deposits into the evidence chest before taking anything, `81332fc38`) and #6569 (declines with no
`CrimeModel`, `dcc3dc681`), #6510/#6511 (Oblivion's caller-scoped crime-gold getters honour the caller, `a48017e7b`;
`SendTrespassAlarm` declines, `baa93fe87`), #6615 (`select_info` takes a short `QuestStageState` read per question, not a
body-long one, `6af13ef37`), #6619 (a scripted `AddPerk` raises a held perk's rank on FO3/FNV/FO4, `2d9c5802c`), #6620
(`MenuMode` answers Oblivion's barter code 1008 from the menu registry's per-game codes, `16d9e18f3`, re-seated by M48 GUI-EVT-003), #6716 (`populate_scene_runtime` /
`materialize_scene_actor_alias_stubs` live in `scene/scene_runtime.rs`, `6413d542b`). Closed since the 2026-10-27 sync: #6355 (*obscript_effects.rs* crossed 2 000 LOC after the #6139 table conversion — now
`obscript_effects/`, `aa29774ec`), #6460 (ten FO3/FNV script getters — `IsChild` 365, `GetTalkedToPC` 50, `GetHasNote` 382,
`IsInList` 372, `GetLocked` 5, `GetCurrentTime` 18, `GetInSameCell` 32, `GetBaseActorValue` 277, `GetDestructionStage` 471,
`GetMapMarkerVisible` 492 — are `CATALOG` rows read through the ObScript getter's own body, `vm_getter_command`; modeled on FO3/FNV only (Oblivion for four of them since #6554),
`102e4f5cd`; Oblivion's 365 `GetPlayerInSEWorld` moved to `OBLIVION_DIALECT`), #6478 (`IgnoreCrime` 0x10ab, `GetIgnoreCrime` 0x10c0,
`SetEnemy` 0x1078, `SetAlly` 0x1079 and `SendAssaultAlarm` 0x105f are `Games::Fallout` rows: as `Games::Any` they shadowed Oblivion's
`IsPlayerInJail` / `CloseCurrentOblivionGate` / `PositionWorld` / `PositionCell` / `Yield`, `598067e2a`,
`fallout_only_opcodes_do_not_shadow_oblivions`), #6466 (a Find package's activate arrival queues through
`PendingFragmentActivations` instead of a PostUpdate `ActivateEvent` insert that only Late readers saw, `9f783b30f`), #6470
(`item_count` — GetItemCount and its ObScript getter — sums a form list through `Inventory::count_of_any`, saturating, `457c5cd0d`),
#6447 (`player_controller_system` declares its `PendingScriptStoryEvents` write, `1ebb38bce`). Closed since the 2026-10-24 sync: #5646 (`GetRandomPercent` drew `pick(101)`, 0..=100; the CK/GECK say
0-99 — now `pick(100)`, pinned by `get_random_percent_is_an_integer_in_zero_to_ninety_nine`, `6701086fd`), #5647 (the
one-slot `StoryEvent` marker lost a second same-frame event on one entity — all three engine producers, `CLOC`/`AHEL`/`KILL`,
now go through `story_manager::raise_story_event`: the first event on an entity takes the marker, a later one queues on
`PendingScriptStoryEvents`; `two_events_on_one_entity_in_a_frame_both_dispatch`, `eca0c4709`), #6139 (the ObScript
command chain became the `obscript_cmd.rs` table and `ObScriptCommandHost::call` was split, `bd4cabf81`..`d5d13edcc`),
#6142 (`apply_effect` / `evaluate_guard` / `check_call` / `guard_reading` / `call_statement` split by family,
`b269744f2`), #6221 (`GetIsPlayerBirthsign`, `GetAnimAction` and every `IsPlayerActionActive` index but the tracked
jump (6) return `Action::Declined` instead of a constant, `c1b2b1d12`,
`untracked_state_declines_instead_of_answering_a_constant`), #6226/#6281 (script sounds go through the bounded
voice cache, skip decode with no device and honour SNDD attenuation and the 2D/Menu bits; ObScript `PlaySound` has no
source reference — `NON_LOCATIONAL_SOURCE` — and is heard at the `AudioListener`, the player body only when no
listener exists, `f04c3433d`), #6333/#6335 (per-frame cost: `collect_due` asks the stub question per due instance,
`4f6cac254`; `StoryLocationMemo`, `80471eb78`), #6338 (`resolve_entity_by_global_form_id` answers from the
`FormIdPool` generation-keyed index `entity_with_local`, `ab3a604bf`), #6365 (fixed: effect handlers reach the caller through
`live_caller` / `open_actor_effects`, `bf27df84c`, `handlers_open_through_the_live_caller_helpers`), #6287 (the scalar
`npc_refuses_dialogue` agrees with the bulk gather, `aa1016f3c`), #6286 (the alias inventory grant folds into the
form's row, `f3c8461fc`). Closed since the 2026-10-21 sync: #5750 (`GetIsVoiceType` catalogued — 426 Skyrim/FO4, 427 FO3/FNV, each foreign in
the other family; true for the speaker's VTCK voice type or any member of an FLST of them, the leveled base's terminal
traits via #6228 `b76a74e45` — plus `IsCommandedActor` 700, a documented 0.0 since the engine has no summon/reanimate,
so Skyrim's Hello greeting selects by voice again — `20d01cd6c`) and its FO3/FNV sibling #6251 (ten functions the
ObScript getters already answered catalogued so the fail-closed gates stop declining them — `f57c75616`). Closed since the 2026-10-20 sync: #5778 (Oblivion's quest-level dialogue gates catalogued —
254 `GetIsPlayableRace`, 365 `GetPlayerInSEWorld` (Oblivion-only through `OBLIVION_DIALECT`; every later game's 365 is `IsChild`, #6460), 70 `GetIsSex`, 310
`GetInWorldspace`; the census now declines 1 quest / 9 INFOs, the one gated by uncatalogued fn 313 — `71e488a26`).
Closed since the 2026-10-15 sync: #5682 (the menu entry carries the INFO that admitted it and selection reuses it, so a fn-77 gate is
rolled once — `8daa24105`, `selected_info_is_not_re_evaluated_after_menu_filtering`; the click half #6007
`f7c8f02a7`, `a_topic_click_speaks_the_info_the_menu_offered`), #5752 (`select_info` declines an INFO whose CTDA
set holds any term `condition::is_modeled` rejects instead of evaluating it against `0.0` — `bd85de5ea`,
`uncatalogued_info_condition_is_declined_instead_of_matching_zero`), the Dim 6 ObScript follow-ups #5787 (`a5e5346d0`,
tests below), #5788 (module doc refreshed, `fecdd043a`), #5789 (`%0.f` precision, `1502fbd3d`), #5790
(`GetButtonPressed` answer global, `173f9e155`). Closed earlier: #5608
(the `ScriptTimer`/`TimerExpired` pair has no production producer or consumer — docs made honest, `bef345396`;
FO4 `OnTimer` rides `fragment/updates.rs`), #5681 (fragment `Utility.Wait` capped at `MAX_PROVIDER_WAIT_SECONDS`,
`FragmentExecutionQueue` capped at `MAX_FRAGMENT_CONTINUATIONS` = 4 096, `ef130cd6c`), #5734 (quest-level dialogue
conditions gate their quest's INFOs, `6709eb65e`), #5763 (interpreter frame budget + `ReferenceScriptIndex`,
`195e3b4ef`), #3817 (cinematic retention reversible, `63bf3347f`), #4415 (magic runtime incl. the racial pair, `9813af435`), #5366 (Story Manager, Phases 0-4 all shipped), #5367 (dialogue
trees: greeting/line lifetime/FO3-FNV force-greet `14cff35ae`, Skyrim force-greet `287214103`) and its #5397
Random-stack follow-up (`0436bea5c`), #4334 (once-only persistence, `ReferenceScriptState`), #4190, #4116.
Not gaps: the M47.1 condition resolvers and fragment lowerer are implemented and live-verified; `MoveTo`
default-materialized shapes lower (#3487); the QUST VMAD property table is wired; a Papyrus interpreter exists
(`fragment/vm/`) — "no VM" findings are stale; structs and array methods run on the VM (`Value::Struct`); only a
struct or array held across a suspension is unmodelled (the `vm.rs` header).

**Instruments**: `crates/scripting/examples/mq101_conformance/` (the MQ101 conformance run — a module directory since #6360: `main.rs` hub, `scenes`/`packages`/`scripts`/`fragments`/`ast_probe`/`report`) and `crates/scripting/examples/{fragment_coverage,extender_preflight,
quest_fragment_populate,dump_stage_fragment_effects,refr_script_coverage,alias_script_coverage,refr_script_props,
terminal_fragment_census,cndf_census,sm_tree_dump,dump_pex_script,obscript_tools}.rs` (need game data; `fragment_coverage` counts fragments through
`Effect::contains_placeholder` primitives separately; `refr_script_coverage` with `VM_REASONS=1` lists why the VM declines
a reference script; `sm_tree_dump` prints a Story Manager event's tree in evaluation order; `obscript_tools
names <ESM> all` measures ObScript call-site coverage, `census`/`avcodes` re-derive block and actor-value ids),
`cargo test -p byroredux-scripting --release --lib -- --ignored --nocapture vm_cost` (interpreter cost bench,
`fragment/vm/tests.rs`), `docs/smoke-tests/m47-triggers.sh` (spawn+attach gate on
Skyrim data via `--scripts-bsa`), `docs/smoke-tests/m47-3-obscript.sh` (ObScript object blocks live on FNV), `tests/{pex_recognize_e2e,location_aliases_real_data,perk_entry_points_real_data,schematics_real_data}.rs`
(`#[ignore]`d, need game data).

## Parameters / Extra Fields / Severity

`--focus` default all 7 · `--depth shallow` (API contracts + decline/bounds invariants) | `deep` (per-frame
ECS lifecycle, lock traces). Finding fields: **Dimension**: Recognizer Chain | Fragment Dispatch & Locks |
Event Runtime | Attach & Reference Identity | Scene/Package/Cinematic | Legacy ObScript | Provider/Extender Layer ·
**Untrusted-Input**: Yes | No (Yes on any path decoding mod-supplied bytes — `.pex` derivatives, `SCDA`,
provider manifests, JsonUtil / JContainers / MCM Helper files).
Escalations over `_audit-severity.md`: recognizer/effect emits on an **unmodeled** term instead of declining,
or a wrong AST is accepted → HIGH; ECS lock held across a second resource/component mutation (deadlock) →
HIGH; transient marker not drained / drained out of stage order (re-fires every frame, or a frame late) →
HIGH; panic/OOB/unbounded alloc or recursion on mod-supplied bytes → HIGH; `feature-matrix.md`/comment rot → LOW.

## Phase 1: Setup

`mkdir -p /tmp/audit/scripting`; dedup `gh issue list --repo matiaszanolli/ByroRedux --limit 300 --json number,title,state,labels > /tmp/audit/scripting/issues.json`;
read the newest `docs/audits/AUDIT_SCRIPTING_*.md` (older reports use the pre-split 8-dimension numbering:
old 5→Dim 1/2, old 6→Dims 2/3, old 7→Dim 4, old 8→Dim 5) and diff against it; read `translate/mod.rs`,
`fragment.rs`, `cleanup.rs` docstrings and `m47-2-design.md` §"Risks & mitigations" to separate designed
declines from defects. Delta-first: `git log --since=<last report> --format='%h %cs %s' -- crates/scripting byroredux/src/cell_loader/references byroredux/src/asset_provider/script.rs byroredux/src/systems/cinematic.rs byroredux/src/systems/npc_dialogue.rs byroredux/src/systems/forcegreet.rs byroredux/src/systems/story_events.rs`.
Run `cargo test -p byroredux-scripting` and `cargo test -p byroredux --bin byroredux boot::schedule`.

## Phase 2: Dimensions

### Dimension 1: Recognizer Chain & Effect Lowering (decline-on-unmodeled — highest yield)
Paths: `crates/scripting/src/translate/**`, `crates/scripting/src/papyrus_provider/{catalog,lower_call,lower_program}.rs` (seam)
First step: `cargo test -p byroredux-scripting -- translate::`; `git log --since=<last report> -- crates/scripting/src/translate/` (`effects.rs` is a thin hub over `translate/effects/`; never scope to the hub file)
Guard (E2): `every_effect_primitive_bounds_its_argument_count` (`translate/effects/tests.rs` — every `prim_*` bounds `args`
with a real *upper* bound or a real call to a bounded helper, comments stripped, row-for-row against the table, #5977
`51f30c95c`; so an over-arity call from a modded `.pex` declines) and `unrecognized_script_is_a_silent_miss`; aim at what
they cannot see:
- **Decline enforcement — two guard paths.** *Handler recognizers* (`compose.rs`): `classify_guard_atom(atom, ..)?`
  propagates `None` on any atom no `GUARD_PRIMITIVES` entry claims (no `if let Some` that drops a `None`);
  `split_and` splits `&&` only, so a `||` declines rather than lowering half
  (`split_and_flattens_conjunction_keeps_disjunction_whole`). *Fragment lowerer* (`translate/effects/lower.rs`, guards in `translate/effects/guards.rs`):
  `classify_condition` folds an `If`/`While` condition into `FragmentGuard`s — quest/objective/global/quest-variable
  reads, actor/scene/location/map-marker atoms, run-time `Compare`, and (M47.2) `Any` for `||` (`A || (B && C)`;
  a negated `||` is a conjunction, a nested disjunction flattens). Any atom no guard claims returns `None` and the
  whole fragment declines (then Dim 2's VM check gets a chance — a decline here is never a partial lowering).
  A comparison operand that casts a numeric reading to `Bool`/`String` declines (a cast is no longer transparent, #6512 `62fb2cd6d`,
  `a_bool_cast_over_a_numeric_reading_no_longer_lowers_as_the_bare_number`); `as_num` applies each cast's own rule to a literal.
  Flat-sequence effect model: `Stmt::ExprStmt → classify_effect_with_providers(..)`, then the quest-script inline /
  `quest_vmad_statement` fallbacks, else decline; locals bind only via `bind_local` (quest / object / player /
  plain, else decline); a named call argument declines instead of binding positionally (#5068). Control flow is
  closed to: `Stmt::While` only via `lower_3d_loaded_wait` (OR-tree of `!<actor>.Is3DLoaded()` + exactly one
  positive `Utility.Wait`) or `lower_wait_while` (any modelled guard + exactly one positive literal `Wait` →
  `Effect::WaitWhile`), and `Stmt::If` only as `Effect::Conditional` (`ElseIf` chains nest as the else branch,
  bounded by the same depth cap; branches lowered against **cloned** `Scope`s, and a branch that re-binds a local
  declared before the `If` declines — `Scope::rebound_by`, #5632 `ed6998c51`; a branch may wait since the cursor
  stack suspends mid-branch, but `has_latent_tail` still refuses a latent effect where nothing can resume it —
  quest scope, speaker line, run-time locals). Bare `Return` lowers only as the body's final
  statement at depth 0 (#5631), and an assignment to a bare identifier that is no declared local declines
  (#5638, `rebinding_a_pre_branch_local_inside_a_branch_declines`, `assignment_to_a_script_variable_declines`)
  — except where the VMAD is the quest's own and the name is one of its script variables
  (`vmad_is_quest && is_script_variable`, M47.2; only Bool/Int/Float declarations count — a non-numeric one
  declines rather than reading `0.0`, #5978 `e802d1705`). A compound assignment (`n += 2`) to a declared local
  declines (#5976 `686885652`); Int `/` lowers only when an operand is provably Float and `SetValueInt` only on an
  integral value (#5974 `4cf0e087f` — `ValueExpr` arithmetic is untyped f32); a truncating global read
  (`GetValueInt`, `GetValue() as Int`) lowers in a guard only as exact bounds on the stored float and declines in a
  value, where the VM runs it (#6215 `a16053fbb`). Widening any of these is a decline-invariant
  regression. `lower_statements` recursion is capped (`MAX_CONDITIONAL_DEPTH` = `MAX_STMT_DEPTH`, the smaller
  upstream cap), and one fragment's lowering across inlined quest-script callees shares `MAX_LOWERED_STATEMENTS`
  = 10 000 (#5970 `07f2a6561` — `MAX_INLINE_DEPTH` alone let N^4 expansion through).
- **Lower only what is modeled, name it from the declared signature.** For each primitive compare against the
  engine class's real Papyrus signature (decompile the vanilla `.pex` — e.g. `faction.pex`, `game.pex`):
  parameters must carry their *declared* names (#4322 `SetInChargen` flags were invented; #4318
  `SetEnemy` lowered `abSelfIsNeutralToOther`/`abOtherIsNeutralToSelf` then discarded them, so "mutually
  neutral" was recorded as hostility). A primitive that lowers an argument and drops it, or accepts a
  non-literal for a default-only parameter, is a finding; the pattern is "accept only the literal-default form,
  decline the rest" (`MoveTo`: ≤ `MOVE_TO_MAX_ARGS`=6; the three offsets and `abMatchRotation` must be literals and
  are *carried* into `Effect::MoveTo` since `24755f1d7` — the player's teleport still declines a non-zero offset /
  `!match_rotation`, and Starfield `abRotateOffset = true` declines; `AddItem`: literal `abSilent`, parsed and not
  applied; a count of 0 adds no row and raises no `OnItemAdded`, #7344 `c3d846c99`). The M47.2 primitive wave (~60 `M47.2:` commits adding `prim_*` / `classify_native_*` pairs) quotes the
  CK page in each module doc — an argument dropped or defaulted beyond what that page says is the finding.
  Post-2026-09-19 primitives to hold to this: `StopCombat`, `AddSpell` (accepts
  and drops a literal `abVerbose`), `RemoveSpell` (#4414/#4415), `AddRaceSpells`/`RemoveRaceSpells` (unqualified argless call onto the player; apply re-applies/clears exactly the stamped `RaceSpells` set, a scripted `AddSpell` survives the clear, `9813af435`; the player's own stamp is `attach_to_player`'s, #5413 `212a71dba` — before it both were silent no-ops on the only actor they target), `SetUnconscious` (`prim_set_unconscious`,
  `[abUnconscious = true]`, player receiver declines; #5017 `3c08cfe50`), and the later census waves:
  `SetRestrained` on a non-player actor, `SetScale` (a literal, positive, finite scale), `MoveToNode` (a literal node
  name; `d349856b2`), `EquipSpell` / `UnequipSpell` and `EquipItemEx`'s hand (`d3460fa73`). Also held to it since 2026-10-10:
  `Lock` takes the compiled two-parameter shape (`abLock`, literal `abAsOwner` parsed and not applied; a
  non-literal or third argument declines, #5653 `2ce808553`), `SetObjectiveDisplayed` parses `abForce` through
  `bool_arg` (#5652 `9777c41a2`), `Enable`/`DisablePlayerControls` fill absent arguments from their *own*
  default tables (`ENABLE_PLAYER_CONTROLS_DEFAULT` vs `DISABLE_PLAYER_CONTROLS_DEFAULT`, #5651 `5e2fc3c8e`), and
  `SetMotionType` integer literals lower only where every game agrees (just `1` = Dynamic; Skyrim/FO4 constants
  differ, the named `Motion_*` property read still lowers; #5633 `92a1782fe`,
  `literal_motion_types_lower_only_where_every_game_agrees`; the game-aware VM accepts Skyrim's raw 1/4/5/7 via
  `ScriptGame` and stops the run on the inertia variants and other games' numbers, `2517782fc`). Since 2026-10-17:
  Skyrim's `DamageActorValue`/`RestoreActorValue` (and `*AV`) lower the amount's magnitude — a literal folded, a
  run-time amount through `ValueExpr::Abs` (CK: negatives convert to positive; FO4/Starfield `*Value` keep the sign,
  #5973 `3f32efc04`); `SetEssential`/`SetProtected` lower only on an ActorBase receiver, FO4/Starfield's per-instance
  Actor/alias spellings decline to the VM (#5972 `40345ea0d`); the set-stage trigger recognizers fall back to the
  script's declared bool initializers for omitted VMAD properties (#5969 `f417c3f64`).
- **Receiver/hole binding never defaults to form-id 0**: `QuestRef::{OwningQuest, SelfRef, Property}` must
  fully resolve (`OwningQuest` needs `ctx.owning_quest` and lowers only from `Self.GetOwningQuest()` — an
  alias property's `GetOwningQuest()` names another quest, #5634 `221befd61`; `SelfRef` on a REFR declines); `ObjectRef` has no
  bare-receiver case (`receiver_object` rejects `self`; object locals resolve through
  `scope.object_locals`, alias-bound via `SceneActorBindings`); a receiver the runtime would *drive* must
  not be the player (`StartCombat`, #4323). `PlayerRef` (0x14) resolves inside the shared
  `resolve_entity_by_global_form_id` (#4694; every other id answers from `FormIdPool::entity_with_local`, a
  generation-keyed index rebuilt only when `FormIdComponent` membership moves, first duplicate wins as the old scan did,
  #6338 `ab3a604bf`) and its inverse `entity_global_form_id` returns 0x14 for the player
  (#5979 `a6e66a08c`, which deleted the per-writer copies) — a local 0x14 special-case elsewhere is drift, and the
  number is spelled `PLAYER_REFERENCE` (the plugin actor module, re-exported by the scripting crate; #7527 `881482a13`), and the currency form 0x0F is `guards::CURRENCY_FORM` (the VM's per-game caps / gold / credits names alias it; #7927 / #7928 `c7ae4e313`, the workspace guard `no_production_source_redeclares_the_player_reference_or_currency_form`). A VMAD
  `None` object property resolves to absent, never form 0 (`ScriptInstance::object_form_id`, #5971 `34cc809ae`). `Disable`/`Enable` classify the receiver through the same
  alias-aware `receiver_object` as their siblings (an alias-bound marker must not decline alone).
- **Placeholders are coverage with a hole**: `Effect::is_placeholder` (`ShowAppearanceMenu`, `RequestSave`,
  `SetHudCartMode`, `AddAchievement` — state no game system reads (`AddAchievement`'s only reader is the `achievement.has` console, `b1b15c12c`); `ShowRaceMenu` left the set when it opened the
  character-creation page, `bcfe6b5dd`; FO4's `ShowRaceMenu(akMenuTarget, …)` lowers only for an omitted, `None` or player target and declines another actor, #7288 `3dada3f58`) must be reported separately by coverage harnesses
  (#4328/#4372), nested ones included (`Effect::contains_placeholder` / `visit_nested` walk `Conditional` arms and
  `QuestScope` bodies, #5975 `fd70bf557`); any *new* effect whose runtime arm only records a value needs listing
  there and a pin (`only_the_counter_only_primitives_are_placeholders`).
- **Chain order**: `RECOGNIZERS` = per-script first (`two_state_activator`, `rumble`), generic second
  (`quest_stage_gate`); first match wins, all-`None` = silent miss; a new generic recognizer must not shadow a
  per-script one. `two_state_activator` resolves `isOpen` at spawn: the placement's VMAD value wins, else a state a door's `attach_door` already seeded from Open by Default is kept, else the `.psc` default (#7306 `d8cb945fd`, `a_seeded_open_state_survives_unless_the_placement_authors_is_open`). `quest_stage_gate` declines when the condition quest and the `SetStage` target disagree, and arms only the
  handler in effect in the script's **boot state** (the `Auto State`'s handler, else script scope; handlers
  only in non-auto states are ignored — #5639 `e1b7e31e7`, `advance_handler_must_be_in_the_boot_state`).
  `rumble` extracts literal property values only. Fidelity gate: `recognizes_the_stage_gate_and_matches_the_hand_builder_shape`
  (`.psc` side) **and** `da10_pex_reproduces_hand_builder_byte_for_byte` (`.pex` side, `#[ignore]`d, Skyrim SE
  data) — the `.psc` half alone never touches the decompiler; run both.
- **Provider catalog is consulted after the canonical table** (`classify_effect_with_providers`: primitives
  first, #3934 — an installed alias must never change how vanilla lowers); lowering must only accept
  provider barriers the dispatcher can serve (`servable_catalog()` gates on `callback.is_some()`;
  `every_lowering_seam_reads_the_servable_catalog` in `asset_provider/script.rs`), and only as many as the runtime can
  cross — the four fragment entry points count the longest path's barriers and decline at
  `MAX_PROVIDER_FRAGMENT_BARRIERS` (#6022 `893ad4838`). A script that mixes provider and non-provider handlers no
  recognizer claims declines whole (`MixedScript`, #6021 `45c28ad66`) — the VM attach is suppressed once a provider
  program attaches, so a half-lowered script left the rest inert.
- **`translate_pex` clean-`None` on bad bytes and on panic**: `catching_panics` wraps the whole
  parse→decompile→analyze→lower sequence (`a_decompile_panic_is_a_silent_none`), now split as `decompile_pex`
  (reference-independent, cached per script) + `translate_decompiled_with_providers` (per reference, #5999
  `f28930504`), and the VM's `check_reference_script`/`check_alias_script` (#6000 `586290057`,
  `the_vm_script_checkers_run_inside_the_panic_net`); it cannot recover OOM/stack
  overflow (those need the bounds `/audit-papyrus` checks). `CanonicalEvent::from_papyrus` is
  case-insensitive; `Unknown` means "no consumer", never a wildcard.
**Output**: `/tmp/audit/scripting/dim_1.md`

### Dimension 2: Fragment Dispatch, Quest Stages & Lock Nesting
Paths: `crates/scripting/src/{fragment.rs,fragment/**,quest_stages.rs,quest_variables.rs,globals.rs}`, `byroredux/src/boot/schedule/`
First step: `cargo test -p byroredux-scripting -- fragment:: quest_stages::`; `cargo test -p byroredux --bin byroredux boot::schedule`
Guards: `boot/schedule/mod.rs` — `scene_and_fragment_dispatch_chain_stays_in_dependency_order`,
`fragment_activation_order_tests`, `hit_event_consumers_run_after_every_producer`,
`every_parallel_system_declares_everything_it_acquires`,
`papyrus_provider_system_…`/`legacy_obscript_load_order_system_declares_everything_it_acquires` (the provider row declares the `NativeActivation` it reads through `papyrus_activations`, #7311 `2d62dccad`), the skill-use exclusives' own `stance_use_system_declares_everything_it_acquires`, `skill_use_system_declares_everything_it_acquires` and `oblivion_level_system_declares_everything_it_acquires` (#7345 `7e9f6cb9c`: `stance_use_system` reads `PlayerMode`, `Dead`, `PlayerControlState`, `ActorControlState` and `VatsState` through `player_movement_input_drives_body`), `byroredux/src/combat/hit_guard_tests.rs::melee_hit_producers_resolve_resistance_before_the_events_guard` (the melee `HitEvent` producers resolve `weapon_ignores_resistance` before taking the events guard, #7302 `2b066f55b`),
`build_scheduler_reports_zero_access_conflicts`. The order guards read the *built* schedule — `build_scheduler()` +
`access_report()` through the `schedule_order` helper, which matches an exact system name and panics on a missing one
(#6684 `2a02c5446`; two parallel systems in one stage count as unordered) — not registration text; the
`…declares_everything_it_acquires` guards still read `boot::SOURCES`, now through the `syn` visitor in
`byroredux/src/acquisition_scan.rs` (#6685 `c98a4552f`: comments, strings and `#[cfg(test)]` cannot match; same-file callees to
depth 3; `drain_into_resource` is listed as a write acquisition, #6707; a listed source that does not define its entry
function now fails instead of scanning nothing, #7489 `a906dbdea`, and `FRAGMENT_EFFECTS_SRC` must name every file under
`fragment/effects/` — `fragment_effects_src_covers_every_effect_file`, #7478 `1223ccccb`). Also `fragment/tests.rs::{nested_lock_contract_documents_
apply_effect_itself, the_nested_lock_residual_list_names_every_type_apply_effect_acquires}` (source scans over
`fragment::SOURCES`: `apply_effect`'s doc block must name every type its per-family helpers acquire — since `51614ceda` that includes `PendingNonArmorEquips`, which `Effect::EquipItem` of an item with no armor slot pushes to for the binary's inventory, `da95c875d`).
- **Nested-lock safety is exclusive scheduling.** `apply_effect` (`fragment/effects.rs`, ~130 lines: every arm
  delegates to `apply_{quest_vars,inventory,placement,scene,lock,player_control,vehicle_cinematic,messages,
  reference_state,player_stats,location_alias,actor_values,actor_lists,ai_combat}_effect`
  + `apply_quest_scoped_effect` in `fragment/effects/*.rs`, #4340/#5468/#6142; `SetGlobalValue` lives in `quest_vars.rs`, and
  `evaluate_guard` delegates to `evaluate_{quest,actor,world}_guard` in `guards.rs`; the scans read those bodies through
  `fragment::SOURCES`, which `sources_completeness` pins to every production file) runs under one `resource_2_mut::<QuestStageState, QuestObjectiveState>()`
  taken in `apply_fragment_guard_free`; `QuestStageFragments` is cloned before any quest lock (no read→write
  nesting). Safe only because every quest-resource system is `add_exclusive` — moving
  `quest_fragment_dispatch_system`, `scene_fragment_dispatch_system`, or any sibling to the parallel lane, or
  adding a nested component/resource lock, needs the ABBA analysis re-derived (`apply_effect`'s doc block is
  the running inventory — re-read it, do not trust a count; since #5986 `9712354c9` it states the real invariant —
  *everything* under the paired guards, VM natives and the `FragmentExecutionQueue` write included, relies on
  exclusive scheduling — and the scan follows the helper bodies, `nested_helper_bodies`: `apply_effects`, `defer`,
  inventory transfers, evaluators, resolvers, equipment emitters, plus the `has`/`query_2_mut_mut`/`resource_2_mut`
  forms. The helper list is by name: since `36039afb4` `remove_items` is a wrapper and the locks sit in
  `remove_items_unannounced`, which the list does not name, nor `note_acquisitions` under `emit_item_transfers` — read
  both by hand). Reverse-order acquirers (`Inventory`/`Transform`/
  `Globals` first, quest resources second) on any path are the finding. The stage/objective *pair* itself is taken
  TypeId-sorted everywhere — `resource_2_mut` for writes, `World::try_resource_2` for the guard-free getter
  (`evaluate_guard_guard_free`, #6101 `824c620a5`; TypeIds move with the feature set, so a code-order pair reddens the
  lock-order lane in only some builds) — two sequential `resource::<…>()` reads of the pair are the recurrence. A guard
  evaluated under those write guards reads quest status from the held `QuestStageState`, never through a second guard:
  `IsEssential()` goes through `bleedout::is_essential_with_stages` and `running_alias_flags_of_entity_in`, since the
  plain getters retake the guard and panicked the lock tracker when an alias carried the Essential flag (#7802 `b5574303c`,
  `an_is_essential_guard_under_the_quest_write_guards_reads_the_held_stages`).
- **A VM run holds the quest write guards** (regression guards, 2026-11-29 ECS audit): a resource or storage its natives
  read must never be held elsewhere while quest state is read. `check_quest_own_scripts` copies the `QuestScriptInstances`
  table and drops it and `QuestOwnScripts` first (the MCM natives), the ambient pass, `explain_ambient_packages` and
  `install_package_now` work on a `PackageRegistry` snapshot (`GetTemplate`), and `detect_trigger_crossings` takes its
  buffers out of `TriggerOccupancyState` for the pass and puts them back (`GetTriggerObjectCount`) (#7471 `b7822141e`,
  `the_quest_script_check_reads_quest_state_with_no_script_table_guard_held`; a new early return between the take and the
  put-back loses the occupancy). Same family: `hit_event_system` copies `akSource` when it matches and holds no
  `EquippedWeapon` guard while `OnHit` runs, since removing the last of a stack takes the write (#7467 `2b6b5daf7`,
  `an_on_hit_may_remove_the_weapon_it_was_struck_with`); a read never overlaps `EquipmentSlots` with `Inventory` by hand —
  the writers lock the pair in `TypeId` order (`worn_form`, #7468 `5f5dbc586`); `mines_in_player_cell` drops `CellRoot`
  before it resolves a FormID (#7469 `8b25bada8`); `placement.rs::named_descendant` collects through
  `collect_subtree_breadth_first` before it takes `Name` and then `StringPool` (#7470 `624bcbb92`, #7477 `47768e77a`).
  `docs/engine/ecs.md` records the settled directions.
- **`apply_effects` is an explicit cursor stack** (#3935) — no per-`Conditional` recursion or program clone; an
  unresolvable guard `QuestRef` declines the whole `Conditional` (neither branch; #3785,
  `apply_effects_declines_conditional_with_unresolvable_guard`), with a `warn!`.
- **Cascade**: `MAX_CASCADE = 64` bounds only fragment-emitted (`is_cascade`) `SetStage`s, not authored
  ingress; FIFO `VecDeque`; overflow warns; a no-op re-set (`previous == new`) does not cascade. A quest started
  with no Start Up Stage reports `QuestStageAdvanced::stage_set == false`, so no stage fragment runs (CK *Quest
  Stages Tab*); `is_run_once` gates the radiant-reset on `start_quest` (#5406). Stopping a quest or scene goes
  through the one `QuestStageState::stop_with_shutdown` (a running quest advances to its shut-down stage first;
  #5812 `32bebaa19`, `stop_with_shutdown_advances_only_a_running_quest`) — a private stop tail is drift.
- **Objective transitions** (#5153): `QuestObjectiveState` mutators push a bounded `QuestObjectiveEvent` only on
  false→true flips (`objective_mutators_emit_transitions_only`); the queue is serde-skipped presentation
  (drained by the app frame into announcements) — a repeat/un-flip that emits is the regression.
- **Quest journal**: `QuestStageState` keeps a sequenced event journal (`QUEST_EVENT_RETENTION` = 16 384) with
  four fixed subscribers (`SCENE_QUEST_EVENT_SUBSCRIBER`, `FRAGMENT_QUEST_EVENT_SUBSCRIBER`, `TERMINAL_QUEST_EVENT_SUBSCRIBER`, and
  `OBSCRIPT_STAGE_QUEST_EVENT_SUBSCRIBER` for `obscript_stage_result_system`, Dim 6), each polling its own cursor
  (`missed_events > 0` ⇒ the subscriber must resync from canonical state). `set_stage` keeps `stages_done`
  history (`GetStageDone(37)` stays true after 40). The journal is authoritative; `QuestStageAdvancedBatch` is a
  compatibility mirror written through `push_quest_stage_advances` (one `SparseSetStorage` slot: a bare
  `insert` drops same-frame producers, #3277). A consumer that reads both must dedup the mirror as a multiset
  (as `quest_fragment_dispatch_system` does — otherwise a double advance) and must not claim (`poll`) the
  journal while it has nothing to consume (#3012); a new consumer picks a subscriber constant, not a private cursor.
- **Populate**: `populate_quest_fragments_from_pex` keeps one `StageFragment` (effects + the QUST VMAD's log-entry
  index) per `Fragment_N` binding, in VMAD order, and *replaces* the stage's installed chain (re-population must not
  duplicate). `quest_fragment_dispatch_system` runs a fragment only when its stage log entry's conditions pass
  (`gated_stage_effects` → `quest_stages::stage_log_entry_passes`, the same fail-closed `evaluate_modeled` gate the
  terminal-stage system uses; #7714 `c1253300e`, `each_other_global_value_runs_only_its_matching_entry`); a binding
  with no entry, or one the quest definitions do not carry, runs. The index is trusted only for VMAD versions below 6
  (`populate_quest_fragments` in `asset_provider/script.rs`) — FO4 / Starfield bindings run ungated, a documented
  gap. A dispatch path that concatenates a chain without the gate is the regression. `QuestStageFragments::vmad`
  is registered so `Property`-targeted effects resolve — a decline with a populated VMAD is a regression.
  `SceneFragments` is one binding per `(scene, event)`.
- **Lock & enable ledgers** (`ReferenceLockState`, `ReferenceEnableState`, FormID-keyed, saved): a scripted
  `SetLocked`/`SetLockLevel` records the component's **full outcome** (level + key), never a partial delta that
  outranks the authored XLOC (#4329); alias-bound receivers come back to a FormID via `entity_global_form_id`;
  non-resident references still record where the ledger can hold them (#4330; `Enable`/`Disable` do). Third
  sibling `ReferenceScriptState` (#4334, save v26): fire-once triggers park their script there and the
  recognizer's spawn closure consults it so a reload does not re-arm. Fourth sibling `ReferenceMotionTypeState`
  (local FormID → `MotionType`, #6237 `6765e60eb`): `Effect::SetMotionType` (lowering and VM) records it through the
  deferred batch and `cell_loader::spawn::scripted_motion_type` applies it to every collider a placement spawns — a
  `RigidBodyData` column cannot carry it, because collision entities never hold a `FormIdComponent`
  (`reference_motion_type_state_survives_save_load_round_trip`,
  `a_scripted_motion_type_is_applied_to_the_placements_rebuilt_colliders`). A "simplification" that keys any of the
  four ledgers by entity is the regression.
- `Effect::StartCombat` also removes the actor's `AmbientEngagement` (moved into `crates/scripting/src/combat.rs`
  beside `AiCombatState`) in its own guard scope, so a scripted fight is never auto-dropped by the ambient
  disengage (#5046 `fef67f3c3`); `Effect::SetUnconscious` writes `ActorControlState` (mutually exclusive with
  restrained) and ends the actor's combat — both acquisitions belong in `apply_effect`'s lock inventory, as do the stance locks `Effect::StartPlayerSneaking` / the `ActorSneaking` guard take through `crate::stance::{toggle_sneaking, is_sneaking}` (`Sneaking`, then `PlayerControlState` and `InputLayers`; the scan requires each acquired type as a whole word, #7300 `90812a777`).
- `Effect::AddSpell`/`RemoveSpell` apply through `magic::{add_spell,remove_spell}` (`SpellList` + permanent
  `ActorValues` modifier, add/undo symmetric — `add_and_remove_spell_apply_and_undo_permanent_modifiers`); both
  types are nested under the quest lock, so they belong in `apply_effect`'s lock inventory.
- `Effect::SetGlobalValue` writes `Globals` (saved, `resolve_property_form_id` — a GLOB is never alias-bound).
  `QuestAliasReadinessGate`: advances only when `is_running`, `stage < only_below_stage`, and
  `!get_stage_done(target)` (idempotent); one gate per quest (upsert).
- **Papyrus VM contract** (`fragment/vm/`, `docs/engine/scripting.md` "The Papyrus VM"): populate installs
  `Effect::Interpret` only through `interpret_fallback`, i.e. when `check_function` accepts the fragment ahead of
  time — against typed placeholders, in every state's version down the `extends` chain, collecting each script the
  run needs (`the_check_takes_what_the_lowering_declines`); reference, alias and quest scripts go through
  `check_reference_script` / `check_alias_script` / `check_quest_script` (every handler of `DELIVERED_EVENTS` /
  `DELIVERED_ALIAS_EVENTS` / `DELIVERED_QUEST_EVENTS` — `OnInit`, `OnGameReload`, `_McmEvent` — must run whole; both lists are built from one `SHARED_REFERENCE_EVENTS` table, the reference list appending the
  documented `REFERENCE_ONLY_EVENTS`, #6158 `fa719a9d5`) and each delivery re-checks via `handler_runs` against the installed scripts. A run that still
  meets a native declining its *actual* values stops and logs — never a guessed value (`feedback_no_guessing`).
  Int-typed natives (`GetStage`, `GetItemCount`, `GetRelationshipRank`, `GetLevel`, `RandomInt`, a truncated
  `GetValueInt`) return `Value::Int` and a typed local keeps its declared numeric type, so `i / 10` and string
  concatenation match the compiled Int/Float split the decompiler erased (#6216 `8dee19ed4`).
  Anything that raises a Story Manager event or touches a resource outside the quest pair defers onto `DeferredFragmentEffects`
  (`fragment/effects/deferred.rs`; dozens of per-family queues, flushed in a fixed order by `apply_at_depth` once the quest guards drop, most through
  the shared `drain_into_resource` helper, #6707): `Faction.SendPlayerToJail` → `jail_sends` and `Game.TeachWord`/`UnlockWord`
  (`Effect::ObtainWord`) → `word_gains` (`jail::send_player_to_jail` raises `ARRT`/`JAIL` and declines with no `CrimeModel`, #6569
  `dcc3dc681`, and deposits into the evidence chest before taking a stack, #6573 `81332fc38` — `PayFine` / `GoToJail` confiscation
  follows the same take-only-what-the-chest-accepted rule, with no delivery queue left, #7589 `e37234f40`, and keeps each
  row's item state, #7561 `12831ea37`; `words_of_power::obtain_word` raises
  `NVPE`; a fake jail moves nobody), `SetRelationshipRank` and the VM friend-rank native → `relationship_events` (`CHRR`, #6572
  `076de275e`) — none may take a second resource lock under the pair; a new native that calls a `raise_*_story_event` inline is the
  recurrence.
  Effect-modelled natives are not interpreted here: `classify_native_{effect,value,guard}` re-use the lowering's
  primitive table and `apply_effects` applies the result, so Dim 1's per-primitive rules and this dimension's lock
  inventory apply to them unchanged. The natives no effect models (`fragment/vm/natives/`, the extender libraries of
  Dim 7 included) read the world — and some write their own stores — inside the run, under whatever guards the run
  holds, so those acquisitions rest on the same exclusive scheduling. Bounds: `MAX_STEPS` = 100 000 statements per *logical* run (the budget's
  `carried_steps` keeps it cumulative across yields), `MAX_DEPTH` = 16 script-function nesting, a `Utility.Wait`
  past `MAX_PROVIDER_WAIT_SECONDS` stops the run (`waits_past_the_shared_cap_stop_the_run`, #5681;
  `Utility.WaitGameTime` instead parks on `FragmentResumeCondition::GameTimeReached` and stops on a non-finite time
  or a missing game clock, with no cap on the hours, `32dca0c93`), the continuation
  queue holds `MAX_FRAGMENT_CONTINUATIONS` = 4 096, enforced at every push (`FragmentExecutionQueue::push` /
  `extend_capped` drop the newest tail — zero-delay deferrals, custom-event deliveries and yields used to bypass it,
  #5984 `73fddb4b8`). Allocation caps (#5791 `5c3c5758d`): `MAX_ARRAY_ELEMENTS` / `MAX_STRING_BYTES` reuse the SDK's
  `MAX_SCRIPT_ARRAY_ELEMENTS` (512) / `MAX_SCRIPT_STRING_BYTES` (4 KiB) and stop the run in `Expr::New`, array
  literals, `Add`/`Insert` and both string-concat sites; a stored script variable follows at most `MAX_STORED_DEPTH`
  = 8 levels (a struct cycle `s.m = s` stops instead of overflowing the stack, #5983 `9018a5523`). A non-finite float
  stops the run where the VM produces it — float `+ - * /` and `Math.Sqrt` / `Pow` / `Log` / `Exp` go through `finite`,
  as an integer division by zero stops — and a `String` cast reads "inf" / "NaN" as 0, so none reaches a quest variable,
  global or `JcHeap` that every later save would then fail on (#7858 `974353266`, `a_non_finite_float_stops_the_script_before_it_is_kept`,
  `a_non_finite_math_result_stops_the_script`; a new float-producing native that skips `finite` is the regression). The *checks* run
  under `catching_panics` (#6000), the run itself does not (populate does); the
  production `unreachable!`/`expect` arms in `fragment/vm/interp.rs` each rest on a "loaded/checked above" invariant — re-verify.
  Script variables live in the saved `QuestScriptVariables` (numbers) / `QuestScriptObjects` (objects, strings,
  arrays, structs) keyed by the *owner id* — a quest FormID, a reference FormID, or an `AliasScriptOwners` id in the
  `ALIAS_OWNER_BASE` (0xFC00_0000) range, which no plugin can occupy since regular slot allocation stops at 0xFB
  (#5988 `0edc61bbf`) — so they outlive the cell unload; keying any of them by entity is the
  regression (same rule as Dim 2's ledgers).
- **Quest scripts' `OnInit`** (`f8b606245`, `ba9f1e304`): a QUST's own VMAD scripts get it once per save through the
  saved `::init::` gate, whether or not the quest runs (`quest_script_init_system`). A Papyrus quest that is not Run
  Once also forgets its own and its aliases' script variables and objects as it starts, then runs `OnInit` before its
  startup stage: `reset_started_quests` drains the serde-skipped `QuestStageState::take_started` at the head of
  `quest_fragment_dispatch_system` and again before each queued stage. A start path that does not push onto that
  list, or a stage run without the call ahead of it, is the finding
  (`a_quest_resets_its_script_state_as_it_starts_unless_run_once`, `a_quest_script_oninit_follows_the_saved_gate`).
  A fragment's own `Start()` resets where it runs, not afterwards: `note_quest_started` records the write-stream
  positions and `flush_quest_script_state` applies `quest_script_reset_owners` / `reset_quest_script_state` at that point
  (writes before `Start()` are forgotten, writes after it stay) and marks `QuestStageState::state_reset`, which the
  dispatch's reset consumes (`take_state_reset`) to skip the wipe and still deliver `OnInit` (#7820 `338c6dc5e`,
  `a_write_after_start_survives_the_started_quests_reset`).
- **Frame budget** (`fragment/budget.rs`, #5763): `VmFrameBudget` = `DEFAULT_FRAME_BUDGET` (10 000 statements) per
  frame, `RUN_START_COST` (16) per run, renewed by `event_cleanup_system` — a budget nothing renews kills the
  interpreter after one frame. A run that has not started defers onto `FragmentExecutionQueue` with zero delay; a
  run in progress yields between statements exactly as a `Utility.Wait(0)` would (`VmResume.carried_steps`); a due
  `OnUpdate` the budget cannot start is left due, not queued; a matching one-shot `RegisterForHitEvent` fires and its
  run defers rather than being dropped (#5987 `746214f29`); `fragment_continuation_system` only advances the
  clocks while `budget::exhausted`. Every Papyrus-call system goes through the shared tail
  `fragment/dispatch.rs::run_papyrus_call` (budget → `defer` → `apply_fragment_guard_free`) and `flush_advances`
  (#5797 — hits, distance, package, perk and terminal ran unbudgeted before it); a new system that hand-rolls the
  tail is the recurrence. Unsplittable (documented residual, open as #5764): a statement inside a function called for its value
  and any frame holding an array/struct local — they finish in-frame, charged to the budget. Guards:
  `a_budget_is_spent_and_renewed`, `a_run_the_budget_cuts_short_resumes_where_it_stopped`,
  `several_runaway_handlers_stay_inside_the_frame_budget`; cost bench `vm_cost_*` (`#[ignore]`d).
  `ReferenceScriptIndex` (one hash lookup for "is this reference loaded, which scripts") is rebuilt at the first
  lookup after an attach and re-validates the entity it finds — a despawned/reused id reads as not loaded.
  `fragment/reference.rs::collect_deliveries` returns before walking the attached scripts on a frame that raised none
  of its sources (`OnDeathEvent` — drained first, ahead of the early-out — bleedout/combat/player-location changes,
  `OnCellLoadEvent`, `OnInitEvent`, `ActivateEvent`, `OnTriggerEnterEvent`, `HitEvent`; #5764 part, `11685934d`): a new
  delivery source not added to that gate is silently never delivered.
- **`Game.PlayBink` freezes the script until its movie ends** (BIK-REQ-002 / BIK-PRES-006, `6aa314bcf`): the lowered
  `Effect::PlayBink` (`prim_play_bink`: literal file + flags only, the CK defaults for omitted ones; a non-literal declines
  to the VM) and the VM's `call_statement_native` arm both queue the request through `obscript_more::queue_video` onto
  `PendingVideos` and suspend with `FragmentResumeCondition::MovieEnded` (the VM sets `DeferredFragmentEffects::awaits_movie`,
  which the suspend path `take`s); `fragment_continuation_system` resumes it once `movies_idle` (`MoviePlaying` — written
  by the app's player once a frame — false and `PendingVideos` empty). A movie suspend that falls back to `DelayElapsed`,
  or a request nothing ever drains (the freeze would never end), is the finding; the player ends every request Played /
  Skipped / Failed, never a stall (`118afd645`: a frame that does not decode is Failed). `Effect::PlayBink` suspends like a `Wait`
  and is in `has_latent_tail` (`translate/effects/lower.rs`), so the speaker-line and run-time-local latent guards decline a fragment that spans a movie
  and the VM runs it (`fb99052cd`, `a_speaker_fragment_across_a_movie_declines_like_a_wait`); `is_latent`, which the VM's call statement and checker use to refuse latent
  calls, excludes it — the VM freezes its own frames on the movie.
- **`Message.Show()` suspends the VM run until the box is answered** (M48 #6667, `b35f2881e`): the interpreter's `Message.Show` arm issues a ticket through
  `messages::reserve_papyrus_box` (`PapyrusMessageAnswers`), sets `DeferredFragmentEffects::awaits_message`, and the run parks on
  `FragmentResumeCondition::MessageAnswered { ticket }`; `fragment_continuation_system` resumes it with the button index once
  `messages::take_papyrus_answer` returns one (a live load's `forget_boxes` makes a waiting run resume with its default, `save_io/live_load.rs`). A suspension that falls back to
  a delay, or a ticket nothing ever answers, is the finding. The catalog guard is taken last (`messages::alias_name` no longer reads the alias
  registry behind it — the `QuestStageState -> MessageCatalog -> SceneQuestAliasRegistry` ABBA cycle, `10f7c16fc`); the value form only *reserves* its ticket under the quest guards (`reserve_papyrus_box`) and defers the box as `PendingMessage::ShowAwaiting`, built after they drop (#7298 `76a415a4a`). The ahead-of-time check counts `Message.Show()` as a wait (#7290 `8cf05458b`), a resumed `While` condition can suspend on one and a statement holds at most one waited box (#7299 `7f7782ed0`), a function called for its value may wait only if it is a box wrapper — a body that is one `Return` (`is_box_wrapper`) — whose box becomes the calling statement's (`ba9f1e304`; the engine's SkyUI `ShowMessage` is one, deferred as `PendingMessage::ShowTextAwaiting`; `a_config_script_waits_for_show_message_and_branches_on_it`), a run the frame budget re-defers goes back already due so its answered button survives (#7289 `c2529b923`), and a box the full `MessageBoxQueue` refuses (`route_script_messages`, `MAX_PENDING_BOXES`) answers its run with the default button 0 once the queue's guard drops, like a load's lost box (#7297 `fc51a738b`, `a_refused_papyrus_box_answers_its_run_with_the_default`). ObScript `PlayBink` (Dim 6) queues the same request through the same
  `queue_video` but does not freeze its caller.
- **Delivery systems** (all exclusive `Update`; order in `boot/schedule/update/`): (`obscript_object_system`, Dim 6) →
  `check_quest_scripts_dispatch` → `quest_script_init_system` → `mcm_registration_system` → `mcm_hotkey_system` →
  `extender_input_system` → `vm_mod_event_system` (Dim 7) → `check_alias_scripts_dispatch` →
  `alias_script_event_system` → `reference_script_event_system` (ahead of quest dispatch so a stage a script sets
  runs its fragment the same frame; drains `OnDeathEvent` at its head; every marker but `HitEvent`) → `activate_parent_relay_system` →
  `animation_event_system` → `scripted_sound_system` → `quest_fragment_dispatch` → `quest_terminal_stage_system` →
  `fragment_continuation_system` → `script_update_dispatch` → `distance_event_system` → … →
  `pending_trap_hit_flush_system` → `reference_script_hit_system` (reference/alias `OnHit`, split out by #5991
  `e4810c125` because projectile and trap hits land after the frame pass) → `hit_event_system` →
  `obscript_hit_system`/`obscript_combat_system` — every `HitEvent` consumer after every producer. Registration families (`fragment/{updates,distance,events,
  hits,anim_events,menu_events}.rs`): per script *instance*, saved, delivered to the registrant only; a quest's registrations
  end when it stops, a reference's wait while it is unloaded; a registration is accepted only when its handler
  passes the VM check, so a delivery never meets an unchecked body (a registration whose handler cannot run is
  skipped without failing the registering code). The SKSE / F4SE families do not follow that registration rule
  (Dim 7). PACK / PERK / TERM fragments (`fragment/{package,perk,terminal}.rs`)
  are *host-reported* (`report_package_end` on a Travel arrival, `report_perk_entry` / `report_terminal_selection`
  from the `perk.run` / `terminal.select` console commands — no engine producer for the activation popup or terminal
  screen yet, a documented gap).
**Output**: `/tmp/audit/scripting/dim_2.md`

### Dimension 3: Event Runtime — Markers, Timers, Conditions, Triggers
Paths: `crates/scripting/src/{events,cleanup,timer,recurring_update,condition,trigger,vm_state,player_control}.rs`, `crates/scripting/src/papyrus_demo/quest_advance.rs`, the marker producers/consumers in the M47.2 request modules (`*_requests.rs`, `havok_impulse.rs`, `activate_parents.rs`)
First step: `cargo test -p byroredux-scripting -- cleanup:: condition:: trigger:: recurring_update:: quest_advance`
Guards: `cleanup.rs::every_drained_marker_is_a_documented_pattern_a_marker` (the one remaining doc-vs-body text pin),
`every_documented_pattern_b_marker_drains_in_its_named_consumer` and `pattern_b_markers_survive_event_cleanup` — behavioural
since #6688 `58caf1799`: the first raises each scripting-crate marker (`OnDeathEvent`, the scene / dialogue / package batches
and requests, `StoryEvent`, `TwoStateTransitionBatch`), runs its named consumer and expects it gone (the old source scan was
satisfied by a producer's `query_mut::<T>` insert just as well); the second runs `event_cleanup_system` and expects every
Pattern-B marker still present. The binary crate's request consumers (`HavokImpulseRequest`, `MotionTypeChangeRequest`,
`PickIdleRequest`, `FleeRequest`, `PushActorRequest`, `ReviveRequest`, `UseWeaponRequest`, `ResetInventoryRequest`) are run in
`byroredux/src/systems/request_drain_tests.rs`; `OnResetEvent`'s private consumer in
`obscript_objects.rs::the_reset_marker_is_taken_even_when_nothing_has_a_script` (it drains ahead of `collect_due`'s
no-instances early returns, #6267 `cf7380e27`) — a new Pattern-B row needs its consumer run in one of those, not a text row. `request_drain_tests.rs::every_pattern_b_table_row_has_a_drain_test` (#7264 `c504ac64f`) requires every `cleanup.rs` table row to yield a marker named by a `drains("<Name>", ..)` case in one crate or the other and a `survives(..)` case in `cleanup.rs` (#7304 `24e49c6c5`); each helper asserts its label is the raised type's name and the scan skips comment lines, so a mislabelled or commented-out case no longer counts (#7273 `a97d2123c`).
Also `cleanup_removes_all_event_types`;
`boot/schedule/mod.rs::{transient_cleanup_is_the_last_late_exclusive, activation_flush_is_scheduled_before_every_activate_event_consumer, extension_event_adapters_run_before_transient_cleanup, dialogue_equipment_events_reach_consumers_before_cleanup}`
(the last since #7481 `0b08b706b`: a spoken fragment equips during Late, so dialogue registers in `late/script_hosts.rs`
ahead of every `EquipmentEventBatch` reader; `obscript_item_system` follows it there, ahead of the other readers,
because it appends to the batches while it runs — #7732 `4bd5c124d`, `item_script_equipment_events_reach_every_reader`;
it also hears what its own blocks add, in at most `ITEM_EVENT_ROUNDS` = 4 rounds, `item_blocks_that_keep_raising_events_stop`;
the extension adapter's `run_after` edge is #7653 `3690bdb73`).
- **Marker lifetime — two sanctioned patterns** (module doc of `cleanup.rs` is authoritative): **A** = listed in
  `event_cleanup_system` for markers with no single owner (last system in `Stage::Late`); **B** = drained
  *unconditionally at the head* of the one owning consumer (no early return before the drain, or the marker
  strands and re-fires forever). A marker in neither is the bug — cross-check every `world.insert` of a
  marker type against the drain lists, and check each Pattern-B owner's first statements. **Multi-producer
  markers must merge, not overwrite** (`SparseSetStorage` = one slot per entity): `QuestStageAdvancedBatch`
  (`push_quest_stage_advances`), `HitEvent` (one row per target: the NPC melee producer holds a strike on an
  already-hit target, #4324; projectile hits ride the `ProcessTrapHit` queue whose flush applies the same hold,
  #5860 `ea28a35b8` — re-verify after any new producer; every producer fills `arrow` / `ignores_resistance` — `TrapHit` carries both onto the landed event, #7055/Resist Normal Weapons, `fba412ebb`; a script's `UseWeapon` reads the fired weapon's flag through `item_ignores_resistance` rather than hard-coding false, #7234 `71f31e0aa`; likewise `physical: Option<PhysicalHit>` — authored base weapon damage and, for a projectile, the direction back to its source; `None` means not a blockable physical attack, as a harmless `UseWeapon` passes — carried by `TrapHit` too, `1ec097d90`; a VATS queue's folded shots ride the sibling `HitParts` (per-shot `PartStrike`, VATS-LIMB-002, `83e9c6c92`), a Pattern-A marker drained with the `HitEvent` it describes), `ActivateEvent` (a system running after the Update consumers must queue through `PendingFragmentActivations`, not insert — the Find package's arrival did, so Update `OnActivate` consumers missed it until #6466 `9f783b30f`; Update-stage consumer order pinned by the flush test, which now
  lists `container_loot_system` and `mg07_on_activate_dispatch` (#4712/#4116), plus
  `reference_script_event_system`; the Late-stage `npc_dialogue` selection system is a further consumer — it must
  stay before `event_cleanup_system`); `NativeActivation` rides an `ActivateEvent` raised by `Activate(akActivator,
  true)` and makes the Papyrus `OnActivate` delivery and the `BlockActivation` gate stand aside (CK
  *Activate - ObjectReference*) — every script-side `OnActivate` consumer (lowered quest-advance, rumble, MG07,
  provider, WASM extension, VM) reads `papyrus_activations` (`ActivateEvent` minus `NativeActivation`, #5994
  `6f7dd2213`), so a raw `ActivateEvent` read in a script consumer is the regression (the last two,
`two_state_activator_system` and `legacy_obscript_load_order_system`, moved over in #6218 `36d1a2c2c`; `two_state_activator_system` ignores an activation while the door's clip runs — `TwoStateActivator::is_animating`, set for the clip's length by `byroredux/src/systems/door.rs`, DRT-ACT-001, `50abfd008`; a runtime door's `door_activation_verdicts` (`systems/door.rs`) first stamps the activation with a one-frame `DefaultActivation` — `Refused` for a lock the activator's inventory has no key for or a script that took the default processing, `Admitted` toggles even a `NativeActivation`, since a door's default processing is the toggle — which `default_toggle_targets` in `vm_state.rs` reads in place of the `papyrus_activations` rule, DRT-ACT-003/-004, `180080de7`, #7059 open); `OnDeathEvent` is Pattern B, drained at the head of
  `reference_script_event_system` (a Late-stage script kill is delivered next frame, not lost to cleanup).
  `event_cleanup_system` also renews `VmFrameBudget` (Dim 2) and drains `NativeActivation` and `DefaultActivation`; its module-doc table
  lists the request markers the engine-side consumers drain (e.g. `HavokImpulseRequest` →
  `scripted_havok_impulse_system`; every binary-side consumer opens with the one head drain `take_requests`, #6150,
so a missing `HavokImpulseRules` drops already-drained requests, #6009 `f00bfd6e5`; a consumer that resolves before
calling `take_requests` is the recurrence).
- **Two-phase lock discipline**: `timer_tick_system` (no production code starts a `ScriptTimer` or reads
  `TimerExpired` — #5608; FO4 `OnTimer` is `fragment/updates.rs`), `trigger_detection_system`,
  `recurring_update_tick_system` collect under one `query_mut`, `drop()`, then acquire the marker-insert
  `query_mut`; two component-mut locks at once forces the TypeId-sorted contract (deadlock vector).
- **CTDA OR-precedence** (`condition/eval.rs::evaluate`): consecutive `or_next` conditions form a block that binds
  tighter than the AND chain (`A AND B OR C AND D` = `A AND (B OR C) AND D`); empty list → `true`; guards
  `or_precedence_quirk_*`, `and_chain_short_circuits_on_first_false`. Function catalog per the module-doc
  table (indices verified against TES5Edit; a function is added as one `condition/catalog.rs` `ROWS` entry, in `CATALOG` order; `CATALOG` was 24 at #5380 `395d2d831`, which added 56 `GetQuestRunning`,
  74 `GetGlobalValue`, 77 `GetRandomPercent` — the last rides `StoryManagerRng`, a documented 50.0 with none
  installed, and draws an integer 0..=99 as the CK says — `pick(100)`, #5646 `6701086fd`; the module-doc table and a row-count pin
  (`the_module_doc_table_lists_the_whole_catalog`) track the catalog, #5648 `2ed7f8ec3`. A row whose `Games` include FO3 moves the declined-INFO pin of `crates/scripting/tests/condition_catalog_real_data.rs` (1 009 of `Fallout3.esm`'s INFOs since `GetOffersServicesNow`, #7879 `3a080ca3c`): re-run and re-pin that leg with the row. `GetQuestRunning`
  reads `is_running` alone — a stopped/completed/failed quest is not running, #5636 `aac92c6ca`; the plugin-side
  `param1_is_form_id` load-order remap mirrors the catalog by index, with rows for 56/71/74 and an exhaustive
  mirror test, #5637 `722c06a76`; M47.2 grew `CATALOG` to 48, #5778 `71e488a26` to 52, #5750/#6251/the crime
getters to 77, #6460 `102e4f5cd` + the tempering read to 88, #6558 `612f876f9` +9 to 97, #6545 `d3db6fd58` +4 to 101 and #6657's `IsWeaponSkillType` (109, FO3/FNV) to 102 and `GetPermanentActorValue` (495, FO3/FNV, #6654 `3ae93950b`) to 103 and `GetSleeping`/`GetUnconscious`/`GetIsCreatureType` (PERK-HOOK-007, `b73899734`) to 106 and Skyrim-only `IsTorchOut` (102, `d3460fa73`) to 107, and `GetOffersServicesNow` (255, true when the `ActivePackages` row's `PackageRegistry` record has package flag bit 0, `955e9676e`, `get_offers_services_now_reads_the_active_package`) to 108 and FO3/FNV's VATS camera-path family — `GetVATSValue` 408 (`84b551a75`), the area checks 518-521 (`359e65b1c`) and the visibility checks 525-528 (`d46924740`), all read from `vats_context.rs`'s `VatsActionContext` and answering 0 outside playback (`GetVATSValue`'s form-parameter rule has one copy, the plugin's `vats_value_param_is_form_id`; the scripting crate's twin was deleted, #7923 `6c561f8fd`); 518-528 resolve to `Unknown` in other games through `from_index_in` — to 117, then `HasSpell` (264, `SpellList`; Skyrim and later) with Skyrim's 543 second index for `GetQuestCompleted` (`2005a26d9`) and `ModdedItemHasKeyword` (749, the `ModdedItem` keywords, `ee21ba7d2`) to 119 and `HasLinkedRef` (362, Skyrim and later, `fee8b082d`), `GetVMScriptVariableByScript` (660, FO4 and later, `af56d021d`), Starfield's `GetPerkRank` (507) and `IsResearchComplete` (874, `5cec0432c`) to 123; 214 `HasMagicEffect` reads `ActiveMagicEffects` natively on Oblivion/Skyrim/FO4 (`has_magic_effect_is_native_in`, no new row; Starfield unmodeled) (the array length is the live count; #6251 `f57c75616` added 35 `GetDisabled`, 47 `GetItemCount`
(a form list sums its members), 64 `GetIsCreature`, 84 `GetDeadCount`, 131 `GetPCIsSex`, 289 `IsInCombat`, FNV's
420/421 `GetObjectiveCompleted`/`Displayed`, 431 `GetHealthPercentage`, 546 `GetQuestCompleted`; #5750 `20d01cd6c`
426/427 `GetIsVoiceType` and 700 `IsCommandedActor`; the crime commits the `GetCrimeGold`/`GetCrime`/`IsGuard`/
`GetPCFame`-family reads, whose state is `crime_*`/`jail`/`guards` — `/audit-gameplay`; #5778 added 254 `GetIsPlayableRace` over `PlayableRaces`, 365 `GetPlayerInSEWorld`, 70 `GetIsSex`, 310
`GetInWorldspace`, whose `param_1` joins the plugin remap) — 629 `GetVMQuestVariable`, the
  location family 181/359/360/562/563/565/566/567/605 plus the cleared / keyword-data location reads (250, 598 and the
  `GetKeywordDataFor*` rows), 576 `GetEventData` (xEdit's packed `function:member` in `param_1`, the form in
  `param_2`), 560 `HasKeyword`, 403 `GetRelationshipRank`, 237 `GetIsGhost` and the essential/protected/
  bleedout/teammate reads — those that need a context read `ConditionContext` (owning quest's aliases, a
  location-alias fill's `location_subject`) through `evaluate_contextual` (`reads_context`), and
  `param2_is_form_id` remaps 605/181's (and 576's) second parameter; 180/610 stay unmapped (Oblivion/FNV collisions); fn 0 is deliberately **unmapped** (xEdit: `GetWantBlocking` on TES5/FO4, no index 0 on
  TES4/FO3/FNV — the short-lived `GetButtonPressed` mapping was removed by #5431; `GetButtonPressed` exists
  only as an ObScript script function in `obscript_quests`)); `GetIsID` compares the Run-On's **base** object
  (`SceneAliasCandidate::base_form_id`), not the placed ref (#5041 `1816bbc14`,
  `get_is_id_matches_run_on_base_object_not_placed_reference`); `GetActorValue` reads through
  `CharacterRuleset::actor_value` (the shared derived+modifier composer, #5042 — `/audit-character` Dim 4; the Base and Permanent views read `ActorValue::base_view` / `permanent`, so a level-up's stored layer counts, #7205 `c781ad41d`, `the_base_and_permanent_views_include_the_stored_layer`), its
  authored enum index translated to the loaded AVIF by `condition_actor_value_form` (FO3/FNV GetAV table, Skyrim UESP
  indices; Oblivion through its engine-supplied roster, `oblivion_actor_values::vanilla_name`, since Oblivion authors no AVIFs and the loader installs them, #7010; an index with no roster installed is unreadable — #5989 `d1dd5e030`); unknown functions return the documented safe default — a
  display/selection default only: a consumer that *acts* on a pass must decline on any `Unknown` term first
  (Story Manager nodes, #5380; the ambient force-greet install's `package_conditions_fully_modeled`, #5376;
  dialogue INFOs, #5752; scene/phase starts, quest-log entries, objective targets, base-form trigger advances and
  consumable branches through `evaluate_modeled`, #5993 `9b6dcf872`; bound stage fragments, #7714, Dim 2;
  every such check goes through the one game-aware `condition::is_modeled` — fn 79 `GetQuestVariable` reads
  `ObScriptQuestLocals` on Oblivion/FO3/FNV and stays unmodeled on FO4/Starfield where 79 is another function,
  `f67d82b3c`; catalogued indices another game reuses or cannot answer — 102 (Skyrim alone models hands), 109, 125, 131, 264 (`GetBarterGold` on Oblivion/FO3/FNV), 362 (Oblivion/FO3/FNV `GetPlayerHasLastRiddenHorse`), 403, 426/427, 431, 438 (FO4/FO76/Starfield `HasKey`), 507, 660 (Skyrim `EPTemperingItemHasKeyword`), 874, 449, 459, 408, 495, 533, 550, 555, 630, 659 (FO4 `HasVMScript`, #6570 `57a49a4d4`) — are unmodeled there (`FOREIGN_INDICES`, per-game rows), #5990 `9f418b4fa`; the VM-bridged getters (`vm_getter_command`: the ten of #6460 plus #6558's nine, #6545's four and the three activate-perk getters, 26 in all) are modeled only where `obscript_cmd::getter_answers_conditions` finds the VM's row — FO3/FNV, and Oblivion for the four `OBLIVION_CONDITION_GETTERS` (5/18/32/50, #6554 `6dec5c4a9`), 214's native read above excepted; an untranslatable `GetActorValue` index is unmodeled), and
  a new intrusive consumer that trusts the fail-open pass is the finding; crafting recipes use the three-way
  `condition::judge` (`Met` only when every OR block has a readable true member, `Refuted` hides the recipe,
  `Undecided` lists it blocked naming the term, `2005a26d9`), and `evaluate_unless_refuted` is its fail-open half
  (ambient packages, `/audit-ai`); `RunOn`
  resolution declines (condition fails) on an unresolvable target rather than defaulting to the subject
  (Linked Reference follows the subject's link under the `param_3` keyword, `linked_refs::linked_entity`, `af56d021d`); a
  wrong sentinel flips a condition. `crates/plugin/src/consumables.rs` borrows fn-586 semantics by profile
  (`/audit-character` Dim 1).
  The perk level-up gate may add the menu's drafted skill points to the subject's `GetActorValue` /
  `GetBaseActorValue` / `GetPermanentActorValue` reads (`plan_take_perk_with_skill_increases`, `e6900ece9`); ordinary
  evaluation passes none.
- **Triggers** (`trigger_detection_system`; boot runs `detect_trigger_crossings` with the player's capsule, and a
  `ModelPhantomTrigger` volume also contacts the capsule's lower hemisphere so a thin floor phantom fires,
  `54d314395`, `the_players_lower_capsule_contacts_a_thin_model_phantom`): edge-triggered (outside→inside); `occupant_inside: Option<bool>`
  with `None` = never checked (first tick never fires for the player — a player loaded inside a volume must
  not fire); `contains` math (Sphere `half_extents.x` radius; OBB via `rotation.inverse()`);
  `OnTriggerEnterEvent.triggerers: Vec<EntityId>` — no consumer may read `[0]` only
  (`preserves_all_actors_entering_one_volume_in_the_same_frame`); actors tracked in `TriggerOccupancyState`
  keyed `(trigger, actor)` and pruned each frame (`retain(observed)`); only tethered horses use
  `intersects_sphere` (`TETHERED_HORSE_TRIGGER_RADIUS`); `became_ready_inside` is a level condition that stops
  once the target stage is done. `GetTriggerObjectCount` counts through `trigger_occupants` (player included; an
  empty candidate list clears stale pairs, #5992 `06f6382fe`). `actor_quest_trigger_is_in_sequence` (gate) and
  `scene_trigger_actor_approach_system_inner` (router, Dim 5) answer "which BaseForm trigger stage is next"
  separately — verify they agree via the shared `base_form_advance_is_eligible`/`scene_phase_awaited_stage`
  (#4333) on cross-quest phase waits and centerless triggers.
- `quest_advance_system` unifies `ActivateEvent` + `OnTriggerEnterEvent` on `QuestAdvanceOnActivate` with a
  three-way `ActivatorGate` (`Any`/`PlayerOnly`/`BaseForm`), evaluated per `(entity, triggerer)` pair, and the first
  passing triggerer of a source wins — one advance per volume per frame, so two actors entering together cannot run
  the stage fragment twice past `onlyOnce` (#5995 `6a85756d6`);
  nothing may deliver both signals to one entity in one frame. `disable_reference_after_advance` (from
  `disableWhenDone`) records into `ReferenceEnableState`; both fire-once variants park in `ReferenceScriptState`
  (`fire_once_advances_park_the_reference_script_state`, #4334).
- `recurring_update_tick_system`: no fire on the registering frame/zero dt; once per interval; overshoot fires
  once and a stall of several intervals wraps onto the next phase point instead of re-firing every frame (#7301 `b1054db6f`, `dt_overshoot_fires_only_once_per_tick`); `UnregisterForUpdate` in a handler terminates cleanly. `QuestAliasReadinessGate` timing: after
  `quest_alias_refresh_system`, before `scene_playback_system`.
**Output**: `/tmp/audit/scripting/dim_3.md`

### Dimension 4: Engine Attach Path & Reference Identity
Paths: `byroredux/src/cell_loader/references/{attach,synth_child,mod}.rs`, `byroredux/src/cell_loader/{spawn,exterior,unload}.rs`, `byroredux/src/cell_loader/exterior/persistent.rs`, `byroredux/src/cell_loader/relocated.rs`, `byroredux/src/asset_provider/script.rs`, `crates/scripting/src/fragment/{reference,alias_scripts}.rs` (the attached component + check), `crates/plugin/src/esm/records/index.rs`
First step: `cargo test -p byroredux --bin byroredux -- cell_loader::references reference_enable_gate`; `grep -rn 'spawn_logical_quest_reference' byroredux/src`
Untrusted-Input: Yes — `.pex` bytes come from possibly-modded archives.
- **Silent-miss everywhere**: no `--scripts-bsa`, VMAD absent, `.pex` missing (`extract_pex` → `None`), decode/
  decompile failure, recognizer miss — every branch is `continue`/`return`, never `unwrap`/`expect`.
  `--scripts-bsa` is repeatable, **first-listed-archive-hit wins** (the inverse of mod-manager priority:
  list overrides first; a copy that fails to extract falls through to the next source, and `source_of` agrees); `pex_archive_path` normalizes to `scripts\<lowercase>.pex` (a wrong prefix/separator =
  every `.pex` misses, zero attach, no error). A script the VM declines at attach is not silent: `report_vm_decline`
  logs it once per name at info (#7624 `d806620bf`, `a_script_the_vm_declines_is_reported`).
- **Script sources**: `base_record_script_instance` (VMAD on ACTI/CONT/NPC/CREA, item family, statics family
  incl. STAT/MSTT/FURN/DOOR/LIGH/…, TERM; pins per family) and legacy `base_record_script` (SCRI incl. the
  statics family). `dedup_vmad_scripts` merges up to three VMADs in priority order: the REFR's, the base's and, on
  Skyrim only, the "Use Script" (0x0200) template chain's (`use_script_template_instance`, `e24a6cc28`, Refs #4137,
  since closed on its `DPLT` half:
  the actor keeps its own scripts and adds the template's; FO3/FNV/FO4 are unmeasured and keep their own). Names
  differing only by case collapse to one attach; a reference that lists a script with fewer properties than the base
  copy (else the template copy) keeps its own values and inherits the rest —
  `a_reference_inherits_the_base_copys_properties_it_does_not_set`,
  `use_script_attaches_the_actors_own_scripts_and_its_templates`,
  `only_a_skyrim_use_script_actor_brings_its_templates_scripts`. `ProviderScriptLibrary::script` answers the
  engine's own scripts first (`mcm::engine_script`: `SKI_ConfigBase`, `SKI_PlayerLoadGameAlias`, `MCM_ConfigBase`,
  `MCM`), shadowing a mod's copy.
  **Attach order**: the `.pex` is extracted and decompiled once per script name (`decompiled_pex` →
  `DecompiledPexCache`, compatibility preflight recorded on first sight; #5999 `f28930504`), then
  `translate_decompiled_with_providers` runs per reference against the shared AST and yields a provider program and/or a recognized
  archetype (each attaches when present); only when neither claimed the script does
  `attach_vm_reference_script` (`asset_provider/script.rs`) run, which declines a reference with no FormID (a
  non-primary SCOL/PKIN child — the VM reaches scripts by FormID, #5998 `838ce679d`) and attaches
  `PapyrusReferenceScripts` when `check_reference_script` accepts every handler of the delivered events (verdict
  cached per script name in `VmReferenceScriptChecks`; a script a recognizer models gets no VM instance, so VM
  calls into it decline). Quest alias scripts are checked lazily by `check_running_quest_alias_scripts` —
  `ALIAS_CHECKS_PER_FRAME` = 4 quests and `ALIAS_SCRIPT_CHECKS_PER_FRAME` = 8 distinct uncached scripts per frame
  (#6001 `b7c04b44b`; a stopped quest resumes next frame), only for running quests — never at cell load. Quests' own
  scripts are checked by `check_quest_own_scripts` (`QUEST_SCRIPT_CHECKS_PER_FRAME` = 8): running quests first, then
  every other quest in the load order, since their `OnInit` does not wait for a start. A legacy
  `SCRI` reference attaches its ObScript object script (`attach_object_script`, Dim 6) in the same `attach.rs` arm
  set. Verifying coverage against only the first few accessor arms re-derives a closed gap.
- **Released cell references** (memory residency, MRS-IDX-006/009/010): the shared parse empties most of a cell's
  `references` (`release_unloaded_references`), keeping what `PlacedRef::stays_resident` names and anything no plugin
  can decode again. A cell loader reads them back through `references_of` (guard
  `every_cell_loader_reads_through_references_of`, `byroredux/src/cell_loader/load_order.rs`); a table built over every cell reads
  `EsmIndex::placement_facts` (activate parents, authored-disabled references, quest-trigger approaches, linked refs),
  and a single placement or a kept kind goes through `locate_refr` / `held_references` (map markers, the jail table) —
  #8035 `530f587ce`, #8040 `8907c0c02`. A new all-cells walk over `cell.references` sees a partial load order and is
  the regression.
- **Every identity-only actor/reference stub must attach scripts.** The stub loops outside `references/` — the persistent-worldspace loop in `cell_loader/exterior/persistent.rs`,
  `materialize_scene_actor_alias_stubs` in `scene/scene_runtime.rs` and XCT's `relocated::reconcile_logical_identities` (stamps `RemoteSceneActorStub`) — go through
  `spawn_logical_quest_reference_with_scripts` (attaches once per `reference_form_id`, #4112/#4331). The one other bare
  caller outside `synth_child.rs` is `cell_loader/enabled.rs::spawn_withheld_actor` (a disabled actor's root, #7465),
  whose caller in `references/mod.rs` pairs it with `attach_identity_reference_script` (no source pin holds that pair). One source
  pin per stub loop rejects the bare spelling and scans production text only (#5650 `a7e05dd7b`):
  `cell_loader/exterior/logical_stub_source_pin_tests.rs`, `scene_actor_alias_stubs_spawn_through_the_script_attaching_helper`
  in `scene/scene_runtime.rs` and `relocated_logical_stubs_spawn_through_the_script_attaching_helper` in
  `cell_loader/relocated.rs` (#7307); `references/synth_child_tests.rs` pins the helper's own body and
  `logical_quest_reference_spawns_identity_and_attaches_scripts` its behaviour. Identity-only entities get `OnInit` alone: `attach_script_for_refr` takes `has_3d` and inserts
  `OnCellLoadEvent` (→ `OnInit`/`OnCellAttach`/`OnLoad`/`OnCellLoad`) only with real 3D, else `OnInitEvent`; every
  `spawn_logical_quest_reference` site in the reference loader pairs with `attach_identity_reference_script`, and a `Disable()`d trigger or static
  placement passes `!placement_disabled` (#5997 `a44d4a20d`; the static tail passed `true` until #7465 `6d634071b`,
  `a_disabled_placement_attaches_without_3d`; `attach_script_for_refr_sends_the_load_events_only_to_entities_with_3d`)
  — a stub that receives `OnCellLoadEvent` runs its `OnLoad` twice. The persistent loader also stamps
  `UnloadedReferenceStub` on a stub whose home cell is not loaded, so ObScript `GameMode` skips it like a
  `RemoteSceneActorStub` while its event blocks still answer (#6220 `335994b4c`). Residual (documented in the helper): a stub followed by the home cell
  streaming in leaves scripts on both — stub/real reconciliation is unbuilt and untracked (the helper doc calls it
  *#2664's half*, but #2664 closed on the stamping/`Transform` half; no open issue owns it). New spawn paths
  that call the bare spawner are the recurrence.
- **Cross-cell actor travel (XCT, #6852/#6853/#6854, `docs/engine/cross-cell-travel.md`, PRD `docs/prd/cross-cell-actor-travel.md`)**:
  where a persistent actor *is* is ledger state, `ActorRelocations` (saved, keyed by load-order FormID; `placements` +
  `journeys`), not "the cell its REFR sits in". Every move — a Travel hop through a load door (`CrossSpaceHop`,
  `systems/travel.rs`), a scripted `MoveTo` / `MoveToPackageLocation`, a follower passing with its leader, an offscreen
  arrival — is one `PendingRelocations` entry drained once a frame by `App::step_actor_relocations` (`app_step.rs`): record
  the placement, evict the body through the same capture-and-release a cell unload runs (inventory/equipment/script
  variables park in `PersistentReferenceStates`, XCT-ROUTE-007), then `relocated_in` → `created::spawn_relocated` once the
  entered cell is loaded. **Every loader of a cell's reference list must consult `skipped_at_home`** (XCT-LOC-002: the
  reference loader in `references/mod.rs`, `exterior/persistent.rs`; `RelocatedSpawning` lets only the relocation step
  through) — a spawn path that never asks puts a travelled actor in two cells. An actor out of sight travels as a
  `Journey` (no body, arrival game time from route length ÷ walk speed, XCT-OFF-001/003; `depart_unwatched` from
  `unload.rs`, `due_arrivals`); `reconcile_logical_identities` gives every bodiless persistent actor a logical stub at
  its ledger pose (XCT-LOC-005) and retires the stub beside a body. **A scripted move never guesses**: the lowered
  `Effect::MoveTo` and ObScript `MoveTo` move in place only when both ends have a body (`!is_logical_stub` —
  `UnloadedReferenceStub` / `RemoteSceneActorStub` are not bodies); otherwise they `queue_actor_move` an
  `ActorMoveRequest` and the engine resolves the target's placement from the load order or ledger (`resolve_actor_moves`,
  XCT-LOC-004/006), ObScript's declining only where no queue is installed (`move_to_an_unloaded_end_is_queued_for_the_engine`; the lowered
  effects log a skipped move at debug, `fa2a17854`). **The player is never ledgered**: a lowered `MoveTo` whose moved end resolves to `0x14` (a `PlayerRef`
  property, or an alias holding the player) goes to `PlayerMoveRequest` as `MovePlayerTo` does — no offset, rotation matched, else skipped — and
  `resolve_actor_moves` declines the player and any FormID the load order does not place (#6916 `d5f3eeb47`,
  `dispatch_move_to_on_a_player_property_requests_a_cell_transition`); ObScript's player `MoveTo` queues the same request on every game, and on
  Oblivion also ends the script (`Action::Returned`, the CS's "also acts as a Return", `8abbd3679`,
  `the_players_move_queues_and_ends_the_script_on_oblivion`). XCT Phase 3 (offscreen arrival, multi-hop, followers, census) shipped with #6854
  `4b71155ca`/`52e514b62` (arrival rates published, PRD SHIPPED `8f187eb44`).
  Door fades (XCT-ROUTE-008): `DoorFade` + `door_fade_system` ramp `AnimatedAlpha` over the game's
  `fActorTeleportFadeSeconds` (0 when unauthored) and pass the door at the ramp's end
  (`a_door_fade_ramps_alpha_over_the_authored_time_and_passes_at_its_end`, `98aa53db9`). **Lock order**:
  `live_body` / `live_forms` take the `FormIdComponent` query *before* the `FormIdPool` resource, the order every other
  holder keeps (core's `entity_with_local`, the save registry, condition evaluation); the reverse closed an ABBA cycle the
  door-fade test tripped under `BYRO_LOCK_ORDER_CHECK=1` (`4c1d54cc0`) — a new resolver here that reaches the pool first is
  the recurrence. Live gates: `docs/smoke-tests/xct-census.sh`, `docs/smoke-tests/xct-scripted-move.sh`; console `actor.where`.
- **Canonical identity stamping** (`stamp_quest_reference`: `FormIdComponent` + `SceneAliasCandidate` +
  `mark_scene_actor_bindings_dirty`) is applied at every synthetic REFR path, gated on the primary synth child
  (`synth_idx == 0`) so a SCOL/PKIN fan-out registers one candidate per authored alias; the no-mesh fallback
  still spawns a `Transform`/`GlobalTransform` entity.
- **Enable/lock gates** consult the FormID ledgers *before* content is built: `reference_is_disabled` is asked
  once per REFR ahead of every branch in `load_references_budgeted` (actor jobs, LIGH-only/fxlight placements,
  invisible triggers — #4326/#4327), `placement_is_disabled` in `spawn_placed_instances` after the root but
  before mesh/collider/light, `scripted_lock_override` at the `Locked` stamp. A disabled actor/trigger keeps
  identity + scripts but no body/volume. Regression = a spawn path that never reaches a gate, or the gate
  moved render-side (`AnimatedVisibility` is honored in static but not skinned rendering). The **enable edge** fills the
  `PlacementContentWithheld` root in place for objects, actors (`hand_root_to_actor_build` → `take_actor_root`; a build
  with no skeleton keeps a reused root withheld instead of despawning it, #7465 `5bde9f0db`,
  `a_disabled_actor_is_offered_to_the_enable_edge`) and model-less primitive triggers
  (`synth_child.rs::spawn_primitive_trigger`, `1ffe8a959`, `enabling_resident_primitive_trigger_fills_its_existing_root`);
  the disable edge still waits for the next cell load. A root being filled keeps the scripts it attached while disabled:
  `attach_script_for_refr` returns early for it (`is_realizing_root`) and sends only the load event, once, if something
  had attached (`ScriptsAwaitingLoad`, #7465 `6d634071b`, `filling_a_disabled_root_sends_the_load_event_without_attaching_again`).
  A re-attach there doubles every VM and provider handler and resets recognized behaviour. A script's `AddItem` /
  actor-value write on a still-disabled actor lands on a bare root, and neither the build nor an unload may discard
  it: the build adds the script's stacks on top of the record's inventory and lays the script's values over the authored
  ones (`ActorValues::overlay`), and an eviction row parked from a root that still withholds its content is marked
  `additions_only`, which `restore` lays over the authored state instead of replacing it — a required saved field, so
  `FORMAT_MAJOR` 161, #7824 `2f5cee45d`, `a_disabled_actors_parked_additions_go_on_top_of_its_authored_state`,
  `an_enabled_actors_build_keeps_the_items_a_script_added_while_it_was_disabled`. An XESP child resolves
  through `reference_enabled_from`: the chain is followed (cycle-capped) to its first parent-less reference, whose
  scripted Enable/Disable beats its authored flag, flipping once per inverted hop; a child cannot be toggled
  independently (CK *Reference*), and a parent-disabled child keeps a content-withheld root with identity + scripts
  (#6077 `22ff0e12e`). Guard:
  `cell_loader/reference_enable_gate_tests.rs`.
- **XPRM → `TriggerVolume`** (`trigger_volume_from_primitive`): bounds are z-up **half**-extents (do not
  divide by 2), permute `[x, z, y]` with `.abs()`, REFR scale baked into a world-space volume, sphere radius in
  `half_extents.x`, shape `1 → Box`, `3 → Sphere`, else `None`
  (`trigger_volume_from_{box,sphere}_primitive_*`); invisible (MODL-less) trigger REFRs compose world space once.
  Oblivion trigger zones and Skyrim oil pools author the volume as a model phantom instead:
  `trigger_volume_from_phantom` builds a box from the cached phantom bounds, placed with the REFR, and
  `attach_model_trigger` (`attach.rs`) installs it with `ModelPhantomTrigger` only when the placement has no explicit
  volume and has a handler — an ObScript trigger block, or VM reference scripts handling `OnTriggerEnter`; unhandled
  and disabled placements get none (`00c2bf882`, `54d314395`).
- **Spawn/unload hooks the VM reads** (M47.2): `spawn.rs` stamps `EditorLocation` (the spawn pose, for
  `MoveToMyEditorLocation`), `ExplicitOwner` / `ExplicitEncounterZone` from the REFR, and re-applies scripted
  faction edits (`reapply_scripted_faction_changes`) after the actor job so record-derived membership never undoes
  them; `unload.rs` calls `raise_unload_events` on the victims *before* despawn (`OnCellDetach` / `OnUnload`) — but a
  save load's own teardown must not deliver them: `byroredux/src/save_io/live_load.rs` calls `discard_pending_unload_deliveries` and
  `rebaseline_actor_watch` (no cross-timeline `OnUnload` / `OnEnterBleedout` / `OnCombatStateChanged` /
  `OnLocationChange`; #6083 `4b8e62d87`, `a_load_discards_the_unload_events_its_own_teardown_raised`). The ledgers a live load restores before the reload (`ReferenceEnableState`, `ActorRelocations`, `LeveledActorPicks`, the rest of `PRE_RELOAD_RESOURCES`) translate through the load order the reload will install: `translator_before_reload` falls back to the shared parse of the plugins it loads when the session has none, else every saved pair reads as the null form (#7950 `aa6a7dae0`, `pre_reload_ledgers_translate_when_the_session_has_no_load_order`). An
  evicted reference's `TwoStateActivator` / `ScriptVariables` (ObScript object locals included), `ScriptTimer` /
  `RumbleOnActivate` (#6085 `3b9060701`) and its `ScriptPackage` slot are parked in the eviction row
  (`cell_loader/reference_state.rs`, `/audit-gameplay`) and put back over the defaults the re-attach stamps, before the
  `OnLoad` marker is consumed (#6071/#6072 `611769b16`). A door is the exception: eviction no longer parks the open state of an entity carrying `Door` (its other script state still parks), so it returns to Open by Default (#7305 `7a7cc9aa7`, `a_doors_open_state_is_not_parked_but_a_levers_is`; a lever keeps the park), and `restore_script_state` re-derives the door script's `isOpen`/`isAnimating` mirror from the live component (`ScriptVariables::mirror_two_state`, #7338 `129d939f9`); only a save parks a door's state (the exterior ring's `PersistentReferenceStates` row), which `restore_parked_door_state` puts on the door in `attach_door` (#7342 `73a7c142f`) and, when the row also holds script locals, timer or rumble state, leaves in the row so `restore_script_state` restores it over the recognizer's re-stamp (#7346 `d4a8614c3`). A new spawn path that skips these is the recurrence.
- The `M47.2 scripts:` cell-load summary counters (`recognized`, `trigger volumes`) must be wired or
  `m47-triggers.sh` is vacuous; exterior stub loops report attach counts. `commands/quest.rs`
  (the `quest.*` and `scene.*` console commands, incl. `quest.effects`; every FormID argument reads through `commands/shared.rs::parse_console_form_id`, bare or `0x` hex, while stages, alias ids and `cond` parameters stay decimal-first, #7333 `9b8fffed2`) stays read-only over `&World` except the explicit start/stage
  commands.
**Output**: `/tmp/audit/scripting/dim_4.md`

### Dimension 5: Scene / Package / Dialogue / Cinematic Playback
Paths: `crates/scripting/src/{scene.rs,scene/**,package.rs,dialogue.rs,cinematic.rs,story_manager.rs,location.rs,animation_graph.rs}`, `byroredux/src/systems/{cinematic,npc_dialogue,forcegreet,story_events}.rs`, `byroredux/src/cell_loader/unload.rs`, `byroredux/src/asset_provider/animation.rs`
First step: `cargo test -p byroredux-scripting -- scene:: package:: dialogue:: cinematic:: story_manager::`; `cargo test -p byroredux --bin byroredux -- cinematic strip_ active_tether npc_dialogue forcegreet story_dispatch_and_forcegreet`
The M47.2 MQ101 cart sequence is the first scripted sequence that drives *animation*, not just ECS state.
- **Scene alias substrate**: `SceneActorBindings` `(quest, alias) → EntityId` is what `resolve_object`,
  `RunOn::QuestAlias`, and `SceneShowCommand` all resolve through (one entry point — a debug view must not use
  a different path); an unfilled alias returns `None`, never fabricates an entity;
  `apply_alias_injections`/`QuestAliasInjectionState` (permanent inventory-grant ledger, saved) must not
  double-grant after load. A save load seats alias package overlays before the ambient re-seat through
  `seat_alias_package_overlays`, a packages-only refresh (no faction memberships or inventory grants) that must leave
  the bindings dirty so the first Update redoes the full refresh (#7694 `0cd2257ce`,
  `seating_a_load_stamps_only_the_alias_package_overlays`). **Refresh pre-filters must be exact supersets**: `refresh_scene_actor_bindings`
  visits per-fill `CandidateIndex` buckets and skips/filters condition-only fills via `subject_requirement`
  (`ConditionFunction::reads_run_on_entity` and `is_deterministic` must stay exhaustive — a stochastic
  function like `GetRandomPercent` is never folded into a once-for-everyone value, #5645; `run_on_identity`
  is shared with the evaluator) — a bucket or requirement that excludes a candidate the full fill test or `evaluate` would admit silently
  unbinds an alias (`subject_requirement_never_excludes_a_passing_subject`,
  `condition_only_identity_fill_binds_what_the_full_scan_would`).
- **NPC dialogue selection** (`systems/npc_dialogue.rs`, Late exclusive): consumes the player's `ActivateEvent`
  on an NPC that `running_quests_binding_entity` names (owned DIALs via `DialRecord::quest_refs` — QSTI and,
  for Skyrim, QNAM). Candidates are **Player-category** topics with an INFO that passes `select_first_info` for
  this NPC (actor subject, player target); a qualifying **Blocking** DLBR entry opens the conversation and its
  INFO's TCLT links replace the list; otherwise the list is the **Top-Level** starting topics, and mid-branch
  children are reached only through links (#5037/#5045 `7ab87c0fb`; FO3/FNV branch-less topics without the DIAL
  Top-level flag are link-only, #5224 `305363122`). It stamps `NpcDialogueTopic` on exactly one NPC (the
  surface keys on `DialogueSurfaceState::npc`, #5038); both entry points gate on `player_can_act` and the shared
  `npc_refuses_dialogue` (dead / `AiCombatState` / unconscious — the whole `collect_unconscious` set, so also knocked
  down, fleeing or `SetActorsAI 0`, #6287 `aa1016f3c`), also applied by the interaction Talk arm
  (#5043, `1d31ced2b`) and by `default_activation_blocked` (a script `BlockActivation`, M47.2). A follow-up INFO resolves to its topic through the `FollowUpTopics` map (#7115), keyed by the loaded index's `Weak` pointer; `follow_up_topic_agrees_with_a_scan_of_every_topic` / `follow_up_topic_rebuilds_for_a_new_index` pin it against a full scan and an index swap, and a world without the resource warns once instead of skipping every follow-up silently (#7308 `b55022dbc`). `DialogueSurfaceState`
  lives in `crates/scripting/src/dialogue.rs` (re-exported by `npc_dialogue.rs`). UI re-selection goes through `select_topic_by_form_id` and must re-check live
  ownership. Each menu entry records the INFO that admitted it and a click on a listed topic speaks that INFO —
  conditions are evaluated once per offer, never re-rolled at selection (#5682 `8daa24105`, #6007 `f7c8f02a7`); an
  unlisted topic is evaluated fresh. The Late selection system's head ends the open conversation (OnEnd, selection,
  voice) once `npc_refuses_dialogue` holds for the partner, and `begin_barter` applies the same refusal (#5867
  `ca3caf411`). **Spoken-line fragments** (#5152, `c59600138`): `DialogueInfoFragments` (TIF_ INFO VMAD, rebuilt
  from plugin data, unsaved) dispatches the line's OnBegin at selection and the outgoing line's OnEnd on
  selection change / close via `apply_spoken_info_fragment` (the speaking NPC is passed as `akSpeaker`, M47.2) — the same guard-free executor + journal polling
  as the quest/scene dispatchers (`the_spoken_lines_fragments_advance_the_stage`); every native leave path
  (Close, Escape, the Inventory key) funnels through `App::leave_dialogue_page` → `end_open_conversation`, so
  the OnEnd dispatches on all of them (#5409 `14b0d33f2`). `finish_service_dialogue_line` also runs End when the line
  finishes — every FO3/FNV line, and Skyrim's `OfferServicesTopic` (`edf8ad551`, `c94298a83`) — behind the one-shot
  `DialogueSurfaceState::line_end_ran` that replacement and close share; a second End path that skips it runs a result
  script twice (`fallout_dialogue_end_opens_barter_once_when_the_line_finishes`). On Skyrim `top_level_menu` also appends
  `OfferServicesTopic` (no starting-topic link; its quest must be running and an INFO must pass), and `open_conversation`
  never auto-selects it. Greetings and line
  lifetime (#5367 `14cff35ae`): `open_conversation` falls back to the master's generic greeting topic
  (`GREETING` Oblivion/FO3/FNV, `DialogueGenericHello` Skyrim — resolved once per load order onto
  `EsmIndex::generic_greeting_form`, the map scan kept only as the hand-built-index fallback, #5426
  `411d0eeaf`) when no owned quest topic qualifies; `select_info`
  first gates each candidate through its owning quest's own condition list (`DialogueQuestConditions`, the CK
  *Quest Conditions* tab, #5734 `6709eb65e`) — memoised per quest per call, an uncatalogued function fails the gate
  closed (a hijacker gated only by functions we cannot read must not win on priority; on Oblivion that once declined 87 % of
  INFOs until #5778 `71e488a26` catalogued the gate functions — re-run `condition/tests.rs::oblivion_quest_level_dialogue_gates_census`, `#[ignore]`d, after any catalog change), and the list is cloned out and its guard released before `evaluate` (the `QuestStageState` ↔
  `DialogueQuestConditions` cycle, `8e4c6e40a`); `select_info` never holds `QuestStageState` across an `evaluate` either — the
  running-quest check takes a short read per question, because `GetStageDone` re-reads the resource and a body-long read was a
  recursive read behind a parked writer on every FNV force-greet (#6615 `6af13ef37`, pinned by a per-thread warning counter); an INFO whose own CTDA set holds any term `is_modeled` rejects is
  declined outright (#5752 `bd85de5ea`); then `select_info`
  collects every passing candidate — the first wins, and a Random first INFO rolls within its positional
  Random stack (ended by the next passing non-Random INFO or a Random End, #5397 `0436bea5c`) through the seeded
  `DialogueRandomState`; position is the merged INFO chain (override INFOs fold by FormID after their PNAM
  predecessor, #5375 `168b81322`, one pass per override since #5644 `0c2bd4d6d` — the merge itself is `/audit-esm`). Spoken Say-Once INFOs are disqualified
  per actor through the saved `DialogueSpokenInfoForms` ledger — `(speaker reference FormID, INFO)` pairs since
  FORMAT_MAJOR 38 (Skyrim ENAM/legacy-DATA flags now decode; #5300 `f18224b02`; re-selecting the same INFO ends
  the outgoing line first); a spoken Goodbye closes on
  the presentation estimate. FO3/FNV
  INFOs honour their own owning quest (QSTI, #5271 `dbc07e8f0`). **Force-greet**
  (`systems/forcegreet.rs`, `ForceGreetDirective` bridge): FO3/FNV Dialogue procedure (`PKDD` topic on
  `PackRecord::dialogue_topic`) and the Skyrim `ForceGreet` procedure-tree leaf (#5367 `287214103`; a concrete package's leaf and topic are
  sought on its own tree first, then on its PKCU template — 334 of 339 Skyrim.esm force-greet packs are template
  instances, #5511 `72e863d80`) walk the NPC to the player and open the topic through the same selection path
  without activation. The walk goes through `navmesh_path::cached_walk_step` and honours KCC-blocked: a mover
  held (a blocked step, or no net headway, #7464 `4d0a73336`) for `LOCOMOTION_STUCK_REPICK_SECS` gives up the approach
  and opens in place, only within `STUCK_GREET_GRID_REACH` cells of the player — farther out it keeps approaching (#5452
  `6316719ed`, `34268f498`), and the step is gated on the shared `ai_locomotion_enabled()` kill switch (the in-radius open
  stays live and the directive stays pending, #5430 `bd366e300`). Two installers: the
  `dialogue.forcegreet` console door (any Dialogue package, unconditionally — the drivable one, smoke `dt1`/`dt2`)
  and FO3/FNV ambient package selection, which installs only from a fully-modeled, player-targeted (PTDT 0x14 or
  none) Conversation (`PackRecord::dialogue_type` 0) — #5376 `4e58f241d`, `AmbientBehavior::from_package` in
  `byroredux/src/npc_spawn/ai_package.rs` (`/audit-ai`), pinned by `dialogue_ambient_install_declines_unmodeled_offtarget_sayto`;
  the Skyrim+ tree dialect installs a `ForceGreet` leaf from the ambient driver under the same rule (every leaf condition modelled,
  target the player or absent; `ai_package/tree.rs`, AIP-TREE-005, `88c239b35`). A failed open consumes the directive (no per-frame retry);
  `forcegreet_system` holds every directive while `player_can_act` is false and holds one while the player talks
  to another NPC (consumed if already talking to the greeter) — #5392 `16544d4c9`,
  `dead_player_holds_the_forcegreet_directive`, `open_conversation_holds_or_consumes_the_forcegreet_directive`.
  Pass 2 re-reads the open conversation partner per open (`open_conversation_partner`), so a second same-tick
  greeter holds instead of stripping the first's line (#5642 `c0c9c9d1b`,
  `two_same_frame_force_greeters_open_one_conversation`). A restrained greeter takes no walk step: out of reach it holds the directive where it stands, in reach it greets (`flee::is_restrained`, #7863 `d2aae959d`, `a_restrained_greeter_greets_only_from_where_it_stands`); the dialogue systems' `npc_dialogue::open_conversation_partner` is the one reader of the surface's partner for the package side's hold (#7852 `d3c5dd963`).
  Walk steps write `Transform` (not `GlobalTransform`) and `PhysicsWorld` is held for the step alone (#5373/#5371
  `f0c683ef1`), through the shared `navmesh_path::apply_walk_step` (#7701 `a153f615d`,
  `cached_single_actor_movers_share_apply_walk_step`). A directive no package owns (script, crime alarm, guard rush) is
  a saved column and rides the stream snapshot; a package-owned one is re-stamped by the reinstalled package (#7695
  `3e785e0d6`, `an_unowned_force_greet_directive_survives_save_load_round_trip`). The unsaved `Greeted` marker stops a
  package that already greeted from greeting again after a stream respawn (#7693 `4847eb7b5`). Every opened conversation raises an `AHEL` story event; `raise_hello_story_event` resolves the
  location *before* taking the `StoryEvent` guard and the open sites scope their `LoadedCellIndex` read to a clone
  (#5372 `1c15a2270` — the `LoadedCellIndex → StoryEvent → LoadedCellIndex` cycle). The `npc_dialogue_selection`
  Access row declares the cross-file voice and AHEL hops, and the declaration scan
  (`npc_dialogue_selection_declares_everything_the_spoken_fragment_path_acquires`) lists `dialogue_voice.rs`,
  `story_events.rs`, `apply_effect` / `evaluate_guard` and the equipment / challenge / subtree hops (#7478 `1223ccccb`), the condition evaluator (`evaluate_function`, incl. the `StoryManagerRng` write and what the VM-bridged
  getters read) and `apply_at_depth` (the deferred flush, four hops from the entry) explicitly (#5414 `9d8fd4cc9`, #5649
  `197a9e245`, #6685 `c98a4552f` — the same-file callee walk cannot follow a hop into another file); the row's
  fragment-effect claims live in `fragment_effect_family_access`, and the crime-faction / crime-gold / ownership claims in
  functions those subsystems export through `Access::with` (#6701 `c22a9d410`), which the scan follows into the delegate files. A replaced or closed line cuts its voice (`stop_line_voice` →
  `AudioWorld::stop_sounds_for`; #5432 `40b77828b`). Talk-candidate filtering (`populate_candidates`, `byroredux/src/interaction.rs`)
  takes each alias-resource guard alone and builds bulk sets per storage (`running_quest_bound_entities`;
  #5025 `2a1a7a362` closed two ABBA cycles, #5109 `83d52707e`) — a guard nest reintroduced there reddens the
  lock-order lane. The egui response page itself is `/audit-tooling`.
- **Story Manager** (`story_manager.rs`, `docs/engine/story-manager.md`; #5366 Phases 0-4, live gate `docs/smoke-tests/sm1-story-manager.sh`):
  `install_story_manager` folds the parsed `SMBN`/`SMEN`/`SMQN` map into an `SmTree`. `SNAM` names the
  **previous** sibling (xEdit): the head is the `SNAM == 0` (or dangling) member and the fold follows the inverse
  edges, authored top-down (#5385 `846e4a6dd`, `snam_previous_semantics_walk_head_first`; every member of a
  sibling group is placed — groups replay in FormID order, not one SNAM chain, #5405 `76a927f8a`; the earlier same-parent
  check held in both directions, so a direction pin must be asymmetric); a sibling cycle must still terminate
  (`sibling_cycle_builds_and_dispatch_terminates`).
  The tree build is linear in sibling-group size and the walk runs on an explicit stack capped at
  `MAX_WALK_DEPTH` = 64 (#5643 `b79f0d2eb`, `a_huge_sibling_group_builds_and_keeps_every_member`,
  `a_hugely_nested_tree_walks_without_overflowing_the_stack`).
  The walk holds no `SceneQuestAliasRegistry` guard: `required_event_slots` copies the required `FromEvent` slots out
  first, because its conditions read `QuestStageState` and a fragment guard under the quest write guards reads the
  registry (an Essential alias) — the reverse order was a lock-order cycle (#7802 `b5574303c`).
  `story_manager_dispatch_system` (exclusive, Update; `StoryClock` synced from `GameTimeRes` first) drains the
  `StoryEvent` marker (Pattern B) and `PendingScriptStoryEvents` (script-raised `SCPT`, below) and walks the event mnemonic's `SMEN` root: a node whose CTDA set holds any
  uncatalogued function **declines before evaluation** — neither starts nor consumes, the walk continues to its
  siblings (#5380 `395d2d831`, `unknown_condition_function_declines_the_node`; the Unknown→0.0 default once
  passed `== 0` gates vacuously) — otherwise node CTDA runs through the shared M47.1
  evaluator with `RunOn::EventData` resolved over the positional R1/R2/L1/L2 slots, a passing quest node starts
  through the canonical `QuestStageState` lifecycle (never a private start path), `FromEvent` aliases fill from
  the slots via `StoryEventAliasFill` consumed by `refresh_scene_actor_bindings`, which probes slot liveness
  (despawned id, or `Dead` without ALLOW_DEAD → `StoryManagerEventUnavailable`, never a stale bind; #5419
  `1dfdeb4f9`, `from_event_alias_skips_stale_and_dead_slot_entities`) and honours the shared reserved set — a slot
  entity another alias reserved stays unbound unless the alias is Allow Reserved (#6006 `e4afa2b0d`). `DNAM` policies: random parents
  shuffle (`StoryManagerRng`, whose write guard is taken for the draw alone — `GetRandomPercent` fn 77 re-enters
  it during `evaluate`, #5628 `faa00de2a`; the `StoryManagerNodeState` pool marks are written after the
  `QuestStageState` guard drops, a source pin keeping them out of the stages-held region, #6003 `738fbbd5d`), a non-sharing quest node consumes the event only when its own pool
  queued a start candidate (a passing node with an exhausted pool no longer swallows the event, #5404
  `76a927f8a`), pools round-robin with
  `RNAM` reset windows (hours, decoded through xEdit's 1/24 scale, #5386) in `StoryManagerNodeState`. Saved SM
  resources: `StoryManagerNodeState` and `StoryEventAliasFill` (the CLOC location cursor is session-local and reset on every save load, #5435 `557ead21d`; #5394 `03e51dfad`, column added at FORMAT_MAJOR 35 — the R1/R2
  slots persist as reference FormIds and re-resolve among resident candidates, session `EntityId`s serde-skipped;
  `story_event_alias_fill_survives_save_load_as_reference_forms`); `SmTree`/cursors/clock/RNG are
  not-saved-by-design, so a quickload cannot re-fire spent radiants. Update ordering (the M43 polling producers — `register_random_conversations` in `boot/schedule/update/quest_scene/story_manager.rs` — and the CLOC producer → dispatcher →
  `quest_alias_refresh_system`, ambient installer → `forcegreet_system`) is pinned by
  `story_dispatch_and_forcegreet_update_ordering_is_pinned` (`byroredux/src/scheduler_access_tests.rs`, #5415).
  Producers: `KILL` (`raise_kill_story_event`, called from all four live death producers — combat, NPC and
  player drowning, SDK actor-value batch — with the session LCTN as L1; corpse restores deliberately do not
  raise it, #5434 `c85d50356`; the per-frame CLOC key derivation early-outs on an empty `SmTree`, #5447, and otherwise runs once per cell context through `StoryLocationMemo`, #6335 `80471eb78`),
  `CLOC` (`systems/story_events.rs`, LCTN-granularity key), `AHEL` (every opened conversation), `sm.event` console, the M43 families below, and
  **`SCPT`**: `Keyword.SendStoryEvent(akLoc, akRef1, akRef2, aiValue1, aiValue2)` lowers to `Effect::SendStoryEvent`,
  which queues onto `PendingScriptStoryEvents` once the quest-state guards drop (a queue, not a per-entity marker, so
  several raised in one frame all dispatch — `queued_script_events_in_one_frame_all_dispatch`; the engine producers
  `CLOC`/`AHEL`/`KILL` share the one-slot `StoryEvent` marker through `raise_story_event`, whose second event on the same
  entity in a frame queues on `PendingScriptStoryEvents` too — #5647 `eca0c4709`,
  `two_events_on_one_entity_in_a_frame_both_dispatch`); `SCPT` nodes route on condition fn 576 `GetEventData`
  (K1/L1/L2 `GetIsID`, location `HasKeyword`, V1/V2 `GetValue`), and a non-optional `FromEvent` alias with an empty
  slot makes its quest ineligible so the walk continues (`a_required_from_event_alias_without_its_slot_fails_the_start`);
  **M43 (closed session 106, `docs/engine/story-manager.md` §6.4) added the rest of the producer inventory**, each idle
  when the tree has no root for its mnemonic: `ADIA` (`systems/random_conversation.rs` — NPC-to-NPC random conversations,
  every number a game setting; the pair is held by `ConversationHold` while the initiator walks over, an enabled
  `ComplexSceneMarker` suppresses it; `BYRO_NO_RANDOM_CONVERSATIONS=1`) and the natural moving-actors `AHEL` beside it;
  `LEVL`/`ASSU`/`AIPL`/`REMP`/`CRFT`/`OAAT` in `systems/story_events.rs` (`raise_*_story_event`; an integer payload rides
  `ScriptedStoryEvent { keyword: 0, .. }`, which reads as no `K1`) and `LCLD` beside `CLOC` in `emit_change_location_on_key_change`;
  `DEAD` (`dead_body.rs`), `IRON` (`iron_sights.rs`), `TMEE` (`mines.rs`), `AOBJ` (`attraction.rs`), `LOCK`/`HACK`
  (`byroredux/src/lockpick.rs`), and in the scripting crate `CAST` (`magic_effects.rs`), `CHRR` (`relationships.rs`; raised at the deferred flush, not under the quest guards, #6572 `076de275e`), `SKIL`
  (`skills.rs`), `NVPE` (`words_of_power.rs`) and `JAIL`/`ARRT`/`ESJA` (`jail.rs`). `MNAM`/`XNAM` (Num quests to run /
  Max concurrent) are consumed — a pass starts up to *Num quests to run* pool quests and stops at the running-pool cap, re-checked
  when phase B starts a second event's pick in one frame (`max_concurrent_holds_across_events_in_one_frame`); the FO4+
  node-level `HNAM` window gates the whole node; `FNAM` bit 2 is an **inferred** per-link *shares event* (`af51f6730`; xEdit
  declares `FNAM` unknown — one-line removal if a source disagrees, not a finding). Every producer's engine-policy numbers and
  "Not modelled" list are in §6.4 — documented gaps. Each engine producer must go through `raise_story_event` (never a bare
  `StoryEvent` insert, #5647; the `sm.event` debug console still inserts directly), and a new one's reads/writes belong in its system's `Access` declaration (#6447). The console doors
  are `commands/story_actions.rs` (`lock.status`/`lock.open`, `word.teach`, `jail.send`/`jail.escape`, `place.at`, `sm.nodes`,
  `conv.status`, `entity.move`) plus `sm.event`.
- **Locations & location aliases** (`location.rs`, `docs/engine/scripting.md` "Locations and location aliases"):
  `install_location_table` flattens `LCTN` + each cell's `XLCN` into `LocationTable`; a cell-loaded entity's current
  location is its `CellRoot`'s cell location, the player's is published as `PlayerLocation` by
  `story_change_location_system` only where the load order authors locations (FO3/FNV/Oblivion keep #5447's
  no-per-frame-work contract). `ALLS` aliases fill in list order with the reference aliases inside
  `refresh_scene_actor_bindings` (Specific / Reference-Alias / External / Find Matching), the binding is saved
  (`LocationAliasBindings`), a Find Matching alias never picks a cleared location unless flagged Allow Cleared.
  Reference-alias fills read *this pass's* location bindings, not the committed ones (#6002 `2424b119c`), and a
  Location Alias Reference fill is scoped to its bound location (listed by it under the ref type, or standing in it;
  declines while the location alias is unbound — #6004 `f52a048f3`).
  Cleared state is `LocationClearState`, fed by `note_actor_death` on the one death path every kill / start-dead
  actor / save load funnels through — a new death path that skips `reconcile_dead_actor` never clears a location.
- **Placed-object animation graphs** (`animation_graph.rs`, `asset_provider/object_graph.rs`,
  `object_graph_step_system`, `docs/engine/scripting.md` "Animation graphs of placed objects" / "Behavior graph
  depth"): `PlayAnimation` sends an event to the reference's `ObjectAnimationGraph`; an event takes the state's own
  transition (else a wildcard one; `DISABLED` transitions never fire), enters the new state and starts its clip on
  the object's `AnimationPlayer` (a lazily decoded clip restarts only the graphs whose pose it changes,
  `start_if_pose_changed`, #6005 `d55940d0a`); the clip's trigger events are scheduled in real time and raised by
  `object_graph_step_system` (bounded by `MAX_TRIGGERS_PER_STEP` = 1 024; a saturated step drops still-due one-shots
  too, not just periodic ones, and reports once through the runaway latch — mutually re-arming zero-length triggers
  used to spend the cap every frame forever, #6010 `26e8afb52`; a seat holding a pose pauses the owner's graph, `pause_graph_for_seat`, and a lazy clip restart leaves a paused graph alone, `374607963`,
  `one_shots_that_re_arm_each_other_are_dropped_once_a_step_saturates`), and graph-raised events reach `OnAnimationEvent` through registrations
  (`fragment/anim_events.rs`). FO4 actors run their own graph (`asset_provider/actor_graph.rs`,
  `systems/graph_locomotion.rs`) — `/audit-ai` Dim 3.
  The behavior-graph decode is `/audit-parsers`; collider/motion halves `/audit-physics`.
- **Marker patterns** for this domain (Pattern B, drained at consumer head): `Scene{Start,Stop}Request`,
  `SceneActionCompletionBatch`, `DialoguePresentationEventBatch`, `DialogueLineCompletionBatch`,
  `ScenePackage*Batch`, `EvaluatePackageRequest`, `ReleasePackageHold`, `MotionTypeChangeRequest` (head drain via
  `take_requests`, #6150). `ReleasePackageHold` is raised only by `request_package_evaluation` (the explicit `Actor.EvaluatePackage` / ObScript `EVP`; `queue_package_evaluation`, which the actor's own script-package state uses, raises the request alone) and taken by `ambient_ai_package_system` at the head of its pass, before any early return, so the next ambient selection ignores the Must Complete extension and the running package survives only while its own window is open (GECK *EvaluatePackage*; #7243 `aa15ee950`, pinned by `an_explicit_evaluate_package_ends_a_must_complete_hold` in `byroredux/src/npc_spawn/ai_package.rs`; the no-Done-state hold rule is #7224 `94e785c7e`). `EvaluatePackageRequest` has two consumers: `ambient_ai_package_system` records the requests it read in `AmbientPackageRequestsSeen` (a NOT_SAVED resource `register` installs) and `scene_package_system`, later in the frame, drains only those, so one raised between them (a PF_/PRKF_/TERM_ fragment, an ObScript script) waits for the next ambient pass instead of being lost with its release unused (#7291 `6fc191177`, `an_evaluate_package_raised_after_the_ambient_pass_reaches_the_next_one`); ObScript `SetPackDuration` declines rather than end the actor's package (#7292 `c62c7f9d5`). A Once Per Day package's block (`PackageDayBlocks`, not saved) is owned by the actor's placed reference, not its `EntityId`, so a stream respawn under a fresh id keeps it; `stamp_quest_reference` calls `adopt_entity_day_blocks` to move a block noted before the `FormIdComponent` stamp (#7317 `c99ccdb23`, `a_once_per_day_block_survives_the_actor_respawning`), and undoes a spawn pick the reference's live block forbids (#7340 `765affbe2`). A live load restarts the blocks its reload noted at the restored clock (`restart_day_blocks_at_loaded_clock`, #7341 `48266eed6`) and `drop_day_blocks_of_packages_not_running` then drops every block whose package its actor is not running after the re-seat (#7350 `7b3b9b6c2`; the load drain's order pin, #7351 `f2ea5b7de`). Its drain is pinned by `ambient_ai_package_system_takes_its_release_marker` (`byroredux/src/systems/request_drain_tests.rs`, #7264), and its survival of `event_cleanup_system` by `pattern_b_markers_survive_event_cleanup` (#7304). Pattern-A `SceneEventBatch`/`SceneFragmentInvocationBatch` feed
  `scene_fragment_dispatch_system` (Dim 2 order guard). SCEN package `Activate` leaf ordering vs `ActivateEvent`
  consumers is pinned by the schedule tests.
- **Playback lifecycle**: `idle_clip_playback_system` starts a scoped player once per serial and drains the
  request (`idle_request_starts_scoped_animation_player_once_per_serial`); a partial one-shot Fallout idle
  (`IdleClipCatalog::layered`) plays as a layer over the running base clip (#7456 `5f8de22bd`). A finished idle's
  request stays on `ActorCinematicState`, so walk and graph locomotion ask `cinematic_controls_pose` (plus
  `PlayingScriptedIdle`), not whether the component exists (`7cf4e0079`,
  `partial_fallout_idle_restores_the_running_base_and_releases_locomotion`). The player's script package plays its
  `PackEventIdles` begin / change idle through the same request (`play_player_script_package_idle`, `f7da2b3d6`); `cinematic_root_motion_system` applies
  then drains the delta (`cart_exit_root_motion_moves_and_orients_actor_then_drains_delta` — an undrained
  delta launches the actor); `cinematic_animation_event_system`/`behavior_completion_events` ignore unknown
  annotations safely and a missing completion event cannot deadlock a quest stage;
  `vehicle_attachment_system`/`scripted_motion_type_system` flip motion type with the same `Keyframed`
  discipline `npc_spawn` uses (physics half → `/audit-physics`); `cinematic_horse_route_system` drives the
  tethered cart along the horse's XLKR marker chain from `PackageTargetRegistry` (markers are not render
  entities). Clip conversion (`convert_hkx_clip`: unmatched bones reported not dropped; Z-up→Y-up exactly
  once; deterministic candidate order in `idle_animation_candidates`) — decode itself is `/audit-parsers`.
- **Router vs gate**: `scene_trigger_actor_approach_system_inner` (registered via
  `make_scene_trigger_actor_approach_system`, persistent scratch) routes an offscreen actor to the lowest-stage
  reachable `BaseForm` trigger; the gate in `trigger.rs` decides whether it may fire. They must share one
  eligibility predicate (#4333) and agree on cross-quest phase waits and centerless triggers. Lock order:
  the `SceneRegistry` read guard is held across the scan and must not invert the canonical scene→quest order
  (drop before quest resources); the router's conditioned advances are evaluated in a pre-pass *before* the
  `QuestStageState` guard (the evaluator re-reads it for the GetStage family; source-pinned, #6008 `22ba1f5fe`). Cinematic systems take `Transform` before `ActorCinematicState`/
  `HorseTetherState` (#4546, `docs/engine/ecs.md` canonical chain; `BYRO_LOCK_ORDER_CHECK=1` is the gate).
  `cinematic_horse_route_system` clones `PackageTargetRegistry` rather than hold it over component locks (travel and
  escort read it under `Transform`, `d6e2f30e5`).
- **Cinematic retention** (`cinematic_retained_entities` computed once per unload batch;
  `strip_retained_cell_root(world, victims, retained)` per cell, scoped to `retained ∩ victims`): walk is
  transitive over `Children` (`active_tether_retains_horse_cart_rider_and_hierarchy`); stripping never
  orphans an entity from indexes that expect a `CellRoot`; the retention set's lifetime is bounded since
  #3817 `63bf3347f`: `cinematic_horse_route_system` releases the tether at the XLKR chain's terminal marker, and
  released entities that lost their `CellRoot` to a mid-tether unload queue on `CinematicReAdoption` (unsaved,
  session-local ids) for the streaming step (`retry_cinematic_readoption`) to stamp onto the loaded exterior cell
  root containing them — un-rooted entities are despawn-immune, so a non-draining list is residency leak. Only
  **parentless** members queue and a root's adoption stamps its whole `Children` subtree (a local `Transform` is
  not a world position, #5384 `faf8e5682`); the player's subtree is never queued or cell-owned, and
  `purge_cinematic_retention_state(world, ctx)` releases the still-pending roots' whole `Children` closure
  (minus the player rig) through `release_entities` at session replacement (#5379 `203be9ed4`; the closure and
  the render-side release, #5490 `99cd9fd6c`); `retry_cinematic_readoption` collects the player subtree before taking its storage guards and walks `Children` only after they drop (#7945 `520133db8`, tidying: no cycle was reachable). `release_finished_tethers` clears `vehicle`, so `ExitCart`'s exit
  heading falls back to the rider's own rotation — equal only because `vehicle_attachment_system` last wrote
  `vehicle.rotation * vehicle_local_rotation` (`released_rider_exit_heading_matches_the_attached_heading`, #5461).
  Pins: `systems/cinematic.rs` (the #3817 lifecycle pair plus `parented_subtree_rides_the_roots_adoption`,
  `player_rider_is_never_queued_or_cell_adopted`) and `cell_loader/unload.rs`
  (`pending_readoption_victims_are_the_whole_subtree_closure`, `pending_readoption_victims_spare_the_player_rig`); a release path
  that strips `vehicle`/`cart_seat` would break the awaited-event exit.
- Player `CinematicPresentationState`/`PlayerControlState` flags are saved; a flag a consumer never reads is
  a placeholder (Dim 1) — `disable_saving` is read by `SaveCommand`; `hud_cart_mode` had no reader at #4372.
  `fighting_enabled` / `activation_enabled` were such placeholders (read only by ObScript `GetPlayerControlsDisabled`)
  until #7337 `382a5720e`: `systems/character.rs::{player_may_fight, player_may_activate}` gate the swing/block/ready/bow/cast/iron
  sights and `activate_target`, and Oblivion's argless `DisablePlayerControls` now selects movement, menu and activation
  but leaves fighting and looking enabled (CS page; the Fallout selection is unchanged).
**Output**: `/tmp/audit/scripting/dim_5.md`

### Dimension 6: Legacy ObScript Execution (Oblivion/FO3/FNV; M47.3 quest + object scripts)
Paths: `crates/scripting/src/obscript{,_runtime,_vm,_quests,_objects,_cmd,_actions,_actor_values,_anim,_speech,_state,_ledger,_more,_schematics}.rs`, `crates/scripting/src/obscript_schematics/`, `crates/scripting/src/obscript_more/`, `crates/scripting/src/obscript_effects/`, `crates/scripting/src/{magic_effects,magic_shaders,script_packages,challenges,music_requests}.rs`, `byroredux/src/cell_loader/references/attach.rs` (`attach_scpt_script`, `obscript_dialect_for`, `attach_object_script` call), `byroredux/src/asset_provider/script.rs` (`install_quest_scripts` / `install_object_scripts` / `install_item_scripts` calls), the request consumers `byroredux/src/systems/{script_requests,script_queries,revive,knockdown,flee,magic_shader,head_look}.rs`
First step: `cargo test -p byroredux-scripting -- obscript`; `cargo test -p byroredux --bin byroredux -- attach::tests`; `git log -p --since=<last report> -- crates/scripting/src/obscript_vm.rs`
Untrusted-Input: Yes — `SCDA` bytecode comes from mod-supplied plugins. Distinct from the (unbuilt) `.psc`-side
SCTX frontend (`ScriptSource::Obscript` placeholder).
- **`obscript_vm.rs` (pure interpreter) bounds discipline**: statement framing `[op][len][payload]`,
  `0x1c` explicit-caller escapes, implicit-caller statement calls (line opcode = command id), RPN expression
  tokens, `[u16 count]` typed arguments, `If/ElseIf/Else` nesting with `Return`-inside-arm early exit,
  1-based SLSD local / SCRO+SCRV reference resolution — compiled reference indices are 1-based into the
  *interleaved* SCRO+SCRV list (`ScriptRef`; `SCHR.num_refs` counts both; an unresolved explicit caller is
  declined, #5629). Remote variables (`Quest.var`, `ref.var`) are read and written by ordinal through the synthetic
  `CMD_GET_REMOTE_VARIABLE` / `CMD_SET_REMOTE_VARIABLE` host calls (`72fd96dfe`;
  `remote_variables_read_and_write_by_ordinal_on_the_vanilla_bytes`); `exec_remote_set` declines and counts
  (`CMD_DECLINED`) a malformed or unresolvable target, never storing it as a ref assignment (#5630). Reference
  variables hold exact form ids (`VmState::ref_locals`). Argument payload reads (#5655 `291af4528`) and an
  `If`/`ElseIf` condition (#6016 `9a7298283`) are bounded by the statement's own payload, not the script buffer.
  Every `read_u16`/`checked_add`/span end must be bounds-checked
  and malformed input must yield `BlockOutcome::Malformed`, never panic (`truncated_bytecode_reports_malformed`;
  `installed_legacy_masters_have_structurally_valid_scda` is the real-data check, `#[ignore]`d). Recursion is
  capped by `MAX_OBSCRIPT_VM_NESTING` = 32 on both `exec_if_chain` ↔ `run_arm_body` and nested `X` argument
  decode (`decode_args_at_depth`); guards `excessive_nested_if_chains_are_malformed`,
  `excessive_nested_x_arguments_are_rejected` — a new recursive path that skips the depth parameter is the
  regression. The operand stack in
  `eval_expr`/`apply_operator` must not grow unbounded from a lying token count; the process-wide unknown-operator report list is capped at `MAX_REPORTED_UNKNOWN_OPERATORS` (32, #7295 `3bdc0f7f0`, `the_unknown_operator_report_list_is_capped`).
- **Command and block IDs are empirical** — recovered by aligning each script's `SCTX` with its compiled stream over
  the vanilla masters (`obscript_tools`), never from a spec. The quest core (`SetStage` 0x1039, `GetStage` 0x103a,
  `GetStageDone` 0x103b, `StartQuest`/`StopQuest` 0x1036/0x1037, `GetQuestRunning` 0x1038, `GetSecondsPassed`
  0x100c, `Message` 0x1059, `GetButtonPressed` 0x101f, `GetSelf` 0x10ce) carries a per-game evidence table in the
  `obscript_quests.rs` module doc (#6015 `3f78f9fe1`): all agree across the three games except `MessageBox`
  0x1000, which no Fallout script compiles to, so FO3/FNV decline it. Getters run through the M47.1 evaluator (id =
  `0x1000` + CTDA index); the wider surface is split by family — `obscript_effects/` (the effect bridge: `mod.rs` holds `EFFECT_COMMANDS`, the shared `Binder` and helpers, `getters.rs` the 43 getters' `GETTER_COMMANDS`, the handlers sit in `inventory`/`combat`/`actor_state`/`world_state`/`presentation`;
  commands lowered to the Papyrus `Effect` their namesake builds and applied through `apply_fragment_guard_free`, so
  Dim 1's per-primitive rules and Dim 2's lock inventory cover them), `obscript_actions.rs` (reference-bound
  `Enable`/`Disable`/`MoveTo`/`EVP`/`AddScriptPackage` onto the existing sinks), `obscript_actor_values.rs` (GECK AV
  codes → AVIF, checked by `obscript_tools avcodes`), `obscript_anim.rs`, `obscript_speech.rs`, and
  `obscript_more.rs` and its four sibling files (`actions`/`extras`/`state`/`tail`). Every one of those commands is a **row of the command table**
  (`obscript_cmd.rs`, #6139: id, `Games`, `needs_caller`, handler; each family file exports its own `*_COMMANDS`
  slice, listed in `FAMILIES`); the host asks the table, not a `match cmd` chain, so an id claimed twice in one
  game is `duplicate_rows`' test failure, never a shadowed arm, and one id that names different commands per family
  (`0x116b`, `0x116c`, `0x10db`) is two rows told apart by the loaded game (`Game::of`: Oblivion, Fallout, or
  `Other`, which runs only the `Games::Any` rows). A row whose id Oblivion numbers differently must be `Games::Fallout`, never `Any` —
  the table runs ahead of the CTDA-getter route, so an `Any` row answers Oblivion's `IsPlayerInJail` (0x10ab) /
  `CloseCurrentOblivionGate` (0x10c0) with a Fallout effect (#6478 `598067e2a`, `fallout_only_opcodes_do_not_shadow_oblivions`). The `FALLOUT` / `OBLIVION` census lives in
  `obscript_more/tests.rs`, checked against the rows both ways. Only the VM's own statements
  (`ObScriptCommandHost::call`: `Set`, quest variables, `RemoveMe` / `DropMe`, `GetSecondsPassed`) stay outside it.
  Handlers that act on the calling actor open through
  `obscript_effects/mod.rs::{live_caller, open_actor_effects}` (decline when the caller is not loaded; #6365 `bf27df84c`,
  source guard `handlers_open_through_the_live_caller_helpers`, which reads every production file of the split through `SOURCES`) — a hand-spelled `caller_of` + `live` prologue is the
  recurrence. Anything unmodelled
  is a **traced no-op returning 0, counted per owner in `ObScriptQuestTimers.unknown_commands`, never faked**
  — a command that returns a guessed value, or answers state the engine does not keep, is a finding
  (*feedback_no_guessing*; #6221 `c1b2b1d12` turned `GetIsPlayerBirthsign`, `GetAnimAction` and every
  `IsPlayerActionActive` index but the tracked jump into `Action::Declined`, pinned by
  `untracked_state_declines_instead_of_answering_a_constant`; `obscript_more` answers only from a named page, engine state or the ledger); the
  remaining unmodelled tail and each command's blocker are tabled in `docs/engine/scripting.md` (M47.3 phase 3) —
  not new findings. The VM runs the extender load-order queries `IsModLoaded` / `GetModIndex` (xNVSE and OBSE) and
  xNVSE's `GetNumLoadedMods`, each only under the loaded game's own `ScriptExtender` dialect (#7621 `801fa653d`,
  `the_vm_runs_the_extenders_load_order_queries`). Both the VM and `legacy_obscript_load_order_system` answer through
  `LegacyObscriptVirtualLegacyIndex` (the SDK's `VirtualLegacyIndex`, published by `cell_loader/load_order.rs` and
  `extensions/systems.rs`; an overflow plugin gets a sentinel instead of rejecting the catalog, LMC-ID-005 `e7ae0d915`). Dialect tables (xNVSE vs xOBSE opcode
  numbering, `ObscriptDialect`) stay separate because the same number names unrelated commands.
- **Message / MessageBox** (`5182f7817`): `decode_message` parses the `[u16 length]` text, the set/if-format variable
  list and the button strings out of the statement's own argument region (untrusted: every length is checked against
  `end`; a payload that fails to decode is declined and counted `CMD_DECLINED`, never shown half-decoded). The
  decoded `ObScriptMessage` reaches the host's `message`, which substitutes the variables (`substitute_numbers`
  reads width before precision, so `%0.f` / `%2.0f` give zero places, #5789 `1502fbd3d`; `[+- 0#]` flags, minimum
  field width and `%e`/`%g` per the CS *MessageFormatting* template, #6014 `a4e524c9c` — an unparsed spec used to
  shift every later argument; mod width/precision clamped, #6011) and queues it through
  `messages::show_obscript_message`, which drops any unread answer (the CS: −1 while a box is open, #6013
  `cbee28109`); `GetButtonPressed` consumes the last answered box from one global slot (`messages::take_button`, any
  quest's first call gets it — CS wiki contract, #5790 `173f9e155`, `obscript_button_answer_is_consumed_globally_once`),
  −1 otherwise. Fallout's compiled `ShowMessage <MESG>` goes the same way, not through the Papyrus `Message.Show`
  effect: `messages::show_obscript_record` makes a box's answer the script's (`MessageAnswer::ObScript`; #7772
  `c88478148`). From the moment any script box is queued no `GameMode` block runs — `obscript_more::game_mode_held`
  (menu mode, or `messages::box_awaiting_presentation`), asked by the quest tick and again per object block — and
  `present_script_messages` republishes the menu registry as it takes the box
  (`a_show_message_box_answers_get_button_pressed_and_holds_game_mode`,
  `a_taken_message_box_is_published_as_a_menu_at_once`). A new `GameMode` runner that asks only `in_menu_mode` is the
  recurrence.
- **Fallout 3 schematic workbench** (`obscript_schematics.rs`, #7657 `d2fc10dfc`/`ebad143da`;
  `docs/engine/crafting.md` §6, `docs/engine/crafting-corpus.md` §4): `recognize` reads each button branch of the
  workbench script's `GameMode` dispatcher out of `SCDA`, and declines a branch holding any statement it does not
  account for, or whose removals differ from its component check — a declined branch runs as authored
  (`a_branch_that_does_anything_unaccounted_is_declined`). For a recognized one the VM asks the host at each arm
  (`ObScriptHost::enters_arm` / `skips_statement`): `takeover::take_over` has the crafting transaction make the
  exchange as the commit arm is entered and the script's own `RemoveItem` / `AddItemHealthPercent` are skipped; a
  refusal ends the script (`a_taken_commit_runs_everything_but_its_item_statements`,
  `a_refused_commit_runs_nothing_of_the_arm`). An inventory changed twice, or a success message after a refusal, is
  the finding; `take_over` copies out of `ScriptCrafting` (unsaved) before calling the transaction. This is a second
  `SCDA` reader: its `if` stack is explicit, but dropping the tree, `only_bookkeeping` and `conjuncts` recurse, so it
  declines past `MAX_OBSCRIPT_VM_NESTING` open `if`s and that depth of operators in one expression (#7823 `8458f4d8c`,
  `an_if_nest_past_the_vm_bound_is_declined_not_built`, `an_expression_nested_past_the_vm_bound_is_declined_not_built`;
  a new recursive walk that skips the bound is the regression). A condition above 1.0 is stored as full health, as a retail trace showed (#7661 `729db63de`, `record_item_health`; `docs/engine/crafting-corpus.md` §4); the transaction itself is
  `/audit-gameplay`'s. Live gate `docs/smoke-tests/crafting-fo3.sh`.
- **`obscript_quest_tick_system`** (exclusive `Stage::Update`): runs only *running* quests' GameMode block — due
  quests in FormID order, never `QuestStageState`'s `HashMap` order (#6013 `cbee28109`; two quests polling
  `GetButtonPressed` or cross-`SetStage`ing in one tick raced per process) — each on
  `quest_script_interval` — the authored `QUST` delay (FO3/FNV), overridden by a runtime `SetQuestDelay` (saved in
  `ObScriptQuestLocals`), either one ≤ 0 meaning the INI default `QUEST_SCRIPT_INTERVAL_SECS` = 5 s (GECK
  *SetQuestDelay*). It runs through `ObScriptCommandHost` (generic over its owner — a quest, a placed reference or an
  inventory item), which lowers onto the same
  `QuestStageState`/`Globals` and emits the same stage events as the fragment path (so Dim 2's journal and
  cascade rules apply). Timers/effect ring (`ObScriptQuestTimers`, `ObScriptEffectLog`, cap 64) are unsaved by
  design — elapsed time restarts on load: the live-load drain resets `ObScriptQuestTimers` (`discard_outgoing_session_requests`, #7253 `bf977bfb3`; it was only ever built at boot, so an in-process load carried the outgoing cadence over), the cap-64 ring is runtime observability only (documented residual, not silent save loss). Quest-script **locals persist**
  between GameMode runs in the saved `ObScriptQuestLocals` (seeded into each run's `VmState`, stored back after the
  run; an unassigned slot reads 0) and condition fn 79 `GetQuestVariable` reads them on Oblivion/FO3/FNV only
  (`f67d82b3c`; the game split and the cross-tick read are pinned since #5787 `a5e5346d0` by
  `get_quest_variable_uses_obscript_locals_only_for_legacy_game_paths` and
  `quest_game_mode_local_is_read_on_the_next_tick_and_by_condition_79`); `StartQuest`/`StopQuest` attach/detach the
  script loop consistently. `Begin MenuMode [code]` blocks run in the sibling `obscript_quest_menu_mode_system` and, for object scripts, `obscript_object_menu_mode_system` (an exclusive Update system right after `obscript_object_system` since #7293 `cc18c616d`, `object_menu_mode_blocks_run_in_the_update_schedule` — it had run only by hand on paused frames, so a dialogue ran neither block) (GUI-EVT-006;
  only while the menu registry holds a menu-mode menu, `obscript_more::in_menu_mode` — a block's own code via `menu_mode_block_runs`; the app also calls it by hand on the frames a native page pauses
  the simulation; its own per-quest `menu_mode_elapsed` timer on the quest's cadence, a code-less block runs for any menu —
  NV's `VCG01` stage 36 → 40 rides `Begin MenuMode 1036`); a quest-delay change is logged only when the value changed.
  The 255-script corpus gate in `obscript_quests.rs`
  (`vanilla_oblivion_quest_scripts_execute_and_setstage`, `#[ignore]`d) resolves Oblivion.esm via
  `test_paths::oblivion_esm()`, panics under `BYROREDUX_REQUIRE_GAME_DATA=1` instead of returning green, and runs in
  `.github/workflows/real-data-gates.yml` (#5088 `1377d3463`).
- **A bed sleep is script-visible** (#7834 `9f403bc19`): confirming one queues its hours in `PendingSleep` (what
  *IsPCSleeping* / *GetPCSleepHours* read), and the paused frame (`byroredux/src/menu_stack.rs::run_menu_mode_frame`) runs the quest
  and object MenuMode blocks, then stage results, then the rest clock (`oblivion_rest::step_request`) last;
  `SetPCSleepHours 0` / `WakeUpPC` empties the queue and cancels the sleep
  (`a_confirmed_bed_sleep_reaches_the_menu_mode_blocks_and_can_be_woken_there`). A wait publishes nothing, by design —
  moving the clock ahead of the blocks is the regression.
- **Result scripts** (`obscript_results.rs`, `6db47b0e4`): the compiled streams a FO3/FNV/Oblivion `QUST` stage item and
  a dialogue `INFO` carry inline (`QuestStageLogEntry::result_script`, `result_script_begin`/`_end`).
  `obscript_stage_result_system` (exclusive `Update`, run **twice**: first as `obscript_stage_results_before_quest_ticks` (#7558 `6b7b68a44`), before `obscript_quest_tick_system`, so a
  stage set after last frame's pass applies its result before GameMode reads it, and after the tick and MenuMode
  systems; `f7da2b3d6`, `stage_results_run_before_and_after_the_quest_ticks`) polls the quest journal as
  its own subscriber, shared by both registrations so each result runs once (`OBSCRIPT_STAGE_QUEST_EVENT_SUBSCRIBER`, Dim 2), and runs every stage item whose conditions pass
  (GECK: all of them, not the first) plus the stages they set, up to `MAX_STAGE_SCRIPT_ROUNDS` = 16
  (`a_stage_cycle_is_bounded`); an INFO's Begin/End scripts run with the speaker as implicit reference (for a *spoken* line `obscript_speech_system` runs Begin when the line starts and End when it finishes, `e8fdab51a`; a Say-Once line is marked spoken at that start, not when `say` chooses it, so two same-frame `SayTo`s pick the same line and the second replaces the first, `71d1e9ebb`; the line in flight is a saved `SpeakingLine` component on its speaker (#6944 `2924ce138` — after a load it finishes its remaining seconds silently, then runs End and `SayToDone` once, Begin does not rerun; `PendingScriptedLines` keeps only the voice/conversation requests, and a live load drops the outgoing session's lines first through `discard_outgoing_session_requests`, `cfff182ea`)). Documented
  deviation: the calling script finishes before the stage's items run (the original ran them inside the
  `SetStage` statement). Same decline rules as the other hosts: an `If` whose condition reads a declined getter runs no
  arm. Any new `SCDA` path here is untrusted input (above).
- **Music and video requests left `script_requests.rs`**: `PlayMusic` / `StreamMusic` (`PendingMusic` / `PendingStreamMusic`) and OBSE
  `Get/SetCellMusicType` (`CellMusicTypes`) are consumed by the music controller (`byroredux/src/music/`, `Layer::Script`): a
  `PlayMusic` *replaces* what plays — the vanilla scripts re-issue it every frame to stay queued and `PlayMusic 1NoMusic` cuts the
  cell's music (#6899 `d8654678f`), and a folder-form `MUSC` `FNAM` (the #6438 "nothing plays" fence) now expands to the playable files directly in the folder
  (`music/directive.rs`; an empty folder or a missing file leaves the playing track alone, MUS-SRC-012; Oblivion's `StreamMusic` in combat, for a missing file or in a Default-type place restarts the playing track instead, `MusicController::stream`, #7332 `5f5f14bab`) — `systems/script_requests.rs`
  holds no music or video consumer (it keeps `UseWeapon`, inventory reset, sleep, actor alpha, reload and menu reporting; the case-insensitive name lookup is `name_lookup.rs`'s `get_case_insensitive`). `PlayBink` (`PendingVideos`, string-form command) goes to the app's
  movie player (`video.rs`) and logs nothing to `ScriptRequestLog`; character-creation `PendingMenus` open `chargen.rs`'s page and a bench script's `ShowRecipeMenu` opens the crafting
  page (`crafting::request_category`, `a83e1eb58`).
  Skyrim's Papyrus `MusicType.Add` / `Remove` (no longer a no-op, `fdd2c34a6`) queue onto `PendingMusicTypes`
  (`music_requests.rs`) only for a form `MusicTracks` knows; `MusicController::apply_music_type_requests` keeps one
  request per form, the lowest priority number takes `Layer::Script`, a finished or missing playlist retires its request (a track whose stream dies on a decode error is logged once, listed through `SoundFailures` and not offered again, so the playlist moves on, #7827 `a4b2782b1`),
  and the stack survives cell changes but a save load clears it (`end_session_music`,
  `discard_outgoing_session_requests`; `music_type_requests_follow_priority_and_restore_the_next_eligible_type`,
  `finished_music_type_retires_and_load_clears_the_remaining_requests`).
  ObScript `~` is **unary minus** (the compiler writes `-1` as `1 ~`): `a_tilde_negates_its_operand` (#6905 `ce438eb1a`) — an
  unknown RPN operator that pushes 0 without consuming its operand is the failure shape.
- **Sound commands** (`systems/scripted_sound.rs`, `crates/scripting/src/sound_requests.rs`): `PlaySound` is
  non-locational (GECK) — its request carries `NON_LOCATIONAL_SOURCE` (form 0, never a placement) and plays at the
  `AudioListener` entity, the player body only when none exists (`listener_or_player`; #6226 `f04c3433d`,
  `a_non_locational_play_is_heard_at_the_listener`); `PlaySound3D` and a Papyrus `Sound.Play` keep their source, and a
  record's 2D bit takes the listener too. All script plays use the byte-budgeted voice cache and skip decode on an
  inactive `AudioWorld` (#6281 `41b53ab41`); the audio engine itself is `/audit-audio`.
- **Dispel and expiry** (`magic_effects.rs`, `1ffe8a959`): an ending effect applies no further tick or `Update` block;
  one dispelled before it started is dropped with no Start or Finish; a self-dispel inside its own block keeps `started`
  so the next pass still gives a recovered value back; per-second ticks are clamped to the duration
  (`dispel_cancels_an_effect_before_it_starts`, `dispel_from_start_keeps_the_modifier_eligible_for_cleanup`). Fallout's
  `ShowBarterMenu` is an `EFFECT_COMMANDS` row (0x1173, a discount outside -100..=100 declines) raising
  `PendingBarterMenu` (`edf8ad551`; the barter runtime is `/audit-gameplay`'s).
- **Ledger honesty** (#6190 `7e867cf47`): a command whose value no system, gate or UI reads back declines instead of
  storing it in the saved `ObScriptLedger` and reporting done (`ModDisposition`, `SetQuestObject`,
  `SetItemValue` were removed; `GetTalkedToPC` is written by `apply_selection`; `AddTopic` runs on Oblivion since
  #7844, where Oblivion's known-topics dialogue list reads its `known_topics` set, and still declines on FO3/FNV). The form column broke it for ~40 `Set...` rows (`SetCombatStyle`, `SetCellOwnership`, `SetHardcore`, `SetForceRun` ...): each now points at the one `obscript_more::no_reader` handler, which declines (the command-table census stays intact), and the ledger lost its `forms` column (`FORMAT_MAJOR` 143, #7309 `ed8c4c968`) — a new `Set...` row that stores a value must name its reader or take `no_reader`. Mod-supplied accumulators saturate
  (`ModCrimeGold`/`ModDisposition`, #6187 `50e743a56`). The compiled and source `If`/`ElseIf`/`Else` line forms share one
  `parse_conditional` recursion that enforces `MAX_LEGACY_OBSCRIPT_NESTING` once (#6159 `3c553b7ca`). Same rule since 2026-11: `SendTrespassAlarm` declines
until trespass is routed into the crime runtime (#6511 `baa93fe87`); Oblivion's caller-scoped `GetCrimeGold` / `SetCrimeGold` /
`ModCrimeGold` / `GetGold` honour the calling reference — no caller or the player's own keeps the player path, any other named
actor declines (crime gold) or counts that actor's own `Gold001` (`GetGold`), and an unloaded caller never falls through to the
player (#6510 `a48017e7b`); `MenuMode` reads its per-game codes from the M48 menu registry (`MenuRequest::code`, GUI-EVT-003; it was the retired *MenuCodes* resource until then), so Oblivion answers barter 1008
(#6620 `16d9e18f3`).
- **Object and item scripts** (`obscript_objects.rs`, M47.3 phase 2; live gate `docs/smoke-tests/m47-3-obscript.sh`
  on FNV): a placed reference whose base carries an `SCRI` gets an `ObScriptInstance` at attach; blocks run on the
  events the engine already raises — `GameMode` every frame per loaded scripted reference (not an `UnloadedReferenceStub` / `RemoteSceneActorStub`, #6220; the
  residency question is asked per due instance, #6333 `4f6cac254`), `OnLoad`, `OnDeath`,
  `OnActivate`, the trigger trio, `OnHit`/`OnHitWith`, `OnStartCombat`/`OnCombatEnd`, the package blocks,
  `SayToDone`, the item blocks `OnAdd`/`OnDrop`/`OnEquip`/`OnUnequip`, `OnReset` (a cell's pending reset lives for
  its whole budgeted load — each pass marks the scripted references that appeared since, once each — and the loaders'
  `obscript_state::cell_load_finished` makes the next pass retire it, scriptless or cancelled cells included; #6102
  `2efed9843`; the worldspace persistent CELL's apply job retires it too, #6219 `a99b2f461`, and a save load's own
  reload drops the resets it raised via `discard_pending_cell_resets`, #6238 `078df54e1`,
  `live_load_drain_discards_the_cell_resets_its_reload_raised`), `OnDestructionStageChange`, and
  the scripted-effect blocks in `magic_effects.rs` (an `ActiveEffect` carries its `effect_index`, so `effect_conditions` reads that effect's own CTDA list when a spell lists one MGEF twice, #6941 `f3677b704`). A block written for one reference (`Begin OnTrigger player`)
  runs only for it (`BlockInfo`). **`OnActivate` replaces default processing**: `has_activate_block` feeds
  `default_activation_blocked` (the same gate Papyrus `BlockActivation` uses) and the script's own `Activate`
  queues the native activation — but an `OnActivate` run that declined any command or came back malformed lets the
  default go ahead (a door nothing can open is the failure mode). Block ids (`BLOCK_*` in `obscript_vm.rs`) differ
  between Oblivion and the Fallout pair for 0x1a/0x1b (`OnTriggerActor`/`OnTriggerMob` vs enter/leave) — a block
  read in the wrong game's meaning is the finding. Object locals live in the saved `ScriptVariables` and ride the
  eviction row (#6071, Dim 4). Systems: `obscript_object_system` before `reference_script_event_system` (which drains
  `OnDeathEvent`), `obscript_hit_system`/`obscript_combat_system` after every `HitEvent` producer,
  `obscript_destruction_system` (right after `destruction::self_damage_system`, `54d314395`), the Late `obscript_item_system`; `BYRO_NO_OBSCRIPT_OBJECTS` is the kill switch. New
  saved state (`ObScriptLedger`, the `obscript_state` stores, `magic_effects` — each `register_saved`) is a
  `FORMAT_MAJOR` question for `/audit-save`.
- **Legacy load-order/extender path**: `attach_scpt_script` resolves SCPT via `ScriptRegistry` (logs an error
  when the resource is absent); dialect selection is by *profile row*, pinned by
  `obscript_dialect_follows_the_profile_not_the_game_kind`; source-less FNV/FO3 bytecode is decoded
  structurally (`decode_extender_calls`, only registered xNVSE/xOBSE opcodes) and FO3 must not apply the
  xNVSE table (`source_less_fo3_scpt_does_not_apply_xnvse_opcode_table`). Arguments/bytes obey the SDK caps
  (`MAX_SCRIPT_CALL_BYTES`, `MAX_SCRIPT_STRING_BYTES`, `MAX_LEGACY_OBSCRIPT_NESTING`); the compatibility analysis
  caps findings per script (`MAX_COMPATIBILITY_FINDINGS_PER_SCRIPT`) and retained entries per registry
  (`MAX_COMPATIBILITY_RETAINED_ENTRIES`), logging the first truncation (#6024 `fcead3b9d`).
**Output**: `/tmp/audit/scripting/dim_6.md`

### Dimension 7: Provider / Extender-Compatibility Layer (SKSE, JContainers, StorageUtil, ModEvent seam)
Paths: `crates/scripting/src/{papyrus_provider/**,compatibility.rs,extender_catalog.rs,form_facts.rs,script_sources.rs,json_util.rs,jcontainers.rs,mcm.rs,mcm/**}`, `crates/scripting/src/fragment/{input_events,mod_events,external_events}.rs`, the `skse_*` / `json_util` / `jcontainers` / `mcm*` / `extender_probes` files under `crates/scripting/src/fragment/vm/natives/`, `crates/scripting/tests/extender_compat_e2e.rs`, `byroredux/src/extensions/`, `byroredux/src/{mcm_files,mcm_hotkeys}.rs`, `crates/pex/src/call_sites.rs` (consumer)
First step: `cargo test -p byroredux-scripting -- papyrus_provider compatibility extender_catalog json_util jcontainers mcm fragment::vm`; `cargo test -p byroredux --bin byroredux -- boot::schedule::system_access_declaration_tests`
This layer (~8.8k LOC scripting-side: `papyrus_provider/` + `compatibility.rs`, incl. tests) was a reported coverage gap through 2026-09-14 (only its *seams* were
audited); the figure leaves out the VM-side libraries and the MCM host listed above. Its SDK half (`crates/sdk`:
StorageUtil/JContainers verbs, typed script values, limits, manifests) is `/audit-tooling`; audit here the runtime
that consumes it, and the VM's own JsonUtil store and JContainers heap (separate from the SDK's sandbox container
registry by design).
- **VM extender natives** (no extender binary runs; `docs/engine/extender-catalog.md`): a native answers only from
  engine state or decoded records. A component the engine does not read, or state it does not track, stops the run
  with that reason rather than answering the empty value (`form_facts.rs`; the voice slot and `GetSpellCount` /
  `GetNthSpell` are declared gaps). `extender_catalog.rs` loads `docs/data/extenders/*.tsv` (generated by
  `scripts/extender-catalog.py`); coverage is measured by `extender_catalog::served` and pinned by
  `coverage_counts_are_the_published_ones`: the row's own VM serves it (Papyrus: the checker accepts the declared
  signature; ObScript: the VM has a row for the compiled opcode), or, for a Papyrus row only, the SDK classifies it
  `Native` — an SDK adapter alone does not serve an ObScript command (#7621 `801fa653d`). SKSE / F4SE version probes answer
  per mod from the calls its own scripts make — a mod being its root's loose tier plus mounted archives, winning copies
  only, the same grouping preflight uses (`61c9fdfdf`) — (`probe_answer`, installed by `install_extender_probes` for Skyrim and
  Fallout 4 load orders only), so a native the check accepts but every run then stops on overstates the answer. The
  checker judges by name and receiver kind (a documented over-count). SKSE `ActorBase.SetVoiceType` (Skyrim only; an NPC
  base and a known voice type or None, else the run stops) writes a session override into `ActorBaseTraits` that dialogue
  voice, `GetVoiceType` and `GetIsVoiceType` read; it is not saved, and `install_actor_base_traits` carries it across
  cell loads (`35d08f983`, `skyrim_set_voice_type_updates_the_exact_base_and_the_actors_using_it`).
- **Extender registrations and events**: SKSE key / control / menu registrations are per *object* (every attached
  script with the handler hears them), F4SE key / control ones per script; they are saved
  (`InputEventRegistrations`), a quest stopping does not drop them, and delivery does not wait for menus. SKSE mod
  events are one registration per object and event, saved with the `ModEvent` builders (`ModEventRegistrations`,
  `VmModEventBuilders`); `VmModEventInbox` is transient and capped at `MAX_VM_MOD_EVENTS` = 256. There is one mod-event
  bus: `extension_custom_event_dispatch_system` copies each legacy event to the provider lane and the VM inbox, and
  `send_mod_events` feeds both directly only with no host — a second channel is the regression. F4SE external events
  are never saved and a live load clears them. In `mcm_hotkeys.rs`, `mcm_hotkey_system` stops while a menu pauses the
  game and `extender_input_system` does not; they keep separate key trackers.
- **File-backed mod state** (`json_util.rs`, `jcontainers.rs`; untrusted names and bytes, and it writes to disk):
  `resolve` / `resolve_folder` never leave `SKSE/Plugins/`, JContainers' `resolve_data_path` never leaves `Data/`
  (`names_resolve_inside_the_plugins_folder`), and writes go only to the profile's `moddata` directory
  (`byroredux/src/mcm_files.rs`; durable writes through `core::atomic_file`, #7483 `158e0254d`,
  `production_file_replacement_uses_the_shared_atomic_writer`). `install_json_util` runs on every cell load and must keep
  a store that already serves the profile directory, with its unsaved changes (#7472 `490636c3d`,
  `a_cell_load_keeps_the_json_util_files_a_script_has_changed`). Bounds: `MAX_FILE_BYTES` (4 MiB), `MAX_OPEN_FILES` (256), `MAX_RESIZE` (500),
  `MAX_PATH_INDEX` (`MAX_FILE_BYTES / 5`; `set_path` refuses a larger index whole, before touching the document, #7821
  `e60926072`, `a_path_index_past_the_bound_is_refused_untouched`; the same number bounds the `null` padding a document may hold across nested indices and separate paths, #8054 `5ce18f4cb`, `path_padding_adds_up_across_a_path_and_a_document`), JContainers `MAX_OBJECTS` (262 144),
  `MAX_ARRAY_ITEMS` (2 Mi; `add` / `addFromArray` past it add nothing) and `MAX_DEPTH` (128; `to_json` returns `None`,
  so `writeToFile` writes nothing and `toJSONString` is empty; `deep_copy` walks an explicit stack, #7822 `fd99449cf`,
  `a_deep_chain_copies_without_recursing_and_keeps_its_cycles`, `a_graph_nested_past_the_depth_bound_is_not_written`,
  `jarray_add_from_array_stops_at_the_array_bound`). A profile file that does not read or parse is never replaced
  (`json_fault`, `read_profile_file`, #7751 `5e766dd86`, `a_profile_file_that_does_not_read_is_never_replaced`), and
  a successful JsonUtil write clears the shipped file's read error so only the first save over a broken shipped file is
  special-cased (#7932 `8e64e3c9c`, `a_broken_shipped_file_does_not_block_saves_after_the_first`). Changed JsonUtil files are written after a save commits and discarded by a
  load. `StorageUtilValues`, `JcHeap`, the registration stores above and the hand slots are saved columns
  (`/audit-save` for the format verdicts).
- **MCM host** (`mcm.rs`, `mcm/helper/`, `docs/engine/mcm-host.md`): the engine's own config-base scripts shadow
  SkyUI's and MCM Helper's (Dim 4); `McmHost` is session state, a SkyUI config's settings are its script variables, and
  `mcm_registration_system` raises `OnGameReload` so configs register again after a load. MCM Helper's `config.json`,
  `settings.ini` and `keybinds.json` (and Fallout 4's config folders) are mod bytes; only the profile's own settings
  and bindings files are written (`write_atomically`, mod name through `path_safe`). The cell-load installer keeps
  `McmHelperStore` and `McmHost` while profile directory, plugin names and slots match (`McmInstallation`); a changed
  load order resets both, and a save load goes through `mcm_files::reset_session` (#7476 `89d32b948`,
  `a_cell_load_keeps_registered_mcm_hotkeys_and_the_open_page`). A control or hotkey action runs
  only after the VM has checked its function — whole or not at all — and `RunConsoleCommand` is declined. `mcm::accept`
  (the console and the panel share it) refuses a non-finite slider value and leaves the dialog open, and the console's
  `obscript.cmd` / `anim.var` numbers parse through `parse_finite` — a NaN written to a global or script variable fails
  every later save (#7748 `610f5d670`).
- **Untrusted-input**: preflight/lowering run on `.pex`-derived data and provider manifests. `compatibility`
  caps its script table (`MAX_COMPATIBILITY_SCRIPTS`, `truncated()` must surface); lowering recursion is capped
  (`MAX_PROVIDER_HANDLER_NESTING` = 32 — an `elseif` chain counts its clause index into the depth so lowering and
  the per-dispatch `validate_provider_statements` agree, #5656; `MAX_PROVIDER_FRAGMENT_BARRIERS` = 64 —
  cap-before-descend); a literal `Utility.Wait` is capped at `MAX_PROVIDER_WAIT_SECONDS` (one game day) at
  lowering so a mod cannot park immortal continuations in the bounded 4 096-slot queue, #5657 `05d8d5864` — the
  same bound is shared by the fragment lowerer, the VM and `FragmentExecutionQueue`, #5681 `ef130cd6c` (Dim 2);
  `execute_statements` runs on an explicit cursor stack, not a recursion per executed `If` (#5635 `afa5186a1`,
  20 000 sequential `If`s on a 256 KiB stack; nesting depth is threaded through receiver chains too, and saved
  `Wait` values obey the same cap, #6025); `papyrus_provider_system` groups ModEvent registrations by entity
  once per frame and only when events are pending (#5640 `34a47ba81`). ModEvent runtime (#6018–#6025, `2f4b59041`):
  registrations whose registrant no longer carries a provider program are pruned (entity ids are never
  reclaimed), delivery runs under `MAX_PAPYRUS_MOD_EVENT_DELIVERIES_PER_FRAME` = 1 024 with the rest left queued in
  order, owner FormIDs resolve per entity on demand, and a failing provider call keeps the registrations collected
  before it. A reference's provider `OnInit` runs once, its first-init flag saved in `QuestScriptVariables` under
  the reference FormID (#6017 `0b1f1545f`), and only for references holding a `PapyrusProviderProgram` — every scripted reference raises `OnInitEvent`, VM and ObScript attaches included (#7312 `00fcad383`, `the_on_init_flag_is_kept_only_for_references_with_a_program`). Value sizes
  obey `MAX_SCRIPT_ARRAY_ELEMENTS`/`MAX_SCRIPT_CALL_BYTES`/`MAX_PENDING_PAPYRUS_MOD_EVENTS` (256) /
  `MAX_PAPYRUS_MOD_EVENT_REGISTRATIONS` (4 096). `execute.rs` has
  `unreachable!` arms guarded by "validated …" invariants — each must be truly established by lowering.
  The `catching_panics` net (#3948) wraps the translate/lower path; check whether runtime execution in
  `papyrus_provider_system` has any equivalent (none found 2026-10-20: no `catch_unwind` under `papyrus_provider/`, nor around the VM's run in `fragment/vm/interp.rs` — only the VM's ahead-of-time checks joined the net, #6000;
  re-checked 2026-11-30).
- **Decline-on-unmodeled at the seam**: a provider call that cannot be typed declines the whole fragment/
  handler (`lower_provider_call` errors → `None`), it never lowers a prefix and silently drops the tail — nor
  lowers a script's provider handlers while leaving its other handlers inert (`MixedScript`, #6021, Dim 1); a
  `PapyrusProviderRuntime::default()` with a non-empty catalog but `callback: None` is not servable (Dim 1).
- **Continuation persistence**: `PapyrusProviderContinuationQueue` and `FragmentExecutionQueue` are saved
  resources; continuations must stay principal-owned and typed (no raw closures or process-local handles).
  Locals holding `ScriptValue::Entity(EntityRef)` are session-scoped (`world_generation`) — they are dropped
  after load by `drop_entity_bound_continuations` (#4139; `/audit-save` Dim 5 owns the ordering); any new
  saved shape here is a `FORMAT_MAJOR` question (`/audit-save` Dim 2).
- **Lock/access**: `papyrus_provider_system` and `legacy_obscript_load_order_system` declare what they acquire
  (the schedule tests scan bodies to 3 call hops), and so does the custom-event adapter
  (`extension_custom_event_dispatch_declares_its_snapshot_queues_and_commands`, #7480 `1223ccccb`); `extension_*` adapters run before `event_cleanup_system`
  (`extension_event_adapters_run_before_transient_cleanup`). Any new SDK-state exposure that nests a resource
  lock against `QuestStageState`/`Inventory`/etc. is a Dim 2-class finding. `sdk_input_action` (`extensions/mod.rs`) returns `Option`: the engine's
  `CastSpell`/`NextSpell`/`PreviousSpell`/`Wait` actions have no row in the host contract's `input-action` enum, so they never reach an extension (a new
  `InputAction` variant needs an arm there or an explicit `None`).
- **Provider resolvers/callbacks** (`set_papyrus_provider_{runtime,entity_resolver,form_resolver,
  mod_event_publisher}`, `set_extension_script_function_invoker`, `set_legacy_obscript_content_catalog`) are
  installed by boot/extension setup; an uninstalled resolver must degrade to a decline, not a panic.
- Census/instrument: `crates/scripting/examples/extender_preflight.rs`; docs: `feature-matrix.md`/ROADMAP M47.2
  rows must acknowledge this layer (SCR-ORCH-2026-09-06-01).
**Output**: `/tmp/audit/scripting/dim_7.md`

## Phase 3: Merge

Combine `/tmp/audit/scripting/dim_*.md` into `docs/audits/AUDIT_SCRIPTING_<TODAY>.md`: **Executive Summary**
(shipped vs deferred; findings by severity; **untrusted-input verdict** for the runtime-side decoders —
`SCDA`, provider manifests, the mod JSON / INI files of Dim 7 — must be NO panic/OOB/OOM/overflow; frontends' verdict lives in the newest
`AUDIT_PAPYRUS_*`) · **Decline-Invariant Audit** (every recognizer/composer/effect decline point ×
verified-conservative vs leaks-a-partial-lowering) · **Runtime Lifecycle Matrix** (marker drain coverage;
two-phase lock-drop per system; cascade bound; edge-trigger seed; CTDA OR-precedence; journal subscribers) ·
**Findings** (CRITICAL first, deduplicated) · **Future-Phase Readiness** (invariants pinned for ObScript
phase 2, alias follow-ups). Dedup ownership: marker-drain coverage = Dim 3 (pointers from others);
`translate_pex` clean-`None` = Dim 1 (pointer from Dim 4); half-extent convention = Dim 4; cinematic router/
gate agreement = Dim 5 (pointer from Dim 3).

## Phase 4: Cleanup

`rm -rf /tmp/audit/scripting`; tell the user the report is ready; suggest
`/audit-publish docs/audits/AUDIT_SCRIPTING_<TODAY>.md` (domain label `scripting`; add `quests` for
QUST/alias findings and the matching `game:*` for one title's scripts).
