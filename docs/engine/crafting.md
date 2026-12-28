# Crafting — Design

**Status**: DESIGN (Phase 0, 2026-11-30). The how of the
[Crafting Support PRD](../prd/crafting-support.md) (tracking
[#7654](https://github.com/matiaszanolli/ByroRedux/issues/7654), Phase 0
[#7655](https://github.com/matiaszanolli/ByroRedux/issues/7655)). The measured
inputs are in the [corpus](crafting-corpus.md); this document cites PRD
requirement IDs and does not restate them. Nothing here is built beyond the
Skyrim path that [byroredux/src/crafting.rs](../../byroredux/src/crafting.rs)
already runs; each section says which phase builds it.

## 1. Shape

Every title's recipe reaches one runtime, and only the first step knows the
title.

| Step | Owns | Per-title? | Phase |
|---|---|---|---|
| Ingest | `plugin` decodes the recipe and station records into typed records | Yes: one decoder per dialect | 1 (Skyrim exists, FNV new), 3, 4 |
| Translate | One boundary turns a typed record into a canonical `Recipe` | Yes: this is the only per-title code (CRFT-DATA-005) | 1 |
| Catalog | An ECS resource indexes recipes by station and carries a generation | No | 1 |
| Session | Binds an actor, a station and the catalog generation | No | 1 |
| Plan, preview, commit | One transaction for exchange, modify and research | No | 1 |
| Consequences | Event and reward after a successful commit | Reads the reward table | 1 |

The boundary follows the NIFAL rule: nothing past `Translate` branches on the
game. A difference the runtime must see (a skill gate, a batch range, a
research bench) is a field of the canonical `Recipe` or station, filled by the
translator.

## 2. The canonical records

A `Recipe` carries: its identity ([§3](#3-identity-and-load-order)); an
operation kind (exchange, modify, research: PRD §3); an ingredient list of
`(item, count)` rows, where Fallout 4 and Starfield component rows resolve to
the items they stand for at translation; an output list of `(item, count)`;
the authored conditions; the gate (skill and level for New Vegas, required
perks for Starfield); and the station selector. A recipe whose output is a
modification is a modify operation and names the modification, not an item.

A station selector is either a **keyword** (Skyrim, Fallout 4, Starfield: the
recipe's `BNAM`) or a **category** (New Vegas: the recipe's `RCPE` category).
Fallout 4 modification recipes author no `BNAM`; the Fallout 4 CK says they
reach a workbench through attach-point and mod-association keywords
([corpus §5](crafting-corpus.md#5-fallout-4-starfield-and-fallout-76)), so
Phase 3 adds that selector: the item-based link of
[§8](#8-modify-operations-the-equipment-contract).
A **station** is what the player activates; it resolves to a set of selectors
and an operation kind.

| Source | Operation kind | Credited skill | Selectors |
|---|---|---|---|
| Furniture `WBDT` Bench Type (Skyrim, Fallout 4, Starfield) | From the Bench Type | Skyrim: Uses Skill; Fallout 4 and Starfield: none | The furniture's keywords |
| A menu request carrying a category (New Vegas `ShowRecipeMenu`) | Exchange | The recipe's own skill gate | The named category |

New Vegas furniture authors no `WBDT` ([corpus §5](crafting-corpus.md#5-fallout-4-starfield-and-fallout-76)),
so the category is the only link there (CRFT-GATE-001). In Skyrim the
station's `WBDT` decides improve versus create and which skill is credited
(CRFT-DATA-006, CRFT-DATA-009); no keyword editor ID is read. A Bench Type that
opens no recipe menu (none, enchanting, alchemy) makes the furniture no bench.
Skill XP is banked only where a source gives the amount, which is Smithing
([corpus §6](crafting-corpus.md#6-per-title-reward-table)).
Phase 1 decodes Skyrim `WBDT` in `crates/plugin`; Phase 3 reads Fallout 4's
(the Bench Type alone, one byte, no skill) and Phase 4 adds Starfield's. A
Fallout 4 Create Object or Alchemy bench (the cooking stove and chemistry lab
are Alchemy) lists item recipes by its keywords; its Weapons, Armor, Power
Armor and Robot Mod benches list no item recipe, because they modify a held
item ([§8](#8-modify-operations-the-equipment-contract)). A `COBJ` whose result
is placed in the world or is an `OMOD` is never an item exchange
(CRFT-NG-001); a `FVPA` component row resolves to the component's scrap item
(`CMPO` `MNAM`), the loose item the player holds.

## 3. Identity and load order

A recipe's identity is its authored source: the record's content-addressed
FormID (the keep-list decision on plugin identity), never its slot or its
winning plugin; the winner is provenance (CRFT-DATA-003). A recipe the
translator derives from a script needs a branch identity, a stable key inside
the script (the button, for Fallout 3). Saved references use
[Portable Save References](../prd/portable-save-references.md); this design
adds no second scheme (CRFT-SAVE-002).

The catalog is built from the record index after the plugin merge, so deleted
winners are absent by construction (CRFT-DATA-001).

## 4. Catalog and sessions

`CraftingCatalog` is a resource: the recipe list, an index from station
selector to recipe indices, and a **generation** number. Today's
`CraftingBook` is the same shape without the index and the generation.

- **Query.** A station's menu reads `index[selector]` for each of its
  selectors; no other recipe is touched (CRFT-UI-004). The full scan in
  `recipes_at` goes away.
- **Reuse.** The catalog is rebuilt only when the active load order changes.
  Today `install_crafting` runs inside `populate_scene_runtime` on every
  interior cell load; Phase 1 moves the build behind a load-order identity
  check (CRFT-UI-008). Phase 1 names the identity token (the form resolver
  already holds the installed load order) and counts builds for the load
  benchmark.
- **Never saved.** The catalog is derived state (CRFT-SAVE-003). It is
  rebuilt after a load from the active definitions, or reused when the
  load-order identity matches.
- **Session.** `(actor, station reference or menu authorization, catalog
  generation)`. A commit carries its session; the commit rejects a session
  whose station is gone, whose cell changed, whose actor differs or whose
  generation is stale (CRFT-GATE-004). A load drops every open session
  (CRFT-SAVE-003).

## 5. Eligibility

Each recipe's eligibility is the conjunction of its gate, its conditions and
its materials, reported as separate reasons so the menu can show *hidden*,
*visible but blocked* and *craftable* distinctly (CRFT-GATE-002,
CRFT-UI-001).

- **Visibility versus craftability.** New Vegas conditions decide
  visibility; skill, level and ingredients decide craftability (GECK *Recipe
  Entry*). Skyrim and Fallout 4 conditions decide visibility, and materials
  decide craftability. The translator records which side each authored gate
  falls on.
- **Unresolved conditions.** A condition with no model blocks the recipe,
  unless a modeled arm already decides the authored Boolean expression
  (CRFT-GATE-003): `condition::judge` answers met, refuted (hidden) or
  undecided (listed, blocked, and the condition named). No installed Skyrim
  recipe is undecided
  ([corpus §3](crafting-corpus.md#3-skyrim-stations-skill-and-conditions)).
- **Dependencies.** An evaluation reads inventory, actor values, perks, quest
  variables and the station. The menu records which it read so a change to
  one invalidates the preview and nothing else (CRFT-UI-006). Idle frames
  reuse the snapshot (CRFT-UI-005). Both are counted by an evaluation counter
  the benchmark reads (§8 metrics).

## 6. Fallout 3: script-derived operations

Fallout 3 has no recipe record; its workbench is a script
([corpus §4](crafting-corpus.md#4-fallout-3-the-workbench-is-a-script)). The
design keeps the ObScript VM as the authority for what a script does, and
moves only the **mutation** of a recognized pattern onto the transaction
(CRFT-DATA-007).

A pattern qualifies when a script's commit block is: a gate on note
ownership, a check of item counts, a removal of those items, and an addition
of an output with a condition. The vanilla workbench's seven branches share
that shape: each of the seven has one success message and one `Weapons Created` stat
update, and adds its weapon with `AddItemHealthPercent`. For a
qualifying branch the translator emits a recipe whose gate
is the note test, whose ingredients are the counted items, and whose output
carries the computed condition; the branch key is its identity. The
transaction then owns the removal and the addition, and the script's own
`RemoveItem` and `AddItem` for that branch are not run, so the inventory
changes once.

The reader is `crates/scripting/src/obscript_schematics.rs`; it records where
each commit arm starts and which statements move items. A branch's identity is
its script and button, printed `0001B01E:5`. When the VM enters a commit arm at
a placed workbench, the transaction plans and applies the exchange in one step
(`obscript_schematics/takeover.rs`, `byroredux/src/crafting/schematics.rs`),
and the VM skips the arm's `RemoveItem` and `AddItemHealthPercent` statements.
A refusal ends the script there, so it reports no success. The script's menu is
the only way to make a schematic: the crafting page does not show one and
`craft make` refuses it, since only the script raises the stat and the
achievement. `craft list` shows the unlocked ones. The condition is stored on
the copy and where `GetWeaponHealthPerc` reads it, which keeps one value per
holder and base item, as `AddItemHealthPercent` already does.

A script that does not match keeps its existing ObScript route and appears in
preflight as unsupported (CRFT-DATA-008). Schematic acquisition (the item
script's `OnAdd`, which swaps note tiers) is not crafting; it stays in the VM
and its result, a note in the inventory, is what the gate reads. Phase 2
confirms each branch against the corpus before the pattern is enabled for it.

A computed condition above 100% (a `…Note20` copy at Repair 100) is stored as 100%,
as retail Fallout 3 does
([corpus §4](crafting-corpus.md#4-fallout-3-the-workbench-is-a-script)).

## 7. The transaction

One transaction serves exchange, modify and research (CRFT-G-003).

1. **Plan.** From a recipe, a session and a quantity, build the full effect
   without touching state: aggregated demand per item (repeated rows are
   summed), the material sources used, the outputs, and any modification. Every
   count is checked arithmetic, so a zero quantity, an overflow or a short
   stock is a refusal before anything moves (CRFT-TXN-004). A recipe with no
   ingredient rows is valid, not a refusal: two vanilla Skyrim improvements
   author none ([corpus §3](crafting-corpus.md#3-skyrim-stations-skill-and-conditions)).
   A recipe with no created object never reaches the plan: the catalog drops
   it, and the retail game offers none of vanilla's seven (same section).
2. **Preview.** The plan is what the menu shows. It carries the session
   generation and the inventory it read.
3. **Commit.** Revalidate the session, re-run the plan against current state,
   and compare it with the previewed plan. If it differs, return the new
   preview and spend nothing (CRFT-TXN-001). If it matches, apply every
   change under the component locks in `TypeId` order (the architecture
   invariant; CRFT-TXN-008), then publish the event and the reward.
4. **At most once.** A confirmation carries a nonce that the commit consumes;
   a replay or a second submission finds it spent (CRFT-TXN-003).

**Quantity (CRFT-UI-002).** A batch is the recipe with every material and
output multiplied, planned and committed like any other: one commit, one event,
one experience award, while New Vegas's misc stat rises once per run. Two
stations take a quantity, each recipe carrying its limit. Starfield's
Industrial Workbench (bench keyword `WorkbenchIndustrialKeyword`,
[Bethesda guide](https://help.bethesda.net/app/answers/detail/a_id/61003/))
states no maximum, so its range ends at what the loose materials and the
inventory count allow. A New Vegas recipe stops at 100 as well (retail trace,
[corpus §6](crafting-corpus.md#6-per-title-reward-table)). The page offers the
range on the preview, and the console as `craft make <recipe> count <n>`. On
New Vegas's screen the preview starts at the maximum, as retail's prompt does,
and left and right change it; retail's separate "How many?" dialog is not
reproduced.

Failure leaves state unchanged: an output that cannot be added, or a target
that moved after the preview, aborts before the first removal (CRFT-TXN-002).
The apply reuses the inventory primitives' unannounced halves
(`remove_items_unannounced`, `inventory::add_item_unannounced`, the
item-instance pool) and orders them by what can fail. The fallible step goes
first (the output, or the improved copy), the stock is checked again, and only
then are the materials taken, which the check guarantees. A failure before the
materials leave restores the player's inventory and the pool from a snapshot.
Item events are published only after the last change, so a refused or
rolled-back request reaches no script (CRFT-TXN-010). The
implementation is `byroredux/src/crafting/transaction.rs`: `plan`, `preview`
and `confirm`, with the session's generation bumped when the page opens or
closes, a save loads or the catalog is replaced. The page's snapshot is cached
against a digest of the state its recipes read (inventory and item quality,
actor values, perks, spells, equipment, notes, quest stages and objectives,
globals, the quest variables and kill counts their conditions name, and
whether the bench still stands), so an idle frame evaluates nothing
(CRFT-UI-005).

**The page.** A recipe's button opens a preview of what it consumes and gives;
confirming it spends the preview's ticket, cancelling drops it. A rebuild
redraws a preview whose effect is unchanged, replaces it (with a new ticket)
when the effect moved, and withdraws it when the recipe can no longer run
(CRFT-UI-006). The blocking reason a row shows comes from the same check the
transaction refuses with (`executable`), as does `craft list` (CRFT-UI-001,
CRFT-UI-007). A bench that disappears or is disabled closes its page and
returns input to gameplay (CRFT-UI-003).

**Stations and New Vegas.** A craft happens at a `Station`: a placed bench and,
for a station that opens a category (a New Vegas bench's
`ShowRecipeMenu <category>`), that category; a Skyrim station is its bench's
keywords. The recipe's `station` field is the selector either way, so one
index and one plan serve both. The `RCPE` translation keeps every output row
(`RecipeBreakdown127mm` yields four), the recipe's own name, and its skill and
level as a gate. Visibility and craftability stay distinct (CRFT-GATE-002): a
condition the player fails hides the recipe, and a skill, level or material
shortfall lists it and blocks the craft, spending nothing. A recipe with a NULL
category is in no menu and is not translated; one with a category and a NULL
sub-category is listed and blocked (CRFT-GATE-006). What a New Vegas recipe
makes arrives without its `OnAdd` block running, though it still counts as
acquired (CRFT-TXN-009), and a `NOTE` it makes joins the player's notes instead
of the inventory (CRFT-TXN-011). A committed New Vegas craft
raises the `Items Crafted` misc stat by the number of runs
[corpus §6](crafting-corpus.md#6-per-title-reward-table). The page opens from the bench's own
script: `ShowRecipeMenu <category>` queues a recipe-menu request that carries the
script owner, and the engine opens the crafting surface (New Vegas's
`recipe_menu.xml`, [UI System](ui.md#new-vegas-recipes); the native page as its
fallback) at that reference with that
category, so a bench a script gates (the tutorial campfire) behaves as authored.
For the diagnostic path an activator whose script names a recipe menu is a
station too, so `craft list` and `craft make` find it (`craft at <reference> …`
names one when several are in reach). A menu is a category some recipe names as
its category; the `RCCT` `DATA` byte does not say so.

**Material sources** are the actor's inventory for every title. Fallout 4 adds the settlement workshop and junk
breakdown; the engine keeps no workshop stock, so for now only the inventory is drawn (the CK says the workbench
is consumed first, then the player: [Constructible Object](https://falloutck.uesp.net/wiki/Constructible_Object)).
Loose components are spent first. A shortfall is met by breaking down whole junk items that author the missing
components (`CVPA` rows, each component paid as its scrap item), cheapest by the item's own value first; an item a
later pick makes unnecessary is left whole, and every component beyond the need returns loose to the inventory
(`crafting/sourcing.rs`). A running quest's quest objects are never broken down: a pickup by the player off a
reference a Quest Object alias holds is remembered and saved, and an item such an alias creates straight into an
inventory is already in the alias grant ledger. The count is per base form, so while the quest runs an ordinary copy
is also kept if the quest's own is elsewhere. The plan names the loose spend, the junk broken and the components
returned, so a confirm that finds any of them changed re-previews.

That junk choice and the quest-object exclusion follow retail
([corpus §5](crafting-corpus.md#5-fallout-4-starfield-and-fallout-76), traced 2026-12-26), including its two cases
with two components short. The rest of the retail rule does not yet hold here: the engine keeps no workbench or
workshop inventory and follows no supply line. Retail draws from the station's own inventory, then the settlement
workshop, then supply-linked workshops, then the player, and leaves the broken components, surplus included, in the
station's inventory.

The order among junk of equal value is untraced (#7664); the engine takes equal values in stored order.

## 8. Modify operations: the equipment contract

A modify operation targets one item instance, not a base form (CRFT-GATE-005).

- **Selection.** The target is a row in the actor's inventory resolved to an
  `ItemInstanceId` in the item-instance pool. A stack of several is split so
  the selected copy becomes its own row; the others keep their state. Skyrim's
  `improve_item` already does this for quality.
- **Change.** The result is a new value of the instance's quality, condition
  or installed modifications. Everything the operation does not name is
  preserved (CRFT-TXN-006). Equipped state follows the instance: an equipped
  item stays equipped and its stats and attachments update.
- **Returns.** A swap or removal can return the loose modification the
  record authors (`OMOD`'s loose-item link); the transaction adds it in the
  same commit.
- **Save.** Instance state is saved with the `ItemInstancePool`; adding a
  field is a save-format change and follows
  [Save/Load Roundtrip](save-load-roundtrip.md).

**The Fallout 4 selector** is the selected item, not a bench keyword. A
modification recipe is offered for an item when the recipe exists, the
`OMOD`'s Target Type is the item's record type, its attach point is among the
item's attach parent slots (or those of an installed mod), every keyword in its
mod-association list is on the item, and the recipe conditions pass
([corpus §5](crafting-corpus.md#5-fallout-4-starfield-and-fallout-76)). The
attach point is the category the menu shows. Phase 3 implements this as a
catalog query over an item, so a modification recipe never needs a bench
keyword.

Unsettled, with the interim rule Phase 3 builds until a retail trace replaces
it ([#7665](https://github.com/matiaszanolli/ByroRedux/issues/7665)):

- **Bench to class.** A weapons bench lists weapons and an armor bench lists
  armor. The power-armor and robot benches are not built: telling power armor
  from armor needs either a keyword's editor id or a field no source names, and
  the engine reads no bench from an editor id. The data supports a clean
  partition by attach point; no source names the rule.
- **Swap.** The replaced modification is returned as its loose item when the
  record authors one, and is lost when it does not.
- **Removal without a replacement.** Not offered until the trace shows the
  game offers it.
- **Other copies.** Only the selected copy changes; a stack is split first.

**What Phase 3 builds** (`crafting/modify.rs`, `Workbench::modifies`). A weapons
or armor bench lists the modification recipes of the attach points the held items
of its class have, each for the first copy that takes it. A recipe makes the
`OMOD`; the engine installs it on a copy instead of adding it to the inventory.
`ItemInstance.mods` holds the installed `OMOD`s by durable identity (a save-format
change, v157), so a reordered load order resolves the same modifications and a
removed plugin's are dropped. The attach points a copy has are the item's `APPR`
and those the installed mods open (their `DATA` Attach Parent Slots); the keywords
it carries are its `KWDA` plus the `Keywords` properties its installed mods add
and minus those they remove (3 009 add rows and 42 remove rows in the shipped
master). `ModdedItemHasKeyword` (CTDA 749) reads that set for the copy being
judged, and every other condition is judged as for any recipe, so a perk or a size
keyword hides the recipe before and after it changes. A confirmation re-plans on
the row it previewed and refuses a different copy that moved into it.

Two stat effects are modelled: a weapon's Attack Damage (property 28) and an armor
piece's Weight (property 4). The installed modifications' float MUL+ADD rows with
Value 2 = 0 are summed, and the value is `base * (1 + sum)`. Damage is applied
when the copy is equipped and refreshed when a modification is installed on the
copy in hand; weight is read wherever a copy is weighed (the inventory row, the
carried total and the worn total). The sum is the rule the Fallout wiki's own
tables follow, a community source, not the Creation Kit, xEdit or an extender
([corpus §6](crafting-corpus.md), #7788). A modification with any other row on
the property (ADD, SET, a nonzero Value 2) leaves the whole item at its authored
value, never a partial number. No shipped armor's stock modifications change
weight (0 of 250 templates); 83 of 113 shipped weapons' do, so a weapon keeps its
authored weight.

Not modelled: every other property a modification changes (weapon weight, AP cost,
armor rating and the rest; the combine rule for ADD beside MUL+ADD, SET and
integer rounding are unsourced: [corpus §7](crafting-corpus.md#7-verify-register)), the modifications a
base record starts with (`OBTE` templates), so a stock mod is not known to be
replaced and returns nothing and its damage row is not read, and a power-armor or
robot bench. The
operation's stat is `Weapons Improved` or `Armor Improved`, raised once per
commit; no experience is awarded (corpus §6, #7761). An item exchange raises the
stat its bench keyword names: `Chems Crafted` at the chemistry lab
(`WorkbenchChemlab`), `Food Cooked` at the cooking stove (`WorkbenchCooking`), and
none at any other bench. Both are bench type Alchemy and the output's `Food Item`
flag does not tell them apart (14 of the 35 items the chemistry lab makes carry
it), so the keyword's editor id is the discriminator.
A craft at either bench also awards experience: the master's `fCookingExp` Base, Mult and Max applied to the
summed value of the recipe's ingredients (a component at its own value), floored, queued as a modified grant:
the engine's experience system then scales it by `fXPModBase` + `fXPModMult` × the player's current Intelligence,
as it does a script's `RewardPlayerXP` (corpus §6, #7761), and by the player's perks' *Mod Exp* entries (Well Rested
and kin, PERK-HOOK-013).

A modified item looks like its base item. The visual attachment is not built, and it
is not Hand Equipment's to build either: the `BSConnectPoint` parents and children a
weapon NIF exposes are imported and stamped on a placement root and nothing reads them
([ECS components](ecs.md)), the `OMOD` parser reads no model (`MODL`), and Hand
Equipment's slots are Skyrim's (Fallout 4's are creature limbs and grenades), so a
held Fallout 4 weapon is not drawn in a hand. CRFT-TXN-006 checks appearance "where
the attachment path supports it", and none does, so the Phase 3 scenarios check the
installed modifications, the item's identity and its other copies, not a mesh. A
weapon assembled from its modifications is its own feature, with its own PRD ([#7791](https://github.com/matiaszanolli/ByroRedux/issues/7791)).

**Starfield** uses the same selector and transaction at its weapon and armor
benches (bench types Weapons and Armor), with one difference: its modification
recipes name a bench keyword, so each is offered only at a bench carrying it.
Ship-part and creature `OMOD`s are not offered. The engine reads a Starfield
`OMOD`'s item class, attach point, association keywords and loose item only, so
an installed modification is recorded and saved on the copy but changes no
stat, and the attach points or keywords a modification itself adds are not
seen. A base item's template modifications are not read, as on Fallout 4.

## 9. Research

A research project (Starfield `RSPJ`) holds required items and perks, and
becomes reachable at the stations carrying its workbench keyword. A
contribution is a transaction: it spends items, advances the project's
progress, and on completion unlocks what the project names, all in one commit
(CRFT-TXN-002, CRFT-TXN-003). Progress and completion are saved state
(CRFT-SAVE-001).

Each project is a catalog entry at its bench keyword, so visibility, perk
gates, preview and confirm are the recipes' own. It asks for what it has not
been given, is blocked until its required research is complete, and leaves the
list once complete. One confirm gives everything held that is still needed
(interim rule, #7765: no retail trace). A contribution raises no crafting
event, stat or experience. Progress is `ResearchState` (saved, stable
FormIDs); `IsResearchComplete` reads it, and `GetPerkRank` the perks. The
console door is `craft list` / `craft make <project>` at a research bench.
Preflight lists each project
as an `RSPJ` entry. `perk.add <perk> [rank]` gives a rank for driving a gated
project.

## 10. Consequences and rewards

After a successful commit the transaction emits the title's crafting event and
progression reward once, from the per-title table
([corpus §6](crafting-corpus.md#6-per-title-reward-table)). The credited skill
is the station's (CRFT-DATA-009). The Story Manager's `CRFT` event is the
Skyrim event today (`raise_craft_story_event`). A refusal emits nothing.

**Not built: Starfield's perk challenges.** Its progression is perk **Craft**
activities rather than experience (corpus §6). The engine does not read the
`PERK` activity tracker, so a Starfield craft counts toward no challenge.

Where no source names a rule, the corpus states an interim and the design
follows it: no XP outside Skyrim, Fallout 4's chemistry and cooking crafts and Fallout 3's misc stat; one tracked-stat
step per commit; a batch is one commit, one event and one reward. Fallout 4's
"no XP" is a known shortfall: the original awards it. The owner accepted the amount for a chemistry or cooking craft at community level on
2026-12-15 (corpus §6) and the engine awards it; a modification and a build stay at none, their amount unsourced. A Starfield
perk that scales a craft's cost or result is reported by preflight as not
modeled, and the recipe shows its authored cost
([corpus §6](crafting-corpus.md#6-per-title-reward-table)).

## 11. Saved and unsaved

| State | Saved? | Why |
|---|---|---|
| Inventory and item-instance changes | Yes | The result of a craft |
| Learned recipes, schematic tiers (notes), unlocks | Yes | Persistent eligibility inputs |
| Research progress and completion | Yes | Phase 4 |
| Catalog, station index | No | Derived from the load order |
| Sessions, previews, pending confirmations | No | Expire on load |

## 12. Preflight

The crafting section of the headless profile check
([Legacy Mod Compatibility](../prd/legacy-mod-compatibility.md#511-tooling-and-explainability-lmc-dx),
LMC-DX-001) lists, per title, each recipe form and script entry point with its
disposition, the winning plugin, and the reason for every unsupported or
invalid one: unknown required fields, absent references, NULL categories,
placement recipes, recipes that need an unmodeled condition (CRFT-DATA-003,
CRFT-DATA-004, CRFT-DATA-008). It classifies each record
(`byroredux/src/crafting/report.rs`), and calls none supported that the
translator did not take. The dispositions of script entry points are the
corpus's [§9](crafting-corpus.md#9-script-entry-points). The §6.1 interim
rules of the title are listed with their trace issues (CRFT-DATA-011).

## 13. Requirement map

| Requirements | Section |
|---|---|
| CRFT-DATA-001 to -003, -005, -006 | §1 to §4 |
| CRFT-DATA-004, -008 | §12 |
| CRFT-DATA-007 | §6 |
| CRFT-DATA-009 | §2 |
| CRFT-GATE-001, -002, -003 | §2, §5 |
| CRFT-GATE-004 | §4 |
| CRFT-GATE-005, CRFT-TXN-006 | §8 |
| CRFT-TXN-001 to -005, -008 | §7 |
| CRFT-TXN-007 | §10 |
| CRFT-UI-001, -004 to -006, -008 | §4, §5 |
| CRFT-UI-002, -003, -007 | Phase 1 and 4 menu work, on this transaction |
| CRFT-SAVE-001 to -003 | §4, §9, §11 |
