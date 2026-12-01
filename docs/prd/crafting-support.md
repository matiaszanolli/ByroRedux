# Crafting Support — Product Requirements

**Status**: ACTIVE (2026-11-30). Revision 10 files the tracking issues. Revision 9 records the owner's approval: Q1–Q4 decided as recommended and folded in. Revisions 2–8 folded in review rounds 1–7.

**Tracking**: #7654 (parent). Phases: #7655 (0), #7656 (1), #7657 (2), #7658 (3), #7659 (4). Phase 0's verify items are listed in #7655.

**Scope**: Station-driven item creation, cooking, breakdown, equipment
tempering and modification, and the unlocks and research that gate those
operations. Playable targets are Fallout 3, Fallout: New Vegas, Skyrim,
Fallout 4, and Starfield, delivered by the waves in §7. Fallout 76 is a
data-only target. Building placement, automated production, dynamic alchemy
and enchanting (Q3, CRFT-NG-002), and online progression are outside this
contract.

**Related**: This PRD states player and mod-author behavior. Phase 0 writes
the missing crafting design and its conformance corpus.

| Mechanism | Owning design or contract |
|---|---|
| Record ingestion, identity, override precedence and provenance | [Plugin Loading](../engine/plugin-loading.md), [Legacy Mod Compatibility](legacy-mod-compatibility.md) |
| Recipe translation, station lookup, material resolution and atomic commit | Crafting design, to be written in Phase 0 |
| Skill and perk gates, experience and gameplay events | [CHARAL](../engine/charal.md), [Perk Entry Points](perk-entry-points.md), [Story Manager](../engine/story-manager.md) |
| Item instances, equipped state and visual feedback | [Hand Equipment](../engine/hand-equipment.md). Phase 0 adds the crafting design's equipment-modification contract |
| Menu activation, snapshots and input ownership | [Game UI Integration](game-ui-integration.md) |
| Persistent item changes, unlocks and research | [Save/Load Roundtrip](../engine/save-load-roundtrip.md), [Portable Save References](portable-save-references.md) |
| Playable and data-only title tiers | [Game Compatibility](../engine/game-compatibility.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119 meanings.
Requirement IDs use the `CRFT-` prefix.

## 1. Product thesis

This framing is the author's; the owner has not stated one. Each title that
§7.1 puts in scope ships station crafting in its base game, with the sources
cited there; Fallout 3's schematic workbench is a **Phase 0: verify** item.
Players should be able to use the stations and progression
in their game data. Mod authors should be able to add a recipe, override
one, or introduce a station through the game's supported authoring
mechanisms and see that change in the same player workflow.

One crafting transaction serves vanilla, DLC and supported mod content.
Per-game translation preserves what each recipe consumes, produces,
modifies or unlocks. The menu previews the outcome that the engine will
validate and commit.

## 2. Terminology

| Term | Meaning |
|---|---|
| **Recipe** | An authored operation after translation from a winning plugin record or supported script pattern. |
| **Recipe dialect** | A title's authored recipe record format, with the record schemas cited per title in §7.1 and §6. Dialects end at ingestion (CRFT-DATA-005). |
| **Recipe identity** | The durable identity of its authored source. The winning plugin is separate provenance. See [Portable Save References](portable-save-references.md). A translated script needs a stable branch identity where it supplies several recipes. |
| **Station** | The placed object or authored menu activation context that grants access to a set of recipes. A category or keyword describes the set, while the session identifies the actual access context. |
| **Crafting session** | The transient association between an actor, the active station or menu authorization, and the current load order. |
| **Material source** | An inventory or storage authorized to supply the operation's ingredients. |
| **Eligibility** | The result of evaluating authored visibility and execution gates in the current actor, station and target context. |
| **Crafting transaction** | The inventory, item-instance or research changes committed together for one accepted request. |
| **Disposition** | The catalog's answer for an authored operation: supported, unsupported, or invalid. A supported recipe may still be hidden or unavailable to the current player. |
| **Preflight** | The headless profile check of [Legacy Mod Compatibility](legacy-mod-compatibility.md#511-tooling-and-explainability-lmc-dx) (LMC-DX-001): dispositions per mod and per mechanism, record winners and unsupported calls. This PRD adds a crafting section to its output. |
| **Playable title** | A title in Tier 1 or Tier 2 of [Game Compatibility](../engine/game-compatibility.md), where a cell loads and the player acts. Crafting operations execute. |
| **Data-only title** | A Tier 3 title of [Game Compatibility](../engine/game-compatibility.md): parser and archives complete, cell loader pending. Crafting records are decoded and reported by preflight, never executed. |

## 3. Core model

| Operation | Inputs | Result |
|---|---|---|
| Exchange | Item stacks or components | One or more output stacks or instances. Creation, cooking and breakdown use this operation. |
| Modify | A particular item instance or selected copy of a stack, plus any costs | The same item's changed quality, condition or installed modification. The operation can emit additional authored returns. |
| Research | A research project and an authorized resource contribution | Committed project progress and any authored completion or unlock. |

Unlocks are persistent eligibility inputs. The catalog derives recipes and
station mappings from the active load order. The player sees authored
visible recipes with localized names and actionable blocking reasons.
Unsupported content and invalid references have diagnostic dispositions.
The §7 acceptance corpus checks that a hidden recipe and an unavailable
visible recipe remain distinct.

The inventory below is the state at HEAD on 2026-11-30. Phase 0 replaces this
inventory as an implementation baseline with a repeatable catalog and
scenario report keyed by game and operation.

| Surface | Today |
|---|---|
| Skyrim recipe creation | `parse_cobj` decodes Skyrim-shaped ingredients, result count and bench keyword. `CraftingBook::from_index` builds the book from `EsmIndex.recipes` and furniture keywords. It drops a recipe with no ingredients and treats a missing result count as one. [COBJ parser](../../crates/plugin/src/esm/records/misc/equipment.rs) · [Crafting runtime](../../byroredux/src/crafting.rs) |
| Skyrim tempering and rewards | `improve_item` updates item quality in the item-instance pool. `craft` queues forge Smithing experience and raises `CRFT` on its creation path. The existing live gate exercises the tanning rack and Story Manager. [Crafting runtime](../../byroredux/src/crafting.rs) · [M43 smoke gate](../smoke-tests/m43-crafting.sh) |
| Station kind and skill | The improving path and forge Smithing experience are selected by hard-coded keyword editor IDs (`IMPROVE_BENCH_KEYWORDS`, `SMITHING_FORGE_KEYWORDS`). The plugin crate does not decode the furniture `WBDT` workbench data. [Crafting runtime](../../byroredux/src/crafting.rs) |
| Eligibility and commit | `conditions_met` permits a recipe if its condition list includes an unmodeled condition. `craft` checks individual ingredient rows, removes them, then attempts to add the output. `improve_item` removes ingredients before reselecting the target. [Crafting runtime](../../byroredux/src/crafting.rs) |
| Catalog and menu cost | `recipes_at` iterates the full recipe list, reads the player's inventory for ingredient rows, and builds views. `snapshot` invokes it for the active crafting bench. `populate_scene_runtime` calls `install_crafting` on every interior cell load, so the book is rebuilt per cell. [Crafting runtime](../../byroredux/src/crafting.rs) · [Scene runtime](../../byroredux/src/scene/scene_runtime.rs) · [Cell loader](../../byroredux/src/cell_loader/load.rs) |
| New Vegas | `RCPE` and `RCCT` dispatch store minimal records. The ObScript `ShowRecipeMenu` handler queues a coded menu request. The crafting book reads `EsmIndex.recipes` from `COBJ`. [Record dispatch](../../crates/plugin/src/esm/records/dispatch_misc_stub.rs) · [Menu request](../../crates/scripting/src/obscript_more/actions.rs) · [Crafting runtime](../../byroredux/src/crafting.rs) |
| Fallout 4 and later formats | The current `COBJ` decoder reads Skyrim's `CNTO` and `NAM1` fields. The `OMOD` branch extracts the optional loose-item link for inventory classification. Component costs and the instance modification contract are proposed in §5. [COBJ parser](../../crates/plugin/src/esm/records/misc/equipment.rs) · [OMOD dispatch](../../crates/plugin/src/esm/records/dispatch_items.rs) |
| Presentation and transient state | `present_crafting_menu` opens the native crafting page when the overlay is available. `CraftingBook` is rebuilt from records and documented as transient. [Frame presentation](../../byroredux/src/app_frame.rs) · [Crafting runtime](../../byroredux/src/crafting.rs) |

## 4. Goals and non-goals

### 4.1 Goals

- **CRFT-G-001 — Playable crafting.** Each playable wave MUST pass its named
  station, eligibility and result scenarios in §7.
- **CRFT-G-002 — Mod authoring parity.** A supported recipe authored by a mod
  MUST pass the same conformance cases as a vanilla recipe of that kind.
- **CRFT-G-003 — Inventory integrity.** Refused operations MUST leave the
  crafting transaction state unchanged.
- **CRFT-G-004 — Bounded menu work.** Opening and refreshing a station MUST
  meet the work and latency gates in §8.
- **CRFT-G-005 — Durable progress.** Crafted items, modifications and
  unlocks MUST survive the supported save and load scenarios in §7.

### 4.2 Non-goals

- **CRFT-NG-001.** World placement, workshop or outpost networks, ship
  building and factory automation have distinct placement and simulation
  lifecycles. Their recipes receive explicit catalog dispositions.
- **CRFT-NG-002.** Decided by Q3. Combinatorial alchemy, player-authored enchantments and
  spellmaking need their own effect-composition requirements. Data-authored
  food and consumable recipes are in scope.
- **CRFT-NG-003.** Fallout 76 online gameplay, account entitlements and
  service-side progression follow the repository's hosted-services boundary.
  Local data characterization is in scope. [Roadmap](../../ROADMAP.md#what-we-are-not-doing-anti-scope)
- **CRFT-NG-004.** Original-game save import, a new load-order sorter and
  binary extender compatibility remain governed by the existing save and mod
  contracts. [Legacy Mod Compatibility](legacy-mod-compatibility.md) · [Portable Save References](portable-save-references.md)

## 5. Requirements by area

### 5.1 Translation and load order (`CRFT-DATA`)

- **CRFT-DATA-001.** The active catalog MUST use the winning recipe and
  station definitions from the existing plugin merge policy, including
  deleted records. A deleted winner disappears from the station catalog
  after reload. [Plugin Loading](../engine/plugin-loading.md) · [Legacy Mod Compatibility](legacy-mod-compatibility.md)
- **CRFT-DATA-002.** Translation MUST keep all authored output rows and
  quantities for supported exchanges. The FNV breakdown fixture checks
  every output. [FNV xEdit recipe schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFNV.pas#L8473-L8503)
- **CRFT-DATA-003.** Each recognized authored recipe MUST carry its recipe
  identity and winning-plugin provenance in preflight output.
- **CRFT-DATA-004.** Preflight MUST give a disposition and a reason for each
  invalid or unsupported recipe it encounters, including unknown required
  fields, absent references, and recognized placement operations. The FNV
  corpus reports each Dead Money recipe whose category is NULL, which xEdit's
  `RCPE` definition notes. [FNV xEdit recipe schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFNV.pas#L8473-L8503)
- **CRFT-DATA-005.** Recipe dialects MUST translate at ingestion into the same
  runtime operations. A trace of menu preview and commit uses the same
  operation handlers for equivalent Skyrim, FNV and FO4 exchange fixtures.
- **CRFT-DATA-006.** A mod-authored recipe and a mod-authored station MUST
  become usable through their resolved authored category or keyword without
  registering their editor IDs in engine code.
- **CRFT-DATA-007.** Fallout 3 translated recipe execution MUST have one
  mutation authority. The crafting transaction owns every inventory change
  for a recognized script-derived action. Phase 0 records which script
  patterns qualify and which keep their existing ObScript route.
- **CRFT-DATA-008.** Preflight output MUST include a crafting section that
  lists, per title, each supported authoring form and script entry point with
  its disposition. The mod fixture checks that a tool can
  distinguish supported plugin content from a mechanism that needs porting.
  **Phase 0: verify** the author-facing behavior of the candidate script
  hooks against the original game and the existing runtime host catalog.
- **CRFT-DATA-009.** A station's operation kind and credited skill MUST come
  from its authored workbench data: in Skyrim, the furniture `WBDT` Bench
  Type selects the crafting menu and Uses Skill names the skill. Fallout 4
  and Starfield author the same Bench Type without a skill. Starfield's
  Research type opens the research menu, which lists the projects whose
  workbench keyword the station carries. New Vegas furniture authors no
  workbench data, so its operation follows the recipe category
  (CRFT-GATE-001). A fixture station with a new keyword and Bench Type
  Smithing Weapon improves the selected copy and credits its Uses Skill.
  [CK Furniture](https://ck.uesp.net/wiki/Furniture) · [Skyrim xEdit `WBDT`](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsTES5.pas#L5173-L5185) · [FO4 xEdit `WBDT`](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO4.pas#L6821-L6836) · [Starfield xEdit `WBDT`](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsSF1.pas#L12209-L12224) · [Starfield CK Furniture](https://starfield.creationkit.bethesda.net/Furniture) · [Starfield xEdit RSPJ](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsSF1.pas#L16962-L16989) · [FNV xEdit `FURN`](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFNV.pas#L4774-L4787)

### 5.2 Activation and eligibility (`CRFT-GATE`)

- **CRFT-GATE-001.** Activation MUST list the recipes of the category or
  keyword that the activated furniture or the scripted menu request names.
  The FNV fixture opens `ShowRecipeMenu` with its recipe category argument,
  and a separate fixture activates a mod's custom furniture; each checks the
  listed set. [GECK ShowRecipeMenu](https://geckwiki.com/index.php?title=ShowRecipeMenu)
- **CRFT-GATE-002.** Eligibility MUST preserve the authored distinction
  between visibility and craftability. §7 asserts the result before and
  after a skill, perk, quest, schematic or research gate changes. In New
  Vegas a recipe's conditions decide whether it appears at all, while its
  required skill, level and ingredients gate crafting.
  [GECK Recipe Entry](https://geckwiki.com/index.php?title=Recipe_Entry)
- **CRFT-GATE-003.** An unresolved required condition MUST block the
  operation when eligibility cannot be established. A supported true arm
  can still satisfy the authored Boolean expression. Phase 0 measures
  conditions and run-on contexts on shipping recipes before this replaces
  Skyrim's permissive behavior.
- **CRFT-GATE-004.** Commit MUST recheck authority against the current
  crafting session. Stale commands after station loss, cell transition,
  load, actor change or catalog replacement are rejected.
- **CRFT-GATE-005.** Qualification for a targeted modification MUST be
  evaluated on the selected copy. The equipment fixture exercises two
  copies of the same base with different quality, condition or mods.

### 5.3 Transaction and consequences (`CRFT-TXN`)

- **CRFT-TXN-001.** Confirmation MUST commit exactly the previewed operation
  at the accepted quantity. A changed material plan or outcome returns a
  new preview for confirmation before anything is spent.
- **CRFT-TXN-002.** A refused or interrupted request MUST leave inventories,
  item instances and research progress unchanged. Inject failures after
  planning and before publication, including output creation failure and
  a target moved or consumed after preview.
- **CRFT-TXN-003.** A single accepted request MUST commit at most once.
  Test replay, rapid submission of the same confirmation, and competing
  requests for the last ingredient.
- **CRFT-TXN-004.** Ingredient accounting MUST aggregate repeated demand
  and check quantity arithmetic before mutation. Test a zero requested
  quantity, count overflow, output overflow and repeated requirements with
  insufficient stock. **Phase 0: verify** how each authoring format represents
  a valid zero-cost recipe and a default result quantity.
- **CRFT-TXN-005.** A supported component recipe MUST draw from the authorized
  material sources in the verified precedence for its station. Acceptance
  compares the cost and surplus ledger before and after a mixed loose
  component and junk spend. **Phase 0: verify** precedence, exclusions,
  attribution and surplus with a retail FO4 trace.
- **CRFT-TXN-006.** A supported modification MUST preserve the identity and
  unaffected state of the selected item. The fixture checks equipped stats,
  appearance where the attachment path supports it, other copies, and
  authored loose-mod returns. **Phase 0: verify** the selected family and
  its swap/removal behavior against retail data.
- **CRFT-TXN-007.** The title's crafting event and progression reward MUST
  be emitted once per verified operation after successful commit. The
  Phase 0 per-title reward table names each operation's event and reward
  rule; a skill it credits is the station's (CRFT-DATA-009). The Skyrim gate
  compares the event and XP counts before and after success, failed commit
  and retry. **Phase 0: verify** per-title payloads and batch reward rules,
  including FNV quantity handling, whether Fallout 4 crafting awards
  experience, and Starfield perks.
- **CRFT-TXN-008.** Crafting mutations MUST honor the existing ECS lock order.
  Transaction acceptance exercises commit alongside inventory readers under
  lock tracking. [Architecture decisions](../../ROADMAP.md#architecture-decisions)

### 5.4 Menu and performance (`CRFT-UI`)

- **CRFT-UI-001.** A visible recipe MUST show available versus required
  materials, the result, and the current blocking reason when unavailable.
- **CRFT-UI-002.** A title with verified batch crafting MUST expose the
  allowed quantity range and submit it through the same transaction.
  Starfield's Industrial Workbench is a confirmed batch surface.
  [Bethesda Industrial Workbench guide](https://help.bethesda.net/app/answers/detail/a_id/61003/)
- **CRFT-UI-003.** Menu activation, cancel and confirm MUST use M48's input
  ownership. The station fixture checks return to gameplay after close or
  station loss. [Game UI Integration](game-ui-integration.md)
- **CRFT-UI-004.** Catalog queries MUST scale with the active station's
  candidate recipes. Adding unrelated recipes changes no recipe-evaluation
  count for an unchanged station in the §8 stress fixture.
- **CRFT-UI-005.** A stationary menu MUST reuse its unchanged presentation
  snapshot. The benchmark measures zero recipe eligibility evaluations on
  idle frames after the initial snapshot.
- **CRFT-UI-006.** A change to an eligibility dependency MUST invalidate
  its affected preview. Acceptance changes inventory, actor values, perks,
  quest variables and station context independently while the menu is open.
- **CRFT-UI-007.** A noninteractive diagnostic path MUST expose the same
  recipe identity, eligibility and result as the player menu fixtures.
  Existing `craft list` and `craft make` provide regression coverage.
  [M43 smoke gate](../smoke-tests/m43-crafting.sh)
- **CRFT-UI-008.** An unchanged active load order MUST reuse its recipe catalog
  across cell transitions. The load benchmark tracks catalog builds during
  repeated entries to the same station. At HEAD on 2026-11-30 the catalog is
  rebuilt on each interior cell load (§3).

### 5.5 Persistent results (`CRFT-SAVE`)

- **CRFT-SAVE-001.** Save and load MUST preserve committed crafting results,
  learned unlocks and partial research. §7 checks inventory count, quality,
  selected equipment modifications and research progress after reload.
- **CRFT-SAVE-002.** Persisted recipe, unlock and modification references
  MUST resolve to the same durable identities under supported load-order
  changes. Removed content follows the field-specific missing-reference
  disposition. [Portable Save References](portable-save-references.md)
- **CRFT-SAVE-003.** An in-flight crafting session, preview or pending
  request MUST expire on load and cannot spend materials after restore. The
  catalog after load is derived from the active definitions, never from the
  save; CRFT-UI-008 governs whether it is reused.

## 6. Deliberate deviations and risks

| Original or current behavior | Redux behavior | What it replaces | Risk and guard |
|---|---|---|---|
| Fallout 3 has no recipe record; the GECK adds the form type in New Vegas, so Fallout 3's workbench runs through authored scripts. [GECK Recipe Entry](https://geckwiki.com/index.php?title=Recipe_Entry) **Phase 0: verify** the vanilla flow (scripted message menu versus recipe menu) against `SchematicsWorkbenchScript` in the GOTY `Fallout3.esm` and a retail trace. The community CRAFT framework supplies its own dialogue-driven crafting UI. [CRAFT author documentation](https://www.nexusmods.com/fallout3/mods/4447?tab=docs) | Verified script-derived operations can use the common crafting transaction. | The original item mutation path for an operation Redux has taken over. | Duplicate grants or bypassed mod scripts. Cover precedence and one execution authority in CRFT-DATA-001 and CRFT-DATA-007. |
| Fallout 4 `COBJ` represents several kinds of constructions. The record layout exposes components, a result and a bench keyword. [FO4 xEdit schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO4.pas#L10203-L10221) | Classify by verified operation and context. Expose a reason for deferred placement recipes. | Treating every constructible record as an inventory item. | Misclassifying a workshop object as bench output. CRFT-DATA-004 and the Phase 0 corpus. |
| Redux currently permits mixed conditions with an unmodeled function. | Treat unresolved eligibility as a blocked craft and preserve authored Boolean evaluation where a result can be determined. | The current permissive branch in `conditions_met`. | A valid recipe may become unavailable until its condition is supported. CRFT-GATE-003 requires a baseline comparison and a diagnostic. |
| Starfield has industrial crafting and research-supported unlocks. Its record schema represents crafting and research separately. [Bethesda guide](https://help.bethesda.net/app/answers/detail/a_id/61003/) · [Starfield xEdit research schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsSF1.pas#L16962-L16989) | Apply the same transaction guarantees to research contributions and item exchange. | Independent mutable state owned by a menu. | Partial progress or completion returned twice. CRFT-TXN-002, CRFT-TXN-003 and CRFT-SAVE-001. |

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

| Game | In scope | Wave and boundary |
|---|---|---|
| Oblivion | No | Effect composition and spellmaking are outside the station-recipe milestone. Existing gameplay remains covered by its owning milestones. |
| Fallout 3 | Yes | Wave 2. Schematic acquisition, authored workbench activation, ingredient spend and starting item condition. Fallout 3 has no recipe record; the GECK adds the form type in New Vegas. **Phase 0: verify** acquisition, upgrade and item condition against the retail bench and `SchematicsWorkbenchScript` in the local GOTY master. [GECK Recipe Entry](https://geckwiki.com/index.php?title=Recipe_Entry) |
| Fallout: New Vegas | Yes | Wave 1. `RCPE` and `RCCT`, category activation through furniture or `ShowRecipeMenu`, the skill and level gate in `RCPE` `DATA` and condition gates, multi-output breakdown, vanilla and add-on recipes, including Dead Money's Vending Machine category. [GECK Recipe Entry](https://geckwiki.com/index.php?title=Recipe_Entry) · [GECK ShowRecipeMenu](https://geckwiki.com/index.php?title=ShowRecipeMenu) · [FNV xEdit schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFNV.pas#L8473-L8503) |
| Skyrim LE / SE / AE | Yes | Wave 1 preserves SE creation, cooking, processing and tempering. **Phase 0: verify** whether LE and SE `COBJ` and `FURN` data differ; xEdit defines one TES5 layout for both, so without a difference LE runs the SE fixtures. AE gets an edition-specific corpus for installed official content. Runtime claims are made per tested edition under [Game Compatibility](../engine/game-compatibility.md). [Skyrim xEdit schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsTES5.pas#L8270-L8283) |
| Fallout 4 | Yes | Wave 3. Item stations, component sources, weapon and armor modification, and their perk gates. Settlement placement and automated manufacturing are outside this milestone. [FO4 xEdit schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO4.pas#L10203-L10221) |
| Fallout 76 | Data only | Wave 4 corpus. Decode and report representative bench recipes and learned-plan requirements as a data-only title. [Bethesda crafting guide](https://help.bethesda.net/app/answers/detail/a_id/44404/) · [Game Compatibility](../engine/game-compatibility.md) |
| Starfield | Yes | Wave 4. Industrial workbench, representative food or medicine station, research and supported equipment modifications, gated on a reachable authored station and the applicable runtime dependencies. [Bethesda Industrial Workbench guide](https://help.bethesda.net/app/answers/detail/a_id/61003/) · [Starfield Creation Kit](https://starfield.creationkit.bethesda.net/Constructible_Objects) |

### 7.2 Acceptance

Use locally installed masters and official add-ons. Fixture plugins authored
for the tests use original test IDs and data. Record a missing install as
skipped. Every required scenario must run and pass to close a playable wave.
Candidate editor IDs below were checked in the installed masters. Phase 0
pins the placements, versions and expected deltas with observed retail
behavior.

The shared-transaction row runs under the engine bin test target and the
Fallout 76 row is a preflight corpus run. Every other row is driven by a
per-title smoke script under `docs/smoke-tests/`, added in Phase 0, that
holds the engine with `--bench-hold` and drives the CRFT-UI-007 diagnostic
path through `byro-dbg`, as the M43 gate does. Today that path is
`craft list` and `craft make`; the phases that add modification and research
extend it. The FO3 row activates the authored bench through its script.

| Scenario | Required data and route | Pass condition |
|---|---|---|
| Shared transaction | Owned synthetic plugins and ECS fixtures, run under the engine bin test target | Duplicate demand, output failure, stale session, quantity overflow and competing confirmation leave no partial mutation. Successful exchange matches the full expected inventory delta. |
| Vanilla Skyrim | `Skyrim.esm`, official plugins as applicable, Whiterun's rack from the existing gate, a forge, a cooking station and a tempering station | [M43 crafting smoke](../smoke-tests/m43-crafting.sh) passes. A perk-gated forge recipe, a cooked item and an improvement on a selected copy each match the fixture's costs, rewards and results. A craft at a smelter or a tanning rack credits no skill, as their `WBDT` authors none (CRFT-DATA-009). |
| FNV stations | `FalloutNV.esm` with `RecipeGeckoSteak`, `RecipeWeaponRepairKit`, `Recipe127mm` and `RecipeBreakdown127mm`. `DeadMoney.esm` with `RecipeNVDLC01VendingWeaponRepairKit`. | The campfire, workbench and reloading bench expose their own categories. Skill and material refusal spend nothing. Breakdown produces all authored outputs. The DLC vending menu opens its own category and commits through the same path. |
| FO3 schematics | `Fallout3.esm` GOTY, `SchematicsWorkbenchScript`, an authored bench, a Railway Rifle schematic and an independently authored schematic extension | Verify locked, learned and upgraded behavior against the retail trace. Reload preserves the learned state and the created item's condition. The mod addition or override executes once. |
| FO4 components and gear | `Fallout4.esm`, `co_food_VegetableStarch`, a 10mm receiver recipe and a representative armor mod, plus controlled loose and junk components | The food recipe creates the authored count. A selected weapon and armor copy receive the allowed changes, component and surplus counts match the verified ledger, and results survive save and load. |
| Starfield workbench and research | `Starfield.esm` with `co_mfg_Tier01_AdaptiveFrame` and candidate `Equipment_Research_Backpack_01`. Phase 0 pins a reachable bench and confirms the dependent equipment recipe. | Batch fabrication consumes the validated cost. A partial contribution survives save/load and completion unlocks the dependent recipe once. The selected equipment instance retains the supported modification. |
| Fallout 76 corpus | `SeventySix.esm`, representative component, recipe and plan records pinned to a recorded version | Preflight identifies recognized fields, invalid references and data-only dispositions. |
| Mod wins and saved identity | Two owned fixture plugins with an addition, whole-record override, deleted winner, custom station and equal-output distinct recipes. Use a light or medium plugin fixture where that title and the loader support it. | Catalog provenance matches the shared merge policy. Overrides and deletions reach the correct station, duplicate outputs preserve distinct operations, and reordering unrelated plugins preserves saved identity. |

## 8. Metrics

Phase 0 opens a crafting row in the [active Roadmap](../../ROADMAP.md#active-roadmap),
and the results below publish there. Keep per-test timings and the versioned
inputs in the conformance results. Phase 0 names the reference machine and
release build, collects the baseline, and records the measurement protocol.
By Q4, the menu CPU ceiling and zero idle evaluations below gate Phase 1,
and the ceiling is re-baselined on the Phase 0 reference machine before
Phase 1 closes.

| Metric | Definition and proposed target | Granularity |
|---|---|---|
| Catalog accounting | Records with an explicit disposition / enumerated crafting records. Target 100% of the pinned corpus. Report supported share separately. | Game, edition, plugin and operation |
| Behavioral conformance | Passing required scenarios / total required scenarios. Target 100% for a playable wave. Record skips separately. | Game, wave and scenario |
| Atomicity | Refused, interrupted or replayed requests with an unexpected state change. Target zero. | Fault type and operation |
| Station query complexity | Candidate evaluations with 100 relevant recipes and 10,000 total recipes compared with the same 100 in a sparse catalog. Target equal evaluated recipe counts. | Cold open and state-change refresh |
| Menu CPU time | Release-build p95 wall time of station query plus snapshot build, with disk I/O and rendering excluded. Ceiling 4 ms on the reference machine for the fixture above (Q4). Idle frames have zero recipe eligibility evaluations. | Cold open, one dependency change, idle |
| Load cost | Change in load time and peak resident memory attributable to recipe catalog construction versus the baseline. Report before promoting a new title wave. | Game, master set and load-order fixture |

## 9. Delivery sequence

**Phase 0 — Evidence, design and budgets (no engine code).** Pin the
master versions and the owned mod fixtures. Catalog recipe dialects,
station links, visibility and gate coverage, and executable operations
versus placement. Record retail traces for FO3 schematic learning, condition
and upgrades, FNV activation and outputs, FO4 component sources and surplus,
and Starfield research and equipment changes. Build the per-title reward
table: the crafting event and reward rule for each operation, with the
credited skill taken from the station (CRFT-DATA-009). Profile the
community CRAFT framework (Q2). Apply Q1–Q4 as decided, and write the
crafting design with its content authoring and save boundaries.
Dependencies: [Plugin Loading](../engine/plugin-loading.md), [Game
Compatibility](../engine/game-compatibility.md), M43, M45, M46, M47 and M48.
Exit: each playable row in §7 has a versioned fixture, reachable route,
expected outcomes, and a measurable baseline or a named blocking issue; the
crafting design is written and registered in the
[engine index](../engine/index.md); the per-title reward table is checked in
with it; the crafting row is open in ROADMAP.

**Phase 1 — Shared transaction, Skyrim regression and FNV (wave 1).** Reuse
the existing crafting entry point and M48 menu path. Replace the full scan
with indexed station queries, establish commit and refusal semantics, then
translate New Vegas recipes and wire authored activation. Dependencies:
M43 crafting/CRFT, M46 load order, M47.3 ObScript, M48 and the portable save
contract where stored identities change. Exit: Skyrim and FNV §7 scenarios
pass, including the mod override, failure-injection and station query
fixtures. Publish the §8 latency and work measurements, and meet the menu
budget Q4 sets.

**Phase 2 — Scripted schematics (wave 2).** Add the verified FO3 schematic
route and learning persistence through M47.3 and M45. Test one authored
independent plugin. By Q2 the CRAFT framework does not gate wave 2; it is
promoted when its own fixture passes. Exit: the corpus verifies the outcome of each vanilla schematic branch,
the scripted workbench passes the §7 condition and save/reload scenario,
and measured duplicate mutations are zero.

**Phase 3 — Components and equipment (wave 3).** Add FO4 component costs,
authorized material sources and verified instance modification. Dependencies:
M46 plugin assets, M48 menu ownership, [Perk Entry Points](perk-entry-points.md),
[Hand Equipment](../engine/hand-equipment.md), and [Portable Save References](portable-save-references.md).
Exit: component spend and returns match the retail fixture, and both
weapon and armor scenarios pass with a mod override and across save/reload.

**Phase 4 — Starfield research and Fallout 76 data (wave 4).** Use the prior
transaction and instance paths for Starfield stations and research. Record
Fallout 76 plan requirements at its data-only tier. Dependencies:
[Game Compatibility](../engine/game-compatibility.md), M45, M46 and M48.
Exit: a loaded Starfield station executes the §7 batch, research and selected
modification scenarios. The Fallout 76 corpus produces dispositions for
every pinned record.

## 10. Decisions required

1. **Q1 — Which new playable route leads?** Recommended: FNV first, with
   Skyrim as the compatibility gate. FNV tests authored categories and
   multiple outputs before a scripted FO3 adapter or component sources
   enter the shared model. Alternative: FO3 first to release in title order,
   with scripting and schematic persistence on the critical path.
   **Decided** (2026-11-30): as recommended: FNV leads wave 1 with Skyrim as the compatibility gate; FO3 follows in wave 2.
2. **Q2 — What counts as the first FO3 mod compatibility promise?**
   Recommended: ship with an independently authored schematic fixture and
   profile the community CRAFT framework in Phase 0. Promote that framework
   when its authored dialogue and script paths pass as a separate fixture.
   Alternative: require the framework before wave 2 ships, adding its
   dialogue and script dependencies to the release gate.
   **Decided** (2026-11-30): as recommended: wave 2 ships with an independently authored schematic fixture; the CRAFT framework is profiled in Phase 0 and promoted when its own fixture passes.
3. **Q3 — How broad is the first crafting milestone?** Recommended: ship
   the station and item operations in §7 and let effect composition and
   world placement have their own requirements. Alternative: include
   dynamic alchemy and enchanting in the Skyrim wave, which adds authored
   effect composition, generated-item identity and additional save behavior
   to the first release.
   **Decided** (2026-11-30): as recommended: the first milestone ships the §7 station and item operations; effect composition and world placement get their own requirements (CRFT-NG-001, CRFT-NG-002).
4. **Q4 — What menu budget gates Phase 1?** Recommended: adopt the §8 menu
   CPU ceiling and zero idle evaluations as the Phase 1 exit gate, and
   re-baseline the ceiling on the Phase 0 reference machine before Phase 1
   closes. CRFT-G-004 then has a pass threshold from approval. Alternative:
   set no ceiling until Phase 0 publishes a baseline; Phase 1 then publishes
   its numbers without a threshold, and CRFT-G-004 waits for a later revision.
   **Decided** (2026-11-30): as recommended: the §8 menu CPU ceiling and zero idle evaluations gate Phase 1, with the ceiling re-baselined on the Phase 0 reference machine before Phase 1 closes (CRFT-G-004).

## 11. Document map

| Need | Go to |
|---|---|
| Recipe dialects, station routing, transaction and corpus | Phase 0 crafting design and appendix, registered in the [engine index](../engine/index.md) |
| Record winners and mod conformance | [Plugin Loading](../engine/plugin-loading.md) · [Legacy Mod Compatibility](legacy-mod-compatibility.md) |
| Eligibility, effect consumers and rewards | [CHARAL](../engine/charal.md) · [Perk Entry Points](perk-entry-points.md) · [Story Manager](../engine/story-manager.md) |
| Item instances and equipped changes | [Hand Equipment](../engine/hand-equipment.md) and the Phase 0 crafting design |
| Menu surface and input contract | [Game UI Integration](game-ui-integration.md) |
| Persistent state and identity | [Save/Load Roundtrip](../engine/save-load-roundtrip.md) · [Portable Save References](portable-save-references.md) |
| Existing real-data craft and event gate | [M43 crafting smoke](../smoke-tests/m43-crafting.sh) |
| Per-game runtime status and published results | [Game Compatibility](../engine/game-compatibility.md) · [Roadmap](../../ROADMAP.md) |

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-29 | First draft: authored recipes, per-game rollouts, transactional execution, mod conformance and performance gates. | — |
| 2 | 2026-11-30 | Review round 1 folded in: xEdit citations pinned to a commit; station kind and skill from FURN WBDT; HEAD inventory (per-cell catalog rebuild, zero-cost filter); FO3/FNV/LE sourcing; testable DATA-008/GATE-001/TXN-007; NG-002 vs Q3; menu budget decision Q4; Phase 0 exit and §10 timing; tier vocabulary; ROADMAP row; acceptance drivers | claude: revise |
| 3 | 2026-11-30 | Review round 2 folded in: preflight term (LMC-DX-001); FO3 and FNV sourcing via GECK Recipe Entry; WBDT station kind split into CRFT-DATA-009; Phase 0 reward table; Phase 1 exit tied to Q4; acceptance drivers | claude: revise |
| 4 | 2026-11-30 | Review round 3 folded in: WBDT station kind in FO4 and Starfield; reward table defers the credited skill to the station | claude: revise |
| 5 | 2026-11-30 | Review round 4 folded in: Starfield research bench per the CK Furniture page; TXN-007 covers titles without skills | claude: revise |
| 6 | 2026-11-30 | Review round 5 folded in: RSPJ citation for the Starfield research bench | claude: revise |
| 7 | 2026-11-30 | Review round 6 folded in: Scope line defers dynamic alchemy and enchanting to Q3; SAVE-003 one observable, catalog reuse left to UI-008 | claude: revise |
| 8 | 2026-11-30 | Review round 7: no findings; ready for the owner's approval | claude: revise |
| 9 | 2026-11-30 | Owner approval: Q1–Q4 decided as recommended and folded in (Scope line, CRFT-NG-002, §8 menu ceiling, Phase 0 CRAFT profiling, Phase 2 fixtures) | owner: approved |
| 10 | 2026-11-30 | APPROVED → ACTIVE: tracking issues filed (#7654 (parent). Phases: #7655 (0), #7656 (1), #7657 (2), #7658 (3), #7659 (4)), each with acceptance criteria citing CRFT IDs | — |
