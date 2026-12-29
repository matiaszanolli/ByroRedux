# Crafting Support — Product Requirements

**Status**: ACTIVE (2026-12-29). Revision 29 records the pinned CRAFT 1.25 profile and host match ([corpus §8](../engine/crafting-corpus.md#8-the-craft-framework-q2), #7670); the framework remains outside wave 2 and promoted only by its own fixture. Revision 27 records the retail New Vegas trace (#7760): its §6.1 row is removed, and the recipe menu is a confirmed batch surface (CRFT-UI-002). Revision 28 records the owner's approval of revision 27. Revision 26 records the third retail Fallout 4 trace (supply lines, two-short picks, quest objects) and the engine keeping quest objects whole (#7664), with the owner's approval. Revision 25 corrects §6.1's Fallout 4 component row from a second retail trace (#7664), with the owner's approval. Revision 24 records the retail Fallout 4 trace of material sources, junk breakdown and surplus (#7664), with the owner's approval of narrowing its §6.1 row. Revision 23 records the retail Fallout 3 trace that settled the crafted condition above full health (#7661), with the owner's approval of removing its §6.1 row. Revision 22 records the owner's decision that Intelligence's factor applies to that experience. Revision 21 records that the engine applies it. Revision 20 records the owner's acceptance of the Fallout 4 chemistry and cooking experience fit as a community-level rule (#7761). Revision 19 records the owner's decision that Fallout 76 is out of scope. Revision 18 records the owner's approval of revision 17's §6.1 interim rule for Fallout 4 material sources, junk breakdown and surplus. Revision 16 records the owner's approval of the reworded Fallout 4 reward rule in §6.1. Revision 15 recorded the §6.1 trace issues. Revision 14 recorded the owner's approval of revision 13's §6.1 interim rule for crafting stations whose Uses Skill is not Smithing. Revision 12 recorded the owner's approval of revision 11.

**Tracking**: #7654 (parent). Phases: #7655 (0), #7656 (1), #7657 (2), #7658 (3), #7659 (4). Verify items are tracked in the [corpus verify register](../engine/crafting-corpus.md#7-verify-register).

**Scope**: Station-driven item creation, cooking, breakdown, equipment
tempering and modification, and the unlocks and research that gate those
operations. Playable targets are Fallout 3, Fallout: New Vegas, Skyrim,
Fallout 4, and Starfield, delivered by the waves in §7. Building placement,
automated production, dynamic alchemy and enchanting (Q3, CRFT-NG-002),
Fallout 76 (CRFT-NG-003) and online progression are outside this contract.

**Related**: This PRD states player and mod-author behavior. The
[crafting design](../engine/crafting.md) owns the how, and the [crafting corpus](../engine/crafting-corpus.md)
holds the evidence.

| Mechanism | Owning design or contract |
|---|---|
| Record ingestion, identity, override precedence and provenance | [Plugin Loading](../engine/plugin-loading.md), [Legacy Mod Compatibility](legacy-mod-compatibility.md) |
| Recipe translation, station lookup, material resolution and atomic commit | [Crafting](../engine/crafting.md), [Crafting corpus](../engine/crafting-corpus.md) |
| Skill and perk gates, experience and gameplay events | [CHARAL](../engine/charal.md), [Perk Entry Points](perk-entry-points.md), [Story Manager](../engine/story-manager.md) |
| Item instances, equipped state and visual feedback | [Hand Equipment](../engine/hand-equipment.md), [Crafting §8](../engine/crafting.md#8-modify-operations-the-equipment-contract) |
| Menu activation, snapshots and input ownership | [Game UI Integration](game-ui-integration.md) |
| Persistent item changes, unlocks and research | [Save/Load Roundtrip](../engine/save-load-roundtrip.md), [Portable Save References](portable-save-references.md) |
| Playable and data-only title tiers | [Game Compatibility](../engine/game-compatibility.md) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119 meanings.
Requirement IDs use the `CRFT-` prefix.

## 1. Product thesis

This framing is the author's; the owner has not stated one. Each title that
§7.1 puts in scope ships station crafting in its base game, with the sources
cited there; Fallout 3's schematic workbench is a script in its master
([corpus §4](../engine/crafting-corpus.md#4-fallout-3-the-workbench-is-a-script)).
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
| **Recipe status** | The catalog's answer for an authored recipe: supported, unsupported, or invalid, the last two with a reason. Placement and a title this milestone does not execute are reasons under unsupported. A supported recipe may still be hidden or unavailable to the current player. This is separate from the [disposition](legacy-mod-compatibility.md#3-the-disposition-model) preflight gives a mechanism such as a script entry point. |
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
Unsupported content and invalid references carry a recipe status and reason.
The §7 acceptance corpus checks that a hidden recipe and an unavailable
visible recipe remain distinct.

The Phase 0 baseline is the [crafting corpus](../engine/crafting-corpus.md): its census, and the
[routes and measurements](../engine/crafting-corpus.md#11-acceptance-routes-and-the-measurement-baseline) taken before
implementation. Progress since is recorded in #7656 and the crafting row of
the [active Roadmap](../../ROADMAP.md#active-roadmap). This PRD keeps no
inventory of its own.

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
  lifecycles. Their recipes receive an explicit recipe status and reason.
- **CRFT-NG-002.** Decided by Q3. Combinatorial alchemy, player-authored enchantments and
  spellmaking need their own effect-composition requirements. Data-authored
  food and consumable recipes are in scope.
- **CRFT-NG-003.** Fallout 76 is not a target: it depends on online servers, so
  no wave decodes, reports or gates it. Its data files may be studied where they
  help explain Starfield; a finding taken from them is confirmed against
  Starfield's own data before a requirement rests on it. [Roadmap](../../ROADMAP.md#what-we-are-not-doing-anti-scope)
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
- **CRFT-DATA-004.** Preflight MUST give a recipe status and a reason for each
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
  for a recognized script-derived action. The qualifying pattern is
  [crafting design §6](../engine/crafting.md#6-fallout-3-script-derived-operations); a script that does not
  match keeps its ObScript route and preflight reports it.
- **CRFT-DATA-008.** Preflight output MUST include a crafting section that
  lists, per title, each authoring form with its recipe status and each
  script entry point with its
  [disposition](legacy-mod-compatibility.md#3-the-disposition-model). The mod
  fixture checks that a tool can distinguish supported plugin content from a
  mechanism that needs porting. The entry points are in
  [corpus §9](../engine/crafting-corpus.md#9-script-entry-points). **Phase 0: verify** the behavior of Fallout 4's
  `OnPlayerUseWorkBench` and Starfield's script entry points against those
  games' script references.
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

- **CRFT-DATA-010.** A recipe with no ingredient rows MUST translate and be
  craftable at no cost. Two vanilla Skyrim improvements author none
  ([corpus §3](../engine/crafting-corpus.md#3-skyrim-stations-skill-and-conditions)), and UESP lists the Blade of Woe's improvement material
  as nothing. [UESP Grindstone](https://en.uesp.net/wiki/Skyrim:Grindstone)
  At HEAD on 2026-12-05 `CraftingBook::from_index` drops such a recipe
  ([crafting.rs](../../byroredux/src/crafting.rs)).
- **CRFT-DATA-011.** Preflight's crafting section MUST report each §6.1
  interim rule that applies to a title in the profile.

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
  can still satisfy the authored Boolean expression. Phase 0 measured which
  shipping recipes this blocks ([corpus §3](../engine/crafting-corpus.md#3-skyrim-stations-skill-and-conditions),
  [§5](../engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76)); §9 names the condition models each
  phase needs.
- **CRFT-GATE-004.** Commit MUST recheck authority against the current
  crafting session. Stale commands after station loss, cell transition,
  load, actor change or catalog replacement are rejected.
- **CRFT-GATE-005.** Qualification for a targeted modification MUST be
  evaluated on the selected copy. The equipment fixture exercises two
  copies of the same base with different quality, condition or mods.

- **CRFT-GATE-006.** A New Vegas recipe that names a category and a NONE
  sub-category MUST be listed and MUST NOT be craftable.
  [GECK Recipe Entry](https://geckwiki.com/index.php?title=Recipe_Entry) A mod fixture covers it. At HEAD on
  2026-12-05 translation ignores the sub-category (`recipe_from_rcpe` in
  [crafting.rs](../../byroredux/src/crafting.rs)).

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
  insufficient stock. A recipe with no ingredient rows is valid
  (CRFT-DATA-010). Fallout 4 and Starfield author the result count in every
  recipe ([corpus §7](../engine/crafting-corpus.md#7-verify-register)), and no installed Skyrim recipe omits it
  ([corpus §3](../engine/crafting-corpus.md#3-skyrim-stations-skill-and-conditions)).
- **CRFT-TXN-005.** A supported component recipe MUST draw from the authorized
  material sources in the documented precedence for its station. In Fallout 4
  the workbench is consumed first, then the player's inventory.
  [CK Constructible Object](https://falloutck.uesp.net/wiki/Constructible_Object)
  Acceptance compares the cost and surplus ledger before and after a mixed
  loose component and junk spend. **Phase 0: verify** exclusions, junk
  breakdown, attribution and surplus with a retail FO4 trace (#7664).
- **CRFT-TXN-006.** A supported modification MUST preserve the identity and
  unaffected state of the selected item. The fixture checks equipped stats,
  appearance where the attachment path supports it, other copies, and
  authored loose-mod returns. The link from a recipe to an item is in
  [corpus §5](../engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76). **Phase 0: verify** swap,
  removal, which bench lists which class and the other copies' state with a
  retail trace; the §6.1 interim rules stand in.
- **CRFT-TXN-007.** The title's crafting event and progression reward MUST
  be emitted once per verified operation after successful commit. The
  [per-title reward table](../engine/crafting-corpus.md#6-per-title-reward-table) names each operation's event
  and reward rule, marked sourced or interim (§6.1); a skill it credits is the
  station's (CRFT-DATA-009). The Skyrim gate compares the event and XP counts
  before and after success, failed commit and retry.
- **CRFT-TXN-008.** Crafting mutations MUST honor the existing ECS lock order.
  Transaction acceptance exercises commit alongside inventory readers under
  lock tracking. [Architecture decisions](../../ROADMAP.md#architecture-decisions)

- **CRFT-TXN-009.** An item a New Vegas recipe produces MUST NOT run its
  `OnAdd` block. [GECK Recipe Entry](https://geckwiki.com/index.php?title=Recipe_Entry) The translator records
  this on the recipe (CRFT-DATA-005). The FNV mod fixture crafts a scripted
  output and checks that the block did not run. At HEAD on 2026-12-05 outputs
  are added through `add_item`, which runs it
  ([inventory](../../byroredux/src/inventory/mod.rs)).
- **CRFT-TXN-010.** A refused or rolled-back request MUST announce no item
  transfer to scripts. Inject a failure after the output is added and check
  that no item-added or item-removed handler runs. At HEAD on 2026-12-05 an
  announced transfer is not recalled
  ([transaction.rs](../../byroredux/src/crafting/transaction.rs)).
- **CRFT-TXN-011.** A Note a New Vegas recipe produces MUST arrive as a note
  the player holds, with no further step (§6). A mod fixture crafts one and
  checks that `GetHasNote` answers true.

### 5.4 Menu and performance (`CRFT-UI`)

- **CRFT-UI-001.** A visible recipe MUST show available versus required
  materials, the result, and the current blocking reason when unavailable.
- **CRFT-UI-002.** A title with verified batch crafting MUST expose the
  allowed quantity range and submit it through the same transaction.
  Starfield's Industrial Workbench is a confirmed batch surface.
  [Bethesda Industrial Workbench guide](https://help.bethesda.net/app/answers/detail/a_id/61003/)
  So is the New Vegas recipe menu, which asks for 1 to 100 runs within what the
  materials allow (retail trace, [corpus §6](../engine/crafting-corpus.md#6-per-title-reward-table), #7760).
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
  repeated entries to the same station. At HEAD on 2026-12-05
  `an_unchanged_load_order_reuses_the_catalog` in
  [crafting.rs](../../byroredux/src/crafting.rs) covers it.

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
| Fallout 3 has no recipe record; the GECK adds the form type in New Vegas. [GECK Recipe Entry](https://geckwiki.com/index.php?title=Recipe_Entry) Its vanilla workbench is a scripted message menu, read from the shipped `SchematicsWorkbenchScript` ([corpus §4](../engine/crafting-corpus.md#4-fallout-3-the-workbench-is-a-script)). The community CRAFT 1.25 framework supplies its own crafting dialogue: its files are pinned and its dialogue, quests, scripts, add-on registration records, and host-catalog match are recorded in [corpus §8](../engine/crafting-corpus.md#8-the-craft-framework-q2). Its Q2 promotion fixture is separate and not yet built (see that section). | Verified script-derived operations can use the common crafting transaction. | The original item mutation path for an operation Redux has taken over. | Duplicate grants or bypassed mod scripts. Cover precedence and one execution authority in CRFT-DATA-001 and CRFT-DATA-007. |
| Fallout 4 `COBJ` represents several kinds of constructions. The record layout exposes components, a result and a bench keyword. [FO4 xEdit schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO4.pas#L10203-L10221) | Classify by verified operation and context. Expose a reason for deferred placement recipes. | Treating every constructible record as an inventory item. | Misclassifying a workshop object as bench output. CRFT-DATA-004 and the Phase 0 corpus. |
| At HEAD on 2026-12-05 Redux permits a condition list that holds an unmodeled function (`conditions_met` in [crafting.rs](../../byroredux/src/crafting.rs)). | Treat unresolved eligibility as a blocked craft and preserve authored Boolean evaluation where a result can be determined. | The current permissive branch in `conditions_met`. | A valid recipe may become unavailable until its condition is supported. CRFT-GATE-003 requires a baseline comparison and a diagnostic. |
| Starfield has industrial crafting and research-supported unlocks. Its record schema represents crafting and research separately. [Bethesda guide](https://help.bethesda.net/app/answers/detail/a_id/61003/) · [Starfield xEdit research schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsSF1.pas#L16962-L16989) | Apply the same transaction guarantees to research contributions and item exchange. | Independent mutable state owned by a menu. | Partial progress or completion returned twice. CRFT-TXN-002, CRFT-TXN-003 and CRFT-SAVE-001. |

| A New Vegas Note output arrives as a misc item that must be dropped and picked up to become a Note. [GECK Recipe Entry](https://geckwiki.com/index.php?title=Recipe_Entry) | The output arrives as the Note it names. | The drop-and-pick-up step. | A mod that works around the original behavior sees a different item state. CRFT-TXN-011. |

### 6.1 Interim rules (Q5)

No documented source settles the behavior below. A wave MAY close on an interim
rule listed here when preflight reports it (CRFT-DATA-011) and an open issue
tracks the retail trace that would replace it. A pass condition that depends on
that behavior checks the rule until the trace is recorded. Each rule risks
differing from the original; the report and the open issue keep that visible.

| Interim rule | Wave | Trace issue open on 2026-12-05 |
|---|---|---|
| Skyrim crafting at a station whose Uses Skill is not Smithing (Dragonborn's staff enchanter uses Enchanting) credits no experience ([corpus §6](../engine/crafting-corpus.md#6-per-title-reward-table)) | 1 | #7766 |
| Fallout 4 chemistry and cooking crafts award `floor(min(1 + 0.15 × the summed value of the recipe's ingredients, 10))` experience, the `fCookingExp` settings fitted to a community table and accepted by the owner on 2026-12-15 (rev 20) and applied by the engine (rev 21), and scaled by Intelligence as a script's experience reward is, `fXPModBase` + `fXPModMult` × the player's current Intelligence, rounded (owner decision, rev 22); a weapon or armor modification and a settlement build award none until their amount is sourced; each operation raises the tracked stat named for it ([corpus §6](../engine/crafting-corpus.md#6-per-title-reward-table)) | 3 | #7761 |
| A batch is one commit, one event and one reward; New Vegas is excepted, its reward being traced (#7760) ([corpus §6](../engine/crafting-corpus.md#6-per-title-reward-table)) | Each wave with batch crafting | #7762 |
| Starfield shows a recipe's authored cost; perks that scale cost or result are reported as not modeled ([corpus §6](../engine/crafting-corpus.md#6-per-title-reward-table)) | 4 | #7763 |
| Fallout 4 component recipes (rev 17, approved rev 18, narrowed rev 24, corrected rev 25, narrowed rev 26; [corpus §7](../engine/crafting-corpus.md#7-verify-register)): retail traces settled that a station draws from its own inventory, then the settlement workshop, then supply-linked workshops, then the player; that junk is broken cheapest first by item value, leaving whole what a later pick makes unnecessary; that a broken item's components, surplus included, stay in the station's inventory; and that weapons and running quests' quest objects are never broken down ([corpus §5](../engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76)). The engine follows the junk choice and keeps quest objects whole. It keeps no station or workshop inventory and follows no supply line, so it draws only the player's inventory, spends loose components first and returns a surplus loose to that inventory. Still interim: junk of equal value is broken in stored order | 3 | #7664 |
| Fallout 4 bench-to-class, swap, removal and other copies ([crafting design §8](../engine/crafting.md#8-modify-operations-the-equipment-contract)) | 3 | #7764 |
| Starfield research contribution and equipment change follow [crafting design §9](../engine/crafting.md#9-research) and §8; no retail trace was recorded | 4 | #7765 |

The order among Fallout 4 junk of equal value, and the workbench, workshop and supply-line stock the engine does not
keep, have the interim rule in the row above (#7664).

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

| Game | In scope | Wave and boundary |
|---|---|---|
| Oblivion | No | Effect composition and spellmaking are outside the station-recipe milestone. Existing gameplay remains covered by its owning milestones. |
| Fallout 3 | Yes | Wave 2. Schematic acquisition, authored workbench activation, ingredient spend and starting item condition. Fallout 3 has no recipe record; the GECK adds the form type in New Vegas. Acquisition, upgrade and item condition are read from the shipped scripts ([corpus §4](../engine/crafting-corpus.md#4-fallout-3-the-workbench-is-a-script)); condition above full health is stored as full health, as retail does ([corpus §4](../engine/crafting-corpus.md#4-fallout-3-the-workbench-is-a-script)). [GECK Recipe Entry](https://geckwiki.com/index.php?title=Recipe_Entry) |
| Fallout: New Vegas | Yes | Wave 1. `RCPE` and `RCCT`, category activation through furniture or `ShowRecipeMenu`, the skill and level gate in `RCPE` `DATA` and condition gates, multi-output breakdown, vanilla and add-on recipes, including Dead Money's Vending Machine category. [GECK Recipe Entry](https://geckwiki.com/index.php?title=Recipe_Entry) · [GECK ShowRecipeMenu](https://geckwiki.com/index.php?title=ShowRecipeMenu) · [FNV xEdit schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFNV.pas#L8473-L8503) |
| Skyrim LE / SE / AE | Yes | Wave 1 preserves SE creation, cooking, processing and tempering. LE and SE author the same recipe-relevant `COBJ` and `FURN` data ([corpus §3](../engine/crafting-corpus.md#3-skyrim-stations-skill-and-conditions)), so LE runs the SE fixtures. AE gets an edition-specific corpus for installed official content. Runtime claims are made per tested edition under [Game Compatibility](../engine/game-compatibility.md). [Skyrim xEdit schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsTES5.pas#L8270-L8283) |
| Fallout 4 | Yes | Wave 3. Item stations, component sources, weapon and armor modification, and their perk gates. Settlement placement and automated manufacturing are outside this milestone. [FO4 xEdit schema](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO4.pas#L10203-L10221) |
| Fallout 76 | No | Online-only (CRFT-NG-003). Its data files are study material for Starfield, not a target. [Game Compatibility](../engine/game-compatibility.md) |
| Starfield | Yes | Wave 4. Industrial workbench, representative food or medicine station, research and supported equipment modifications, at the stations pinned in [corpus §5](../engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76), gated on the applicable runtime dependencies. [Bethesda Industrial Workbench guide](https://help.bethesda.net/app/answers/detail/a_id/61003/) · [Starfield Creation Kit](https://starfield.creationkit.bethesda.net/Constructible_Objects) |

### 7.2 Acceptance

Use locally installed masters and official add-ons. Fixture plugins authored
for the tests use original test IDs and data. Record a missing install as
skipped. Every required scenario must run and pass to close a playable wave.
The pinned versions are in [corpus §1](../engine/crafting-corpus.md#1-pinned-inputs), and
the placements and routes in [corpus §11](../engine/crafting-corpus.md#11-acceptance-routes-and-the-measurement-baseline).
Where a pass condition depends on retail behavior that is not traced, it checks
the §6.1 interim rule (Q5).

The shared-transaction row runs under the engine bin test target, the mod-wins
row under that target and a live gate. Every other row is driven by a per-title smoke script under
`docs/smoke-tests/` that holds the engine with `--bench-hold` and drives the
CRFT-UI-007 diagnostic path through `byro-dbg`, as the M43 gate does; a script
skips until its phase arms it. At HEAD on 2026-12-05 that path is the `craft`
console command ([gameplay.rs](../../byroredux/src/commands/gameplay.rs)); the
phases that add modification and research extend it. The FO3 row activates the
authored bench through its script.

| Scenario | Required data and route | Pass condition |
|---|---|---|
| Shared transaction | Owned synthetic plugins and ECS fixtures, run under the engine bin test target | Duplicate demand, output failure, stale session, quantity overflow and competing confirmation leave no partial mutation. Successful exchange matches the full expected inventory delta. A rolled-back request announces no item transfer (CRFT-TXN-010). |
| Vanilla Skyrim | `Skyrim.esm`, official plugins as applicable, Whiterun's rack from the existing gate, a forge, a cooking station and a tempering station | [M43 crafting smoke](../smoke-tests/m43-crafting.sh) passes. A perk-gated forge recipe, a cooked item and an improvement on a selected copy each match the fixture's costs, rewards and results. A craft at a smelter or a tanning rack credits no skill, as their `WBDT` authors none (CRFT-DATA-009). The free Blade of Woe improvement is listed and commits (CRFT-DATA-010). |
| FNV stations | `FalloutNV.esm` with `RecipeGeckoSteak`, `RecipeWeaponRepairKit`, `Recipe127mm` and `RecipeBreakdown127mm`. `DeadMoney.esm` with `RecipeNVDLC01VendingWeaponRepairKit`. An owned fixture plugin with a scripted output, a Note output and a NONE sub-category recipe. | The campfire, workbench and reloading bench expose their own categories. Skill and material refusal spend nothing. Breakdown produces all authored outputs. The DLC vending menu opens its own category and commits through the same path. The fixture recipes behave as CRFT-TXN-009, CRFT-TXN-011 and CRFT-GATE-006 require. |
| FO3 schematics | `Fallout3.esm` GOTY, `SchematicsWorkbenchScript`, an authored bench, a Railway Rifle schematic and an independently authored schematic extension | Verify locked, learned and upgraded behavior against the shipped scripts' flow ([corpus §4](../engine/crafting-corpus.md#4-fallout-3-the-workbench-is-a-script)). Reload preserves the learned state and the created item's condition. The mod addition or override executes once. |
| FO4 components and gear | `Fallout4.esm`, `co_food_VegetableStarch`, a 10mm receiver recipe and a representative armor mod, plus controlled loose and junk components | The food recipe creates the authored count. A selected weapon and armor copy receive the allowed changes, component and surplus counts match the ledger (a retail trace, or §6.1), and results survive save and load. |
| Starfield workbench and research | `Starfield.esm` with `co_mfg_Tier01_AdaptiveFrame`, `Equipment_Research_Backpack_01` and its dependent modification recipe `co_mod_Backpack_Slot02_Medic`, at the benches pinned in [corpus §5](../engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76). | Batch fabrication consumes the validated cost. A partial contribution survives save/load and completion unlocks the dependent recipe once. The selected equipment instance retains the supported modification. |
| Mod wins and saved identity | Two owned fixture plugins with an addition, whole-record override, deleted winner, custom station and equal-output distinct recipes. Use a light or medium plugin fixture where that title and the loader support it. | Catalog provenance matches the shared merge policy. Overrides and deletions reach the correct station, duplicate outputs preserve distinct operations, and reordering unrelated plugins preserves saved identity. |

## 8. Metrics

The crafting row in the [active Roadmap](../../ROADMAP.md#active-roadmap)
publishes the results below. Keep per-test timings and the versioned inputs in
the conformance results. The reference machine, release build, baseline and
measurement protocol are in [corpus §11](../engine/crafting-corpus.md#11-acceptance-routes-and-the-measurement-baseline).
By Q4, the menu CPU ceiling and zero idle evaluations below gate Phase 1, and
the ceiling is re-baselined on the Phase 0 reference machine before Phase 1
closes.

| Metric | Definition and proposed target | Granularity |
|---|---|---|
| Catalog accounting | Records with an explicit recipe status / enumerated crafting records. Target 100% of the pinned corpus. Report supported share separately. | Game, edition, plugin and operation |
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
with it; the crafting row is open in ROADMAP. Closed 2026-12-01 (#7655). The
retail traces named above were not recorded; §6.1 lists what stands in.

**Phase 1 — Shared transaction, Skyrim regression and FNV (wave 1).** Reuse
the existing crafting entry point and M48 menu path. Replace the full scan
with indexed station queries, establish commit and refusal semantics, then
translate New Vegas recipes and wire authored activation. Dependencies:
M43 crafting/CRFT, M46 load order, M47.3 ObScript, M48, the portable save
contract where stored identities change, and a Skyrim model for
`GetQuestCompleted`, without which CRFT-GATE-003 blocks the recipes that use it
([corpus §3](../engine/crafting-corpus.md#3-skyrim-stations-skill-and-conditions)). Offer New Vegas's batch quantity
(CRFT-UI-002). Exit: Skyrim and FNV §7 scenarios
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
[Hand Equipment](../engine/hand-equipment.md), [Portable Save References](portable-save-references.md),
and a condition model for `ModdedItemHasKeyword`, which gates modification
recipes ([corpus §5](../engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76)).
Exit: component spend and returns match the ledger, from a retail trace or a
§6.1 rule, and both
weapon and armor scenarios pass with a mod override and across save/reload.

**Phase 4 — Starfield research (wave 4).** Use the prior transaction and
instance paths for Starfield stations and research. Dependencies:
[Game Compatibility](../engine/game-compatibility.md), M45, M46, M48, models
for `IsResearchComplete` and the other unmodeled recipe conditions
([corpus §5](../engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76)), and Phase 3's item-based modification selector, which the
pinned research-gated recipe needs.
Exit: a loaded Starfield station executes the §7 batch, research and selected
modification scenarios.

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

5. **Q5 — May a playable wave close on an interim rule?** Recommended: yes,
   when §6.1 lists the rule, preflight reports it (CRFT-DATA-011) and an open
   issue tracks the retail trace; a pass condition that depends on the traced
   behavior checks the rule until the trace replaces it. Alternative: no wave
   closes until every trace it depends on is recorded, which holds each wave
   that relies on an interim rule, including wave 1 through the New Vegas
   reward rule.
   **Decided** (2026-12-05): as recommended: a wave may close on a declared interim rule (§6.1).

## 11. Document map

| Need | Go to |
|---|---|
| Recipe dialects, station routing and transaction | [Crafting](../engine/crafting.md) |
| Census, reward table, verify register and baseline | [Crafting corpus](../engine/crafting-corpus.md) |
| Record winners and mod conformance | [Plugin Loading](../engine/plugin-loading.md) · [Legacy Mod Compatibility](legacy-mod-compatibility.md) |
| Eligibility, effect consumers and rewards | [CHARAL](../engine/charal.md) · [Perk Entry Points](perk-entry-points.md) · [Story Manager](../engine/story-manager.md) |
| Item instances and equipped changes | [Hand Equipment](../engine/hand-equipment.md) · [Crafting §8](../engine/crafting.md#8-modify-operations-the-equipment-contract) |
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
| 11 | 2026-12-05 | Review round 8 folded in: stale HEAD inventory replaced by the corpus; New Vegas `OnAdd`, sub-category and Note-output rules; zero-cost recipes; interim rules and Q5 (owner decided: a wave may close on a declared rule); condition-model dependencies; recipe status vs disposition; batch scope; refused-craft events; settled verify items and design links | claude: revise |
| 12 | 2026-12-05 | Owner approval of revision 11: CRFT-DATA-010, CRFT-DATA-011, CRFT-GATE-006 and CRFT-TXN-009 to CRFT-TXN-011, and the reworded exits and phase dependencies | owner: approved |
| 13 | 2026-12-05 | §6.1 interim rule for a Skyrim crafting station whose Uses Skill is not Smithing (the staff enchanter) | claude: revise |
| 14 | 2026-12-05 | Owner approval of revision 13: the §6.1 interim rule for a Skyrim crafting station whose Uses Skill is not Smithing | owner: approved |
| 15 | 2026-12-05 | §6.1 trace issues filed and recorded: #7760 to #7766 | — |
| 16 | 2026-12-05 | §6.1 Fallout 4 reward rule reworded: shipped data shows the original awards crafting experience (#7761); the engine still awards none until the amount is sourced | owner: approved |
| 17 | 2026-12-06 | §6.1 interim rule proposed for Fallout 4 material sources, junk breakdown and surplus (#7664); CRFT-TXN-005 unchanged | claude: revise |
| 18 | 2026-12-06 | Owner approval of revision 17: the §6.1 interim rule for Fallout 4 material sources, junk breakdown and surplus | owner: approved |
| 19 | 2026-12-06 | Owner decision: Fallout 76 is out of scope because it depends on online servers, and its data files may be studied for Starfield. CRFT-NG-003 widened; the data-only target, its wave 4 corpus row and its Phase 4 exit removed | owner: approved |
| 20 | 2026-12-15 | Owner decision: the Fallout 4 chemistry and cooking experience fit ([corpus §6](../engine/crafting-corpus.md#6-per-title-reward-table), #7761) is accepted as a community-level rule. §6.1's Fallout 4 reward row is reworded to say so; the engine applies it in a later slice, and a weapon or armor modification and a settlement build stay at none until sourced | owner: approved |
| 21 | 2026-12-15 | The engine applies the rule revision 20 accepted: a Fallout 4 chemistry lab or cooking stove craft queues `floor(min(1 + 0.15 × the summed value of the recipe's ingredients, 10))` experience as a direct grant, without Intelligence's factor, from the master's `fCookingExp` settings and each component's own value. §6.1's Fallout 4 reward row says so; a weapon or armor modification and a settlement build stay at none. No requirement changed | — |
| 22 | 2026-12-15 | Owner decision: Intelligence's factor applies to a Fallout 4 chemistry or cooking craft's experience, as it does to a script's reward: the amount revision 20 accepted is scaled by the master's `fXPModBase` + `fXPModMult` × the player's current Intelligence and rounded, before the level roll. §6.1's Fallout 4 reward row says so; the order of the factor against the rounding stays unsourced. No requirement changed | owner: approved |
| 23 | 2026-12-26 | A retail Fallout 3 trace settled the crafted condition above full health ([corpus §4](../engine/crafting-corpus.md#4-fallout-3-the-workbench-is-a-script), #7661): it is stored as full health, the behavior the interim rule already had. Its §6.1 row is removed and the Fallout 3 row cites the trace. No behavior changed | owner: approved |
| 24 | 2026-12-26 | A retail Fallout 4 trace at a settlement weapons workbench ([corpus §5](../engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76), #7664) settled the junk breakdown order (player's before workshop's) and the surplus (it stays in the workshop stock). §6.1's Fallout 4 component row is narrowed to what is still unknown and to the engine's lack of workshop stock. No requirement or behavior changed | owner: approved |
| 25 | 2026-12-26 | A second retail Fallout 4 trace ([corpus §5](../engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76), #7664) corrects revision 24: broken components stay in the station's inventory, not the workshop stock, and junk is chosen cheapest first across the player's and workshop's, not the player's first. §6.1's Fallout 4 component row states the traced rule and the engine's gaps; the engine now breaks the cheapest junk first. No requirement changed | owner: approved |
| 26 | 2026-12-26 | A third retail Fallout 4 trace ([corpus §5](../engine/crafting-corpus.md#5-fallout-4-starfield-and-fallout-76), #7664) settled the draw across a supply line, the picks with two components short and quest objects (counted by the menu, never broken). §6.1's Fallout 4 component row is narrowed to match; the engine now keeps quest objects whole. No requirement changed | owner: approved |
| 27 | 2026-12-28 | A retail New Vegas trace ([corpus §6](../engine/crafting-corpus.md#6-per-title-reward-table), #7760) found no experience or skill change from a craft, `Items Crafted` rising once per run, and a recipe menu that asks for up to 100 runs. §6.1's New Vegas row is removed, CRFT-UI-002 names the menu as a batch surface, and the engine applies both | — |
| 28 | 2026-12-28 | Owner approval of revision 27: the New Vegas §6.1 row is removed on the retail trace (#7760), and the recipe menu is a batch surface (CRFT-UI-002) | owner: approved |
| 29 | 2026-12-29 | CRAFT 1.25 files pinned and profiled ([corpus §8](../engine/crafting-corpus.md#8-the-craft-framework-q2), #7670): the §6 row's Phase 0 verify item is replaced by the recorded profile; the framework remains outside wave 2 and promoted only by its own fixture. No requirement changed | — |
