# NPC Spawn → AI Package Execution

Fourth in the cross-cutting series alongside [Pipeline Overview](pipeline-overview.md),
[Exterior Grid Streaming](exterior-grid-streaming.md), and
[Save/Load Round-Trip](save-load-roundtrip.md). This one traces an NPC_
record from cell-load spawn through AI package selection to an actor
actually running behavior — and it's the most incomplete of the four.
Say that up front rather than let the prose imply otherwise: of the
~17-value FO3/FNV package-procedure enum, **ten procedures execute
something at runtime** (the seven locomotion procedures, plus Eat/Sleep
from M42, Dialogue from #5367's greeting work, and the graph-locomotion
and console-walk systems registered beside them). This doc documents
what's real, not what's planned.

> **Currency note.** Verified against the tree as of 2026-07-15. One
> stale comment found and fixed: `boot/`'s inline comment gating
> `BYRO_SANDBOX_SIT` (and its runtime log message) still describes the
> M42.0 float bug — "actors will float above seats until the sit-enter
> transition lands" — but that transition landed in M42.1
> (`c5dcad97`, 2026-07-12); `systems/sandbox.rs`'s own module doc
> already describes the fix correctly. Also fixed: ROADMAP.md's Known
> Issues list still carried `PACK records have stubs only — no
> evaluator (#446, M42)` as an open item, contradicting its own M42 row
> three sections above, which documents #446 as closed.
>
> **Update, same day (M42.3).** Wander (procedure type 5) now has a
> runtime too — §6 below. This is the engine's first NPC locomotion of
> any kind (Sandbox never needed one; it teleports onto a seat), and the
> pattern it establishes is the seam future procedures (Follow, Travel,
> Patrol, Guard, …) build on.
>
> **Update (M42.4, 2026-07-16).** Travel (procedure type 6) now has a
> runtime too — §7 below. It's the second consumer of Wander's
> locomotion primitive (extracted into a shared `step_toward` helper
> rather than duplicated) and the first procedure to attempt resolving a
> PLDT target to a real live entity's position instead of only ever
> approximating with the actor's own spawn position.
>
> **Update (M42.5, 2026-07-16).** Follow (procedure type 1) now has a
> runtime too — §8 below. It required decoding `PTDT` for the first time
> in this codebase (previously 0% parsed) and is the first procedure to
> track a *live* target position every tick rather than a frozen
> destination or hash-picked point.
>
> **Update (M42.6, 2026-07-16).** Escort (procedure type 2) now has a
> runtime too — §9 below. It's the first M42 procedure needing **no new
> sub-record decode work** — it combines `PTDT` (from Follow) and `PLDT`
> (from Travel) onto one component, running a two-phase collect-then-lead
> state machine over the same `step_toward` primitive.
>
> **Update (M42.7 + M42.8, 2026-07-16).** Guard (type 14) and Patrol (type
> 13) now have runtimes too — §10 and §11 below. Guard needs only `PLDT`,
> and never reaches a terminal state (it holds a post indefinitely,
> returning if displaced). Patrol runs no algorithm of its own at all — no
> patrol-route data is decoded anywhere in this codebase, so v0 Patrol
> calls `wander_system`'s shared oscillating-walk core directly rather
> than duplicating it under a new name.
>
> **Scope note added 2026-08-19 — this whole doc is FO3/FNV-only.** Every
> section below reads `PackRecord`'s flat `procedure_type`/`schedule`/
> `location`/`target` fields — the shape FO3/FNV/Oblivion(-probably, see
> [PACKAL](packal.md) §3) packages use. Skyrim+ packages are
> tree/template-shaped (`procedures`/`package_template_form_id`/
> `data_inputs`) and were **entirely invisible** to `AmbientBehavior::
> from_package` until [PACKAL](packal.md)'s first slice (2026-08-19) added
> a shape-fallback branch for Sandbox specifically — real data: 722 of
> 2,052 `Skyrim.esm` NPCs now resolve a Sandbox radius, 0 before. The
> package scan (`package_flags::scan_with_flags`) + `PackRecord::is_*`/`PROCEDURE_*` machinery this doc
> describes is unchanged and still FO3/FNV-only; PACKAL is a separate
> fallback path in the same function, not a rewrite of anything here.
> (`active_package_is_*` is a different, unrelated thing: the seven
> per-procedure wrapper selectors #2031 made redundant — see §4.)

> **Update (M42.10/M42.11, 2026-09-18).** The per-procedure opt-in gates
> described throughout this document (and in every "opt-in via `BYRO_*`"
> note below) are **gone**: sandbox seat and the six locomotion
> procedures register unconditionally in the exclusive PostUpdate lane
> behind a single `BYRO_NO_AI_LOCOMOTION=1` kill-switch, and walking
> NPCs are now the default observable behavior in any cell whose
> residents carry walk-class packages. Three pieces landed together:
> authored **walk cycles** (per-game archive-verified clips — FNV/FO3
> `mtforward.kf` male/female/child, Oblivion `handtohandforward.kf`,
> creature `<dir>forward.kf`, Skyrim `1hm_walkforward.hkx` via the HKX
> path with COM bound as accum root) swapped in per actor by
> `npc_walk_animation_system` while the actor displaces; **physics-
> backed steps** (`locomotion::step_toward` drives the XZ move through
> Rapier's KCC with `filter_groups` masking the actor's own bone
> colliders, autostep, 64 BU ground snap, and a drop-clamped airborne
> fallback); and **authored stride speed** (M42.11: each actor's
> `WalkSpeed` derives from its clip's accumulation-root travel instead
> of a fixed 100 u/s). Wander/Patrol re-pick a deterministic target
> after 2.5 s of continuous blocking instead of grinding into
> architecture. Verified live on FNV `CampMcTermInt01`: monorail Travel
> troopers walked 316/203 units in 30 s while the player walked grounded
> under byro-dbg input control in the same session.

## 1. Spawn trigger: NPC_ vs. static

`cell_loader::references::load_references` (`byroredux/src/cell_loader/references/mod.rs:92`)
checks each REFR against the NPC index **before** the statics index —
deliberately: NPC_ records are *also* indexed as statics (they carry a
MODL body-mesh path), so if the statics check ran first every actor
would render as a single unskinned static mesh instead of dispatching
to actor spawn. A pre-fix regression test name preserves the symptom:
"61 statics hits, 0 NPCs spawned" for a 31-NPC test cell.

Dispatch branches on FaceGen strategy: `game.has_runtime_facegen_recipe()`
→ `NpcSpawnJob::runtime` (`byroredux/src/npc_spawn/resumable/`, FO3/FNV
— morphs computed at load time); `game.uses_prebaked_facegen()` →
`NpcSpawnJob::prebaked` (same module, Skyrim+ —
resolves a pre-baked FaceGen NIF by plugin+FormID).

## 2. What spawn produces

T-pose humanoid + skeleton + body/hand meshes + head mesh + FaceGen
morphs (via `byroredux_facegen::apply_morphs`, kf-era games only) —
confirmed current against README's "State" section, no drift found
there. Components stamped on the placement root: `Name`,
`FactionRanks`, `ActorValues` (via CHARAL's `derive_npc_actor_values` —
see [CHARAL](charal.md)), `CharacterLevel`/`Background`/`Perks`,
`Inventory` + `EquipmentSlots`, `AnimationPlayer` (idle clip, kf-era
only) — and, when the actor's packages include a Sandbox-, Wander-,
Travel-, Follow-, Escort-, Guard-, or Patrol-type entry,
`SandboxBehavior`, `WanderBehavior`, `TravelBehavior`, `FollowBehavior`,
`EscortBehavior`, `GuardBehavior`, or `PatrolBehavior` respectively (§4).

## 3. PACK record parsing

`crates/plugin/src/esm/records/dispatch_misc_gameplay_a.rs` dispatches `b"PACK"` groups
to `parse_pack` (`crates/plugin/src/esm/records/misc/pack.rs:178`),
populating `EsmIndex.packages: HashMap<u32, PackRecord>`. `PackRecord`
(`pack.rs`) decodes four sub-records: `PKDT` (flags +
`procedure_type`, a **single byte** — a pre-#446 bug had read this as a
polluted `u32`), `PSDT` (`PackSchedule { start_hour, start_minute, duration_minutes, days, date }` —
hours on FO3/FNV/Oblivion, minutes on the 12-byte Skyrim+ layout, #6210; `days` and the Oblivion-only day-of-month `date` are tested against the game calendar, #6079/#6257),
`PLDT` (`PackLocation { location_type, target, radius }` — only 3
of the location-type variants carry a resolvable FormID), and `PTDT`
(`PackTarget { target_type, target, count_or_distance }`, M42.5 — only 2
of the 4 target-type variants carry a resolvable FormID). `PTD2` (a
second target) is parsed (`PackRecord::target2`) and only UseWeapon
reads it (the thing to shoot); Escort-someone-to-someone's second target
is unused — Escort's own v0 runtime (§9) only ever escorts one actor.
`NpcRecord.ai_packages: Vec<u32>`
(`crates/plugin/src/esm/records/actor/npc.rs:237`, from `PKID`
sub-records) holds the NPC's package list in priority order.

## 4. Package selection: narrower than "priority stack" suggests

The package scan (`scan_with_flags` in `npc_spawn/package_flags.rs`, the
one selector since #7699 removed `PackRecord::active_package`) picks the
**first** package in priority order whose `PSDT` schedule covers a given
hour (no `PSDT` = always eligible) **and whose `CTDA` conditions pass** —
that's the selection logic as of M42.2, plus the three `PKDT` flags. Package conditions *are* now evaluated
(they were not before 2026-07-15): `parse_pack` captures the flat CTDA
list onto `PackRecord.conditions`, and the selector takes a
caller-supplied `condition_met` predicate that the spawn site fills
with the M47.1 evaluator (`byroredux_scripting::condition::evaluate`).
The predicate lives at the caller because `scripting` depends on
`plugin`, not the reverse — the plugin crate carries the conditions but
can't reach the evaluator. **Fail-open on unimplemented functions:**
the M47.1 catalog covers 125 of Bethesda's ~300 condition functions, so
if any condition in a package's list references an out-of-catalog
function, `package_conditions_pass` (`npc_spawn/ai_package.rs`) treats the whole
list as passing rather than let an unevaluable `Func == 1` silently
resolve to `0.0 == 1` (false) and drop a package the engine can't
reason about. Only lists whose every function is implemented gate for
real — honoring the common `GetIsID` / `GetActorValue` /
`GetFactionRank` / `GetStage` cases without regressing the rest.

Fallout 4's Encounter Manager sleep package (`EMSystemLinkToSleepPackage`, `00066513`) shows the cost of the
fail-open. Its conditions are `HasLinkedRef(0x66510) == 1`, `HasLinkedRef(0x2C967) == 0` and
`GetVMScriptVariable("EMSystemTurfScript", "::EncounterActive_var") == 0` run on the reference linked under
`0x1812F6`. Only placements the Encounter Manager linked pass the first term (734 of `Fallout4.esm`'s 7,615 `ACHR`;
719 of them also carry the turf link), but with 362 uncatalogued the term was unreadable, so every actor whose package
list reached it won a package its tree declines (`Sit` has no runtime, AIP-TREE-004) and installed nothing, whatever
the list held behind it: the Shamrock raiders and molerats were on it. `HasLinkedRef` (362, Skyrim and
later) is now catalogued, read from the placement's `XLKR` pairs and a script's `SetLinkedRef`
(`byroredux_scripting::linked_ref`), so the term refutes the package for an unlinked actor and it falls through
(`ShamrockTaphouse01`: no actor wins it now, eleven take `DefaultMasterPackage`, whose Sandbox forbids sitting and so still installs nothing, and a Protectron its own pod package; `AndrewStation01`, whose placements carry the link, still gives it to four).
A `HasLinkedRef` run on package data stays unreadable (`RunOn::PackageData` resolves to nothing, so it would read false
and refute eight vanilla packages that author `== 0` there).

The third term reads too now. Fallout 4's 660 is `GetVMScriptVariable(script, variable)` on the **Run-On** reference
(catalogued as `GetVMScriptVariableByScript`: Skyrim's 630 names the reference in `param_1`, and Skyrim authors 660 as
`EPTemperingItemHasKeyword`), and a Run-On *Linked Reference* resolves the subject's link under the keyword in `param_3`
(`byroredux_scripting::linked_entity`; the plugin remaps that keyword to load-order space). The variable is read where
Skyrim's is, from the entity's `ScriptVariables` or the VM's saved reference-script variables, by name alone, so the
`CIS1` script name is not consulted. On `AndrewStation01` the turf is a loaded entity, `EncounterActive_var` reads 0,
and `pack.ambient` shows the four linked sleepers' sleep package as `conditions pass (modelled)`. The same function
gates 26 other vanilla packages, 16 of them on the Workshop settler flags (`workshopnpcscript::bIsGuard_var`,
`bIsWorker_var`, `bNewSettler_var`): the engine runs no Workshop script, so those read 0 until something writes them, and a package that
needs `== 1` is refuted where the fail-open used to select it.

A `Sit` leaf installs the Eat runtime (AIP-TREE-004): the actor walks to the furniture its `Target` input names and
takes that piece's sit marker, the Travel-to-furniture rule applied to a leaf whose whole job is the seat. The target
is a placed reference, or the actor's own link under a keyword (below); a quest alias, an object type or the actor itself
has no reference to walk to, so the leaf declines as `unresolved-input`. `UseIdleMarker` stays `no-runtime`. Skyrim's
`SitTarget` template (`Sit`, `Wait`) was 138 NPC package edges across 100 packages that declined whole; 296 of the 341
`Sit` targets in `Skyrim.esm` name a reference (every one authors a distance of 0, so the seat search keeps its default
radius). In `RiftenHaelgasBunkhouse` Haelga now walks to her chair and sits on `chair_leftenter.hkx` under
`RiftenHaelgaWork0x0` (`pack.ambient` reads `installs`, the log line is `[m42] eat npc=… seated at furn=…`, her
`AnimationPlayer` is parked on the clip's last frame).

**Near Linked Reference carries its keyword.** From Skyrim on, a `PLDT` of type 6 holds the link's KYWD (xEdit `wbPLDT`
`{6} 'Keyword'`; 175 of Skyrim's 244 type-6 locations and most of Fallout 4's name one, while FO3's 59 and FNV's 238 all
author 0). The plugin decodes it as `PackLocationTarget::LinkedReference(keyword)`, remapped to load-order space, where
it used to be kept raw in `Other` and ignored; a `Sit` leaf's Linked Reference target is the same keyword. The anchor is
`EatSleepLocation::NearLinkedReference(keyword)`: a keyword names that link exactly, through the keyword-aware lookup
conditions and scripts use (`byroredux_scripting::linked_ref`, so a script's `SetLinkedRef` wins over the authored
edge), and `0` keeps the registry's older rule, the unkeyworded link else the first, which is all FO3 and FNV author.
A keyword the actor has no link under stays unresolved and is retried, never answered with another link. The Travel
leaf installs for such a location too (the flat Travel already resolved its linked anchor each tick). In
`MarkarthWizardsQuarters03`, `dunMarkarthWizard_GuardsStayAtLinkedRef` was `Travel unresolved-input`; the four guards
now each walk 110-125 units to their own link's position and stop. Install census (`real_*_esm_package_install_counts`,
`PKID`-referenced packages, 2026-12-22): Skyrim 2,061 of 2,315 (1,909 after #7736), FO4 662 of 723 (506), FNV unchanged at
1,907 of 1,966.

On Fallout 4's `AndrewStation01` the four Encounter Manager sleepers now install the package (`NearLinkedReference(0x66510)`)
and walk to their link target (they were placed 45-246 units from it). With the `FURN` positions decoded (AIP-SEAT-007,
[below](#fallout-4-and-starfield-furn-positions)) and a Fallout 4 sit-enter clip ([below](#fallout-4-sit-enter-clip)),
each now takes a chair (`[m42] eat npc=… seated`, all four, 2026-12-22) and holds the seated pose; nothing lies down.
The lying-down clips now exist ([below](#fallout-4-lying-down-enter-clips)) but these four never reach one: the package's
leaves are Sit, Sit, Wait and Eat, with no Sleep leaf, so what keeps them from sleeping is the furniture state of the
behaviour graph (AIP-SIT-003) and the `Eat` leaf, which tests 612 `GetNumericPackageData` and so needs the package's own
data inputs.

Selection (`select_active_package`, `npc_spawn/ai_package.rs`) runs at spawn
and again from `ambient_ai_package_system`, once per in-game minute and on
`EvaluatePackage`. That pass leaves out actors that cannot or must not switch,
among them the one the player is talking to, which the travel system also
holds where it stands until the conversation closes (#7852): a New Vegas
force-greet line removes its own script package, and the actor's next one
walked it out through the door. Of
the FO3/FNV procedure enum's values, only `PROCEDURE_SANDBOX = 12`
(`pack.rs`), `PROCEDURE_WANDER = 5` (`pack.rs`, M42.3),
`PROCEDURE_TRAVEL = 6` (`pack.rs`, M42.4), `PROCEDURE_FOLLOW = 1`
(`pack.rs`, M42.5), `PROCEDURE_ESCORT = 2` (`pack.rs`, M42.6),
`PROCEDURE_GUARD = 14` (`pack.rs`, M42.7), `PROCEDURE_PATROL = 13`
(`pack.rs`, M42.8), `PROCEDURE_EAT = 3` and `PROCEDURE_SLEEP = 4`
(`00f580e09`, dispatched into `eat_sleep_system`), and
`PROCEDURE_DIALOGUE = 15` (#5367 Phase F, the force-greet bridge —
modeled player-targeted Conversations only, #5376) and
`PROCEDURE_FLEE_NOT_COMBAT = 10` (`flee_package_system`) and
`PROCEDURE_USE_WEAPON = 16` (`use_weapon_package_system`) have a name and a
consumer, as do `PROCEDURE_ACCOMPANY = 7` (it runs on the Follow runtime),
`PROCEDURE_AMBUSH = 9` (Guard's runtime plus a hostility gate) and
`PROCEDURE_USE_ITEM_AT = 8` (Eat's walk-and-sit runtime) and
`PROCEDURE_FIND = 0` (`find_package_system`); the one other, CastMagic (11),
is captured as a raw integer and dispatched nowhere - no FO3/FNV package uses
it, so there is nothing to run. The per-procedure
`active_package_is_*` / `active_*_location` / `active_*_target` selectors
this section used to describe are gone: #2031 collapsed the spawn path onto
a single package-scan resolve whose winner goes to
`AmbientBehavior::from_package`, and #3042 deleted the unreachable
wrappers. Since an NPC's active package is always a single winning
`PackRecord`, the seven `PackRecord::is_*` checks are naturally mutually
exclusive per actor with no extra guard logic needed
(`a_package_is_exactly_one_procedure_class` in `pack.rs` pins it).

## 5. Sandbox seating

Wired at `npc_spawn/ai_package.rs`: one package-scan resolve
(`crates/plugin/src/esm/records/misc/pack.rs`) picks the winning
`PackRecord`, `PackRecord::is_sandbox()` routes it to
`AmbientBehavior::from_package`'s Sandbox arm, which inserts
`SandboxBehavior { search_radius }`
(`crates/core/src/ecs/components/sandbox.rs`) using the active
package's authored `PLDT.radius` when present. (The per-procedure
sandbox selectors this section used to describe were replaced by that
single resolve in #2031 and deleted in #3042.) At runtime,
`sandbox_seat_system` (`byroredux/src/systems/sandbox.rs`) — **live by
default since M42.10** (`BYRO_NO_AI_LOCOMOTION=1` opts out;
`byroredux/src/boot/schedule/post_update.rs`) —
finds the nearest unreserved `Furniture` sit marker within radius,
snaps the placement-root `Transform` onto it, and swaps
`AnimationPlayer` onto a sit-**enter** clip.
**Every** sit marker on a furniture is its own reservable seat, keyed
`(furniture entity, marker index)` (M42.2 seat-polish) — a multi-seat
piece (counter / bench / multi-chair table authored as one FURN with
several `BSFurnitureMarker` positions) seats one actor per marker; before
this the reservation was keyed by furniture entity alone and a six-stool
counter seated exactly one NPC. The seat pose comes from the sit-enter
clip (`sandbox_sit_enter_kf_path`, `npc_spawn/anim_clips.rs` — FNV/FO3
`chairskirt_leftenter.kf`, Oblivion `chair_leftenter.kf`, Skyrim `chair_leftenter.hkx` decoded by
`asset_provider::load_skyrim_sit_clip`, FO4 `chair\neutral\enterfromstand.hkx` by `load_fallout4_sit_clip`; FO76 and
Starfield none yet), parked at its **final frame**
(`local_time = duration`, `playing = false`). A sleeper on a Fallout 4 bed parks a lying-down enter clip instead
([below](#fallout-4-lying-down-enter-clips)); every other sleeper keeps the sit clip.

That last detail is the M42.1 fix worth calling out explicitly: the
generic `dynamicidle_*` sit **loop** clips carry no `Bip01`/`Pelvis`/
`NonAccum` channel — they fold the limbs but never lower the body, so
an actor floated ~90 units above the seat (M42.0). FNV's sit-**enter**
transition clips do drive the accum root down onto the seat, and their
final frame is a complete grounded pose — so M42.1 holds that frame
instead of switching to the loop, and no walk-up/transition handling is
needed. Full detail and v0-scope caveats (nearest-chair-only, no
scoring/scheduling/wander/ownership, one enter clip for all sit
markers) live in `systems/sandbox.rs`'s module doc.

Search *center* is the actor's own position (its `EditorPlacement` for a
Near Editor Location package, #7262), not a resolved `PLDT` target
reference — a same-day investigation
(2026-07-14, see `SandboxBehavior`'s doc comment and `npc_spawn/ai_package.rs`)
found only ~12% of vanilla FNV `NearReference`-type packages resolve to
anything spawnable, so FormID-based center resolution isn't planned as
a near-term follow-up.

### Marker and clip evidence

The data behind the [AI Packages Completion PRD](../prd/ai-packages-completion.md)'s
AIP-SEAT-002 and AIP-SIT-002.

**Legacy marker refs** (`crates/nif/examples/furniture_marker_census.rs`,
positions per `position_ref_1`, 2026-11-19). Oblivion's 75 furniture NIFs use
only 1–4 and 11–14; FO3's 106 and FNV's 134 also use 15–23, plus 26 in FNV.
The NIFs that author the higher refs:

| Ref | Authored by (vanilla NIF names) |
|---:|---|
| 15 | FO3 `stool01`, `dinerstool01`; FNV `nv_blackjacktablegambler` (four positions) |
| 16 | `tlpodchair01` (the Tranquility Lounger pod chair), `mq04tranquilitypod01` |
| 17 | `floorsitmarker`; FO3 `benchsuburban02clean` |
| 18 | `restrainedsitmarker`; FO3 `benchsuburban02clean` |
| 19 | `wallmarker`, the Pitt `dlcpittweldingmark*`; FO3 `benchsuburban02clean` |
| 20 | `subcouchdirty01`, `childbarmarker` |
| 21, 23, 26 | only their own `markers\furnituremarkerNN.nif` (no vanilla furniture NIF uses them) |
| 22 | `useclosedwallterminalmarker`, `anvil01`, `warmupnearfire`, `floorworkmarker`, `cookingstove`, `nv_grindingwheel`, `blackboardmarker`, `nv_blackjacktabledealer` |

Refs 19 and 22 are authored by markers whose names read as wall and
standing-work positions, not seats, while every ref above 10 resolves to Sit,
so a Sandbox actor can be seated at a terminal, an anvil or a stove. The
suburban bench authors 17, 18 and 19 for three positions of one piece, so a
ref is not a seat *kind* on its own. The names are evidence, not a source for
what a ref means.

**Skyrim sit-enter clip** (archive scan of `Skyrim - Animations.bsa`,
2026-11-19, the `hkx` crate's `root_travel` example). SE ships
`meshes\actors\character\animations\male\chair_leftenter.hkx`, with
`female\` twins, `chair_rightenter`, `chair_frontentervar1` and the child
`chair_enterchild*` clips. In the male left-enter clip `NPC COM` drops from
69.08 to 39.00 over 1.77 s, and 39.00 is the seated height of the loop
`chair_idlebasevar2.hkx` (38.97), so the clip ends on the pose it hands to and
the behaviour graph's furniture state is not needed. A Skyrim sit marker sits
32-34 units above the furniture origin (the seat height). Putting the root on
the marker hung the pelvis that far over the cushion, so the root goes to the
furniture's floor for a Sit marker that carries a heading
(`seat_world_transform`).

#### Fallout 4 sit-enter clip

Fallout 4's human race names its chair animations in the Furniture-role subgraph for `AnimFurnChairSitAnims`
(`Actors\Character\Animations\Furniture\Chair\Neutral`, with `Female`, `Depressed`, `Elderly` and `Kellog` variants
by actor keyword). Its enter takes are in `Fallout4 - Animations.ba2`: `enterfromstand`, `frontenterfromwalk`,
`leftenterfromwalk` and `rearenterfromwalk` (archive scan and the `hkx` crate's `root_travel` example, 2026-12-22).
`SandboxSitClip` holds `chair\neutral\enterfromstand.hkx` (`asset_provider::load_fallout4_sit_clip`, resolved inside
`load_sit_clip`, which stays the one per-game lookup, AIP-SIT-004):

- 3.50 s, 95 tracks over the 95-bone `characterassets\skeleton.hkx`; `COM` drops 69.08 to 36.26. The three walk-in takes
  end at 36.26, 36.18 and 36.26, so the seated pose does not depend on the approach.
- Its last frame is the seated idle: against the first frame of `posea_idle1.hkx` no bone differs by more than 2.0 degrees
  (thigh 1.98, pelvis 1.90; the `Camera` helper's translation is 8.3 units off).
- Unlike Skyrim's clip it has a Havok reference frame: the entry's 53.1-unit step and half turn ride on the `Root` bone,
  which `convert_hkx_clip` binds as the accumulation root, so the held frame stays on the marker instead of 53 units past
  it. The male take serves both genders, as in Skyrim.

A parked `AnimationPlayer` alone did not seat a Fallout 4 actor. Its behaviour graph keeps an `AnimationStack` on the
actor, applied after every player, so the raider was snapped onto the chair and stood in it (legs through the seat). The
seat now pauses the graph of an actor it holds (`pause_graph_for_seat`): the graph's stack is dropped, its clock stops,
the lazy-clip restart and the `moveStart`/`moveStop` events of `graph_locomotion_system` leave it alone, and
`object_graph_step_system` starts it again, from its state, when the seat lets go. Both of those paths had restarted the
graph over the held pose in the first live run. This is AIP-SIT-002's "furniture-enter HKX clip"; the graph's own
furniture state (AIP-SIT-003) stays open. The same clip seats a `Sleep` marker, as the Skyrim and legacy clips do,
unless the bed has a lying-down clip of its own (next section).

#### Fallout 4 lying-down enter clips

The human race's Furniture-role subgraph maps `AnimFurnBedAnims` to `Furniture\SleepBed\Neutral` and
`AnimFurnFloorBedAnims` to `Furniture\FloorBed\Neutral` (`HumanRaceSubGraphData`, read from `Fallout4.esm`). 43 of
Fallout 4's `FURN` records carry the first keyword and 10 the second, all 53 flagged `Is Sleep Furniture` and none
both (measured 2026-12-23); the other 55 beds (cryo pods, hospital beds, ambush and creature sleeping places) name
neither and keep the sit clip. Each directory ships `leftenterfromstand`, `rightenterfromstand`, the same pair of exits
and the `posea_idle1` lying loop (`Fallout4 - Animations.ba2`); there are no walk-in variants, and
`enterfromstand` is the take that starts where a placed actor stands.

- **The held frame is the lying idle.** `NPC COM` drops 69.08 to 52.49 on a bed (8.33 s) and to 18.96 on a floor
  mattress (9.50 s), the heights of the two `posea_idle1` loops, so the mattress height is in the clip and the root
  stays on the marker. On the 73 body bones the last frame matches the idle's first frame within 0.06 degrees for
  `SleepBed\rightenterfromstand` and `FloorBed\leftenterfromstand`, which are the two held
  (`asset_provider::load_fallout4_sleep_clips`); the other side of each ends in the same pose (at most 3.8 and
  5.3 degrees, in the arms and fingers), so the side only says where the actor starts. Like the chair take, the clip's Havok
  reference frame (a 79- and 66-unit step onto the mattress) rides on `Root`, which `convert_hkx_clip` binds as the
  accumulation root.
- **The bed class is stamped, not read from the game.** `EsmIndex::authored_sleep_surface` resolves the keyword to a
  `SleepSurface` (`Bed`, `Floor`) on the placed furniture, beside the markers `stamp_authored_furniture` already
  stamps; `SleepEnterClips` (resolved by `load_sleep_clips` beside `load_sit_clip`, so the per-game lookup stays at the
  asset boundary, AIP-SIT-004) holds one clip per surface. `systems::sandbox::seat_clip` is the one choice shared by
  the Eat/Sleep seat path and the streamed-cell restore: a sleeper takes its bed's clip, else the sit clip.
- **Live check (2026-12-23).** In `CabotHouse01` a sleeper on a raised bed lies along the bed on the mattress,
  `anim.pose` `clip 1 ... time 8.333 (held)`; in `DmndPembrokesHouse01` one on a floor mattress lies along it on his
  side, `clip 2 ... time 9.500 (held)`.

**Which leaf of a tree runs: lead-ins (2026-12-23).** The `Sleep` template (Fallout 4 `0x2F75`, Skyrim `0x19717`,
Starfield's `Sleep`) is `Sequence[Travel, LockDoors, Simultaneous[Find, Sandbox], Sleep]`. The CK says a Simultaneous
branch ends when any child ends and that Find is paired with a "natural looking" procedure so the actor looks busy
while it looks, so the Sandbox only fills the time the Find takes and the sequence goes on to Sleep. `tree_decision`
used to run a tree's Sandbox leaf before every other, so these packages installed as Sandbox and an ordinary night
sleeper never reached a bed (64 Fallout 4 packages, 133 placed-actor package references). The `PRCB` child counts that follow each branch
`ANAM` give the tree's shape, and `parse_skyrim_procedures` keeps one fact of it on each leaf, `PackProcedure::lead_in`:
an enclosing Sequence has a sibling after the child the leaf sits in. `leaf_order` tries the leaves that close their
sequences first (Sandbox, then Patrol, then the rest, each in tree order, as before) and the lead-ins after them, so a
lead-in is the fallback when no closing leaf installs. A tree whose shape is not authored has no lead-ins and keeps the
old order, and so does the shared `Travel -> UnlockDoors -> Sandbox` template, which ends in its Sandbox.

A Sleep or Eat leaf names what to use (an `ObjectList` the Find leaf filled, or the `TargetSelector` it looked for), not
where to look, so it searches where that Find leaf does (`found_by_location`): the whole cell for the Sleep template's
`In Cell` location, where the leaf alone left the default radius around the actor.

Static census of the vanilla masters (leaf conditions ignored, so an upper bound): the chosen leaf changes for 852
Skyrim packages (1,341 package references: Sandbox to Sleep 711, Sandbox to Eat 560 on the `Eat` template, Travel to Sit
63), 107 Fallout 4 packages (187: Sandbox to Sleep 133; 46 more are `RECheckpointPackageAttacker`, whose two leaves test
the same actor value for 1 and for 2, so only one passes either way) and 122 Starfield packages (64: Sandbox to Sleep
58). The install census (`real_*_esm_package_install_counts`) holds: Skyrim 2,061 of 2,315, Starfield 792 of 847 and
Fallout 4 664 of 723 (662 before). Live: in `CabotHouse01` at 03:00 Edward lies on his bed (`clip 1 ... (held)`); Jack, who sandboxed on a chair
until then, now searches the whole cell and walks to a bed but stops 28 units short of door `0003D7A2`, locked with no
key: see "A bed behind locked doors" below. In Skyrim's `RiverwoodAlvorsHouse` Sigrid takes the bed
(upright, the v0 sit pose, as Skyrim has no lying clip); Alvor and Dorthe first stood still, blocked on their first
step, which the leaf order did not cause: see "Standing up out of furniture" below.

**Standing up out of furniture (2026-12-23).** A sandbox seat snaps the actor's root onto the furniture marker, which
sits inside the furniture's own collision mesh, and the package handover (`clear_ambient_behavior`) removes `Seated`
and puts the animation back but leaves the root where it is. Rapier's character sweep cannot walk an actor out of a
collider it already overlaps (it meets the surface at time zero, every `toi` 0.00, and gains nothing), so a walker
that handed over from a seat whose marker lies in that collision stalled on its first step: Skyrim's Alvor and Dorthe
(`blocked=true` on 19,020 consecutive sweeps each, on a `TriMesh` at their own x and z) and Fallout 4's Jack after a
chair. A nudge with `entity.move` (4 to 60 units) did not free them; `actor.walk`, which writes `Transform` directly,
did.
`step_toward_detailed`, the one step every walker takes, now stands such an actor up: when a step is blocked and the
axis of the actor's capsule (thickened by the 4 BU contact offset, tested where the walk holds it) is inside solid
geometry, `stand_up_point` takes the nearest clear, walkable spot, searched on rings of 16 to 96 BU in 16 directions,
the way the actor is heading first, through the spawn ladder's floor probe (`probe_walkable_floor_in`, the
`PhysicsWorld` core of `probe_walkable_floor_near`) so the capsule fits there and the support is within a step of its
feet. The axis rule is what keeps it to actors actually inside something: the sweep leaves a walker pressed against a
bed's edge with the capsule's shell up to 12 BU into the mesh, blocked, and standing that actor up only walked it back
into the same edge (measured as a jitter of 12 to 15 BU, one pop a second); a seat's root overlaps even a 1 BU capsule.
Nothing within reach means nothing is invented: the walker stays blocked for its caller's own stuck handling. Live,
with the cell at 03:00: Alvor, Dorthe and Sigrid all reach a bed with no `actor.walk` kick (three stand-ups in the
whole run: the two seat roots, and one at a bed edge; Sigrid and Alvor share one double bed, one marker each), and
in `CabotHouse01` Jack, standing up out of his chair, walks about 540 units to (288, 516, 316) with no kick and stops
there, 28 units short of the locked door `0003D7A2` ("A bed behind locked doors", below).

**A bed behind locked doors (2026-12-23, measured, nothing changed).** Jack's stop at `0003D7A2` is not a bed
choice that reachability would mend. The four beds of `CabotHouse01` (three owned by bedroom factions, one by
Edward himself) cannot be reached from Jack's spawn without passing one of three locked doors, `0003D79E`, `0003D7A1`
and `0003D7A2`, all base `0001D92C`, lock level 255, no key (`0003D7A2` is `CabotHouseDoorLabToUpstairs`, owned by
`GenericOwnershipFaction`, which Jack is not in). The navmesh does not know them: its only door triangle is `0x3C0F3`
(`NVNM` door list, triangle 719), so the route to any bed runs straight through a locked door (67 waypoints from
Jack's spawn to the bed he picks). With the three doors' triangles (189, 59, 506) taken out of the triangle search no
within-tile route to any of the four beds exists; with only `0003D7A2` out, the route (81 waypoints) runs through the next locked door, and
Jack, walking it, stood 28 units short of that one. So skipping the nearest unreachable bed finds no other,
and what a door-aware search would change here is that Jack stays where he is instead of walking 540 units to a
door. The vanilla rule is only sourced for load doors (CK *Locking and Unlocking Doors*: a non-player actor must own
the door, be in the owning faction or carry the key, "otherwise their AI package will not start"); the in-cell rule is
assumed the same (AIP-DOOR-005, still open), and what vanilla's Jack does about a door no one can open is not
documented, so no change was made. Two things the measurement turned up, both outside this gap: the seat choice reads
no ownership at all (the CK `Find` page: it "will skip any owned furniture that the actor does not own"; the CS *Sleep
Package* page says a bed "not owned by another NPC"; here every bed is owned and Jack's nearest happens to be his
faction's), and the sandbox seat is a snap, not a walk: Jack, placed at y = 256, was set on a chair at y = 512
(distance 411 inside the 512 search radius) with no route.
The ownership half has changed since: under #6660 the sleeper's, sandboxer's and Find searches read
`FurnitureOwnership` (`HeldOnly` for Skyrim and Fallout 4). This walk has not been measured again.

**Open:** a Stacked or Random branch picks one child by its own conditions, which the decode does not keep, so the
Fallout 4 `Eat` template (`Stacked[Simultaneous[Find, Sandbox], Sequence[Sit, ...]]`) still resolves to its Sandbox;
Starfield has no sit or lying clip, so its sleepers walk to their Sleep location and stand there.

#### Fallout 4 and Starfield `FURN` positions

Neither game authors its furniture positions in the mesh (19 Fallout 4 meshes carry a `BSFurnitureMarker`, every position
with `AnimationType` 0). The `FURN` record's `SNAM` carries one entry per position: offset, Rotation Z in radians and a
`KYWD`, then the entry types (form version 125 and later) and, in Starfield (555 and later), the exit types. The entry is
20, 24 or 28 bytes by the record's form version (xEdit `wbSNAMMarkerParams`); every `Starfield.esm` `FURN` is version 581
and every one of its `SNAM` arrays is a whole number of 28-byte entries. `parse_furniture_markers`
(`crates/plugin/src/esm/records/misc/furniture.rs`) decodes them into `EsmIndex::furniture_markers`, and
`EsmIndex::authored_furniture` resolves a base to the `Furniture` component, which `stamp_authored_furniture` puts on the
placed reference in place of the mesh's.

**The kind is not authored.** The `SNAM` keyword names who may use a position (`AnimFurnBatteryInsert`, `ActorTypeDog`,
`PlayerKeyword`; 82 of Fallout 4's 760 entries carry one), and `FNPR`'s Sit type appears on bar counters, clipboards and work
objects (115 records, 65 of them with as many `FNPR` as `SNAM` entries), so neither says what the position is. The engine
picks an animation set from the furniture's keywords: `HumanRaceSubGraphData`'s `Furniture`-role subgraphs map
`AnimFurnChairSitAnims` to `Furniture\Chair`, `AnimFurnBedAnims` to `SleepBed`, `AnimFurnWallLean` to `WallLean`.
`furniture_marker_kind` follows that: the `MNAM` flag `Is Sleep Furniture` (108 Fallout 4 records, the same 108 that carry
`IsSleepFurniture`) makes every position a bed; a keyword in `SIT_KEYWORDS` or `LEAN_KEYWORDS` (the editor ids of those
keywords) makes a seat or a lean; anything else (a work station, a power armor frame) attaches no `Furniture`.

| | `FURN` | with `SNAM` | positions | seats | beds | leans |
|---|---:|---:|---:|---:|---:|---:|
| Fallout 4 | 598 | 598 | 760 | 126 | 108 | 4 |
| Starfield | 899 | 844 | 976 | 424 | 56 | 0 |

(2026-12-22, `fo4_and_starfield_furn_markers_resolve_to_seats_and_beds`, an ignored real-data test.) The seats it leaves out
are the ones whose keyword the table does not name: a church bench, a school desk, a kid on the ground, a newspaper reader.
Starfield's table lists only the keywords its `HumanRace` subgraphs map to a chair, bench, table seat or stool; its other
`AnimFurn` keywords (`AnimFurnStool`, `AnimFurnConsoleSitting`) resolve to nothing until a subgraph or a census says what
they are. In `AndrewStation01` 57 placed references carry the component (45 seats, 9 beds, 3 leans, all from `SNAM`); a
seat gives the player the Sit prompt like any other seat, and the NPCs stay standing for want of a clip.

## 6. Wander locomotion (M42.3)

The first non-Sandbox procedure runtime, and the first NPC locomotion
of any kind in the engine — Sandbox never needed one because it
teleports an actor onto a seat rather than walking there. Wired at
`npc_spawn/ai_package.rs` exactly like Sandbox: one package-scan
resolve picks the winning PACK, and `AmbientBehavior::from_package`
turns it into the `WanderBehavior` insert
(`crates/core/src/ecs/components/wander.rs`). The per-procedure
wander selectors this section used to describe were replaced by that
single resolve in #2031 and deleted in #3042; `npc_spawn.rs` itself was split
into `npc_spawn/`.

`wander_system` (`byroredux/src/systems/wander.rs`, live by default
since M42.10, previously opt-in via `BYRO_WANDER=1`) drives a
`WanderState` (home / target / phase / pick_count) per actor: walk
toward `target` via `Vec3::move_towards`, NAVM-routed within the actor's
own resident tile (`navmesh_path`, Phase 3, landed 2026-08-23) and
straight-line for any remainder beyond it, ground-snap Y each tick via
`PhysicsWorld::cast_ray_down` (the same downward-raycast mechanism
`scene.rs` uses for camera placement), turn to face the direction of
travel via `Quat::slerp`, and on arrival pause for a few seconds before
picking a new point. Target points and pause durations are **not**
`rand`-crate randomness — both are derived from a SplitMix64-style
avalanche hash seeded on `(WanderBehavior::form_id,
WanderState::pick_count)`, the same no-RNG-dependency, save/reload-
stable convention `npc_spawn/anim_clips.rs::idle_desync` uses for per-actor idle
phase/speed desync.

v0 scope, mirroring Sandbox's own documented approximations: no
animation-clip swap (no verified walk `.kf` path exists anywhere in
this codebase — verifying one against a real archive is deferred, not
guessed at); no target-reference resolution (center is the actor's own
position, same call Sandbox made and for the same reason — except a Near
Editor Location package, which centres Wander, Travel, Guard, Ambush and
Sandbox on the actor's `EditorPlacement`, #7225 / #7254 / #7262);
no per-frame package re-evaluation (same limitation as Sandbox).

## 7. Travel locomotion (M42.4)

The second consumer of Wander's locomotion primitive — the per-tick
straight-line move (XZ `Vec3::move_towards`, ground-snap via
`PhysicsWorld::cast_ray_down`, turn-to-face via `Quat::slerp`) was
extracted from `wander_system` into `byroredux/src/systems/locomotion.rs`
(`step_toward`) once a second procedure needed the exact same math,
rather than copy-pasting it. Wired at `npc_spawn/ai_package.rs`
alongside Sandbox/Wander: the same package-scan resolve, gated
on `PackRecord::is_travel()`, feeds `AmbientBehavior::from_package`'s
Travel arm, which inserts `TravelBehavior`
(`crates/core/src/ecs/components/travel.rs`) — the per-procedure
travel selectors this section used to describe were replaced by that
resolve in #2031 and deleted in #3042 — reusing the same
`game_hour`/`condition_met` closure.

Travel differs from Wander in what it's *for*: Wander repeats
indefinitely and only needs a search center, so "actor's own spawn
position" is a legitimate v0 approximation; Travel walks **once** to a
destination and stops, so a real destination actually matters. To that
end, `travel_system` (`byroredux/src/systems/travel.rs`, live by
default since M42.10, previously opt-in via `BYRO_TRAVEL=1`) is the first
procedure to attempt resolving a PLDT target to a **live entity's
position** rather than only ever falling back to the actor's own spot:
on its own first tick per actor (i.e. *after* the whole cell has
finished loading — a strictly better vantage point than a spawn-time
attempt, since it sidesteps the same-pass spawn-ordering half of the
2026-07-14 Sandbox investigation's finding), it calls
`byroredux_scripting::condition::resolve_entity_by_global_form_id`
(made `pub` for this — it already existed, built for M47.1's
`GetDistance` condition function) against the package's
`TravelBehavior::target_form_id`. That field is only ever populated
when the PLDT location type is `NearReference` — the one type
`resolve_entity_by_global_form_id` can resolve directly (a specific
instance's FormID); `InCell`/`ObjectId`/`Other` location types leave it
`None`. On any resolution miss (including those other location types),
`travel_system` falls back to `wander_system::pick_wander_target`
(reused directly, not duplicated) — a hash-picked point within
`TravelBehavior::radius` of the actor's own spawn position, Wander's
same v0 approximation. It still won't resolve most targets: the same
2026-07-14 investigation found only ~12% of `NearReference` targets
resolve to anything spawnable at all (most are off-cell, or the
hardcoded XMarker family `cell_loader` never spawns) — this system
inherits that ceiling, just from a better vantage point.

Once resolved or picked, the destination is frozen in `TravelState` —
no re-resolution, so a moving target isn't followed (that would be
Follow's job, a different, unimplemented procedure). On arrival,
`travel_system` tags the actor `Traveled` (a terminal one-shot marker,
mirroring `Seated`'s role for Sandbox) and stops processing it.

v0 scope, mirroring Wander's own documented approximations: no
animation-clip swap (same no-verified-walk-`.kf`-path gap); no
per-frame package re-evaluation (same limitation as Sandbox/Wander);
target resolution attempted only for `NearReference`, not
`InCell`/`ObjectId` (the latter means "nearest instance of this *base*
form," a different, unimplemented lookup).

## 8. Follow locomotion (M42.5)

The third consumer of `step_toward`, and the first procedure requiring
`PTDT` ("Target Data") — a sub-record that was **0% parsed** anywhere in
this codebase before this milestone. Layout verified against the same
xEdit-derived reference (`tes5edit.github.io/fopdoc`) already cited for
PLDT/PSDT, cross-checked against those two *already-implemented and
tested* layouts before trusting it for a brand-new sub-record: fetched
PSDT and PLDT layouts both matched this codebase's existing, tested
decode exactly, which is what made the PTDT fetch trustworthy despite
being new. New `PackTarget`/`PackTargetKind` types
(`crates/plugin/src/esm/records/misc/pack.rs`) mirror
`PackLocation`/`PackLocationTarget`'s exact shape — only `SpecificReference`/
`ObjectId` target types get named, resolvable-FormID variants; the rest
fold into `Other`. `PTD2` (a second target) is decoded into
`target2`, but only UseWeapon reads it — no other implemented procedure
needs one yet.

Follow's defining difference from both Wander and Travel: it's the first
procedure to track a **live** target rather than a fixed point. Wired at
`npc_spawn/ai_package.rs` alongside Sandbox/Wander/Travel: the same
package-scan resolve, gated on `PackRecord::is_follow()`, feeds
`AmbientBehavior::from_package`'s Follow arm, which inserts
`FollowBehavior` (`crates/core/src/ecs/components/follow.rs`) — the
per-procedure follow selectors this section used to describe were
replaced by that resolve in #2031 and deleted in #3042 — capturing PTDT's target
FormID (only for `SpecificReference`/`ObjectId`) and its
`count_or_distance` field (interpreted here as a stand-off distance).
`follow_system` (`byroredux/src/systems/follow.rs`, live by default
since M42.10, previously opt-in via `BYRO_FOLLOW=1`) resolves the
target FormID to a live `EntityId` exactly
once, lazily, on its own first tick per actor — via the same
`resolve_entity_by_global_form_id` Travel uses — but then, unlike
`TravelState`'s frozen destination, **re-reads that entity's
`GlobalTransform` fresh every tick**. A moving target is actually
chased, not walked toward where it once was. If resolution fails (no
target FormID, or the FormID doesn't resolve to a live entity), the
actor simply never moves — v0 has **no fallback wandering**, since
silently substituting different movement would be an undocumented
behavior swap; a Follow package with nothing to follow has nothing
meaningful to do.

v0 scope: no animation-clip swap (same gap as Wander/Travel); no
per-frame package re-evaluation; target-*entity* resolution happens only
once (a target that spawns late, or despawns after resolution, is never
retried); no combat/dialogue/relationship gating beyond straight-line
stand-off distance.

## 9. Escort locomotion (M42.6)

The fourth consumer of `step_toward`, and the first M42 procedure that
needed **no new sub-record decode work** — it's built entirely from two
pieces already parsed for prior milestones: `PTDT` (who to collect, the
same read Follow does) and `PLDT` (where to lead them, the same read
Travel does), both landing on one `EscortBehavior`
(`crates/core/src/ecs/components/escort.rs`). Wired at
`npc_spawn/ai_package.rs` alongside Sandbox/Wander/Travel/Follow: the
same package-scan resolve, gated on `PackRecord::is_escort()`,
feeds `AmbientBehavior::from_package`'s Escort arm and inserts the
component — the per-procedure
escort selectors this section used to describe were replaced by that
resolve in #2031 and deleted in #3042 — reusing the same
`game_hour`/`condition_met` closure.

`escort_system` (`byroredux/src/systems/escort.rs`, live by default
since M42.10, previously opt-in via `BYRO_ESCORT=1`) runs a two-phase
state machine per actor:

1. **Collect** — resolve the PTDT target once (exactly like
   `follow_system`), then re-read its live `GlobalTransform` every tick
   and walk toward it until within `ESCORT_COLLECT_DISTANCE` (128
   units).
2. **Lead** — once collected, resolve the PLDT destination exactly once
   (reusing `travel_system`'s `resolve_destination` shape verbatim:
   `NearReference`-type FormID first, `wander_system::pick_wander_target`
   hash-pick fallback within `EscortBehavior::destination_radius`
   otherwise), freeze it in `EscortState::destination`, and walk there
   — tagging the actor `Escorted` (a terminal one-shot marker,
   mirroring `Traveled`) on arrival.

The one deliberate behavioral difference from Follow: **Escort skips
straight to the lead phase when there's nothing to collect** — no
`target_form_id`, a resolution miss, or a despawned target all fall
through to "just go to the destination" rather than Follow's "stand
still forever." This is a considered departure, not an oversight:
Escort's whole point is reaching a destination, and per `pack.rs`'s own
PLDT doc, most FO3/FNV packages carry one regardless of PTDT — treating
"nobody to escort" as "silently give up on the destination too" would
throw away the more useful half of the package.

v0 scope, mirroring Follow/Travel: no animation-clip swap; no
per-frame package re-evaluation; target-entity resolution happens only
once (not retried on a later miss); destination is frozen once resolved
(a `NearReference` destination that moves after resolution isn't
re-tracked, unlike the live collect phase); no use of `PTD2` for Escort (the
second target is decoded but only UseWeapon reads it, so v0 only ever
escorts one actor); one
settle tick on the collect→lead transition is avoided by resolving and
taking the first lead-phase step on the same tick collection completes
(mirrors `travel_system` moving on the tick it resolves).

## 10. Guard locomotion (M42.7)

The fifth consumer of `step_toward`. Guard needs only `PLDT` — no new
sub-record decode work. Wired at `npc_spawn/ai_package.rs` alongside
Sandbox/Wander/Travel/Follow/Escort: the same package-scan
resolve, gated on `PackRecord::is_guard()`, feeds
`AmbientBehavior::from_package`'s Guard arm and inserts
`GuardBehavior` (`crates/core/src/ecs/components/guard.rs`) — the
per-procedure guard selectors this section used to describe were
replaced by that resolve in #2031 and deleted in #3042 — reusing the same
`game_hour`/`condition_met` closure.

`guard_system` (`byroredux/src/systems/guard.rs`, live by default
since M42.10, previously opt-in via `BYRO_GUARD=1`) resolves an anchor
point exactly once, on first sight:
a `NearReference`-type PLDT FormID first (via
`resolve_entity_by_global_form_id`, the same call Travel/Escort make),
falling back — **deliberately not** to Travel's random-pick-within-radius
— to the actor's own spawn position. That fallback choice is worth
calling out because the more "consistent-looking" choice (reuse Travel's
`resolve_destination` verbatim) was tried first and reverted: handing a
Guard actor a random point exactly `radius` away from its own spawn
trivially satisfies the leash check below, so the actor "arrives" by
construction and never actually walks anywhere. Guard's fallback instead
matches Sandbox/Wander's "center is the actor's own position" convention
(the editor placement for a Near Editor Location package, #7254),
since Guard's job is "hold a post", not "go explore."

What actually distinguishes Guard from Travel isn't the resolution call,
it's what happens after arrival. Travel tags `Traveled` and stops
forever; Guard never reaches a terminal state — every tick,
`guard_system` checks whether the actor has drifted more than
`GuardBehavior::radius` from the anchor, and walks back if so. No system
in the engine currently displaces a placed actor (no combat, no shove,
no ragdoll-to-Transform writeback), so in practice v0 Guard is
observably a non-terminal Travel today — walk to the anchor once, then
hold. The leash check itself is real and tested, just dormant until
something can actually push a guarding actor off its post.

v0 scope, mirroring Travel/Wander: no animation-clip swap; no
per-frame package re-evaluation; anchor is frozen once resolved (a
`NearReference` anchor that moves after resolution isn't re-tracked).

## 11. Patrol locomotion (M42.8)

The sixth consumer of `step_toward` — except `patrol_system` doesn't
call it directly. Real Bethesda Patrol packages walk a route defined by
linked patrol-idle markers. The links are decoded (`XLKR` into
`PlacedRef.linked_refs`, `crates/plugin/src/esm/cell/walkers.rs`: keyword plus
target on Skyrim, target only on FO3/FNV, #5223), but Patrol does not follow
them yet. Absent that, there is nothing to distinguish
v0 Patrol from Wander: both reduce to "walk to a random point within a
PLDT radius, pause, repeat," with no target-reference resolution. Rather
than copy-paste `wander_system`'s ~40-line phase-transition state
machine under a new name, `wander_system`'s core was extracted into a
shared, ECS-component-agnostic function —
`step_oscillating_wander` (`byroredux/src/systems/wander.rs`) — that
both `wander_system` and `patrol_system`
(`byroredux/src/systems/patrol.rs`, live by default since M42.10,
previously opt-in via `BYRO_PATROL=1`) call.
The two systems differ only in which component types they read/write
(`PatrolBehavior`/`PatrolState` vs `WanderBehavior`/`WanderState`, kept
separate so Patrol and Wander actors stay independently
selectable/inspectable — every other M42 procedure has its own
component pair too). `PatrolState` reuses `WanderPhase` directly rather
than defining an identical second enum. Wired at
`npc_spawn/ai_package.rs`: the winning package resolves through the
same single package-scan call every other procedure uses,
mirroring Wander's own wiring exactly.

If real patrol-route data is ever decoded, `patrol_system` is the seam
to swap — it would gain its own state machine without touching
`wander_system`.

v0 scope: identical to Wander's documented approximations
(single-tile-only pathing, no target-reference resolution, no
animation-clip swap).

## What's not covered / honest state

- **Sixteen procedures of ~17 execute.** Sandbox, Wander (M42.3), Travel
  (M42.4), Follow (M42.5), Escort (M42.6), Guard (M42.7), and Patrol
  (M42.8, which shares Wander's algorithm rather than running a
  distinct one); Eat and Sleep (2026-10-08, `eat_sleep_system` — walk to
  the PLDT anchor, seat at the nearest matching furniture marker, with
  the v0 caveats the GAMEPLAY audit records: legacy sit-marker
  over-match per #5390, In-Cell/NearLinkedRef anchors per
  GAME-D5-2026-10-09-02, fail-open Dialogue starvation per
  GAME-D5-2026-10-09-01); Dialogue (force-greet, #5367 Phase F,
  modeled player-targeted Conversations only per #5376); and
  FleeNotCombat (`FleePackageBehavior` + `flee_package_system`: run
  straight away from the `PTDT` target until its `count_or_distance`
  — the GECK's minimum distance, 256–2500 on all 23 vanilla FNV/FO3
  packages — or walk to a `NearReference` `PLDT` refuge and hold; the
  GECK's start-location-then-keep-away sequence, non-reference refuges,
  navmesh routing and a cower animation are not modeled; it installs only
  from fully modelled conditions, the #5376 rule, #6468); and UseWeapon
  (`UseWeaponPackageBehavior` + `use_weapon_package_system`). In a
  UseWeapon package `PTDT` is the *weapon*, `PTD2` the target to shoot and
  `PKW3` the fire pattern (flags, fire rate, fire count, bursts, volley
  size, pause), all decoded now. The system raises the existing ObScript
  `UseWeaponRequest` once per install, sized from the fire count
  (Repeat Fire = unbounded; bursts × volley midpoint, or × the weapon's
  clip for auto fire) and carrying Do No Damage. It installs only a
  specific weapon (`PTDT` type 1) at a specific target (`PTD2` type 0)
  with fully modelled conditions (the #5376 fail-open rule: a fail-open
  pass would have the Hoover Dam snipers shoot the player on cell entry).
  60 of 82 FNV and 23 of 56 FO3 packages have a specific weapon and
  target (2026-10-24 census); 42 and 13 of those carry conditions, and
  the ones the evaluator cannot fully model are declined on top. Weapon *classes* (`PTDT` type 2)
  are declined because the object-type enum's numbering is not settled:
  by fopdoc's table Ranged is 21, Melee 22 and "NONE" 23, yet the
  `MisfitsShootGood`/`Bad` and `VOVNVAliceHostetlerShootsBecky` packages,
  which by name are gunfire, author 23. Unresolved and not-decided
  packages are declined too. The `PLDT` place to stand,
  the `PLD2` target location, a target-less package (fire into the air, along the actor's facing),
  Hold Fire When Blocked, Always Hit, the authored pause between volleys
  and Crouch To Reload (one crouched reload clip per weapon class held through each pause) all run
  (#6656). No
  CastMagic runtime exists as a PACK procedure; `magic_effects` has the
  caster, but FO3/FNV author no package for it to run. **Find** (81 FNV / 78
  FO3 packages; `FindPackageBehavior` + `find_package_system`): the actor
  settles on a target - a `PTDT` reference, or the nearest loaded reference
  of a base object or placed item of an object type inside the `PLDT`
  area (searched once a second) - walks to it and acts: an item is picked up
  through the player's pickup path (`inventory::take_placed_item`: inventory,
  hidden placement, tombstone, item events, but no player notification and
  no player theft), a creature or an actor the ambient hostility rules would
  attack is attacked (an `AiCombatState` the combat AI fights, not dropped
  on lost contact), the friendly player is greeted through the force-greet
  bridge, another friendly actor is stood beside, and anything else is
  activated (`ActivateEvent` with the actor as activator). Done at the
  object count. The object types searched are the three the item records
  can classify: Ammo 13, Alchemy 17, and Food 18 (new: the `ALCH` Food Item
  flag, `ItemKind::Aid::food`, validated against vanilla - meats and steaks
  are food, Stimpak/RadAway/Jet are not). Declined: any other object type
  (flora, furniture, the weapon classes), a dead target, and - the #5376
  rule - any package with a condition the evaluator cannot fully model,
  since Find sends the actor off to hunt. A target the walk is held away
  from for 2.5 s is dropped for 30 s and then tried again (single-tile
  pathing blocks a straight line across levels: the Hoover Dam troopers'
  `DefaultFindPlayerPackage` shows it live). Not modelled: conversation
  between two NPCs, run speed, dead-creature finds
  (`FFER15FindDeadBrahmin`). Live-gated for install and hunt only; the pickup
  and the attack are unit-gated.
  Ambush
  (`AmbushBehavior` + Guard; installed only from fully modelled conditions,
  like Flee, #6468): the actor waits at the `PLDT` wait location on
  Guard's runtime, and `faction_hostility_system` gates its fights - an
  ambusher attacks only an enemy inside the `PLD2` ambush location, a
  `PTDT` target filter if one is named, and the player also inside
  `fAmbushOverRideRadiusforPlayerDetection` (the GECK's 1000; not authored
  in either master) of where it waits. A zone with no positive radius or
  that cannot be resolved yet gates nothing (the ordinary hostility rules
  apply, as before). Not modelled: hiding while waiting, wandering within a
  wait radius, Continue During Combat (combat always pre-empts the
  package), and the stealth model. 38 FNV / 25 FO3 packages; no interior
  placement reaches one unconditionally, so it is unit-gated only.
  UseItemAt (26 FNV / 20 FO3 packages): 24 of the 26 FNV packages are
  furniture - object type 11 (Furniture, the one object-type number the
  fopdoc table and the data agree on) or a specific chair, throne, stool or
  workbench marker - so it installs `EatBehavior` from the `PLDT` location
  and sits at the nearest marker. The `PTDT` item is not read, so an item
  that is not furniture leaves the actor standing at the location (the
  GECK's "animation, if available", with none). **Live (2026-10-24,
  `vault3c`, gated by `m42-package-procedures.sh`):** `V03MotorRunner`'s
  unconditional `V03MotorRunnerSit` installs `EatBehavior`, walks, and sits
  on `Throne01`. The first live run exposed a bug in the shared Eat/Sleep
  seat step, now fixed: the walk leg judged arrival on the ground plane but
  `seat_at_marker` judged it in 3-D, and the approach climbs onto the
  furniture's own collision (authored height 6144, seat marker 6146, standing
  at 6368), so the pair looped "arrived, now approach the marker" and he never
  sat. Seating snaps the root to the marker, so a height gap is not distance
  left to walk; both tests are horizontal now. This was the first live
  coverage of Eat/Sleep's seat step. Accompany (14 FNV / 24 FO3 packages, each
  a `PTDT` reference plus a 50-768 distance and no `PLDT`) runs as a Follow:
  the GECK calls it "similar to a Follow" but pathing to the target's
  destination, and that lead is not modelled. No vanilla FNV placement
  reaches one at boot (5 NPC bases list them, none placed), so it is
  unit-gated only.
- **No general AI tick, but package selection does tick.**
  `byroredux/src/systems/` still has no `ai.rs` / `behavior.rs` /
  `npc.rs`. Superseded 2026-09-18 by M42.10: the seven *locomotion*
  systems used to be per-procedure opt-in, but now register
  unconditionally in the exclusive PostUpdate lane behind the single
  `BYRO_NO_AI_LOCOMOTION=1` kill-switch (see the header update note),
  and `ambient_ai_package_system` keeps selecting and maintaining
  behavior components once per in-game minute exactly as before. What
  is still *not* general: locomotion is straight-line within one
  resident NAVM tile (see the pathing bullet), movement steps at each
  actor's authored stride speed (M42.11 `WalkSpeed`) but does not
  consume the walk clips' `RootMotionDelta` as the movement source, so
  feet can slide slightly where authored stride disagrees with the
  measured displacement; and walk *animation* covers KF games plus the
  Skyrim humanoid path only — FO4+/FO76/Starfield actors still slide
  through their walk legs (no standalone walk HKX in vanilla archives).
- **Selection re-runs once per in-game minute, not per frame.**
  Superseded 2026 by M42.9 / #2652: `ambient_ai_package_system`
  (`npc_spawn/ai_package.rs`, registered *unconditionally* at
  `byroredux/src/boot/schedule/update/` — unlike the seven locomotion systems, this one is not
  behind an env gate) re-selects the winning package once per in-game
  minute per actor, and immediately on an `EvaluatePackageRequest`. The
  behavior component is swapped only when the winning PACK **FormID**
  changes, so a re-selection that lands on the same package leaves the
  procedure's own state (target point, phase, resolved destination)
  intact. `CTDA` conditions are re-evaluated on each of those passes
  against the current game hour and world state, not just at spawn.
  `PTD2` (a second target) is parsed, but only UseWeapon reads it.
- **Pathing is single-tile.** Superseded 2026-08-23: the six locomotion
  procedures route through `navmesh_path::path_from_resident_tiles` (A\*
  over one NAVM tile's triangle adjacency, waypoints from shared-edge
  midpoints) via `locomotion::step_along_waypoints_detailed`, so obstacles
  *within* a resident tile are walked around. A destination that doesn't
  localize onto the same resident tile as the actor falls back to a
  straight line for the remainder — Phase 2 (cross-tile search) is
  **blocked**, not unscheduled: `NavmExternalConnection` has no confirmed
  source-triangle field. See `docs/engine/navmesh-pathfinding.md` §9.
- **A zero-length PACK schedule window is unsatisfiable.** A `PSDT` with
  a real start hour and `duration == 0` yields an empty window, so
  the package scan can never select it — 12 vanilla FNV packages, 5 of
  them Travel. The original engine's semantic for a zero duration could
  not be sourced (xEdit types the field as a bare `itU32`), so no
  replacement was invented. See `PackSchedule::active_at` (#3352).
- **Sit-enter clip coverage** — FO3/FNV, Oblivion (`.kf`), Skyrim and Fallout 4
  (`.hkx`, AIP-SIT-002); `None` for FO76/Starfield. A Skyrim actor has no
  `AnimationPlayer` until something plays on it, so the seat inserts one and
  un-seating removes it. A Fallout 4 actor also runs a behaviour graph, which
  the seat pauses while it holds the pose (AIP-SIT-003 would drive the graph's
  furniture state instead).

This is the M42 *bootstrap*, by its own module docs' framing — "v0 is
sit in the nearest free chair, once" for Sandbox, "v0 is walk to a
random point, pause, repeat" for Wander (and Patrol, which reuses the
same algorithm verbatim), "v0 is walk to a destination once, stop" for
Travel, "v0 is chase a live target, hold a stand-off distance" for
Follow, "v0 is collect a live target then walk it to a destination
once" for Escort, "v0 is walk to a post and hold it, returning if
displaced" for Guard. Anyone building on this pipeline should treat
package selection and procedure dispatch as a proof of concept, not a
general AI system.

---

## Package-Driven Door Passage (AIP-DOOR-002..006)

This section designs how package movers (Travel, Follow, Escort, Guard, Wander, Patrol, Find, Eat, Sleep) open and pass through in-cell doors. It builds on the [Door Runtime](../engine/door-runtime.md) contract (DRT-STATE-001, DRT-ACT-001, DRT-ACT-003, DRT-MOVE-001, DRT-MOVE-002, DRT-MOVE-004) and is the implementation of AIP-DOOR-002 through AIP-DOOR-006 from the [AI Packages Completion PRD](../prd/ai-packages-completion.md).

### 12.1 What the Sources Settle

| Question | Source | Answer |
|---|---|---|
| What activating a door does | CS *Activate* | The default activation of a door "Opens" |
| That a door animates | CS and GECK *Door* | "Animating doors run their animation when activated. Usually this means swinging open" |
| The state numbers | CS and GECK *GetOpenState* | 0 none (not a door), 1 open, 2 opening, 3 closed, 4 closing; `SetOpenState` takes 0 closed and 1 open, "NOT the same values" |
| Script open of unanimated door | CS *SetOpenState* | "Will animate open/closed if the door is loaded. Calling this to open on certain doors, possibly ones without animations, causes the game to lock up" |
| The default state | CS *GetDoorDefaultOpen*, CS and GECK *Reference* | The state a door reverts to when its cell is unloaded and re-entered; `Open by Default` sets it |
| `Minimal Use` | CS and GECK *Door* | NPCs do not use the door when path finding through the cell |
| Find a door | CS *Find Package* | "Open it. Go through for load doors." |
| Locks and actors | CK *Locking and Unlocking Doors* | For load doors: an actor must own the door, be in the owning faction or carry the key, "otherwise their AI package will not start" |

**Unsourced (Phase 0 verify items, AIP-DOOR-005):**
- How an actor passes an in-cell door that is locked (owner/faction/key rules for in-cell doors)
- Whether an actor closes an in-cell door behind it
- How long an actor waits for the door swing animation
- What an actor does at a locked door on its route

### 12.2 Census: In-Cell Doors by Game

Measured 2026-11-22 over vanilla masters (interior cells only, `DOOR` placements with no teleport):

| Master | Interior `DOOR` refs | Load doors | In-cell doors | Of them locked | Cells with in-cell door | Of those with `PGRD`/`NAVM` |
|---|---|---|---|---|---|---|
| Oblivion | 5,480 | 3,324 | 2,156 | 561 | 807 of 1,855 | 741 (`PGRD`) |
| Fallout 3 | 2,773 | 723 | 2,050 | 158 | 241 of 421 | 0 (navmesh) |
| Fallout New Vegas | 2,095 | 617 | 1,478 | 162 | 203 of 388 | 0 (navmesh) |
| Skyrim SE | 2,557 | 973 | 1,584 | 464 | 334 of 590 | 0 (navmesh) |

Locked = reference's `XLOC` lock data present.

### 12.3 Door Runtime Contract (Dependency)

The [Door Runtime design](../engine/door-runtime.md) delivers:
- DRT-STATE-001: `TwoStateActivator` component on every in-cell door at spawn (`is_open`, `is_animating`)
- DRT-ACT-001: `door_activation_verdicts` system consumes `ActivateEvent` for in-cell doors, flips `is_open`, starts motion, queues sound
- DRT-ACT-003: Lock verdict — activation refused when door is `Locked` and activator has no key (player's key/pick settled at press; actor's key admits without unlocking for others)
- DRT-MOVE-001: `door_motion_system` plays `Open`/`Close` clips from `DoorData`, sets `is_animating` for clip length
- DRT-MOVE-002: Snap fallback for unanimated doors (labelled `Snap` pose about hinge) — *open in #7059*
- DRT-MOVE-004: Keyframed collision follows moving node via existing `push_kinematic` path
- DRT-MOVE-005: Obstructed close — capsule overlap test while `closing` — *open in #7059*

Package-driven passage waits for DRT-STATE-001, DRT-ACT-001, DRT-ACT-003, DRT-MOVE-001, DRT-MOVE-002, DRT-MOVE-004.

### 12.4 Locomotion Integration: Detecting a Blocking Door

**AIP-DOOR-002**: A walking mover MUST identify the collider that blocked its step from the movement sweep's hits (`PhysicsWorld::move_character_observing` → `CharacterSweepHit`). When that collider is a closed, unlocked in-cell door within arm's reach (decided by door's size and distance, not by a navmesh flag), the mover MUST raise one `ActivateEvent` on it with the actor as activator and resume the walk once the door is open, at most once per door per blocked leg.

**Implementation:**
1. In `locomotion::step_toward_detailed` / `cached_walk_step`, when `CharacterMoveResult` indicates blocked (`translation` gained < 25% of requested), inspect the sweep hits from `move_character_observing`
2. For each hit, check if the collider entity has `TwoStateActivator` + `DoorData` and `!is_open` and `!Locked` (lock verdict from `door_activation_verdicts`)
3. Check distance: door's collision bounds intersect the mover's path within `DOOR_ACTIVATION_REACH` (≈ 128 units, the door's width + actor radius)
4. If matched, raise `ActivateEvent` on the door entity with the actor as activator
5. Mark this door as "activated this leg" in a per-actor scratch map to prevent re-activation
6. On next tick, the door's `is_animating` will be true; wait until `!is_animating && is_open` then resume pathing

**Observable test:** `systems::locomotion` test with a door across the route, plus the openable-door smoke case in PRD §7.2.

### 12.5 Locked Door & Give-Up Path

**AIP-DOOR-003**: A mover MUST keep the give-up path (`cannot reach`) when the door denies the actor access. The locked-door smoke case uses vanilla `TempleMothCatacombs02` door `00094D23` and priest `TG08MothPriestBossMale01` (lacks key `0009DAC6`).

**Implementation:**
1. When `ActivateEvent` is raised but `door_activation_verdicts` returns `Refused` (locked, no key), the locomotion system records this door as "access denied"
2. The mover drops the current target and re-picks (like an unreachable target)
3. The path cache (`NavPath`) is cleared for this goal
4. If no alternative path exists, the package reports `cannot reach` and the actor idles at its current position

**Owner/faction/key rules for in-cell locks (Phase 0 verify):** The CK source covers load doors. For in-cell doors, the same rules are assumed until sourced otherwise.

### 12.6 Minimal Use Flag

**AIP-DOOR-004**: The `Minimal Use` door flag (decoded under DRT-REC-001, CS: "NPCs will not use this door when path finding through the cell") MUST keep a route from choosing that door as a shortcut once a router can choose between doors. Today's single-grid walk has no such choice, so until then the requirement is a test that the flag is readable where the walk decides to open a door.

**Implementation:** `DoorData` carries the flag. When a router (future cross-tile NAVM or PGRD inter-cell links) evaluates multiple door candidates, it filters out `Minimal Use` doors unless no alternative exists.

### 12.7 Unsourced Behaviours (Deferred)

**AIP-DOOR-005**: The unsourced behaviours (locked in-cell door rules, closing behind actor, swing wait, locked door on route) MUST be settled from a CS/GECK/CK/UESP page or original-game observation before they are built. Until then, the runtime does the least that unblocks the walk: the mover opens an unlocked door, leaves it open, and resumes once the doorway is passable.

**Current stand-in behaviour:**
- Opens unlocked door via `ActivateEvent`
- Does NOT close door behind actor (door stays open)
- Does NOT wait for swing animation beyond `is_animating` clearing
- At locked door: drops target, re-picks (give-up path)

### 12.8 Oblivion Find Through Door

**AIP-DOOR-006**: An Oblivion Find package whose `PTDT` object type is Doors (7 in xEdit TES4) SHOULD, once AIP-DOOR-001 and -002 hold, install and activate the nearest in-cell door (and for a load door, go through it by the cross-space route), replacing today's `unsupported-object-type` decline.

**Observable:** A `find_package` fixture with both a door and a container raises one `ActivateEvent` on the door for type 7. The same fixture with type 6 selects the container as specified by AIP-FIND-007.

### 12.9 Acceptance Scenarios (from PRD §7.2)

| Scenario | Data | Passes When |
|---|---|---|
| Oblivion Find through openable door | Oblivion + local test override clearing lock on `00094D23` | Priest activates door as package mover, crosses it, emits container `ActivateEvent` |
| Oblivion Find at locked door | Oblivion (vanilla `TempleMothCatacombs02`) | Priest's Find selects container, reaches door, door stays closed, route reports `cannot reach` |

These scenarios are implemented in `docs/smoke-tests/m42-oblivion-packages.sh` extensions.

## 13. M42 Phase 0 Census Output (AIP-DX-003)

The figures in §3.1–§3.3, §5.1, §5.2, §5.4 and §5.6 of the [AI Packages
Completion PRD](../prd/ai-packages-completion.md) were previously "Phase 0:
confirm" figures taken from uncommitted scripts. They are now reproduced by the
checked-in census tool
`crates/plugin/examples/ambient_package_census.rs`, run against each vanilla
master below. Every count matches the hand-written PRD tables, so those tables
are regenerated from this tool and no longer carry the "Phase 0: confirm"
qualifier.

Run the census:
```
cargo run --release -p byroredux-plugin --example ambient_package_census -- <ESM>
cargo run --release -p byroredux-plugin --example ambient_package_census   # all six masters
```

### 13.1 Oblivion (`Oblivion.esm`)

```
================================================================================
Oblivion (Oblivion)
================================================================================
NPC_ records: 2482
PACK records: 7209
SCEN records: 0
NPCs carrying >=1 PKID entry: 2350
distinct packages referenced by some NPC's PKID list: 5729

--- §3.1 flat-shape procedures (all PACK records by PKDT byte) ---
  proc 0   741 packages
  proc 1   208 packages
  proc 2   75 packages
  proc 3   829 packages
  proc 4   725 packages
  proc 5   1820 packages
  proc 6   1924 packages
  proc 7   40 packages
  proc 8   751 packages
  proc 9   80 packages
  proc 10  11 packages
  proc 11  5 packages

--- §5.1 AIP-FIND object types (Find packages) ---
  10 Flora                       4 packages
  10 Misc                        7 packages
  11 Furniture                   5 packages
  12 Weapon                      1 packages
  13 Ammo                        1 packages
  14 NPCs                        35 packages
  18 Food                        2 packages
  4 Book                         1 packages
  6 Container                    7 packages
  8 Ingredient                   2 packages
  unsupported-object-type        19 packages

--- §5.6 PSDT schedule fields ---
  7209 packages, 306 day-constrained, 0 month-constrained, 273 zero-duration

--- AIP-SEAT-007 FURN records with SNAM ---
  0 FURN records author at least one SNAM marker
```

### 13.2 Fallout 3 (`Fallout3.esm`)

```
================================================================================
Fallout3 (Fallout3NV)
================================================================================
NPC_ records: 1647
PACK records: 3266
SCEN records: 0
NPCs carrying >=1 PKID entry: 1372
distinct packages referenced by some NPC's PKID list: 2834

--- §3.1 flat-shape procedures (all PACK records by PKDT byte) ---
  proc 0   78 packages
  proc 1   115 packages
  proc 2   30 packages
  proc 3   296 packages
  proc 4   246 packages
  proc 5   42 packages
  proc 6   907 packages
  proc 7   24 packages
  proc 8   20 packages
  proc 9   25 packages
  proc 10  8 packages
  proc 12  681 packages
  proc 13  180 packages
  proc 14  172 packages
  proc 15  386 packages
  proc 16  56 packages

--- §5.1 AIP-FIND object types (Find packages) ---
  11 Furniture                   17 packages
  12 Weapon                      3 packages
  13 Ammo                        2 packages
  14 NPCs                        4 packages
  17 Alchemy                     1 packages
  18 Food                        2 packages
  unsupported-object-type        1 packages

--- §5.2 AIP-UW weapon classes (UseWeapon packages) ---
  12 Weapons: Any                2 packages
  21 Weapons: Ranged             2 packages
  23 Weapons: NONE               19 packages

--- §5.6 PSDT schedule fields ---
  3266 packages, 90 day-constrained, 0 month-constrained, 34 zero-duration

--- AIP-SEAT-007 FURN records with SNAM ---
  0 FURN records author at least one SNAM marker
```

### 13.3 Fallout: New Vegas (`FalloutNV.esm`)

```
================================================================================
FalloutNV (Fallout3NV)
================================================================================
NPC_ records: 3816
PACK records: 4163
SCEN records: 0
NPCs carrying >=1 PKID entry: 3073
distinct packages referenced by some NPC's PKID list: 1966

--- §3.1 flat-shape procedures (all PACK records by PKDT byte) ---
  proc 0   81 packages
  proc 1   132 packages
  proc 2   12 packages
  proc 3   317 packages
  proc 4   390 packages
  proc 5   31 packages
  proc 6   1260 packages
  proc 7   14 packages
  proc 8   26 packages
  proc 9   38 packages
  proc 10  15 packages
  proc 12  753 packages
  proc 13  505 packages
  proc 14  175 packages
  proc 15  332 packages
  proc 16  82 packages

--- §5.1 AIP-FIND object types (Find packages) ---
  10 Flora                       7 packages
  11 Furniture                   16 packages
  12 Weapon                      2 packages
  13 Ammo                        1 packages
  14 NPCs                        4 packages
  17 Alchemy                     1 packages
  18 Food                        12 packages
  28/29 Actors: Any              1 packages
  unsupported-object-type        5 packages

--- §5.2 AIP-UW weapon classes (UseWeapon packages) ---
  21 Weapons: Ranged             1 packages
  22 Weapons: Melee              6 packages
  23 Weapons: NONE               13 packages

--- §5.6 PSDT schedule fields ---
  4163 packages, 53 day-constrained, 0 month-constrained, 12 zero-duration

--- AIP-SEAT-007 FURN records with SNAM ---
  0 FURN records author at least one SNAM marker
```

### 13.4 Skyrim SE (`Skyrim.esm`)

```
================================================================================
Skyrim (Skyrim)
================================================================================
NPC_ records: 5118
PACK records: 5961
SCEN records: 1706
NPCs carrying >=1 PKID entry: 2052
distinct packages referenced by some NPC's PKID list: 2315

--- §3.2 tree-shape leaves (PKID-referenced packages) ---
  leaf Activate                     1 packages
  leaf Find                         1 packages
  leaf Follow                       2 packages
  leaf Guard                        3 packages
  leaf KeepAnEyeOn                  1 packages
  leaf Patrol                       2 packages
  leaf Sandbox                      6 packages
  leaf Sit                          9 packages
  leaf Sleep                        3 packages
  leaf Travel                       9 packages
  leaf UnlockDoors                  4 packages
  leaf Wait                         2 packages

--- §5.6 PSDT schedule fields ---
  5961 packages, 53 day-constrained, 0 month-constrained, 7 zero-duration

--- AIP-SEAT-007 FURN records with SNAM ---
  0 FURN records author at least one SNAM marker
```

### 13.5 Fallout 4 (`Fallout4.esm`)

```
================================================================================
Fallout4 (Fallout4)
================================================================================
NPC_ records: 3015
PACK records: 3828
SCEN records: 3568
NPCs carrying >=1 PKID entry: 1120
distinct packages referenced by some NPC's PKID list: 723

--- §3.2 tree-shape leaves (PKID-referenced packages) ---
  leaf Eat                          3 packages
  leaf ForceGreet                   2 packages
  leaf Headtrack                    1 packages
  leaf Sandbox                      4 packages
  leaf Sit                          13 packages
  leaf Sleep                        1 packages
  leaf Travel                       11 packages
  leaf UnlockDoors                  7 packages
  leaf UseWeapon                    1 packages
  leaf Wait                         6 packages

--- §5.6 PSDT schedule fields ---
  3828 packages, 4 day-constrained, 0 month-constrained, 1 zero-duration

--- AIP-SEAT-007 FURN records with SNAM ---
  598 FURN records author at least one SNAM marker
```

### 13.6 Starfield (`Starfield.esm`)

```
================================================================================
Starfield (Starfield)
================================================================================
NPC_ records: 7131
PACK records: 3548
SCEN records: 7613
NPCs carrying >=1 PKID entry: 1768
distinct packages referenced by some NPC's PKID list: 847

--- §3.2 tree-shape leaves (PKID-referenced packages) ---
  leaf Combat Travel                4 packages
  leaf Follow                       1 packages
  leaf HeadTrack                    1 packages
  leaf Patrol                       16 packages
  leaf Sandbox                      1 packages
  leaf Sit                          2 packages
  leaf Travel                       15 packages
  leaf UnlockDoors                  1 packages
  leaf UseWeapon                    7 packages
  leaf Wait                         1 packages

--- §5.6 PSDT schedule fields ---
  3548 packages, 1 day-constrained, 0 month-constrained, 0 zero-duration

--- AIP-SEAT-007 FURN records with SNAM ---
  844 FURN records author at least one SNAM marker
```

### 13.7 Furniture markers (§5.4)

The legacy `position_ref_1` histogram (Oblivion / FO3 / FNV mesh archives) is
produced by the sibling example
`crates/nif/examples/furniture_marker_census.rs`:

```
cargo run --release -p byroredux-nif --example furniture_marker_census -- <meshes.bsa>
```

Its output feeds the marker-ref table in §5.4 of this document (legacy marker
refs 1–23) and the Skyrim / FO4 `AnimationType` 0 / 1 / 2 / 4 counts come from
the `BSFurnitureMarker` census recorded there. Starfield's `SNAM` positions
are reported in §13.6 above.
```

