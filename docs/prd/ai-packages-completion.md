# AI Packages Completion — Product Requirements

**Status**: ACTIVE (2027-01-01). Revision 22 records the Fallout 3 condition check. See §12 for the revision history.

It covers the remainder of milestone M42: the
procedures, package fields and per-game prerequisites that do not run yet.
Statements about how the original engines behave cite external sources
(UESP, the CS / GECK / Creation Kit wikis, fopdoc, xEdit, nif.xml). A
claim that could not be verified is marked **Phase 0: verify** instead of
being stated as fact.

**Tracking**: #6634 (parent). Phases: #6655 (0), #6656 (1), #6658 (2), #6660 (3), #6662 (4), #6663 (5). Depends on: #7057 (Door Runtime, AIP-DOOR-001).

**Scope**: What it means for an actor's own AI package list (`PKID`, the
*ambient* packages) to run on ByroRedux in every target game. This covers
procedure coverage, how far each procedure consumes its authored data,
schedules, furniture use, and the per-game sources that let an actor walk
and sit. The scope is the remainder of the
[M42 row](../../ROADMAP.md#tier-7--deep-gameplay-systems), which lists what
already ships. Out of scope: the Scene-driven package executor (PACKAL
keeps it unchanged), combat AI, the dialogue runtime behind force-greet,
navmesh door and cover semantics, and Fallout 76 (§7.1). Walking actors opening in-cell doors is in scope (AIP-DOOR, §5.11).

**Related**: the designs below own implementation. Phase 0 writes missing
designs and files unowned prerequisites. Q7 explicitly schedules the
Starfield `.agx` design at the start of Phase 5, before any reader work.

| Mechanism | Owning design |
|---|---|
| PACK decode, package selection, the FO3/FNV flat procedures, seating | [NPC Spawn → AI Packages](../engine/npc-spawn-ai-packages.md) |
| Skyrim+ tree/template packages on the ambient driver | [PACKAL](../engine/packal.md) |
| Walk-leg routing over `NAVM` | [NAVM Pathfinding](../engine/navmesh-pathfinding.md) |
| FO4 `NVNM` body decode, the prerequisite of AIP-WALK-002 | none. NAVM Pathfinding names it and disclaims it ([§9](../engine/navmesh-pathfinding.md#9-rollout) item 5: "Not this document's job"), and ROADMAP lists it open. Phase 0 files it as an issue |
| Package state across tile eviction and respawn | [Stream-Boundary State Continuity](../engine/stream-boundary-state-continuity.md) |
| Conditions (the M47.1 evaluator), the caster runtime, ObScript package commands | [Scripting](../engine/scripting.md) |
| Oblivion `PGRD` pathing | [NAVM Pathfinding §11](../engine/navmesh-pathfinding.md#11-oblivion-pathgrids-pgrd), written with rev 8 after the code (decision Q5). The stall it targets is recorded in [Playable Vertical Slice](../engine/playable-vertical-slice.md) |
| In-cell door activation, motion and collision contract | [Door Runtime](../engine/door-runtime.md), AIP-DOOR-001 and decision Q8 |
| Package movers opening in-cell doors | Phase 0 adds the passage design for AIP-DOOR-002…006 to [NPC Spawn → AI Packages](../engine/npc-spawn-ai-packages.md). |
| Starfield `.agx` animation-text tables, the walk source of AIP-WALK-001 | Design pending. Q7 schedules it as the first Phase 5 deliverable (AIP-WALK-005). Add its link here when written. |
| Per-game engine tiers | [Game Compatibility](../engine/game-compatibility.md#per-game-support-detail) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `AIP-` prefix.

---

## 1. Product thesis

Players rely on authored NPC routines to make a loaded cell feel inhabited.
A bartender works the bar, a settler sleeps at night, and a guard holds a
post. Mod authors need to see which authored package is running and why
the others were skipped. The `PACK` record supplies the data for these
routines. Following the keep list's "parse data, don't emulate engine" rule
([ROADMAP keep list](../../ROADMAP.md#the-keep-list--what-not-to-change-despite-temptation)),
ByroRedux runs that data through ECS systems. It does not reproduce the
original AI process.

Most of M42 has shipped, and Phases 1–5 shipped most of what this PRD
first listed as open (the
[ROADMAP M42 row](../../ROADMAP.md#tier-7--deep-gameplay-systems) records what
shipped, with its install counts). On FO3
and FNV every authored procedure has a runtime; CastMagic has none, and
FO3/FNV author no CastMagic package (§3.1). What is left is of three kinds:

1. **Data a running procedure still drops.** Find declines the FO3/FNV object
   types that map to no class, 4, 19 and 20 (AIP-FIND-004). UseWeapon declines weapon
   classes 21 and 23 (AIP-UW-009).
2. **Per-game prerequisites.** FO3/FNV, Oblivion and Skyrim SE have a sit-enter
   clip (AIP-SIT-001, -002); FO4 and Starfield have none, and FO4's seat
   positions on `FURN` are not read (AIP-SIT-003, AIP-SEAT-007). Starfield has no walk source, because its `MT`
   subgraph entries name `.agx` tables that nothing reads (AIP-WALK-001,
   decision Q7).
3. **Package diagnostics.** `pack.ambient` and the initial decline lines
   shipped in #6656 (AIP-DX-001, -002). The census still needs per-leaf
   reporting for tree packages (AIP-DX-004).

The engine will **not**:

- reproduce the original engines' internal sub-procedures (GECK
  [GetCurrentAIProcedure](https://geck.uesp.net/wiki/GetCurrentAIProcedure)
  lists about fifty of them);
- invent a meaning for an unsourced field to raise coverage;
- add per-game branches past the parser boundary. A per-game numbering
  becomes one canonical value inside `crates/plugin`.

The corollary is that **every authored ambient package either runs or
reports why it declined**. Section 3 classifies each procedure or leaf by
game. When a source cannot settle a field's meaning, the package reports
the decline and the gap becomes a **Phase 0: verify** item.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **Package** | One `PACK` record. Vocabulary from [NPC Spawn → AI Packages §3](../engine/npc-spawn-ai-packages.md#3-pack-record-parsing). |
| **Flat shape** | The Oblivion / FO3 / FNV package: `PKDT` procedure byte plus `PSDT` / `PLDT` / `PTDT`. `PackRecord::procedure_type` holds the byte. |
| **Tree shape** | The Skyrim / FO4 / FO76 / Starfield package: a `PKCU` template plus a procedure tree (`PackRecord::procedures`, `data_inputs`). Defined in [PACKAL §1](../engine/packal.md#1-whats-already-unified-vs-what-isnt). |
| **Procedure** | A flat-shape `procedure_type` value, or a tree-shape leaf's `procedure_type` string (`"Sandbox"`, `"Travel"`, …). |
| **Ambient driver** | `ambient_ai_package_system` plus `AmbientBehavior::from_package` (`byroredux/src/npc_spawn/ai_package.rs`). It selects an actor's own package and installs a behaviour component. |
| **Scene driver** | `scene_package_system` (`crates/scripting/src/package.rs`). It runs packages that a `SCEN` action names. Unchanged by this PRD. |
| **Install** | The ambient driver attaches a behaviour component (`SandboxBehavior`, `FindPackageBehavior`, …) for the winning package. |
| **Decline** | The ambient driver refuses a package. Either selection skips it (`selectable_by_installer`), or `from_package` returns `None`. |
| **Decline line** | One debug log line plus one `pack.ambient` field naming the package, its procedure and one reason from the closed set in §3. |
| **Fully modelled** | Every condition function in the package's `CTDA` list is in the M47.1 catalog (`package_conditions_fully_modeled`). Procedures that take control of the actor install only from a fully modelled condition pass. This is the #5376 rule, recorded in [NPC Spawn → AI Packages](../engine/npc-spawn-ai-packages.md#whats-not-covered--honest-state). |
| **Object type** | The `PTDT` / `PLDT` type-2 / type-5 enum that names a class of objects ("Furniture", "Weapons: Ranged"). Each game numbers it its own way. |
| **Marker kind** | `FurnitureMarkerKind` (`Sit` / `Sleep` / `Lean`, `crates/core/src/ecs/components/furniture.rs`), resolved at import from the furniture NIF. |
| **Seat procedure** | A procedure whose runtime ends in `seat_at_marker` or the Sandbox seat step: Sandbox, Eat, Sleep, UseItemAt. |
| **Walk source** | The archive data a walking actor animates from: a KF clip, an HKX clip or a behaviour graph. |
| **Sit-enter clip** | The clip whose last frame is the seated pose that seating holds (`sandbox_sit_enter_kf_path`). |
| **Census** | A count over the vanilla masters or archives. Round-1 counts came from uncommitted Python scripts; Phase 0 replaces them with a checked-in tool (AIP-DX-003) that is re-run on demand. |

---

## 3. Core model

Every procedure, per game, is in exactly one class:

| Class | Name | Meaning | Reported as |
|---|---|---|---|
| **R** | Runs | Installs from authored data. Every decoded field is consumed or listed in §6 | the installed component |
| **A** | Approximated | Runs on another procedure's runtime. The difference is listed in §6 | the installed component, plus §6 |
| **P** | Partial | Runs for some data shapes and declines the rest | the component, or a decline line naming the shape |
| **D** | Declined | No runtime. The reason is catalogued | a decline line naming the reason |
| **N** | Not authored | No vanilla package in the game uses it | none |

The census uses the canonical reasons below. AIP-DX-001 and AIP-DX-002
retain the detail that explains a decision, such as a raw object type or
leaf name. The table maps existing diagnostics at HEAD on 2026-11-24
(`npc_spawn/ai_package.rs` and `npc_spawn/ai_package/tree.rs`). An ordinary
closed schedule or a failed package-level condition is a selection result
and is reported in its own column.

| Canonical reason | Existing diagnostics or details |
|---|---|
| `unmodelled-condition` | `unmodelled-condition`, including a leaf whose condition cannot be evaluated without an actor |
| `conditions-not-met` | `conditions-not-met` on an evaluated leaf |
| `unsupported-shape` | `no-target`, `unsupported-target`, `no-fire-data`, `no-weapon`, `no-target-reference`, `dialogue-not-ambient`, `unresolved-input`, `not-root-leaf` |
| `unsupported-object-type` | `unsupported-object-type` with the raw value |
| `unsourced-semantics` | `unsourced-semantics`, including unsettled weapon classes and zero-duration schedules |
| `no-runtime` | `no-runtime` or `no runtime for this procedure` |

**Census provenance.** The counts in §3.1, §5.1, §5.2 and §5.4 were taken
on 2026-11-01 and 2026-11-03 and are reproduced by the checked-in census
tool `crates/plugin/examples/ambient_package_census.rs` (AIP-DX-003),
whose per-master output is checked into
[docs/engine/npc-spawn-ai-packages.md §13](../engine/npc-spawn-ai-packages.md#13-m42-phase-0-census-output-aip-dx-003).
The figures below are those checked-in counts; they are no longer
**Phase 0: confirm** figures. The `PSDT` counts of §5.6 are reproduced by
`crates/plugin/tests/package_schedule_census.rs`, and install and decline
counts by the `real_*_esm_package_install_counts` tests (AIP-DX-004);
both are checked in.

### 3.1 Flat-shape procedures

Counts are `PACK` records by `PKDT` procedure byte, per master (census
tool `crates/plugin/examples/ambient_package_census.rs`, output checked
into [docs/engine/npc-spawn-ai-packages.md §13](../engine/npc-spawn-ai-packages.md#13-m42-phase-0-census-output-aip-dx-003)).
The **Today** column is the state at HEAD on
2026-11-22: revision 16 re-checked every row by its symbol; revision 15's §3
is the earlier record. Where a procedure shipped, the cell
names the issue and the design owns the detail
([NPC Spawn → AI Packages](../engine/npc-spawn-ai-packages.md)). The numbering matches across the three games for 0–10.
Oblivion's enum ends at 11 = Cast magic
([UESP: Oblivion PACK](https://en.uesp.net/wiki/Oblivion_Mod:Mod_File_Format/PACK),
local dump `uesp-wiki/Oblivion Mod/Mod File Format/PACK.wiki`). FO3/FNV
continue to 16, and their 11 is "??"
([fopdoc: FNV PACK](https://tes5edit.github.io/fopdoc/FalloutNV/Records/PACK.html)).
xEdit's shared enum agrees: it names 11 Cast Magic for TES4 only and 12–16
for FO3/FNV only (`wbPackageTypeEnum`, `wbDefinitionsCommon.pas:8084-8103`).

| # | Procedure | Obl | FO3 | FNV | Class (Obl / FO3·FNV) | Today |
|---|---|---:|---:|---:|---|---|
| 0 | Find | 741 | 78 | 81 | P / P | `make_find_package_system` (`systems/find_package.rs`). Object-type targets install through the canonical `PackObjectClass` (`find_target_for`, `npc_spawn/ai_package.rs`: Furniture, Flora and actor classes since #6656, Oblivion's own enum since #6662). A decline logs its reason and the raw number (`find_behavior`, `ai_package.rs`). Every item class has a target except FO3/FNV object types 4, 19 and 20, which map to no class and decline (`PackObjectClass::from_object_type`, AIP-FIND-004) |
| 1 | Follow | 208 | 115 | 132 | R / R | `follow_system` |
| 2 | Escort | 75 | 30 | 12 | R / R | `escort_system` |
| 3 | Eat | 829 | 296 | 317 | P / A | `systems/eat_sleep.rs` walks and sits; food is never eaten. On Oblivion the walk runs and the sit clip is wired (`sandbox_sit_enter_kf_path` → `chair_leftenter.kf`, AIP-SIT-001) and seen live (`m42-oblivion-packages.sh`, rev 12) |
| 4 | Sleep | 725 | 246 | 390 | P / A | `systems/eat_sleep.rs`. A bed is taken or nothing: the #5390 sit fallback is retired (AIP-SEAT-004, `eat_sleep.rs`), and the sit pose is parked at the bed's marker (module doc). Oblivion: walk, no seat |
| 5 | Wander | 1 820 | 42 | 31 | R / R | `wander_system` |
| 6 | Travel | 1 924 | 907 | 1 260 | R / R | `travel_system` |
| 7 | Accompany | 40 | 24 | 14 | A / A | runs as Follow (`from_package`, `is_accompany` arm) |
| 8 | UseItemAt | 751 | 20 | 26 | A / A | installs `EatBehavior`. Neither the `PTDT` item nor the *Sit Down* flag is read (§6 row 11) |
| 9 | Ambush | 80 | 25 | 38 | A / A | Guard wait plus the hostility gate (`AmbushBehavior`). Oblivion authors no `PLD2`, so its ambushers get no gate and fight by the ordinary hostility rules (`ambush_gates`, `systems/faction_hostility.rs`) |
| 10 | FleeNotCombat | 11 | 8 | 15 | R / R | `flee_package_system` |
| 11 | CastMagic | 5 | 0 | 0 | D / N | declines as `unsourced-semantics` (`PROCEDURE_CAST_MAGIC_UNSOURCED` in `npc_spawn/ai_package.rs`, reported by `pack.ambient`; #6656) |
| 12 | Sandbox | n/a | 681 | 753 | — / P | `systems/sandbox.rs`: nearest free sit marker around the package location (`travel::package_home`, AIP-SEAT-008). Scored activity selection is not built (§6) |
| 13 | Patrol | n/a | 180 | 505 | — / A | Wander's core. The route's linked references (`XLKR`) are decoded (`crates/plugin/src/esm/cell/walkers.rs`, FO3/FNV since #5223), but Patrol does not follow them. The module doc of `crates/core/src/ecs/components/patrol.rs` still says this data is decoded nowhere, which is stale (checked 2026-12-04) |
| 14 | Guard | n/a | 172 | 175 | — / R | `guard_system` |
| 15 | Dialogue | n/a | 386 | 332 | — / P | force-greet bridge, installed only for modelled player-targeted Conversations (#5376) |
| 16 | UseWeapon | n/a | 56 | 82 | — / P | `use_weapon_package_system`. Installs a specific weapon (`PTDT` type 1), or the actor's own weapon for types 12 and 22 (decision Q1), with fully modelled conditions; 21 and 23 decline as `unsourced-semantics` (`use_weapon_behavior`, `ai_package.rs`; #6656) |

### 3.2 Tree-shape leaves (Skyrim / FO4 / FO76 / Starfield)

The Skyrim Creation Kit documents 29 procedure leaves
([CK: Procedures](https://ck.uesp.net/wiki/Category:Procedures), local dump
`ck-uesp-wiki/(main)/* (Procedure).wiki`, 29 files). The ambient column is
the state at HEAD on 2026-11-22 (`npc_spawn/ai_package/tree.rs`,
#6660, re-checked in revision 16); the scene column was last checked at HEAD on 2026-11-03:

The ambient classes describe the shared runtime for an authored leaf.
Assign N to a leaf for a particular master only where its inventory
establishes absence.

| Leaf group | Ambient class | Ambient driver Today | Scene driver Today |
|---|---|---|---|
| Sandbox | P | Takes a seat using the existing runtime, with first precedence among eligible leaves (AIP-TREE-001, AIP-NG-007) | none |
| Patrol | A | Installs the Wander-based Patrol behaviour, with precedence after Sandbox (AIP-TREE-001) | move-to |
| Travel, Follow, Escort, Guard, Flee | P | Installs the corresponding component for supported inputs. Unresolved required locations or targets decline (`tree.rs`) | Travel and Escort as move-to (`resolve_command`, `crates/scripting/src/package.rs`) |
| Sleep, Eat | A | Installs the existing bed or walk-and-sit approximation (AIP-TREE-003, §6) | none |
| Wander | P | Installs when it is the whole tree, and reports `not-root-leaf` otherwise (AIP-TREE-006) | none |
| FollowTo | D | `no-runtime` (AIP-TREE-007) | move-to (`resolve_command`) |
| ForceGreet | P | Installs the Dialogue behaviour for a supported player target and fully modelled conditions (AIP-TREE-005, `tree.rs`) | `resolve_command` returns `AwaitExternal` (`package.rs`) |
| Sit, UseIdleMarker | D | `no-runtime` pending leaf wiring and, on FO4+, the furniture state (AIP-TREE-004, AIP-SIT-003) | interaction (`resolve_command`) |
| Acquire, Activate, Shout, UseWeapon | D | `no-runtime` (AIP-TREE-007) | interaction (`resolve_command`) |
| Find, HoldPosition, KeepAnEyeOn, LockDoors, UnlockDoors, Say, UseMagic, Wait, FlightGrab, Hover, Orbit | D | `no-runtime` (AIP-TREE-007) | none |

The FO4 and Starfield leaf vocabularies are not documented locally
(the FO4 CK dump has only `Range (Procedure)` and `Sandbox (Procedure)`).
Walking the decoded package and template trees of `Fallout4.esm` and
`Starfield.esm` on 2026-12-07 gives the names below (**Phase 0: confirm**:
the census code, `ai_package_census`, is not checked in yet). The two
masters spell the head-tracking leaf differently. `SeventySix.esm` was not
walked, because Fallout 76 is out of scope (§7.1).

| Master | Authored leaf names |
|---|---|
| Both | Acquire, Activate, Eat, Escort, Find, Flee, Follow, FollowTo, ForceGreet, Guard, GuardArea, HoldPosition, KeepAnEyeOn, LockDoors, Orbit, Patrol, Range, Sandbox, Sit, Sleep, Travel, UnlockDoors, UseIdleMarker, UseMagic, UseWeapon, Wait |
| FO4 only | Headtrack, Hover |
| Starfield only | Ambush, Combat Travel, HeadTrack, PlayIdle, StayAway |

Use that inventory to check the per-leaf output added under AIP-DX-004 for
the in-scope games.

### 3.3 Prerequisites by game

The state at HEAD on 2026-11-22 (revision 16 re-checked every cell):

| Game | Package shape | Walk source Today | Sit-enter Today | Pathing Today | Day-of-week Today |
|---|---|---|---|---|---|
| Oblivion | flat | `handtohandforward.kf` (`humanoid_walk_kf_path`, `npc_spawn/anim_clips.rs`) | `chair_leftenter.kf` (`sandbox_sit_enter_kf_path`, AIP-SIT-001) | no `NAVM` exists. `PGRD` is resident as `PathGridTile` and routed by `systems/pathgrid_path.rs` (`0580afe57`): one cell's grid at a time. Every walking mover takes it once the character controller has blocked its straight walk for 1.5 s (`GridWalk`, `NavPath.grid`; AIP-WALK-003) | evaluated from the `GameCalendar` origin (`package_weekday`, `crates/scripting/src/globals.rs`), plus the date byte (`package_day_of_month`) |
| FO3 / FNV | flat | `mtforward.kf` per gender and child | `chairskirt_leftenter.kf` | `NAVM` within and across resident tiles (`path_from_resident_tiles`, `systems/navmesh_path.rs`) | evaluated from the `GameCalendar` origin (`package_weekday`) |
| Skyrim LE / SE | tree | `1hm_walkforward.hkx` (`SkyrimWalkClip`, `components/ai_anim.rs`) | `chair_leftenter.hkx` on SE (`SKYRIM_SIT_ENTER_PATH`, `asset_provider/animation.rs`, AIP-SIT-002); LE not scanned | `NAVM` (`NVNM` decoded, `decode_nvnm`) | evaluated, Morndas on the launch master and Sundas on SE / AE (Q2, AIP-SCHED-004) |
| FO4 | tree | behaviour graph `MTBehavior.hkx` (`graph_locomotion_system`, `asset_provider/actor_graph.rs`) | none, and the sit positions authored on `FURN` `SNAM` are not read (AIP-SEAT-007) | none: the `NVNM` body never reconciles and its bytes are retained (`decode_nvnm`, `crates/plugin/src/esm/records/misc/world/navigation.rs`) | evaluated from the authored start date (Q2) |
| FO76 | tree | none | none | not measured | not evaluated (FO76 is out of scope, §7.1) |
| Starfield | tree | none: `humanoid_walk_kf_path` → `None`, `populate_skyrim_walk_clip` is Skyrim only (`asset_provider/animation.rs`), and the graph path is gated by its data, not the game (`is_havok_graph`, `asset_provider/archetype_idle.rs`): all 43 Starfield `MT` entries name `.agx` tables, which nothing reads (AIP-WALK-001, Q7) | none, and `FURN` `SNAM` is not read (AIP-SEAT-007) | not measured: `parse_navm`'s coverage table (`world/navigation.rs`) lists no Starfield plugin | evaluated from the authored start date (Q2) |

These hand-written tables are replaced by the census code (AIP-DX-003) and
`pack.ambient` (AIP-DX-001) and regenerated at each phase exit.

---

## 4. Goals and non-goals

### 4.1 Goals

- **AIP-G-001 — No silent decline.** In every in-scope game, every vanilla
  package referenced from an `NPC_` / `CREA` package list either installs or
  produces a decline line with a reason from the closed set in §3. Measured
  by the census tool and the real-data tests.
- **AIP-G-002 — FO3/FNV authored procedures classified.** The census MUST
  put every authored FO3/FNV procedure in R, A or P. Each approximation has
  a §6 row. Each P row identifies its remaining data shapes, explains their
  decline reasons and cites a requirement or tracking issue for them.
- **AIP-G-003 — One ambient driver for both shapes.** Skyrim+ tree-shape
  packages install the same behaviour components as flat-shape ones,
  through the one ambient driver ([PACKAL goal](../engine/packal.md)). No
  system reads a game kind to decide behaviour.
- **AIP-G-004 — Every walker animates from archive data.** In every
  in-scope game, an actor that a package moves plays a walk source from
  that game's own archives.
- **AIP-G-005 — Schedules honour every authored constraint.** Each `PSDT`
  field a game authors (hour, minute, duration, day of week, date) is
  evaluated, or is declined as `unsourced-semantics` with a verify item.
  The month is the one exception: it is decoded, and the ambient driver
  does not evaluate it (AIP-SCHED-002, §6 row 15).
- **AIP-G-006 — Explainable.** For any actor, a console command shows which
  package won, which procedure ran, and why each higher-priority package
  was skipped.

### 4.2 Non-goals

- **AIP-NG-001.** Resolving `NearReference` targets beyond what resolves
  today. The M42 row deprioritised it.
- **AIP-NG-002.** The Scene driver. PACKAL keeps it unchanged
  ([PACKAL §6](../engine/packal.md#6-what-stays-out-of-scope)).
- **AIP-NG-003.** Reproducing the original AI's internal sub-procedures or
  its evaluation timer. ROADMAP keep list: "parse data, don't emulate
  engine".
- **AIP-NG-004.** Navmesh door and cover semantics, triangle-flag path cost
  and dynamic obstacle avoidance. These are owned and excluded by
  [NAVM Pathfinding §2](../engine/navmesh-pathfinding.md#2-scope). A walking
  actor opening a door in its way is not navmesh door semantics: it is
  detected from the character controller's contact, not from a triangle
  flag, and it is AIP-DOOR (§5.11).
- **AIP-NG-005.** Fallout 76 (§7.1).
- **AIP-NG-006.** New animation content. Every walk, sit and cast pose comes
  from the game's own archives. A game whose archives have no source for a
  pose keeps the posture it has today, and the gap is reported.
- **AIP-NG-007.** Sandbox's scored multi-activity selection (eat, sleep,
  idle markers and conversation, weighted by type). Decision Q6 leaves it
  to a follow-up revision.
- **AIP-NG-008.** Closing the approximations of §6 rows 6, 11, 12 and 13:
  Eat consuming food, UseItemAt's `PTDT` item and *Sit Down* flag (beyond
  AIP-SEAT-006), the authored Ambush behaviours and Patrol's
  linked-reference route. Each runs as its row describes.

---

## 5. Requirements by area

### 5.1 Find object types (`AIP-FIND`)

What a Find does on arrival comes from the editor wikis. The GECK: an
inventory object is picked up, an activator activated, a creature attacked,
a hostile NPC attacked, a non-hostile NPC talked to
([GECK: Find Package](https://geck.uesp.net/wiki/Find_Package)). The CS adds
chair (sit in it), container (open it) and door (open it, go through a load
door) ([CS: Find Package](https://cs.uesp.net/wiki/Find_Package)).

The FO3/FNV object-type names come from fopdoc, which lists 0–27, 28 = "??"
and 29 = Actors: Any. xEdit does not agree with itself at the top of the
enum: `wbDefinitionsFO3.pas` matches fopdoc (sparse `29, 'Actors: Any'`),
while `wbDefinitionsFNV.pas` places Actors: Any at 28 (a commented-out `''`
entry removes the 28 slot). Oblivion's enum is in xEdit
`wbDefinitionsTES4.pas` (`PTDT` "Object type", 0–35, with Apparatus 2 and
Soul Gems 17 shifting every later value), which agrees with the comment in
`find_behavior`.

Vanilla `PTDT` type-2 targets in Find packages (census tool
`crates/plugin/examples/ambient_package_census.rs`, output checked into
[docs/engine/npc-spawn-ai-packages.md §13.1–13.3](../engine/npc-spawn-ai-packages.md#13-m42-phase-0-census-output-aip-dx-003)):

| Object type (fopdoc) | FO3 | FNV | Requirement |
|---|---:|---:|---|
| 0 None | 1 | 3 | AIP-FIND-005 |
| 5 Containers | 0 | 2 | AIP-FIND-005 |
| 10 Flora | 0 | 7 | AIP-FIND-002 |
| 11 Furniture | 17 | 16 | AIP-FIND-001 |
| 12 Weapons: Any | 3 | 2 | AIP-FIND-004 |
| 13 Ammo, 17 Alchemy, 18 Food | 5 | 14 | runs today |
| 14 NPCs | 4 | 4 | AIP-FIND-003 |
| 28 (fopdoc "??", xEdit FNV Actors: Any) | 0 | 1 | AIP-FIND-003 / -005 |

- **AIP-FIND-001.** A FO3/FNV Find package whose target is object type 11
  (Furniture) MUST leave the actor `Seated` on a sit marker of the nearest
  furniture reference inside the `PLDT` area, through the existing seat path
  (`seat_at_marker`). Shipped in #6656 (`systems/find_package.rs`).
  **Phase 0: verify** that FO3/FNV sit in a found chair. The
  GECK Find page has no furniture case; the CS page's "Chair: Sit in it" is
  the Oblivion statement. What settles it: a vanilla FO3/FNV type-11 Find
  package observed live, or an editor-documented furniture case.
- **AIP-FIND-002.** A FO3/FNV Find package whose target is object type 10
  (Flora) MUST raise one `ActivateEvent` on the nearest flora reference in
  the area, with the actor as activator. Shipped in #6656
  (`systems/find_package.rs`). **Phase 0: verify** that a Find activates a flora. The GECK Find page has no flora
  case (an inventory object is picked up, an activator activated); the CS
  *Flora* page, which the GECK *Flora* page links to, says that "when
  activated, the harvested ingredient may be added to the actor's
  inventory". What settles it: one of FNV's seven type-10 Find packages
  observed live.
- **AIP-FIND-003.** A FO3/FNV Find package whose target is object type 14
  (NPCs), 15 (Creatures) or Actors: Any MUST select the nearest loaded live
  actor of that class in the area, then apply the GECK arrival rule for
  that actor (attack, or greet). Shipped in #6656
  (`systems/find_package.rs`). **Phase 0: verify** whether Actors: Any is 28 or 29 on each game. What settles it: the GECK
  Find "Object Type" dropdown order, or `VFSFreesideThugPackage` (FNV's one
  type-28 Find) observed live.
- **AIP-FIND-004.** A FO3/FNV Find package whose target is an item class
  MUST pick up the nearest matching placed item through
  `inventory::take_placed_item`. A class with no classifier SHOULD be
  enabled as soon as one lands, and declines until then (AIP-FIND-005).
  State at HEAD on 2026-12-04 (`PackObjectClass::from_object_type`,
  `pack.rs`; `systems/find_package.rs`):

  | Item object types | State |
  |---|---|
  | 2 Armor, 3 Books, 7 Ingredients, 9 Misc, 12 Weapons: Any, 16 Keys | enabled |
  | 4 Clothing, 19 All: Combat Wearable, 20 All: Wearable | no classifier; declines `unsupported-object-type` |
- **AIP-FIND-005.** A Find package with an object type unsupported after
  translation MUST produce a decline line with reason
  `unsupported-object-type` and the raw number. FO3/FNV examples include
  None (0), Activators (1), Containers (5), Doors (6), Lights (8) and Actor
  Effects (24–27). Oblivion uses the mapping in AIP-FIND-006, with Doors
  covered by AIP-DOOR-006. Shipped in #6656 (`npc_spawn/ai_package.rs`).
- **AIP-FIND-006.** Oblivion Find packages with an object-type target MUST
  be classified through Oblivion's own numbering (xEdit
  `wbDefinitionsTES4.pas`), translated into one canonical object class
  inside `crates/plugin`, so that `find_package_system` never reads the
  game. Shipped in #6662: the decode translates Oblivion's enum into
  `PackObjectClass` and the driver installs from the class
  (`find_target_for`, `ai_package.rs`). Armor (3) and Clothing (5)
  stay declined because `CLOT` and `ARMO` share one item kind, and Soul Gems
  (17) are no item record.
- **AIP-FIND-007.** An Oblivion Find whose target is a container MUST raise
  one `ActivateEvent` on it with the actor as activator ([CS: Find Package](https://cs.uesp.net/wiki/Find_Package)).
  Shipped in #6662 (`systems/find_package.rs`).
- **AIP-FIND-008.** An Oblivion Find whose target is a chair MUST leave the
  actor `Seated` on that chair ([CS: Find Package](https://cs.uesp.net/wiki/Find_Package)).
  The fixture uses the seat path delivered by AIP-SIT-001 and asserts
  `Seated` for the chair. The known vanilla Find-a-chair packages name a
  base their cell lacks (`GottlefontHouse`'s bench) or a tree, so this case
  is unit-gated.

### 5.2 UseWeapon (`AIP-UW`)

The source is [GECK: Use Weapon Package](https://geck.uesp.net/wiki/Use_Weapon_Package).
The `PKW3` layout is from fopdoc. `PKW3`, `PTD2` and `PLD2` are decoded
today (`PackUseWeapon`, `crates/plugin/src/esm/records/misc/pack.rs`).

Vanilla UseWeapon packages with a weapon class (`PTDT` type 2; uncommitted
census, §3). The fopdoc / xEdit names for 21 and 23 are contradicted by the
EditorIDs of every vanilla package that authors them: melee and unarmed
practice at 21 "Ranged", gunfire at 23 "NONE". The name for 22 (Melee) fits
its packages: the sparring and target-dummy packages read melee, and the
four `VRRCInitiation` packages name no weapon. The order Oblivion uses
(xEdit TES4: 23 None, 24 Melee, 25 Ranged), shifted down by two, reads
21 None, 22 Melee, 23 Ranged and fits every package except
`CitInitiatePracticeMelee*`, which reads melee rather than unarmed at 21.
That fit is evidence, not a source, so 21 and 23 stay a verify item
(AIP-UW-009, decision Q1).

| Value | fopdoc / xEdit name | FO3 | FNV | Vanilla EditorIDs |
|---:|---|---:|---:|---|
| 12 | Weapons: Any | 2 | 0 | `MS08HarknessConfrontZimmerShoot`, `MQ01DefendCheckpoint` |
| 21 | Weapons: Ranged | 2 | 1 | `CitInitiatePracticeMeleeA0x24` / `B0x24`, `LittleBusterUnarmedPractice8x4` |
| 22 | Weapons: Melee | 0 | 6 | `VRRCInitiation1PACKAGE`…`4`, `FortLegionarySparringPackage`, `VHDLegionLegateCampAttackTargetDummyPackage` |
| 23 | Weapons: NONE | 19 | 13 | `MisfitsShootGood` / `Bad`, `VOVNVAliceHostetlerShootsBecky`, `TenpennyGuardTargetPracticePackage1`, `BobPRacticeRifle18x4` |

- **AIP-UW-001.** A UseWeapon actor whose package authors a `PLDT` location
  MUST be inside that location's radius before its volley is raised
  (`UseWeaponPackageStarted`). Shipped in #6656; the actor is not walked
  there (`systems/use_weapon_package.rs`).
- **AIP-UW-002.** When the package authors a `PLD2` target location, the
  actor MUST hold fire until its target is inside that location (GECK
  *Target Location*). Shipped in #6656 (`use_weapon_package.rs`).
- **AIP-UW-003.** With Hold Fire When Blocked set, an actor MUST NOT fire
  while a movable object blocks the line of fire to its target (GECK), as
  tested by a physics ray query. Shipped, at HEAD on 2026-12-04
  (`systems/script_requests.rs`, `movable_object_blocks_fire`; test
  `hold_fire_when_blocked_waits_for_a_movable_object_to_clear`).
- **AIP-UW-004.** With Always Hit set, every shot MUST resolve as a hit on
  the package target, whatever it strikes first. Shipped, at HEAD on
  2026-12-04 (`systems/script_requests.rs`; test
  `always_hit_lands_on_a_target_out_of_reach`).
- **AIP-UW-005.** Between volleys, the wait MUST come from the `PKW3` pause
  range, not from the weapon's attack interval (as before #6656). Shipped in #6656
  (`systems/script_requests.rs`). The midpoint of the
  range is the deterministic stand-in (§6).
- **AIP-UW-006.** Crouch To Reload SHOULD put the actor in its sneak
  stance for the length of each reload. The pose exists (archive scan at
  HEAD on 2026-11-19, `crates/nif/examples/kf_root_probe.rs`): FNV's
  `Fallout - Meshes.bsa` ships 59 `meshes\characters\_male\sneak<class>reload<letter>.kf`
  clips (1hp 19, 2ha 10, 2hh 6, 2hl 3, 2hr 21) and FO3's ships 26. In
  `sneak2hrreloadg.kf` and `sneak1hpreloadg.kf` the `Bip01 NonAccum` height
  is 25.0 for the whole clip, against 64.4–65.4 in the standing
  `1hpreloadg.kf` and `2hrreloadd.kf`: a crouch. Shipped in rev 20:
  `npc_spawn::load_sneak_reload_clips` resolves one clip per FO3/FNV weapon
  animation class once per cell load, and `use_weapon_system` holds that clip
  on the actor's `AnimationPlayer` for each `PKW3` pause between volleys,
  handing the actor's own animation back before the next volley
  (`crouch_to_reload_holds_the_pose_through_the_pause`). The pause is this
  runtime's reload: auto fire, whose burst is a clip, has none, so the flag
  does nothing there. Which clip the original picks per class is not sourced;
  the engine's choice is §6 row 18.
- **AIP-UW-007.** A UseWeapon package with no `PTD2` MUST fire along the
  actor's facing direction ("fire weapon in the air in the direction they
  are facing", GECK). Shipped in #6656 (`systems/script_requests.rs`).
- **AIP-UW-008.** A UseWeapon package whose `PTDT` is object type 12
  (Weapons: Any) MUST use the actor's equipped weapon, or else its first
  inventory weapon (a Redux choice, §6 row 14). Shipped for 12 and 22 in
  #6656 (`use_weapon_package.rs`). Values 21 and 23 follow AIP-UW-009.
- **AIP-UW-009.** Each of object types 21, 22 and 23 MUST stay declined
  with reason `unsourced-semantics` until its label is settled (22 by
  decision Q1, 21 and 23 by Phase 0), and then run by AIP-UW-008's rule
  restricted to that class. A melee class means the `WEAP` animation types
  Melee (1 Hand) and Melee (2 Hand) (xEdit `wbWeaponAnimTypeEnum`,
  `wbDefinitionsFNV.pas:2844-2847`). **Phase 0: verify** the 21 and 23
  labels on FO3 and FNV, and whether Hand to Hand counts as melee. What
  settles it: the GECK Use Weapon "Weapon type" dropdown, or one 21, one 23
  and `FortLegionarySparringPackage` (22) observed in the original game.

### 5.3 CastMagic and UseMagic (`AIP-CAST`)

- **AIP-CAST-001.** (withdrawn, rev 6) The five vanilla Oblivion CastMagic
  packages do not carry a spell the way the CS describes (§9, "Measured,
  found in Phase 4"): four of them name no spell in `PTDT`, so there is no
  spell to cast. Oblivion's procedure 11 stays class D with reason
  `unsourced-semantics` (AIP-CAST-004) until a source says which spell an
  actor picks when the package names a reference. The CS statement it
  rested on is [CS: Cast Magic Package](https://cs.uesp.net/wiki/Cast_Magic_Package).
- **AIP-CAST-002.** (withdrawn, rev 6) A consequence of AIP-CAST-001; the
  same measurement applies.
- **AIP-CAST-003.** A Skyrim+ `UseMagic` leaf SHOULD install a runtime that
  casts through `byroredux_scripting::magic_effects::cast_spell`
  (`magic_effects.rs`), with its `CastTimeMin/Max` and `CoolDownTimeMin/Max` inputs
  bounding the cadence and `HoldWhenBlocked` withholding the cast while "an
  actor other than the target is in the way"
  ([CK: UseMagic](https://ck.uesp.net/wiki/UseMagic_(Procedure))). The CK's
  blocker is an actor, not AIP-UW-003's movable object.
- **AIP-CAST-004.** On FO3 and FNV, procedure 11 MUST stay class N. No
  runtime is built for it, because no vanilla package authors it (§3.1).
  A modded package that uses it produces a decline line with reason
  `unsourced-semantics`, because fopdoc lists 11 as "??" and xEdit names
  it for TES4 only (`wbPackageTypeEnum`, §3.1). Shipped in #6656
  (`ai_package.rs`); Oblivion's procedure 11 takes the same
  decline.

### 5.4 Furniture markers and seating (`AIP-SEAT`)

Skyrim+ `BSFurnitureMarker` / `BSFurnitureMarkerNode` positions carry an
`AnimationType`; nif.xml (`docs/legacy/nif.xml:2221-2226`) documents 1 Sit,
2 Sleep and "4 = Lean … Used for lean animations?". Round 1's mesh census
(uncommitted, §3) read every position in the vanilla mesh archives:

| Archive | NIFs with markers | `AnimationType` 0 | 1 | 2 | 3 | 4 |
|---|---:|---:|---:|---:|---:|---:|
| `Skyrim - Meshes0.bsa` | 197 | 0 | 208 | 49 | 0 | 2 (`railleanmarker.nif`, `wallleanmarker.nif`) |
| `Skyrim - Meshes1.bsa` | 44 | 0 | 72 | 10 | 0 | 0 |
| `Fallout4 - Meshes.ba2` | 19 | 71 | 0 | 0 | 0 | 0 |

- **AIP-SEAT-001.** The Skyrim+ `AnimationType` value 4 MUST resolve to
  `FurnitureMarkerKind::Lean`. Shipped in #6656: 4 resolves to `Lean` and
  3 to the `Sit` default (`furniture_component`,
  `byroredux/src/cell_loader/references/attach.rs`, with its test beside it).
  The fault had been latent while Skyrim had no sit-enter clip and would
  have become live with AIP-SIT-002. Only 19 FO4 NIFs carry a marker block,
  all with value 0; FO4 authors its sit positions on the `FURN` record
  instead (AIP-SEAT-007).
- **AIP-SEAT-002.** Legacy (Oblivion / FO3 / FNV) markers MUST resolve to a
  marker kind from the `furnituremarkerXX` they refer to, through a table
  checked in from a census, and refs 19, 20 and 22 MUST NOT resolve to Sit.
  Today refs 1–10 resolve to Sleep, 19 to Lean, 20 and 22 to Other (a kind
  no seating or sleeping procedure takes) and the rest to Sit
  (`legacy_marker_animation_type`, `crates/nif/src/import/mod.rs`, test
  `legacy_marker_numbers_separate_beds_leans_and_work_spots_from_seats`;
  written 2026-12-07). The editor wikis give ranges only, "1 -
  10 for beds, and 11 - 20 for chairs", and say the idle manager uses the
  function to pick the animation to get into and out of furniture
  ([CS: GetFurnitureMarkerID](https://cs.uesp.net/wiki/GetFurnitureMarkerID);
  the geckwiki.com page of the same name). The FO3 and FNV `IDLE` records
  are finer: they test `GetFurnitureMarkerID`, and the clips under each
  value are these (`scripts/idle-marker-census.py`, 2026-12-07):

  | Ref | Clips the idle records select | Seat |
  |---:|---|---|
  | 1, 2 | bed, left and right | no (Sleep) |
  | 3, 4 | floor bed, left and right | no (Sleep) |
  | 5, 6 | floor sleep, left and right | no (Sleep) |
  | 11–14 | chair, entered from left, right, back, front | yes |
  | 15 | stool | yes |
  | 16 | tranquility pod chair | yes |
  | 17 | sit on the floor | yes |
  | 18 | restrained sit | yes |
  | 19 | wall lean | no (Lean) |
  | 20 | child at a bar | no |
  | 22 | work stations: bar, repair, workbench, console, terminal, blackboard, stove | no |
  | 21, 23, 26 | none, in any FO3 / FNV master or DLC | — |

  Which NIFs author each ref is recorded in
  [NPC Spawn → AI Packages §5](../engine/npc-spawn-ai-packages.md#marker-and-clip-evidence);
  one couch authors 20 beside the child-bar marker.
- **AIP-SEAT-003.** Sandbox, Eat and UseItemAt MUST NOT seat an actor on a
  `Lean` or `Sleep` marker. Today this holds by kind (`is_sit_marker`
  accepts `Sit` only, `systems/sandbox.rs`); it is breached only through
  a misclassified marker (AIP-SEAT-001, AIP-SEAT-002).
- **AIP-SEAT-004.** A Sleep package with no bed marker in range MUST idle
  the actor at its Sleep location and MUST NOT seat it on a sit marker
  (decision Q3). Shipped in #6656 (`systems/eat_sleep.rs`, test
  `a_sleeper_with_no_bed_idles_and_never_takes_a_chair`).
- **AIP-SEAT-005.** A creature MUST NOT be posed with a clip authored for
  another skeleton. Today this holds: creatures never take furniture
  (#5495, test `a_creature_actor_never_takes_furniture`, gate
  `docs/smoke-tests/m42-package-procedures.sh`). A creature MAY take a
  marker once a sit clip for its own skeleton is shown to exist. That
  clip exists in two vanilla directories (archive scan at HEAD on
  2026-11-19): `meshes\dlc04\creatures\hillfolk2and3\anims\idleanims\`
  (`specialidle_chairenter.kf`, `dynamicidle_chairsit.kf`,
  `specialidle_chairexit.kf`; FO3's `PointLookout - Main.bsa`) and
  `meshes\dlc05\creatures\alien\idleanims\` (`specialidle_enterchair.kf`,
  `specialidle_exitchair.kf` and the two `…chaircap.kf` variants; FO3's
  `Zeta - Main.bsa`). FNV's `Fallout - Meshes.bsa` also holds both
  directories. The FO3 idle records select them: Point Lookout's hill folk on
  refs 11–14 and Mothership Zeta's aliens on refs up to 14, both entering on
  14 (`scripts/idle-marker-census.py`). No Oblivion creature directory has one (its creature sit and
  sleep clips are idles such as the dog's `specialidle_sit.kf`, and no
  other Skyrim skeleton has a chair clip in `Skyrim - Animations.bsa`).
- **AIP-SEAT-006.** A UseItemAt package whose `PTDT` names a
  non-furniture item MAY play an authored idle for that item, if one
  resolves from the package's idle collection. Otherwise the actor stands
  at the location (today).
- **AIP-SEAT-007.** On FO4 and Starfield, a furniture reference's sit
  positions MUST come from its `FURN` record's `SNAM` marker parameters
  (offset, Rotation Z and keyword per marker: xEdit `wbSNAMMarkerParams`,
  `wbDefinitionsFO4.pas:5314-5332`, used by `FURN` at 6915;
  `wbDefinitionsSF1.pas:6881-6892`, used by `FURN` at 12208), translated
  into `FurnitureMarker` at the plugin boundary. At HEAD on 2026-11-18 `FURN` is read for its model and its `KWDA`
  keywords, and no `SNAM` marker is decoded (`extract_records_with_modl`,
  `crates/plugin/src/esm/records/dispatch_world_placement.rs`). The
  observable is a unit test that decodes a `FURN` fixture into markers.

- **AIP-SEAT-008.** A procedure that searches near its package location MUST
  centre the search on that location, and a Near Editor Location on the
  actor's editor placement (`EditorPlacement`), not on where the actor
  stands: Travel, Wander (and so Patrol, which runs on Wander's core),
  Guard, Ambush, Sandbox, Eat and Sleep, through `travel::package_home`
  (#7225, #7254, #7262). The GECK gives the Sandbox package's Wander
  Location as Standard Location data ([GECK: Sandbox Package](https://geck.uesp.net/wiki/Sandbox_Package)), whose
  default is Near Editor Location ([GECK: Packages, Standard Location](https://geck.uesp.net/wiki/Category:Packages)); 424 FNV and 72 FO3 Sandbox packages author that type.
  An actor with no editor placement (a script-created one) keeps its
  current position. Observable: a test per procedure that a Near Editor
  Location package seats or wanders around the placement after the actor
  has moved away from it.

### 5.5 Sit-enter beyond FO3/FNV (`AIP-SIT`)

- **AIP-SIT-001.** Oblivion seating MUST hold a sit-enter clip from
  `Oblivion - Meshes.bsa`, with a verified path. Built in rev 10:
  `sandbox_sit_enter_kf_path(Oblivion)` returns the clip (it was `None`,
  marked "deferred"), pinned by the unit test
  `sit_enter_kf_path_covers_the_kf_era_games`, and seen live (rev 12):
  `m42-oblivion-packages.sh` seats the Bravil castle's dinner guests on
  it at 21:00. Oblivion has no Sandbox procedure, so its seating comes
  from Eat, not from a sandboxer. The clip is `meshes\characters\_male\idleanims\chair_leftenter.kf` (archive
  scan at HEAD on 2026-11-19, `crates/nif/examples/kf_root_probe.rs`). It is
  the counterpart of FO3/FNV's `chairskirt_leftenter.kf`: both last 1.13 s,
  both bind `Bip01` as the accumulation root and drop it onto the seat
  (−51.6 units against −50.7), with `Bip01 NonAccum` going from 67.4 to 38.4
  (66.7 to 36.9). The three other enter clips (`chair_rightenter` −51.4,
  `chair_backenter` −53.7, `chair_forwardenter` −55.4) do the same, and
  the loop `dynamicidle_sit.kf` does not (its `Bip01` is flat, the
  M42.0 float). Oblivion has no `_female` directory, so both genders take
  the `_male` clip.
- **AIP-SIT-002.** Skyrim SE seating MUST produce a seated pose from the
  game's own animation data: a furniture-enter HKX clip, or the behaviour
  graph's furniture state. Shipped (rev 11, seen live in rev 12 with
  `m42-skyrim-ambient.sh`): the clip
  `meshes\actors\character\animations\male\chair_leftenter.hkx`
  (`asset_provider::load_skyrim_sit_clip`), which also reaches an actor with
  no `AnimationPlayer` and is removed on un-seating. For a Sit marker that
  carries a heading, the actor's root goes to the furniture's floor
  (`seat_world_transform`). How the original engine reads the marker height
  is **Phase 0: verify** (nif.xml says only "Offset of furniture marker"),
  settled by observing an original Skyrim sitter against the marker or by an
  editor source. Skyrim LE was not scanned. The clip evidence is recorded in
  [NPC Spawn → AI Packages §5](../engine/npc-spawn-ai-packages.md#marker-and-clip-evidence).
- **AIP-SIT-003.** FO4 and Starfield seating SHOULD drive the actor's
  behaviour graph into its furniture state, through the same path
  `graph_locomotion_system` uses for walking, rather than through a parked
  clip. Both games' `RACE` subgraph data has a Furniture role (`SRAF` role
  2: xEdit `wbDefinitionsFO4.pas:11317`, `wbDefinitionsSF1.pas:16748-16766`).
  The seat positions come from AIP-SEAT-007.
- **AIP-SIT-004.** Seating MUST resolve its clip through one
  per-game lookup at the asset boundary (today `anim_clips.rs`). Seat
  systems MUST NOT read the game kind.

### 5.6 Schedules (`AIP-SCHED`)

`PSDT` fields authored by the vanilla masters (census tool
`crates/plugin/examples/ambient_package_census.rs`, output checked into
[docs/engine/npc-spawn-ai-packages.md §13.1–13.6](../engine/npc-spawn-ai-packages.md#13-m42-phase-0-census-output-aip-dx-003); the
`PSDT` counts are also reproduced by
`crates/plugin/tests/package_schedule_census.rs`):

| Master | `PSDT` | Day-of-week constrained | Month byte | Date byte |
|---|---:|---:|---|---|
| `FalloutNV.esm` | 4 163 | 53 | −1 on all | 0 on all |
| `Skyrim.esm` | 5 961 | 53 | −1 on all | 0 on all |
| `Fallout4.esm` | 3 828 | 4 | −1 on 1 956 (form version < 122), 0 on 1 872 (form version ≥ 122) | 0 on all |
| `Starfield.esm` | 3 548 | 1 | 0 on all (every record form version ≥ 122) | 0 on all |

Only Oblivion authors a date (`PackSchedule::date` doc, `pack.rs`),
and it is evaluated today (§3.3), so no date requirement follows. The
Skyrim+ `PSDT` day-of-week byte uses the same enum as FO3/FNV, 0 Sunday …
6 Saturday plus four groups (xEdit `wbPackageScheduleDayOfWeekEnum`,
`wbDefinitionsCommon.pas:8007-8025`).

- **AIP-SCHED-001.** On Skyrim, FO4 and Starfield, the `PSDT` day of week
  MUST be tested against the game calendar, whose first weekday
  AIP-SCHED-004 sets (decision Q2). Shipped in #6658: `package_weekday`
  reads the calendar's origin (`crates/scripting/src/globals.rs`).
- **AIP-SCHED-002.** The `PSDT` month byte MUST be decoded into
  `PackSchedule` as one canonical value (a month 0–11, a season 12–15, or
  "any"), with the record-version offset applied inside `crates/plugin`:
  xEdit stores month + 1 on records of form version ≥ 122, so a stored 0
  there is "any" (`wbPackagePSDTMonthValueToStr` /
  `wbPackageScheduleMonthEnum`, `Core/wbDefinitionsCommon.pas`). The census
  agrees: every FO4 and Starfield month-0 record is version ≥ 122. No vanilla master
  authors a month constraint, so the observable is a unit test on a
  synthetic record. Shipped in #6658 (`pack.rs`). No calendar the
  engine runs exposes the month of the year yet, so the decoded month is not
  evaluated (`npc_spawn/ai_package.rs`).

- **AIP-SCHED-003.** A zero-duration window (#3352) MUST stay unselectable
  until its meaning is sourced, and each such package MUST produce a decline
  line with reason `unsourced-semantics`. For four Oblivion types the CS
  gives it. A Travel package runs until the location is reached, with Must
  Complete and Must Reach Location deciding what may interrupt it
  ([CS: Travel Package](https://cs.uesp.net/wiki/Travel_Package)). A Follow
  or Accompany package "will not end until a package of higher precedence
  needs to start" ([CS: Follow Package](https://cs.uesp.net/wiki/Follow_Package),
  [CS: Accompany Package](https://cs.uesp.net/wiki/Accompany_Package)). The
  [CS guide, Appendix 3, Wander](https://cs.uesp.net/wiki/A_beginner%27s_guide_-_Appendix_3)
  adds a fourth case (#8183). With neither flag, the actor wanders until a
  higher-priority package takes over. Must Complete has no effect. Must Reach
  Location defers reevaluation until arrival, then the same priority rule
  applies. These four Oblivion cases have a source, but the runtime still
  declines all four (`PackSchedule::is_unsatisfiable`). The vanilla
  masters author the window on other types too, Find and UseItemAt among
  them, and on FO3 and FNV, which those pages do not describe. The GECK says
  only that "the schedule cannot be in less than one hour blocks"
  ([GECK: Packages](https://geck.uesp.net/wiki/Category:Packages)).
  In [the original FO3](../smoke-tests/zero-duration-packages.md), the
  Rivet City day guard ran Travel package `000B8973` around 06:30 after a
  06:00 start with zero duration. This rules out an empty window for
  that package. **Phase 0: verify** the remaining cases.
  Shipped in #6658: `pack.ambient`
  names each such package as `declines: unsourced-semantics`, and the debug
  log carries the line (test
  `a_zero_duration_window_is_declined_as_unsourced`, `ai_package.rs`).
- **AIP-SCHED-004.** The weekday origin MUST be one value resolved at load
  and held on the calendar resource, and `package_weekday` MUST NOT read
  the game kind (R5, the translation boundary). Shipped in #6658: the origin
  is held on `GameCalendar` (`crates/scripting/src/globals.rs`) and
  `package_weekday` no longer reads the game kind; the per-game rule lives in
  `weekday_origin` (`crates/plugin/src/esm/records/calendar.rs`). Skyrim's origin depends on the edition
  (decision Q2): the loader uses the master HEDR to select ByroRedux's
  origin. Positive versions below 1.0 give Morndas, versions at or above
  1.6 give Sundas, and other versions leave the origin unset. The
  [fresh-start check](../smoke-tests/skyrim-fresh-weekday.md) (#8184)
  records HEDR 0.94 for classic Skyrim and 1.71 for SE. These headers
  identify which rule ByroRedux applies. The original weekday by edition
  remains **Phase 0: verify** (Q2).

### 5.7 Package flags (`AIP-FLG`)

The flag names and meanings are from the GECK Packages page and UESP's
Oblivion PACK page. Shipped in #6656 (decision Q4 took
this area): the ambient driver reads Once Per Day, Must Complete and
Continue If PC Near (`byroredux/src/npc_spawn/package_flags.rs`). The
script-package slot also reads Must Complete and Must Reach Location
(`crates/scripting/src/script_packages.rs`).

- **AIP-FLG-001.** An ambient package with Once Per Day set MUST NOT win
  selection again within 24 game hours of the moment it was first selected
  ("a 24 hour block beginning when the package was first selected", GECK).
- **AIP-FLG-002.** An ambient package with Must Complete set MUST keep
  winning, even after its schedule window closes, until its procedure
  reports done: Travel arrived, Find count met, UseWeapon bursts fired. A
  procedure with no Done state (Sleep, Eat, Wander, Sandbox, Guard) holds
  until something ends it ([GECK: OnPackageDone](https://geck.uesp.net/wiki/OnPackageDone) lists an expired duration as a
  completion cause unless Must Complete is set, and says wanders, sleeps and eats have no Done
  state; [GECK: Guard Package](https://geck.uesp.net/wiki/Guard_Package): a Must Complete guard package never completes; the
  owner kept the hold, #7224). A higher-priority package whose window is
  open still wins over a held one. An explicit `EvaluatePackage` drops the
  held package and re-evaluates ([GECK: EvaluatePackage](https://geck.uesp.net/wiki/EvaluatePackage): it "will still drop that
  package and force a reevaluation of the package list", #7243).
- **AIP-FLG-003.** An ambient package with Continue if PC near set MUST
  keep winning past its window while the player is in the actor's cell. The
  GECK's flag text is "will not terminate … so long as the PC is nearby.
  Primarily used to keep shops open", and `IsContinuingPackagePCNear`
  defines the case: the actor "wants to switch to a new package but can't
  because the player is in the same cell"
  ([CS: IsContinuingPackagePCNear](https://cs.uesp.net/wiki/IsContinuingPackagePCNear);
  the GECK and CK pages of the same name).

### 5.8 Skyrim+ ambient tree (`AIP-TREE`)

- **AIP-TREE-001.** The ambient driver MUST choose a tree-shape package's
  leaf by evaluating each candidate leaf's own conditions, in tree order.
  Shipped in #6660 (`npc_spawn/ai_package/tree.rs`): the first
  leaf whose own conditions pass and that has a runtime wins, and a
  `Sandbox`, then a `Patrol`, leaf keep their precedence from
  [PACKAL §5](../engine/packal.md#5-second-slice-skyrim-ambient-patrol-shipped-2026-08-19).
- **AIP-TREE-002.** A `Travel` leaf MUST install `TravelBehavior`, with
  its destination resolved through the Scene driver's `input_destination`.
  The `Travel` leaf shipped in #6660 (`tree.rs`), but it resolves
  the destination in `tree.rs` from the leaf's `Location` input.
  `input_destination` is still private to `crates/scripting/src/package.rs`
  (checked at HEAD on 2026-11-18), so the sharing this requirement asks for
  is open, and an alias or keyword-link destination declines as
  `UnresolvedInput`.
- **AIP-TREE-003.** `Sleep` and `Eat` leaves MUST install `SleepBehavior` and
  `EatBehavior`, with the location from the leaf's `Location` input.
- **AIP-TREE-004.** `Sit` and `UseIdleMarker` leaves SHOULD install the
  seat runtime. Seating needs AIP-SIT-002 / 003.
- **AIP-TREE-005.** A `ForceGreet` leaf on an actor's own package list MUST
  install the Dialogue behaviour under the #5376 rule (fully modelled
  conditions only). Shipped in #6660 (`tree.rs`).
- **AIP-TREE-006.** `Follow`, `Escort`, `Guard`, `Wander` and `Flee` leaves
  SHOULD install their FO3/FNV counterparts' components. Wander installs
  only when it is the root leaf (PACKAL §5 found every vanilla Wander
  nested inside another template).
- **AIP-TREE-007.** Any other leaf MUST produce a decline line with reason
  `no-runtime` and the leaf name.
- **AIP-TREE-008.** FO4 and Starfield tree packages MUST go through the same
  ambient driver code path as Skyrim. A per-game difference in leaf names or
  input layout MUST be resolved at the `PackRecord` decode, never in the
  driver.

### 5.9 Walk sources and pathing (`AIP-WALK`)

- **AIP-WALK-001.** A Starfield actor moved by a package MUST animate from
  Starfield's own archive data. xEdit settles the record shape: Starfield's
  `RACE` carries the same Subgraph Data group as FO4, role 0 = MT
  (`wbDefinitionsSF1.pas:16748-16766`), which the `RACE` decode reads
  (`subgraph_data`, `crates/plugin/src/esm/records/actor/race.rs`).
  Shipped in part in #6663: the graph path is gated by its data, not the
  game (`is_havok_graph`, `asset_provider/archetype_idle.rs`). All 43
  Starfield `MT` entries name `AnimTextData\Tables\Graphs\*.agx` tables
  (§9, "Measured, found in Phase 5"), which exist in the archives and have
  no reader, so Starfield resolves nothing through it yet. The reader is
  AIP-WALK-005 (decision Q7).
- **AIP-WALK-002.** On FO4, a package's walk legs MUST route over `NAVM`
  once the `NVNM` body decodes. No design owns that decode:
  [NAVM Pathfinding §9](../engine/navmesh-pathfinding.md#9-rollout) item 5
  names it as a prerequisite and disclaims it. This PRD depends on it and
  does not build it; Phase 0 files it as an issue.
- **AIP-WALK-003.** An Oblivion walking mover whose straight walk has been
  held for 1.5 s MUST route over its cell's `PGRD` when both start and goal
  snap onto that grid (decision Q5; the design, including what "held" means,
  is [NAVM Pathfinding §11](../engine/navmesh-pathfinding.md#11-oblivion-pathgrids-pgrd)).
  Shipped on 2026-11-18 and 2026-11-19 (`0580afe57`, then rev 8;
  `systems/pathgrid_path.rs`). The `PGRI` inter-cell links are out of the
  requirement, as decided. Observable: the tests
  `a_traveler_blocked_by_a_wall_takes_the_pathgrid_and_arrives`
  (`travel.rs`), `a_guard_blocked_on_its_way_back_takes_the_pathgrid`,
  `a_follower_blocked_by_a_wall_takes_the_pathgrid`,
  `a_wander_leg_blocked_by_a_wall_takes_the_pathgrid_before_it_re_picks`,
  `a_cached_walk_step_blocked_by_a_wall_takes_the_pathgrid` and
  `a_traveler_with_a_clear_straight_walk_never_takes_the_pathgrid`. No
  system test covers Escort, which shares Follow's and Guard's pattern.
- **AIP-WALK-004.** The walk-source lookup MUST stay at the asset boundary
  (`anim_clips.rs`, `asset_provider/`). The walk-animation systems
  (`npc_walk_animation_system`, `graph_locomotion_system`) MUST NOT read the
  game kind. Today this holds (`systems/walk_anim.rs` and
  `systems/graph_locomotion.rs` name no `GameKind`); the requirement keeps
  it under AIP-WALK-001.
- **AIP-WALK-005.** The Starfield `.agx` animation-text format MUST be
  specified by a design under `docs/engine/` before any reader code is
  written (decision Q7), and this PRD's Related table MUST then link it. The
  observable is the design file and the gate resolving the link (E11).

### 5.10 Explainability and measurement (`AIP-DX`)

`pack.ambient` shipped in #6656 (`byroredux/src/commands/pack_ambient.rs`;
[PACKAL §8](../engine/packal.md#8-tooling) proposed it). The older reader
`cell.owners [<gx> <gy>]` (`byroredux/src/commands/world_info.rs`)
lists, for one exterior grid cell, each actor with an `AmbientPackageRuntime`
and its winning package, with no decline reason and no interior form.
AIP-DX-006 builds on that query rather than copying it.

- **AIP-DX-001.** `pack.ambient <entity>` MUST print the actor's package
  list in priority order, one row per package with: the procedure (byte or
  leaf name), whether its schedule is open, whether its conditions passed
  and whether they were fully modelled, and the install or decline result
  with its reason.
- **AIP-DX-002.** Every decline MUST log one debug line with the package
  FormID, EditorID, procedure and reason. Shipped in #6656 and #6660: Find,
  UseWeapon, procedure 11 and tree leaves log their decline reason
  (`ai_package.rs`; `ai_package/tree.rs`).
- **AIP-DX-003.** The counts behind this PRD's tables MUST come from
  checked-in code, not from scripts, and the census MUST print each authored
  procedure's §3 class per master. At HEAD on 2026-11-18 two pieces exist:
  `crates/plugin/tests/package_schedule_census.rs` (the `PSDT` field counts
  of §5.6) and the `real_*_esm_package_install_counts` tests (AIP-DX-004).
  The legacy furniture-marker counts of AIP-SEAT-002 have one too
  (`crates/nif/examples/furniture_marker_census.rs`, with
  `crates/nif/examples/kf_root_probe.rs` for the clip checks). The §3.1
  procedure counts per master, the §5.1 and §5.2 object-type counts, the
  Skyrim and FO4 marker counts of §5.4 and the number of `FURN` records that
  author `SNAM` (AIP-SEAT-007) have no checked-in tool; until one exists
  those tables are **Phase 0: confirm** figures (§3 census provenance).
- **AIP-DX-004.** An ignored real-data test MUST report install and decline
  counts by procedure or leaf for each master in the §7.2 census.
  At HEAD on 2026-11-24 (`f683f374f`), the six
  `real_*_esm_package_install_counts` tests in `npc_spawn/ai_package.rs`
  group by `procedure_name`, which reads the flat procedure number.
  Per-leaf reporting is open. The tree report must identify the selected
  leaf on install and the evaluated leaves with their reasons on decline.
- **AIP-DX-005.** `pack.ambient <entity>` MUST also print the actor's walk
  animation source and its cached waypoint count. At HEAD on 2026-11-24
  (`f683f374f`), `commands/pack_ambient.rs::walk_line` reports routing and
  waypoint count. Reporting the bound walk animation source is open.
- **AIP-DX-006.** `pack.ambient` with no argument MUST list every actor that
  has an `AmbientPackageRuntime`, with its winning package or its decline
  reason, in interiors and exteriors alike.

### 5.11 Door passage (`AIP-DOOR`)

In the rev 13 Oblivion live gate, the Moth priest reached a closed door
and stopped on his route to a container. Package-driven passage remains
open under AIP-DOOR-002.

**At HEAD (2026-11-22).**

- The [Door Runtime design's Phase 1 status](../engine/door-runtime.md#5-phase-1-status-7059)
  tracks delivery of the AIP-DOOR-001 dependency.
- The character controller's result does not name what blocked a step:
  `CharacterMoveResult` carries `translation`, `grounded` and
  `is_sliding_down_slope`. The sweep's hits are observable:
  `PhysicsWorld::move_character_observing` reports each hit's collider as a
  `CharacterSweepHit` (`crates/physics/src/world/queries.rs`, since
  `3f5223823`; at HEAD on 2026-12-04). Only the input replay trace consumes
  it, and no locomotion system does. AIP-DOOR-002 is unblocked for sequence
  doors.
- Census (uncommitted; `Locked` is the reference's `XLOC`): in-cell doors
  are `DOOR` placements with no teleport, over each master's interior cells.

| Master | Interior `DOOR` refs | Load doors | In-cell doors | of them locked | Cells with an in-cell door | of those with a `PGRD` |
|---|---|---|---|---|---|---|
| Oblivion | 5,480 | 3,324 | 2,156 | 561 | 807 of 1,855 | 741 |
| Fallout 3 | 2,773 | 723 | 2,050 | 158 | 241 of 421 | 0 (navmesh) |
| Fallout New Vegas | 2,095 | 617 | 1,478 | 162 | 203 of 388 | 0 (navmesh) |
| Skyrim SE | 2,557 | 973 | 1,584 | 464 | 334 of 590 | 0 (navmesh) |

**What the original games do (sourced).** An animating door "runs its
animation when activated. Usually this means swinging open" (CS and GECK
*Door*). The `Minimal Use` door flag means "NPCs will not use this door when
path finding through the cell" (CS *Door*); GECK words it as keeping NPCs
from using the door as a shortcut. A Find package whose target is a door
"opens it" and, for a load door, goes through (CS *Find Package*). An
actor does not unlock a load door to travel through it, but must own it, be
in the owning faction or carry the key, "otherwise their AI package will not
start" (CK *Locking and Unlocking Doors*). An actor that carries a locked
door's matching key unlocks it and enters (CS and CK *Key*: "automatically";
the Fallout 4 CK page says "may"). The `DOOR` record's `FNAM` flags
are `Oblivion Gate`, `Automatic Door`, `Hidden` and `Minimal Use` on
Oblivion, and `Automatic Door`, `Hidden`, `Minimal Use` and `Sliding Door`
on Fallout 3, with `Minimal Use` at bit 3 on both (xEdit
`wbDefinitionsTES4.pas:2170-2176`, `wbDefinitionsFO3.pas:4090-4098`);
Skyrim keeps `Minimal Use` in the same list (`wbDefinitionsTES5.pas:4845`).
What an actor without the key does at a locked in-cell door, whether it
closes the door behind it, and how long it waits for the swing are not documented in
these sources: **Phase 0: verify** (AIP-DOOR-005).

- **AIP-DOOR-001.** Package-driven passage MUST build on the
  [Door Runtime contract](door-runtime.md#5-requirements-by-area), per Q8:
  DRT-STATE-001, DRT-ACT-001 and DRT-ACT-003, and DRT-MOVE-001, DRT-MOVE-002
  and DRT-MOVE-004. The AI gate in §7.2 checks that a package actor can cross
  a door it activated through that contract.
- **AIP-DOOR-002.** A walking mover MUST identify the collider that blocked
  its step from the movement sweep's hits (`move_character_observing`).
  When that collider is a closed, unlocked in-cell door within arm's reach
  (decided by the door's size and distance, not by a navmesh flag), the
  mover MUST raise one `ActivateEvent` on it with the actor as activator
  and resume the walk once the door is open, at most once per door per
  blocked leg.
  Observable: a test in `systems::locomotion` with a door across the
  route, plus the openable-door smoke case in §7.2.
- **AIP-DOOR-003.** A mover MUST keep the give-up path (`cannot reach`)
  when the door denies the actor access. The locked-door smoke case in
  §7.2 uses the vanilla `TempleMothCatacombs02` door `00094D23` and priest
  `TG08MothPriestBossMale01`, who lacks key `0009DAC6`. The key rule is
  sourced (*Key*, above), and the door runtime already admits an activator
  that carries the key (DRT-ACT-003; test
  `a_locked_door_admits_only_an_activator_that_carries_its_key`). A mover
  does not reach it yet: AIP-DOOR-002 raises the activation on unlocked
  doors only. Owner and faction rules for an original *in-cell* lock are
  **Phase 0: verify** (AIP-DOOR-005); the CK source above on them covers
  load doors.
- **AIP-DOOR-004.** The `Minimal Use` door flag, decoded under DRT-REC-001
  (CS: "NPCs will not use this door when path finding through the cell"),
  MUST keep a route from choosing that door as a shortcut once a router can
  choose between doors. Today's single-grid walk has no such choice, so
  until then the requirement is a test that the flag is readable where the
  walk decides to open a door. The decode, the sounds and the transition
  belong to the Door Runtime PRD.
- **AIP-DOOR-005.** The unsourced behaviours MUST be settled from a CS /
  GECK / CK page, a UESP page or an observation of the original game before
  they are built, and until then the runtime does the least that unblocks
  the walk: the mover opens an unlocked door, leaves it open, and resumes
  once the doorway is passable (AIP-DOOR-002). The open items are the locked in-cell door for an
  actor without the key, owner and faction access to it, closing behind the
  actor, the swing wait, and what an actor does at a locked door on its
  route.
- **AIP-DOOR-006.** An Oblivion Find package whose `PTDT` object type is
  Doors (7 in the [xEdit TES4 definition](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.6/Core/wbDefinitionsTES4.pas#L2953-L2967))
  SHOULD, once AIP-DOOR-001 and -002 hold, install and activate the
  nearest in-cell door (and, for a load door, go through it by the
  cross-space route), replacing today's `unsupported-object-type` decline
  for that type. Observable for the in-cell door case: a `find_package`
  fixture with both a door and a container raises one `ActivateEvent` on
  the door for type 7. The same fixture with type 6 selects the container
  as specified by AIP-FIND-007.

---

## 6. Deliberate deviations and risks

No deviation below makes an existing mechanism redundant; the column is
kept for the format.

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Sandbox scores every nearby object (eat, sleep, furniture, idle markers, dialogue), with type weights that drop to zero after use and recover ([GECK: Sandbox Package](https://geck.uesp.net/wiki/Sandbox_Package)) | The nearest free sit marker (`pick_nearest_seat`) | — | Cells look less varied. Decision Q6, AIP-NG-007 |
| 2 | The GECK estimates a ten-second reevaluation interval ([GECK: How Are Packages Evaluated](https://geck.uesp.net/wiki/How_Are_Packages_Evaluated)) | Once per in-game minute, and on `EvaluatePackage` (`ambient_ai_package_system`) | — | At the default Timescale of 30 a game minute is two real seconds. Faster reevaluation is an accepted deviation under AIP-NG-003. [GECK: List of Global Variables](https://geck.uesp.net/wiki/List_of_Global_Variables) |
| 3 | [Fallout 3 observation](../smoke-tests/fo3-package-condition.md) (#8185). Crimson's Accompany package tests `GetInCellParam(PFallsEulogysPad, EulogyJonesRef) == 0`. It ran with Eulogy outside the pad (0) and stopped inside (1). | Unmodelled terms pass during selection. A readable group can still rule out a package (`evaluate_unless_refuted`). Procedures that take control of the actor require a fully modelled pass (#5376). | — | An unevaluated condition can let a package win. AIP-DX-001 exposes the modelled status. |
| 4 | Accompany paths to the target's destination ([GECK: Accompany Package](https://geck.uesp.net/wiki/Accompany_Package)) | Follow's trailing runtime | — | The looser formation is not reproduced. §3.1 class A |
| 5 | Volley size and pause are random in [min, max] (GECK: Use Weapon Package) | The midpoint (AIP-UW-005) | — | Volleys are identical every time; tests and saves are deterministic |
| 6 | Eat consumes food ([GECK: Eat Package](https://geck.uesp.net/wiki/Eat_Package)) | Walk and sit only | — | Food stocks never deplete. AIP-NG-008 |
| 7 | Sleep is in a bed ([GECK: Sleep Package](https://geck.uesp.net/wiki/Sleep_Package)) | The sit pose, parked at the bed's marker (the v0 approximation in the `systems/eat_sleep.rs` module doc). With no bed in range the actor idles at its Sleep location; the #5390 sit fallback is retired | — | Sleepers sit on their beds, and stand where no bed is in range. AIP-SEAT-004, decision Q3 |
| 8 | The CS gives a zero duration's behaviour for Oblivion's Travel, Follow, Accompany and Wander (AIP-SCHED-003) | Never selected (#3352) | — | Packages that author the window never run, the four sourced Oblivion types included. AIP-SCHED-003 |
| 9 | FO3's DLC idle records seat two creature skeletons on chair markers (AIP-SEAT-005) | Never seated (#5495) | — | Those creatures stay standing where the original would seat them. AIP-SEAT-005 |
| 10 | A navmesh "tells an actor where it can walk" ([GECK: Bethsoft Tutorial Navmesh](https://geck.uesp.net/wiki/Bethsoft_Tutorial_Navmesh)) | Cross-tile joins by exact vertex match; the rest is straight-line ([NAVM Pathfinding §9](../engine/navmesh-pathfinding.md#9-rollout)) | — | Some walks hit walls across unjoined tiles. Owned by the navmesh design |
| 11 | UseItemAt uses its `PTDT` item: furniture or an activator is sat in or used, an inventory item plays its animation, and *Sit Down* seats the actor in any chair in the radius ([GECK: Use Item At Package](https://geck.uesp.net/wiki/Use_Item_At_Package)) | Eat's walk-and-sit; the `PTDT` item and the *Sit Down* flag are not read | — | An actor sits where the original would use an activator or stand. AIP-SEAT-006 covers only the inventory-item idle; the rest is AIP-NG-008 |
| 12 | The ambusher waits at its Wait Location, wanders within its radius, hides if *Hide while ambushing* is set, and detects better inside the ambush location ([GECK: Ambush Package](https://geck.uesp.net/wiki/Ambush_Package)). Oblivion's Ambush waits at its Location for the target to enter the radius, then activates it ([CS: Ambush Package](https://cs.uesp.net/wiki/Ambush_Package)) | Guard's hold at the wait location, with hostility gated to the `PLD2` zone. Oblivion authors no `PLD2`, so its ambushers fight by the ordinary hostility rules | — | Ambushers stand in the open, and Oblivion's never wait for their target. AIP-NG-008 |
| 13 | Patrol walks the route of linked references from its starting location ([GECK: Patrol Package](https://geck.uesp.net/wiki/Patrol_Package)) | Wander's random walk in the `PLDT` radius. The `XLKR` links are decoded but not followed | — | Patrols wander instead of walking their routes. AIP-NG-008 |
| 14 | A weapon-class package names a class, not a weapon; which weapon of the class the actor draws is not documented (GECK: Use Weapon Package, "Choose a specific weapon or weapon type") | The equipped weapon if it is of the class, else the first inventory weapon of the class | — | An actor may draw a different weapon than the original. AIP-UW-008 |
| 15 | `PSDT` authors a month or a season (xEdit `wbPackageScheduleMonthEnum`, `Core/wbDefinitionsCommon.pas`) | Decoded; the ambient driver passes no month to the schedule test (`npc_spawn/ai_package.rs`) | — | A package that authors one runs all year. No vanilla master does, so only mod content can. AIP-SCHED-002 |
| 16 | (withdrawn, rev 19: the player's cell is the sourced meaning of "nearby", AIP-FLG-003) | — | — | — |
| 17 | Whether an actor closes an in-cell door behind it is not documented in the sources of §5.11 | The mover will leave it open (passage not built yet) | — | Doors a package actor opens stay open. AIP-DOOR-005 |
| 18 | Which `sneak<class>reload<letter>.kf` the original plays for a weapon class, and over what interval (AIP-UW-006; the archive scan found the clips, not the pick) | One clip per class from [`wbWeaponAnimTypeEnum`](https://github.com/TES5Edit/TES5Edit/blob/dev-4.1.5/Core/wbDefinitionsFNV.pas) (`1hp` 3–4, `2hr` 5/7, `2ha` 6, `2hh` 8, `2hl` 9), the `g` variant first and then `a`–`f`, held for the whole `PKW3` pause between volleys | — | An actor may hold a different reload variant than the original, and crouches for the pause rather than the clip's own length. AIP-UW-006 |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

Waves follow the engine tiers in
[game-compatibility.md](../engine/game-compatibility.md#per-game-support-detail).
FNV leads as the engine's reference title.

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes | Wave 3. Tier 3. Same flat shape, so the ambient driver already runs it. Its remainder is door passage (AIP-DOOR-002…006); sit-enter (AIP-SIT-001), the object-type enum (#6662) and `PGRD` pathing (AIP-WALK-003) shipped, and CastMagic is declined (AIP-CAST-004) |
| Fallout 3 | yes | Wave 1. Shares FNV's procedures and runtime |
| Fallout: New Vegas | yes | Wave 1. Reference title. Has the live gates `m42-package-procedures.sh` and `m42-eat-sleep.sh` |
| Skyrim (LE / SE / AE) | yes | Wave 2. Tree shape (AIP-TREE), sit (AIP-SIT-002), weekday (AIP-SCHED-001). LE is counted with SE. **Phase 0: verify** that LE and SE author the same `PACK` records, by running the AIP-DX-003 census on the LE `Skyrim.esm`; until then the counts are SE's |
| Fallout 4 | yes | Wave 2. The same tree driver. Walking already works through the behaviour graph. Pathing waits on the `NVNM` decode (AIP-WALK-002) |
| Fallout 76 | no | Tier 3, parse only: no cell loads with actors to run packages on ([game-compatibility.md](../engine/game-compatibility.md#per-game-support-detail)). Revisit when FO76 cells load |
| Starfield | yes | Wave 3. Tier 2 walkable interior. Needs a walk source (AIP-WALK-001) and the tree driver |

### 7.2 Acceptance

Game data comes from local installs only (`BYROREDUX_FNV_DATA` and the
other per-game variables that the smoke scripts read). Nothing is checked
in, and missing data is `SKIP` (exit 77), never a pass. An ignored
real-data `cargo test` that finds no data prints its skip line and returns
green (the Skyrim test does, `ai_package.rs`); such a run is not
an acceptance pass.

| Scenario | Driven by | Data | Passes when |
|---|---|---|---|
| Existing FNV gates | `docs/smoke-tests/m42-package-procedures.sh`, `docs/smoke-tests/m42-eat-sleep.sh` | FNV | Both still pass after every phase |
| Find furniture / flora / actors | `cargo test -p byroredux --bin byroredux` cases in `systems::find_package` (`a_furniture_search_leaves_the_actor_seated_on_a_marker_of_the_nearest_piece`, `a_flora_search_activates_the_nearest_flora`, `an_actor_class_search_picks_the_nearest_actor_of_that_class`) | none (fixtures) | Each asserts `Seated`, an `ActivateEvent`, or the chosen target |
| UseWeapon place, target location and blocked shot | tests in `systems::use_weapon_package` (`the_volley_waits_for_the_place_to_stand`, `the_volley_waits_for_the_target_location`) and `systems::script_requests` (`hold_fire_when_blocked_waits_for_a_movable_object_to_clear`) | none | No `UseWeaponPackageStarted` before arrival or entry, and no shot while blocked |
| UseWeapon live | `m42-package-procedures.sh` gains a leg: a placed package with a `PLDT` (chosen in Phase 0 by the census) | FNV | `byro-dbg` `entities(UseWeaponPackageStarted)` lists the actor only after it is inside the location radius |
| Lean marker | `resolves_kind_from_animation_type_at_the_boundary` (`attach.rs`) | none | `AnimationType` 4 resolves to `Lean`, 3 to the `Sit` default |
| Crouch To Reload | `crouch_to_reload_holds_the_pose_through_the_pause` (`systems::script_requests`) | none | The pause between volleys holds the class's `sneak*reload*.kf` on the actor's `AnimationPlayer`, and the next volley has the actor's own clip back |
| FO4 furniture positions | new test in `crates/plugin` (AIP-SEAT-007) on a `FURN` fixture transcribed from `Fallout4.esm` | none (fixture) | The decoded markers carry the fixture's offsets, Rotation Z and keywords |
| Decline reporting | `--bench-hold` on FNV `ULKitchen`, then `byro-dbg` `pack.ambient` with no argument | FNV | Every actor prints a winner or a decline reason; none prints an empty result |
| Census | `cargo test -p byroredux-plugin --test package_schedule_census -- --ignored` and `cargo test -p byroredux --bin byroredux package_install_counts -- --ignored --nocapture` (AIP-DX-003, -004) | Oblivion, FO3, FNV, Skyrim SE, FO4, Starfield masters | Every resolved referenced package is counted as installing or declining, every decline carries a `declines:` reason, and the schedule census finds a weekday origin wherever a package constrains the day. Once the AIP-DX-003 census tool lands, every procedure with authored packages also prints a §3 class, with no "unknown" row |
| Skyrim tree | Run `real_skyrim_esm_ambient_packages_now_resolve_for_previously_blind_npcs` and the AIP-DX-004 Skyrim census with `--ignored --nocapture` | Skyrim SE | The existing NPC resolution test passes. The extended census identifies selected or declined leaves for each resolved package, accounts for unresolved references and emits no skip line. |
| Skyrim sit live | `docs/smoke-tests/m42-skyrim-ambient.sh` (rev 12): `--bench-hold` into `WhiterunBanneredMare`, `time.set 19` | Skyrim SE | `entities(Seated)` is non-empty, the clip is installed and the patron's player is parked on its last frame. Passes |
| Oblivion seating | `docs/smoke-tests/m42-oblivion-packages.sh`: Bravil castle dinner at 21:00 | Oblivion | An Eat actor is `Seated` on `chair_leftenter.kf` |
| Oblivion Find chair | `systems::find_package` fixture for AIP-FIND-008 | Synthetic chair and actor | The actor becomes `Seated` on the selected chair |
| Oblivion Find through an openable door | Extend `m42-oblivion-packages.sh` with a `TempleMothCatacombs02` case. Use a locally authored test override that clears the lock on `00094D23` and leaves the door closed at boot. | Oblivion and local test override | The priest activates the door as the package mover, crosses it and emits a container `ActivateEvent` (AIP-DOOR-002) |
| Oblivion Find at a locked door | Extend the same smoke script with the vanilla `TempleMothCatacombs02` case, loaded without the test override | Oblivion | The priest's Find selects a container and reaches the door. The door stays closed and the route reports `cannot reach` (AIP-DOOR-003) |
| Starfield archive-backed walk | `--bench-hold` in Cydonia, query the package actor with `byro-dbg` as it moves (AIP-WALK-001, AIP-DX-005) | Local Starfield install and animation archives | The actor moves with a resolved Starfield archive animation source. Two playback samples show its animation time advancing. |
| Schedules | `byroredux-plugin` tests `psdt_day_of_week_gates_the_schedule`, `psdt_month_gates_the_schedule`, `a_v122_month_zero_is_any` (`pack.rs`) and `skyrim_starts_on_morndas_on_the_launch_master_and_sundas_after` (`calendar.rs`) | none | A day-constrained schedule opens only on its day; `PackSchedule` refuses a month-constrained package outside the month it is given (the driver gives none, §6 row 15); a stored 0 on a version-122 record is "any" |

**Phase 1 gates, run 2026-12-28 (#8053, at `641b303b7`; `FalloutNV.esm` HEDR 1.34, `Fallout3.esm` HEDR 0.94).**
`m42-package-procedures.sh` (four legs) and `m42-eat-sleep.sh` pass on the vanilla FNV view. Both
install-count tests pass with every decline named; the counts are in the ROADMAP M42 row (§8).

**Crouch To Reload has no live leg yet.** 13 FNV and 9 FO3 packages author `PKW3` flag `0x1_0000`, and
only volley fire has a pause for it to act on. Of the volley-fire ones an actor lists, FNV's
`HVInitiateTargetPractice` declines on an unmodelled condition (`GetScriptVariable`, function 53), and FO3's
`TenpennyGuardTargetPracticePackage1` and both `CitInitiatePracticeHandgun` packages decline as weapon
class 23. FO3's `MQ01DefendCheckpoint` installs, but in a probe with MQ01 at stage 60 `MQ01Colvin` did not
spawn at the authored position (cause not investigated). The fixture test stays the only gate.

---

## 8. Metrics

ROADMAP's [M42 row](../../ROADMAP.md#tier-7--deep-gameplay-systems) is the one
home for these numbers. At HEAD on 2026-12-04 it publishes install counts and
decline notes; procedure coverage and seat rate are not published yet. This
section defines what is counted.

The AIP-DX-004 corpus is the set of distinct `PKID` FormIDs referenced by
vanilla `NPC_` and `CREA` records in each measured master. Report unresolved
FormIDs separately and keep them in the denominator. The existing helper
uses distinct IDs from `index.npcs` and counts only the ones it resolves
(`report_real_master_package_install_counts`, `npc_spawn/ai_package.rs`,
at HEAD on 2026-11-24). The test report records the installer context so
the measured install rate can be repeated.

| Metric | Definition | Granularity |
|---|---|---|
| Procedure coverage | Procedures of class R or A ÷ procedures with at least one PKID-referenced vanilla package | per game |
| Install rate | Distinct referenced FormIDs that install in the AIP-DX-004 test context ÷ all distinct referenced FormIDs in the corpus | per game |
| Decline breakdown | Distinct declined FormIDs with each canonical reason ÷ all distinct referenced FormIDs in the corpus. Count a FormID once per reason. | per game, per reason |
| Seat rate | Actors whose winning package is a seat procedure and who have a free marker in range that end up `Seated` ÷ all such actors, in the acceptance cells | per acceptance cell |

The seat rate's acceptance cells are those whose live gates seat an actor:
Skyrim `WhiterunBanneredMare` (`m42-skyrim-ambient.sh`), the Oblivion Bravil
castle dinner (`m42-oblivion-packages.sh`) and FNV Vault 3's throne leg
(`m42-package-procedures.sh`). No command computes the ratio at HEAD:
`pack.ambient` lists winners and `byro-dbg` `entities(Seated)` lists seated
actors, but neither reports whether a free marker was in range. The metric is
published once a command reports that.

---

## 9. Delivery sequence

The phases go in order of what they unblock. Wave 1 finishes FO3/FNV
first because they have live gates and the most decoded data. Every phase
depends on M42's shipped runtime and the M47.1 evaluator.

**Phase 0 — Census, sources and decisions (no engine code).** Close every
verify item in the table below (each is a **Phase 0: verify** marker), and
say for each census table whether checked-in code reproduces it
(AIP-DX-003). File the FO4 `NVNM` body decode as an issue (Related).
Record the §10 decisions and add the package-passage design to
[NPC Spawn → AI Packages](../engine/npc-spawn-ai-packages.md). Q5's Oblivion
`PGRD` design is already linked in Related.

Exit: every verify item is closed or tracked by an issue. Every §10
decision carries **Decided**. Every census table names its checked-in tool
or is marked **Phase 0: confirm**. The package-passage design is linked.

**Open at HEAD (2026-12-04, `885151a5f`).** The AIP-DX-003 census tool, the
package-passage design and the FO4 `NVNM` decode issue are pending. The open
verify items are tracked by #6655, whose acceptance criteria name the rows
that predate revision 18 and cover later ones by their catch-all item.

| Verify item | Requirement | What settles it |
|---|---|---|
| FO3/FNV sit in a found chair | AIP-FIND-001 | a vanilla type-11 Find observed live, or an editor-documented furniture case |
| A Find activates a flora | AIP-FIND-002 | one of FNV's seven type-10 Finds observed live |
| Actors: Any is 28 or 29 | AIP-FIND-003 | the GECK Find "Object Type" dropdown order, or `VFSFreesideThugPackage` observed live |
| The 21 and 23 weapon-class labels, and whether Hand to Hand counts as melee | AIP-UW-009 | the GECK Use Weapon "Weapon type" dropdown, or one 21, one 23 and `FortLegionarySparringPackage` (22) observed live |
| A crouched reload pose exists | AIP-UW-006 | closed 2026-11-19: `sneak<class>reload<letter>.kf` (AIP-UW-006) |
| How the original picks a crouched reload clip per weapon class | AIP-UW-006 | closed 2026-12-14 by decision: the source is still silent, so the engine's per-class pick is a recorded deviation (§6 row 18). The live `sneak*reload*.kf` check stays part of the FNV exit |
| CastMagic target for a self-range spell or a non-reference location | AIP-CAST-001 | closed by withdrawal, rev 6 (§9, "Measured, found in Phase 4") |
| Legacy marker refs above 14 | AIP-SEAT-002 | closed 2026-12-07: the `IDLE` records' `GetFurnitureMarkerID` tests |
| A creature furniture-enter clip exists | AIP-SEAT-005 | closed 2026-11-19: FO3 / FNV `hillfolk2and3` and `alien` directories |
| Creatures use furniture in the original | §6 row 9 | closed 2026-12-07: the Point Lookout and Mothership Zeta idle records |
| How the original reads a furniture marker's height | AIP-SIT-002 | an original Skyrim sitter observed against its marker, or an editor source |
| In-cell door behaviour: locked door without the key, owner / faction rules, closing behind, swing wait, locked door on a route | AIP-DOOR-005 | a CS / GECK / CK or UESP page, or an observation of the original game. The key rule closed 2026-12-07 (CS / CK *Key*) |
| LE and SE author the same `PACK` records | §7.1 | the AIP-DX-003 census run on the LE `Skyrim.esm` |
| The Oblivion sit-enter KF | AIP-SIT-001 | closed 2026-11-19: `chair_leftenter.kf`; wired in rev 10 |
| Skyrim's chair-entry source (HKX clip or graph state) | AIP-SIT-002 | closed 2026-11-19: the `chair_leftenter.hkx` clip; wired in rev 11 |
| What a zero-duration window does outside Oblivion's Travel, Follow, Accompany and Wander | AIP-SCHED-003 | an editor page for the type and game, or such a package observed live. The first three Oblivion types were sourced on 2026-12-07. Wander and an [FO3 Travel observation](../smoke-tests/zero-duration-packages.md) followed on 2027-01-01 (#8183) |
| The radius of Continue if PC near | AIP-FLG-003 | closed 2026-12-07: the player's cell (`IsContinuingPackagePCNear`) |
| FO4 / Starfield authored leaf names | §3.2 | walked 2026-12-07; open: check in the census code and verify the AIP-DX-004 runtime report against the inventory |
| Original Skyrim fresh-start weekday by edition | AIP-SCHED-004, Q2 | [Record the weekday and matching master HEDR](../smoke-tests/skyrim-fresh-weekday.md) on LE, SE and AE with no previously loaded save. |
| Original evaluation of a condition outside ByroRedux's catalog, when parity depends on it | §6 row 3 | Closed for [FO3 function 230](../smoke-tests/fo3-package-condition.md) on 2027-01-01 (#8185). For other parity questions, exercise the specific function with true and false inputs in the original game. |
| Starfield `MT` subgraph entries and their graphs | AIP-WALK-001 | closed 2026-11-09 (§9, "Measured, found in Phase 5") |
| Every census count in §3 and §5 | AIP-DX-003 | checked-in code where it exists; otherwise the count stays a **Phase 0: confirm** figure |

**Phase 1 — FO3/FNV completion (wave 1).** AIP-FIND-001…005, AIP-UW-001…009,
AIP-SEAT-001…004, AIP-FLG-* (per Q4), AIP-DX-001, AIP-DX-002, the waypoint
count in AIP-DX-005, AIP-DX-006, and the FNV, FO3 and Oblivion tests of
AIP-DX-004. Exit: the
FO3/FNV census assigns every authored procedure to R, A or P. A P row
passes only when its remaining shapes, reasons and tracking references
are recorded under AIP-G-002. The §7.2 FNV and Lean-marker scenarios pass.
Publish the R+A procedure coverage from §8 alongside these results.

**Open at HEAD (2026-11-22, #6656).** Find object types 4, 19 and 20
decline as `unsupported-object-type` (AIP-FIND-004). AIP-FIND-001…003 and
AIP-UW-009 still have Phase 0 verification items (#6655).

**Closed on code (2026-12-14, #6656).** Every Phase 1 requirement above has a
runtime, Crouch To Reload (AIP-UW-006) last. Its exit — the two live FNV smoke
legs, the FO3/FNV install census and the R/A/P coverage publication — needs
real masters and is carried by #8053; until it runs, the §7.2 FNV scenarios are
unverified, not passing.

**Phase 2 — Schedules.** AIP-SCHED-001…004 (Skyrim+ weekday per Q2, month
decode). Exit: the schedule tests pass, and the census shows zero
day- or month-constrained packages left unevaluated on any game whose
calendar is settled.

**Phase 3 — Skyrim+ ambient tree (wave 2).** AIP-TREE-001…008, AIP-SIT-002…004,
AIP-SEAT-007, AIP-CAST-003, and the FO4 test of AIP-DX-004. It depends on
PACKAL. Exit: the Skyrim and FO4 real-data tests report an install rate
with no package outside a §3 class, `m42-skyrim-ambient.sh` passes, and the
§7.2 FO4 furniture-position test passes.
**Open at HEAD (2026-11-22, #6660):** the `Sit` and `UseIdleMarker` leaves still decline (AIP-TREE-004), FO4's `FURN` seat positions are not read (AIP-SEAT-007), and FO4 and Starfield have no furniture state (AIP-SIT-003).

**Phase 4 — Oblivion (wave 3).** AIP-FIND-006…008, AIP-SIT-001,
AIP-WALK-003 (per Q5), AIP-DOOR-002…006 (AIP-DOOR-001 per Q8).
AIP-CAST-001 and -002 were withdrawn in rev 6. Exit: the §7.2 Oblivion
seating, chair fixture and both door cases pass, and Oblivion's procedure
coverage is published in M42.

**Open at HEAD (2026-12-04, `885151a5f`, #6662).** Package-driven door
passage still needs locomotion to read the blocking collider from the sweep
hits (AIP-DOOR-002), and the two-case gate in §7.2. The existing script
reports only partial Find success on the vanilla route, and `STRICT_FIND=1`
requires container activation on that same route.

**Measured, found in Phase 4 (2026-11-09, `Oblivion.esm`).** The five vanilla CastMagic packages do not carry a
spell in `PTDT`. Three author a `PTDT` of type 0 (Specific Reference) naming an actor or marker
(`E3DaedrothCast01PACK` → `E3KvatchArcherREF`, `Dark10NPCRaise01` → `Leafrot02XARef`; neither form is a `SPEL`),
`Dark10CastPack` / `Dark10CastPack02` author no `PTDT` at all and a `PLDT` of Near Reference on a trigger marker, and
`TarMeenaPracticeCasting` authors object type 29 (Spells: Range Self) with a Near Editor Location `PLDT`. AIP-CAST-001's
"cast the `PTDT` spell" therefore has no spell to name for four of the five, and the CS statement it rests on ("the
target of the package is the spell") contradicts the data; AIP-CAST-001 / -002 are not built until a source says which
spell an actor picks when the package names a reference. Object type 29's classification needs the `EFIT` range, which
the decode does not yet carry. AIP-FIND-006 / -007 shipped without them: the Oblivion enum translates to
`PackObjectClass` at the plugin decode, Armor (3) and Clothing (5) stay declined because `CLOT` and `ARMO` share one item
kind, and Soul Gems (17) are no item record.

**Measured, found in Phase 5 (2026-11-09).** All 43 Starfield `MT` subgraph entries name `AnimTextData\Tables\Graphs\*.agx`
(`NPC_MT_Wrapping.agx`, `CharGen.agx`, `1stPerson_MT_*`, ...), which exist in `Starfield - Animations.ba2`
(`meshes\animtextdata\tables\graphs\`, 347 `.agx` files) but are not Havok files. AIP-WALK-001's gate is now the data
test (`is_havok_graph`: a graph the engine can read), not a game check, and Starfield resolves nothing through it until an
`.agx` reader exists, which no design owns. The Phase 5 exit's Starfield walk source is therefore unmet.

**Phase 5 — Starfield and FO4 locomotion.** Start with the `.agx` design
(AIP-WALK-005, Q7), then AIP-WALK-001, AIP-WALK-004, the walk animation
source diagnostic in AIP-DX-005 and the Starfield case of AIP-DX-004.
AIP-WALK-002 depends on the FO4 `NVNM` body decode (Related). Exit: the
§7.2 Cydonia archive-backed animation check passes, the Starfield
real-data test reports an install rate, and a Fallout 4 interior Travel
walk reports a non-zero waypoint count in `pack.ambient`.
**Open at HEAD (2026-11-22, #6663):** the Starfield walk source waits on an `.agx` reader that no design owns (AIP-WALK-001, decision Q7), and FO4 routing waits on the `NVNM` body decode: 0 of 7,894 `Fallout4.esm` blobs reconcile (AIP-WALK-002).

---

## 10. Decisions required

Each decision needs the project owner. The recommendation is the first
option.

1. **Q1 — UseWeapon weapon classes.** The ROADMAP M42 row and
   `use_weapon_behavior` decline every weapon class because "the
   object-type enum numbering contradicts the vanilla data"; this decision
   is how far to reopen that. fopdoc and xEdit name 21 Ranged, 22 Melee and
   23 NONE. The vanilla EditorIDs contradict 21 and 23 (melee and unarmed
   practice at 21, gunfire at 23) and fit 22, Legion sparring and a target
   dummy (§5.2). Recommended: run 12 (Weapons: Any) and 22 (Weapons:
   Melee) now (AIP-UW-008, AIP-UW-009), whose names fit their packages, and
   keep 21 and 23 declined until Phase 0 settles their labels (AIP-UW-009).
   The 2 FO3 type-12 and 6 FNV type-22 packages then run; the 35 type-21
   and type-23 packages stay declined with a reason. Alternative A: also run 21 and 23
   by the Oblivion order shifted down by two (21 None, 23 Ranged), which
   fits every name but `CitInitiatePracticeMelee*` (melee at 21). All 43
   class packages then run, the 35 on a mapping no editor document states.
   Alternative B: run 21 and 23 by the fopdoc / xEdit names. The three
   type-21 practice packages draw ranged weapons, and the 32 type-23
   shooting packages stay declined as "NONE". Alternative C: run 12 only
   and keep 22 declined with 21 and 23 (the rev-2 recommendation). The 6 FNV
   type-22 packages keep doing nothing. Alternative D: keep every class
   declined (today). The 2 FO3 type-12 packages keep doing nothing too.
   **Decided** (2026-11-03): the recommendation — run weapon classes 12
   (Weapons: Any) and 22 (Weapons: Melee) now (AIP-UW-008, AIP-UW-009); 21
   and 23 stay declined until Phase 0 settles their labels.
2. **Q2 — Skyrim+ weekday epoch.** UESP disagrees with itself.
   *Skyrim: Statistics* says the game "starts on Morndas, the 17th of Last
   Seed" (local `uesp-wiki/Skyrim/Statistics.wiki:30`). *Skyrim: Unbound*
   says the date is fixed but the weekday "will be Sundas" when no game was
   loaded first, and otherwise whatever it was before
   (`uesp-wiki/Skyrim/Unbound.wiki:184-186`). Recommended: Sundas, which is
   Unbound's fresh-start case and the only one a new ByroRedux game can
   reproduce. Sundas is the `PSDT` Sunday, 0 (UESP *Lore: Calendar*, local
   `uesp-wiki/Lore/Calendar.wiki:55`). For FO4 and Starfield, recommended:
   the Gregorian weekday of the authored `GameYear` / `GameMonth` /
   `GameDay` start date, the rule FO3/FNV use today (`day_of_week`,
   `globals.rs`), which has no source either; the decision adopts
   it explicitly. The 53 Skyrim, 4 FO4 and 1 Starfield day-constrained
   packages then run only on their days. Alternative: Morndas for Skyrim
   (Statistics). The same packages run, each one weekday off from the
   Sundas reading. Alternative: leave Skyrim+ days unevaluated (today).
   Those packages then run every day.
   **Decided** (2026-11-03): ByroRedux uses Morndas for the launch master
   and Sundas for SE / AE, selected by the master's HEDR version
   (AIP-SCHED-004). This is the owner's interpretation of the conflicting
   UESP pages. **Phase 0: verify** the original-engine distinction by
   recording each edition's fresh-start weekday and master HEDR on LE,
   SE and AE, starting with no save previously loaded. FO4 and Starfield
   take the recommendation: the
   Gregorian weekday of the authored start date. The owner's answer of
   2026-11-03 named Skyrim only; the owner confirmed the FO4 / Starfield
   half on 2026-11-18 (review round 3).
3. **Q3 — Sleep with no bed in range.** Recommended: no sit fallback. The
   actor idles at the Sleep location, because the GECK defines Sleep as
   "find a bed and sleep in it" and, with a radius, "pick a valid bed within
   the radius". A sleeper with no bed in range then stands at its Sleep
   location through the window. Alternative: keep the #5390 sit fallback.
   Sleepers stay visibly seated in chairs through their sleep window.
   **Decided** (2026-11-03): the recommendation — no sit fallback; a
   sleeper with no bed in range idles at its Sleep location.
4. **Q4 — Ambient package flags.** Recommended: in scope are the flags that
   change selection: Once Per Day, Must Complete, Continue if PC near
   (AIP-FLG). Shopkeepers then stay while the player is in the shop, and a
   finished package does not re-run the same day. Out of scope are the
   door lock and unlock flags and Always Run / Always Sneak: the
   clip-driven games resolve a walk clip and no faster or crouched gait
   (`anim_clips.rs`, `SkyrimWalkClip`), and only FO4's behaviour graph
   blends to a run, from `Speed` (`systems/graph_locomotion.rs`). Alternative: all flags in a
   follow-up PRD. Shopkeepers then still leave with the player in the shop,
   and finished Travel packages re-run.
   **Decided** (2026-11-03): the recommendation — Once Per Day, Must
   Complete and Continue if PC near are in scope (AIP-FLG); the door lock /
   unlock flags and Always Run / Always Sneak are out.
5. **Q5 — Oblivion pathing.** Oblivion ships no `NAVM` (0 records in
   `Oblivion.esm`, `parse_navm`'s coverage table) and authors path grids
   instead ("A PGRD record defines the path grid for a cell", UESP
   *Oblivion Mod: Mod File Format/PGRD*; CS *Path Grid Generation*). `PGRD`
   is parsed today. Recommended: path Oblivion walks over `PGRD`, designed
   as a new section of [NAVM Pathfinding](../engine/navmesh-pathfinding.md)
   and delivered in Phase 4. Oblivion actors then walk around walls inside
   a cell's grid. Alternative: straight-line walks on Oblivion (today).
   Oblivion's Travel- and Wander-heavy package set (§3.1) then walks
   straight at its goals and stalls against walls, which the character
   controller blocks (`systems/locomotion.rs` module doc).
   **Decided** (2026-11-03): the recommendation — Oblivion paths over
   `PGRD`, designed as a new section of NAVM Pathfinding and delivered in
   Phase 4.
6. **Q6 — Sandbox activity scoring.** Recommended: out of this PRD
   (AIP-NG-007), and a follow-up revision once idle markers and food
   consumption have runtimes. Sandboxers keep taking the nearest free seat
   (§6 row 1). Alternative: in scope as a Phase 1 item. That makes Phase 1
   depend on an idle-marker runtime and on Eat consuming food, neither of
   which exists.
   **Decided** (2026-11-03): the recommendation — Sandbox activity scoring
   stays out of this PRD (AIP-NG-007), for a follow-up revision once idle
   markers and food consumption have runtimes.
7. **Q7 — Starfield `.agx` walk source.** All 43 Starfield `MT` subgraph
   entries name `.agx` animation-text tables, which no design describes and
   no code reads (§9, "Measured, found in Phase 5"). Recommended: keep
   Starfield's walk source out of this PRD until an `.agx` design exists,
   and mark the Phase 5 Starfield exit deferred. Starfield actors keep
   today's posture meanwhile (AIP-NG-006). Alternative A: build it here,
   with the design written first (AIP-WALK-005). Starfield actors then
   animate, at the cost of a new format reader that may grow into a PRD of
   its own (README §1, T2 / T4). Alternative B: a non-goal (a new
   AIP-NG item), withdrawing AIP-WALK-001's Starfield half. Starfield
   packages then run with no walk animation for good.
   **Decided** (2026-11-18): Alternative A, not the recommendation — the
   owner chose to build the reader: AIP-WALK-005 requires the design first,
   and the design is a Phase 5 deliverable. If the design's size meets a
   README §1 trigger, it gets its own PRD before its first implementation
   issue.

8. **Q8 — Where the door runtime lives.** AIP-DOOR-001 is not an AI
   feature: it gives every in-cell door an open state, a swing, a
   collision that follows it and a prompt for the player, and it touches
   `scripting` (`TwoStateActivator` is saved and Papyrus-visible), `core`,
   `physics`, the cell loader and the interaction layer, which meets README
   §1 on its own. Recommended: its own PRD (`door-runtime`, prefix `DRT`),
   written first; this PRD keeps AIP-DOOR-002 to -006 and waits on it, so
   Phase 4's exit moves to the day that PRD's open-state lands. Alternative
   A: build AIP-DOOR-001 here, only as far as an actor needs (activation by
   event, swing, collision), leaving the player's prompt and the Papyrus
   recogniser for later. That unblocks Oblivion sooner and risks a second
   door model the player runtime must later absorb. Alternative B: make
   in-cell doors a non-goal and have movers route around them. Oblivion
   actors then stay behind any closed door for good (807 of its 1,855
   interior cells hold one, 741 of them with a `PGRD`).
   **Decided** (2026-11-19): the recommendation — the door runtime gets its
   own PRD ([Door Runtime](door-runtime.md), prefix `DRT`, drafted in rev 15), AIP-DOOR-001
   becomes this PRD's dependency on it, and Phase 4's exit waits for its
   open state.

---

## 11. Document map

| Need | Go to |
|---|---|
| Per-procedure runtime detail, FO3/FNV selection and seating | [npc-spawn-ai-packages.md](../engine/npc-spawn-ai-packages.md) |
| What the ambient driver does with tree-shape packages | [packal.md](../engine/packal.md) |
| How walk legs are routed, and the FO4 `NVNM` prerequisite | [navmesh-pathfinding.md](../engine/navmesh-pathfinding.md) |
| Package state across tile eviction | [stream-boundary-state-continuity.md](../engine/stream-boundary-state-continuity.md) |
| Conditions, caster runtime, ObScript package commands | [scripting.md](../engine/scripting.md) |
| In-cell door activation and collision contract for package movers | [door-runtime.md](../engine/door-runtime.md) |
| The door requirements AIP-DOOR-001 builds on (decision Q8) | [Door Runtime PRD](door-runtime.md) |
| Per-game engine tiers | [game-compatibility.md](../engine/game-compatibility.md#per-game-support-detail) |
| The live gates and how to run them | [docs/smoke-tests/README.md](../smoke-tests/README.md) |
| Live milestone state and the published numbers | [ROADMAP.md](../../ROADMAP.md#tier-7--deep-gameplay-systems) |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-01 | First draft | — |
| 2 | 2026-11-01 | Review round 1 folded in: census provenance (Phase 0: confirm), FO3/FNV object-type enum and the xEdit FO3/FNV split at 28/29, weapon classes 21–23 and Q1 reworked against the ROADMAP rationale, Skyrim Lean value settled by a mesh census (AIP-SEAT-001 now a fix), FO4 month sentinel settled from xEdit (AIP-SCHED-002), weekday origin at the boundary (new AIP-SCHED-004), Starfield graph gate and `input_destination` stated from HEAD, `pack.ambient` split (AIP-DX-005/006), CastMagic self-range and UseMagic blocker, deviation citations | claude: revise |
| 3 | 2026-11-03 | Review round 2 folded in: HEAD re-verified at 2026-11-03 (Scene driver has no ForceGreet arm, Patrol's `XLKR` links are decoded but unused, Oblivion ambushers have no gate, `find_behavior` span, `cell.owners` as the existing reader); the FO4 `NVNM` decode named as unowned (Related, AIP-WALK-002, Phase 5); weapon class 22 fits its name, Q1 reworked to run 12 and 22; FO4/Starfield furniture positions settled from xEdit (`FURN` `SNAM`, new AIP-SEAT-007); Starfield subgraph shape settled from xEdit (AIP-WALK-001); Find-on-flora and Hand to Hand verify items; §6 rows for UseItemAt, Ambush, Patrol, the class-weapon pick and the bed sit pose; §3.2 leaf-name verify moved to the census tool (AIP-DX-003, now named); Starfield and date columns in §5.6, Starfield in AIP-DX-004; SCHED-004 states today's per-game weekday branches; AIP-UW-006 no longer a decline; real-data skip is not an acceptance pass; Phase 0 verify list as a table; Q2–Q6 consequences stated, Q4 and Q5 premises corrected | claude: revise |
| 4 | 2026-11-03 | Owner decisions Q1–Q6 recorded; Q2 amended by the owner (Skyrim's weekday origin per edition), with AIP-SCHED-004 stating the load-time edition read; the rest take the recommendation | owner: approved |
| 5 | 2026-11-03 | → ACTIVE: parent #6634 and phase issues #6655, #6656, #6658, #6660, #6662, #6663 filed; the Phase 0 verify items are acceptance criteria of #6655 | — |
| 6 | 2026-11-18 | Review round 3 folded in: "Today" claims re-measured at HEAD after Phases 1–5 (FIND, UW, SEAT, SCHED, CAST-004, TREE, FLG, DX, §3.1–§3.3, §6 row 7); AIP-CAST-001 / -002 withdrawn (four of five vanilla CastMagic packages name no spell); Q7 and AIP-WALK-005 added for the Starfield `.agx` reader (Related row); AIP-DX-003 rewritten to the census code that exists; Phase 4 / Phase 5 measured notes logged; Q2's FO4 / Starfield half confirmed by the owner | claude: revise |
| 7 | 2026-11-18 | Oblivion `PGRD` pathing first slice recorded as shipped in part (AIP-WALK-003, §3.3, Related row, §7.1); its open parts and the unwritten NAVM Pathfinding section named | claude: revise |
| 8 | 2026-11-19 | AIP-WALK-003 built: the pathgrid switch moves onto `NavPath.grid` and serves every walking mover (Travel, Follow, Escort, Guard, Wander, Patrol, `cached_walk_step`); design written as NAVM Pathfinding §11; `PGRI` inter-cell links stated as outside Q5 | claude: revise |
| 9 | 2026-11-19 | Archive scans folded in (AIP-SIT-001 `chair_leftenter.kf`, AIP-SIT-002 `chair_leftenter.hkx`, AIP-UW-006 `sneak*reload*.kf`, AIP-SEAT-005 creature chair clips, AIP-SEAT-002 marker census with its table); verify table rows closed or narrowed; two probes checked in (`furniture_marker_census`, `kf_root_probe`) | claude: revise |
| 10 | 2026-11-19 | AIP-SIT-001 built: `sandbox_sit_enter_kf_path(Oblivion)` returns `chair_leftenter.kf`, with a unit test; the Oblivion live gate stays open | claude: revise |
| 11 | 2026-11-19 | AIP-SIT-002 built: Skyrim's `chair_leftenter.hkx` installs as the sit-enter clip, and a seated actor with no `AnimationPlayer` is given one that un-seating removes; the Skyrim live check stays open | claude: revise |
| 12 | 2026-11-19 | Live gates written (`m42-oblivion-packages.sh`, `m42-skyrim-ambient.sh`, `lib/m42_live.sh`): Oblivion Eat seats on `chair_leftenter.kf`, Skyrim sandboxers on `chair_leftenter.hkx`; the Skyrim root height fixed (a headed Sit marker roots the actor on the furniture floor); the Find walk's stall at a ramp recorded under AIP-WALK-003 (not the grid's entry point) | claude: revise |
| 13 | 2026-11-19 | The two walking faults behind the Oblivion Find stall fixed in `step_toward_detailed` (the support correction cancelling an upslope climb; the ledge fallback ray setting an actor on the roof); the gate now requires the priest to walk; the closed door after that named as AIP-NG-004 | claude: revise |
| 14 | 2026-11-19 | NPC door passage scoped as AIP-DOOR (§5.11): what exists at HEAD, a four-master census of in-cell doors, the sourced door behaviour, six requirements, the unsourced behaviours as a verify item; AIP-NG-004 clarified; AIP-FIND-005 and Phase 4 reference it; decision Q8 added and decided by the owner: the door runtime gets its own PRD | claude: revise |
| 15 | 2026-11-19 | Door Runtime PRD drafted (`door-runtime.md`, prefix `DRT`): AIP-DOOR-001 and -004 now cite it; decision Q8 links it | claude: revise |
| 16 | 2026-11-22 | Review round 4 folded in: §5.11's door block restated against the Door Runtime design's Phase 1 status (AIP-DOOR-001 mostly delivered; the snap and the collision test are not, and AIP-DOOR-002 is unblocked for sequence doors); sit-enter on Oblivion and Skyrim SE recorded in §1, §3.1, §3.3 and §7.1; §3 re-checked at HEAD by symbol, and the `.rs` line numbers outside §12 replaced by files and symbols; §1 and §3.1's Find rows name the three FO3/FNV object types still without a class; AIP-FLG-002 gains the no-Done-state hold, the higher-priority yield and EvaluatePackage's release (GECK); new AIP-SEAT-008, the package location anchor (Near Editor Location, GECK Standard Location); §9 names what keeps Phases 0, 1, 3, 4 and 5 open; the status line trimmed and the Tracking line on one line, with the Door Runtime dependency | claude: revise |
| 17 | 2026-11-24 | Review round 5 folded in: Oblivion target values and door gates, HEAD census and door claims, Skyrim weekday provenance, design ownership, tree classes and decline taxonomy, AIP-FIND-008, acceptance metrics, and phase exits | codex: revise |
| 18 | 2026-12-04 | Review round 6 folded in: stale HEAD claims (Patrol doc, Lean test, sweep hits, navmesh table path, UW-003/-004 status), LE record claim as a verify item, §7.2 test names and census pass rule, month exception (AIP-G-005, §6 row 15), decision-deferred requirements stated outright, unpublished metrics and seat-rate cells, Phase 0 verify rows, §6 pointers (new AIP-NG-008, rows 15-17), document map; AIP-SEAT-002 and -SIT-002 evidence moved to NPC Spawn → AI Packages §5, AIP-WALK-003 history left to rows 12-13 | claude: revise |
| 19 | 2026-12-07 | Phase 0 verify items answered from the editor wikis and plugin data: legacy marker refs by their `IDLE` clips (AIP-SEAT-002 now bars 19, 20 and 22 from Sit, and the importer does so; `idle-marker-census.py` checked in), creature seating (§6 row 9), Continue if PC near is the player's cell (AIP-FLG-003, §6 row 16 withdrawn), a zero duration on Oblivion's Travel, Follow and Accompany (AIP-SCHED-003), the in-cell door key rule (AIP-DOOR-003, -005), and the FO4 / Starfield leaf names (§3.2) | claude: revise |
| 20 | 2026-12-14 | AIP-UW-006 built, so Phase 1's last unshipped requirement lands: `npc_spawn::load_sneak_reload_clips` resolves one crouched reload clip per FO3/FNV weapon animation class at cell load into `SneakReloadClips`, and `use_weapon_system` holds it through each `PKW3` pause; the per-class pick the sources never gave is a recorded engine choice (§6 row 18), the Phase 0 verify row is closed by that decision, and §7.2 gains its fixture gate; Phase 1 then closed on code, its live exit gates carried by #8053 | claude: revise |
| 21 | 2026-12-28 | Phase 1 exit gates run (#8053): §7.2 gains the result and why Crouch To Reload has no live leg; no requirement changed | — |
| 22 | 2027-01-01 | Verified FO3 `GetInCellParam` and Crimson's package choice in the original game (#8185). Clarified the scope of fail-open evaluation in §6 row 3. | — |
| 23 | 2027-01-01 | AIP-SCHED-003 (#8183) records the CS rule for Oblivion Wander and a live FO3 Travel check. Other cases remain open. | — |
| 24 | 2027-01-01 | AIP-SCHED-004 (#8184) records the classic and SE master headers and how to verify Q2 in the original games. | — |
