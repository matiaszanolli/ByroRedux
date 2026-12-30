# Crafting Corpus — Phase 0 Evidence

**Status**: Phase 0 slice 1 (2026-11-30), tracking [#7655](https://github.com/matiaszanolli/ByroRedux/issues/7655).
The evidence behind the [crafting design](crafting.md) and the
[Crafting Support PRD](../prd/crafting-support.md). Every number is a raw scan
of the installed masters, reproduced by `python3 scripts/crafting-census.py`
(one job per title, or `all`); a diff of its output against the tables here is
the regression check. Original-engine claims cite xEdit at the commit the PRD
pins, the CK / GECK wikis, or the shipped script text; what no source settles
is in the [verify register](#7-verify-register), each with its follow-up.

## 1. Pinned inputs

The census ran on these files. A different build changes the numbers; re-run
the script and replace the tables.

| Master | Bytes | SHA-256 (first 16) |
|---|---|---|
| Skyrim SE `Skyrim.esm` | 249 752 131 | `e198c3b85e5e48e0` |
| Skyrim LE `Skyrim.esm` | 249 371 467 | `bc84992ac392672a` |
| `FalloutNV.esm` | 245 650 747 | `50991d36804b7d1e` |
| `DeadMoney.esm` | 6 274 851 | `31ede9c21ae6960e` |
| `HonestHearts.esm` | 17 308 500 | `4341d1a35eaac7d9` |
| `OldWorldBlues.esm` | 16 202 800 | `fd6cc6e582582ec0` |
| `LonesomeRoad.esm` | 25 676 818 | `41bf457c1ed31383` |
| `GunRunnersArsenal.esm` | 252 445 | `aee27930699494f0` |
| `Fallout3.esm` (GOTY) | 288 771 262 | `d9fb0a33af495ddb` |
| `Fallout4.esm` | 330 776 576 | `a3fa1e66d75f80f3` |
| `Starfield.esm` | 1 457 098 709 | `1dabed00c3f4282d` |
| `SeventySix.esm` | 925 744 924 | `7558250d700db080` |

## 2. Recipe dialects and what each census shows

The dialect is the title's recipe record. The sources are the xEdit schemas
pinned in the PRD.

| Title | Recipe record | Records | Notes |
|---|---|---|---|
| Fallout 3 | none | `COBJ` 0, `RCPE` 0, `RCCT` 0 | The workbench is a script ([§4](#4-fallout-3-the-workbench-is-a-script)) |
| New Vegas base | `RCPE` + `RCCT` | 105 recipes, 10 categories | 14 have several outputs; 25 carry conditions |
| Dead Money | `RCPE` | 77 | 49 in its vending-machine category; **6 have a NULL category** |
| Honest Hearts / Old World Blues / Lonesome Road / Gun Runners' Arsenal | `RCPE` | 32 / 29 / 30 / 18 | Categories are the base game's three |
| Skyrim | `COBJ` | 601 | [§3](#3-skyrim-stations-skill-and-conditions) |
| Fallout 4 | `COBJ` (+ `OMOD`) | 2 161 recipes, 2 409 `OMOD` | 1 481 recipes create an `OMOD` |
| Starfield | `COBJ` (+ `OMOD`, `RSPJ`) | 3 009 recipes, 2 682 `OMOD`, 82 research projects | 768 are ship building |
| Fallout 76 | `COBJ` (+ `CMPO`, `OMOD`) | 14 797 recipes, 44 `CMPO`, 12 736 `OMOD` | Own sub-record set: `REPM`, `LRNM`, `DESC`, `DNAM`, `RECF` in all but 2 |

New Vegas: no recipe in any master has an empty ingredient list, an empty
output list or a zero quantity, and the base game has no NULL category. The
three base categories (`CampfireRecipes` 36, `WorkbenchRecipes` 32,
`ReloadingBenchRecipes` 37) are the ones every add-on reuses
(`0013B2C0`, `0013B2C1`, `00153621`). The pinned fixtures sit in them:
`RecipeGeckoSteak` Campfire (1 → 1), `RecipeWeaponRepairKit` Workbench (5 → 1),
`Recipe127mm` Reloading (4 → 1), `RecipeBreakdown127mm` Reloading (1 → 4),
`RecipeNVDLC01VendingWeaponRepairKit` in Dead Money's vending category.

## 3. Skyrim: stations, skill and conditions

`COBJ` bench keyword (`BNAM`): `CraftingSmithingArmorTable` 226,
`CraftingSmithingForge` 159, `CraftingSmithingSharpeningWheel` 158,
`CraftingCookpot` 18, `CraftingSmelter` 16, `CraftingTanningRack` 15,
`CraftingSmithingSkyforge` 9.

Furniture `WBDT` (Bench Type, Uses Skill) per crafting station. Bench Type names
are xEdit's; the skill number is the actor-value index xEdit's `wbSkillEnum`
names (10 is Smithing).

| Stations | Bench Type | Uses Skill | Keywords |
|---|---|---|---|
| 3 forges + 1 Skyforge | Create object | 10 | `CraftingSmithingForge` (+ Skyforge) |
| Sharpening wheel | Smithing Weapon | 10 | `CraftingSmithingSharpeningWheel` |
| Armor table | Smithing Armor | 10 | `CraftingSmithingArmorTable` |
| 4 + 1 cook stations | Create object | none (-1) | `CraftingCookpot` |
| Smelter | Create object | none (-1) | `CraftingSmelter` |
| Tanning rack | Create object | none (-1) | `CraftingTanningRack` |

So Smithing is credited by the station's data; a smelter, tanning rack or
cook pot credits no skill. The engine selects both by keyword editor ID today
(PRD §3).

**Conditions.** 526 of 601 recipes carry conditions, from six functions
(xEdit TES5 names): `HasPerk` 503 uses, `EPTemperingItemIsEnchanted` 384,
`GetItemCount` 15, `GetStageDone` 12, `GetGlobalValue` 9, `GetQuestCompleted`
8. The measured baseline for CRFT-GATE-003, on 2026-11-30: `GetQuestCompleted`
(index 543) was the only one the engine's condition catalog lacked, gating the
eight Dark Brotherhood armor tempering recipes (`TemperArmorDB…` Shrouded and
plain, four pieces each), which the engine then let through whatever the quest
state. That count covered `Skyrim.esm` only: `Dragonborn.esm` has 43 staff
recipes gated by `HasSpell` (index 264), also uncatalogued then. Both are
catalogued as of 2026-12-05, so no recipe of the five installed Skyrim masters
has an unmodeled condition.

**Shapes the translation has to handle.** `from_index` drops a recipe with no
`CNAM`; one with no `CNTO` is a free recipe:

| Shape | Count | Recipes |
|---|---|---|
| No ingredients (`CNTO`) | 2 | `TemperWeaponDBBladeOfWoeReward`, `TemperWeaponDBBladeOfWoeAstrid`: free tempering at the sharpening wheel. Both name their created object and carry the same conditions as every tempering recipe (`EPTemperingItemIsEnchanted` OR `HasPerk`, `HasPerk`), so the empty list is authored, and UESP's grindstone table lists the Blade of Woe's improvement material as "Nothing" ([UESP *Skyrim:Grindstone*](https://en.uesp.net/wiki/Skyrim:Grindstone)) |
| No created object (`CNAM`) | 7 | six `TemperArmor…` pieces (Gilded Elven, Steel Plate shield, DA03 mask) and `RecipeArmorSteelPlateShield`; all authored with ingredients and conditions. The retail game offers none of them. No `ARMO` in the five installed SE masters is a Gilded Elven helmet, gauntlets, boots or shield, or a Steel Plate shield (UESP has Elven gilded as a cuirass only, [UESP *Skyrim:Elven*](https://en.uesp.net/wiki/Skyrim:Elven); it lists no shield among the steel plate pieces and reads the two shield recipes as a possible leftover of a planned one, [UESP *Skyrim:Advanced Armors*](https://en.uesp.net/wiki/Skyrim:Advanced_Armors)). So those six have no item to make or improve. The mask exists, and UESP records that it cannot be tempered ([UESP *Skyrim:Masque of Clavicus Vile*](https://en.uesp.net/wiki/Skyrim:Masque_of_Clavicus_Vile)) |
| No count (`NAM1`) | 0 | every recipe authors one |

**Skyrim LE and SE.** `COBJ`: 601 in both, 0 differ. `FURN`: 400 in both, 12
differ, and only in `VMAD` (11) and `DEST` (2), never `WBDT` or keywords. So LE
runs the SE fixtures; the Wine LE install is only needed for a runtime claim.

## 4. Fallout 3: the workbench is a script

`Fallout3.esm` has no recipe record. The retail workbench is
`SchematicsWorkbenchScript` (`0001B01E`) with seven item scripts
(`Schematics…ItemSCRIPT`), read from the master's `SCTX` source text. The flow:

| Step | What the script does |
|---|---|
| Activation | `OnActivate` for the player: `GetHasNote` on the schematic notes (seven weapons × three tiers: base, `…Note10`, `…Note20`; one test also names a `SchematicsRockitLauncherNote30`) sets `HasItems`, then `ShowMessage SchematicsWorkbenchMsg` (a button list) or `SchematicsWorkbenchNoneMsg` |
| Choice | `GameMode` reads `GetButtonPressed`; a button is one weapon |
| Gate | Any of that weapon's three notes, else `SchematicsWorkbenchFailureGenericMsg` |
| Cost | `player.GetItemCount` on four components (the Bottlecap Mine: `LunchBox`, `CherryBomb`, `SensorModule`, 10 `Caps001`); a miss shows the count of each |
| Commit | `ShowMessage` success, `RemoveItem` ×4, `AddItemHealthPercent <weapon> <count> <percent>`, `PlaySound UIRepairWeapon`, `ModPCMiscStat "Weapons Created" 1`, a per-weapon counter, and `addachievement 40` once all seven have been made |
| Reward | The stat and the achievement only: no `RewardXP`, no skill advance |
| Acquisition | Each item script's `OnAdd player`: a first copy adds the base note; a second copy removes it and adds `…Note10` (bonus 1); a third, `…Note20` (bonus 1.25); the item is removed |
| Condition | `weaponCondition = player.getav Repair / 100`, times the weapon's bonus, clamped at 100; the Bottlecap Mine and Nuka Cocktail (the script's "mines and grenades") are always 100% and the tier sets how many (1, 2 or 3) are made |

The per-weapon bonus (`countDartGunBonus` and its siblings) and the made
counters are globals, not script locals. `obscript_schematics::recognize` reads
each branch's gate, cost and output from the compiled script, and
`crates/scripting/tests/schematics_real_data.rs` checks all seven against
`Fallout3.esm`. Each recognized branch is a catalog recipe
(`byroredux/src/crafting/schematics.rs`), and the crafting transaction makes its
exchange when the script reaches its commit
([design §6](crafting.md#6-fallout-3-script-derived-operations)).

Which step the engine needs from the crafting transaction is in the
[design](crafting.md#6-fallout-3-script-derived-operations). The script text is
the authority for the flow. `AddItemHealthPercent` takes a fraction
([GECK *AddItemHealthPercent*](https://geckwiki.com/index.php?title=AddItemHealthPercent):
`0.85` is 85% health), so `Repair / 100` is on the right scale and the
script's clamp at 100 never fires.

**A value above 1.0 is stored as full health** (retail Fallout 3, traced
2026-12-25 for [#7661](https://github.com/matiaszanolli/ByroRedux/issues/7661):
Railway Rifle, Moira's workbench `000BB001`, console `GetWeaponHealthPerc`):

| Case | Fraction | Retail result |
|---|---|---|
| Base schematic, Repair 50 | 0.375 | 37.50 |
| `…Note20` copy, Repair 40 (control: the tier 3 bonus is active) | 0.50 | 50.00 |
| `…Note20` copy, Repair 100 | 1.25 | 100.00 |

The excess is not kept behind the reading. The Repair 100 rifle stacked with a
factory-new one added by `additem` (value 200), and so did a rifle added by
`AddItemHealthPercent … 1.25`, while one added at `0.5` took its own row (value
71). So the command itself caps at full health. The transaction and the ObScript
host both clamp where the condition is recorded (`record_item_health` in
`crates/scripting/src/obscript_ledger.rs`). Only 1.25 was tried: the `100` the
mine and Nuka Cocktail branches pass was not traced on its own. The Fallout
wiki's [*Fallout 3 crafting*](https://fallout.fandom.com/wiki/Fallout_3_crafting)
page states the same ceiling.

## 5. Fallout 4, Starfield and Fallout 76

| Measure | Fallout 4 | Starfield |
|---|---|---|
| Recipes | 2 161 | 3 009 |
| Create an `OMOD` (a modification) | 1 481 | 1 073 |
| No components (`FVPA`) | 76, **all without a workbench keyword** | 1 016 |
| No workbench keyword (absent or NULL) | 1 666, including all 1 481 modification recipes | 483 (NULL), of which 21 modification recipes |
| Output count field | `INTV`, present in all | `NNAM` (required), present in all |
| Required perks (`RQPK`) | 0 | 422 |
| Learn method (`LRNM`) | none | 3 (known by default or when conditions are met) in all 3 009 |
| Furniture with `WBDT` (type: count) | None 526, Create 1, Weapons 2, Alchemy 7, Armor 1, Power Armor 61 | None 882, Weapons 1, Alchemy 12, Armor 1, Robot Mod 1, Research 2 |

Fallout 4 modification recipes author no workbench keyword. The Fallout 4 CK
says the keyword "does not appear to be used for Object Mods", which reach a
workbench through attach-point and mod-association keywords instead
([CK *Constructible Object*](https://falloutck.uesp.net/wiki/Constructible_Object));
the same page says required items are "consumed from the workbench first, then
the player inventory". Starfield's modification recipes do carry one
(`WorkbenchWeaponKeyword`, `WorkbenchArmorKeyword`).

**Fallout 4 material sources, retail trace (2026-12-26, [#7664](https://github.com/matiaszanolli/ByroRedux/issues/7664)).**
Retail `Fallout4.exe` (Steam build 24564252) with the official masters only, no script extender and no mods, at the
Red Rocket settlement's weapons workbench (`001A708B`, workshop container `00054BAE`), after opening workshop mode
there. Each case installs the 10mm Hardened Receiver (`co_mod_10mm_Receiver_MoreDamage1`: 6 steel, 4 screws, 3 oil,
3 adhesive, 4 gears). The player holds exactly the other four components; only steel (`000731A4`) and two junk items
that each yield 2 steel, Tin Can (`0001F90A`) and Wrench (`0004D1F6`), vary. Counts are workshop / player, read from
both inventories before and after:

| Case | Before | Junk the confirm dialog lists | After |
|---|---|---|---|
| 1 player short | 10 steel / 2 steel | none | 4 steel / 2 steel |
| 2 both short alone | 4 steel / 4 steel | none | no steel / 2 steel |
| 3 junk in both | 5 steel + Tin Can / Wrench | Wrench | 1 steel + Tin Can / no steel, no junk |
| 3 swapped | 5 steel + Wrench / Tin Can | Tin Can | 1 steel + Wrench / no steel, no junk |
| 4 both junk needed | 2 steel + Tin Can / 1 steel + Wrench | Wrench, Tin Can | nothing / 1 steel |
| 5 predicted from 1–4 | nothing / 5 steel + Tin Can | Tin Can | nothing / 1 steel |

A second run the same day measured what these six cases could not, with the same build, recipe and bench. Unless a row
says otherwise the other four components are held loose and the workshop is empty. Item values are the `MISC` `DATA`
values in `Fallout4.esm`: Tin Can 1, Combination Wrench 1, Tube Flange 2, Ladle 2, Metal Bucket 2, Bandage Scissors 3,
Empty Paint Can 5, Medical Liquid Nitrogen Dispenser 12. Scissors yield 1 steel, the other seven 2.

*Which junk is broken* (read from the confirm dialog):

| Case | Player holds (junk in inventory order) | Broken |
|---|---|---|
| o1 | 4 steel; Tin Can, Wrench, Flange, Ladle, Paint Can, Bucket, Dispenser | Tin Can |
| o2 | 4 steel; the same seven, added in reverse | Wrench |
| o3 (run twice) | 4 steel; Dispenser, Paint Can, Bucket, Flange, Ladle | Flange |
| o4 | 2 steel; Dispenser, Paint Can, Wrench, Ladle, Bucket, Tin Can | Wrench, Tin Can |
| o5 | 5 steel; Paint Can, Scissors | Scissors |
| o6 | 4 steel; Paint Can, two Scissors | both Scissors |
| o7 | 4 steel; Scissors, Paint Can | Paint Can only |
| w1 | 4 steel; Dispenser. Workshop: Tin Can | Tin Can |
| w2 | 5 steel; Paint Can. Workshop: Scissors | Scissors |

*What is never broken:*

| Case | Player holds | Result |
|---|---|---|
| x1 | no steel; Shipment of Steel (50), Power Relay Coil (value 15), Dispenser, Flux Sensor, Danse's Holotags, Silver Submachine Gun Prop (last three value 1) | the menu counts 57 steel; Coil, Dispenser, Sensor and Holotags are broken |
| x2 | 5 steel; Dispenser, Prop | Prop |
| x3 | 4 steel; two spare pipe pistols | the menu counts 4 of 6 steel and will not build |
| s3 | no steel; Shipment of Steel | the shipment is broken; 44 steel end in the bench |

*Where components are drawn from and left* (built, then every inventory counted; "bench" is the workbench reference's own
inventory). Vegetable Starch yields 5 adhesive against the recipe's 3:

| Case | Before (bench / workshop / player) | After (bench / workshop / player) |
|---|---|---|
| m1 | nothing / nothing / 6 steel, two Desk Fans, Starch, no screws or adhesive | 2 adhesive / nothing / 4 steel, 4 gears |
| m2, adhesive | 0 / 1 / Starch | 2 / 1 / 0 |
| m3, adhesive | 2 / 5 / 0, no junk | 0 / 4 / 0 |
| s1, adhesive, `RailroadHQ01` bench `001AB76D` | 0 / 4 at Red Rocket / Starch | 2 / 4 at Red Rocket / 0; the menu counts 5 |
| s2, adhesive, same bench | 2 / - / 3 | 0 / - / 2 |

A third run the same day measured supply lines, two components short at once, and quest objects. Same build, recipe
and bench.

*Supply lines.* A settler was assigned as a caravan from Sanctuary (workshop `000250FE`) to Red Rocket
(`WorkshopParent.AssignCaravanActorPUBLIC`). The other four components are held loose unless a row says otherwise:

| Case | Before (bench / Red Rocket / Sanctuary / player) | Result |
|---|---|---|
| l1 | nothing / nothing / 10 steel, Tin Can / no steel | the menu counts 12 of 6 steel |
| l2 | no steel / 2 steel / 10 steel / 6 steel | after the build: none / none / 6 steel / 6 steel |
| l3, adhesive | Vegetable Starch in Sanctuary only; the player holds 6 steel and no adhesive | the Starch is broken; after: 2 adhesive in the bench, none anywhere else |
| l4 | the player holds 4 steel and a Dispenser; Sanctuary holds a Tin Can | the Tin Can is broken |

*Two components short* (all junk held by the player). Used Oil Can (value 2) yields 1 steel and 1 oil, Full Paint
Can (10) 2 oil and 2 steel, Cutting Fluid (7) 3 oil and 1 steel:

| Case | Player holds | Broken |
|---|---|---|
| n1 | 5 steel, 2 oil; Tin Can, Used Oil Can | Used Oil Can only |
| n2 | 4 steel, 1 oil; Full Paint Can, Cutting Fluid, Tin Can | Cutting Fluid, Tin Can |

*Quest objects.* `BoSM02` was running; its `BoSRylanHolotag` alias is flagged Quest Object (`FNAM` `0x4`) over Knight
Rylan's Holotag (`000BDCDD`, 1 steel, value 1):

| Case | Player holds | Result |
|---|---|---|
| q1 | 5 steel; the alias's holotag, Dispenser | the menu counts 8 of 6 steel; the Dispenser is broken |
| q2 | 5 steel; the alias's holotag | the menu counts 6 of 6 and refuses to build |
| q3 | 5 steel; an added copy of the same base form, in no alias | the holotag is broken |

The reading that fits every case above:

- A station draws from its own inventory first, then the settlement workshop, then the workshops its supply lines
  link (traced with one line), then the player's loose components. Outside a settlement there is no workshop to draw
  from.
- Junk is broken down only when the loose stock of those together is short.
- The item broken is the cheapest by its own value, not by value per component, across the junk of the player, the
  workshop and linked workshops together. An item that a later pick makes unnecessary is left whole (o7, and the Prop
  in x1). With two components short, n1 and n2 fit the same pass: cheapest first, then leaving whole what is
  unnecessary.
- Between a player's and a workshop's item of equal value the player's was broken (cases 3 and 3 swapped). Among equal
  values in one inventory the pick is repeatable, but neither inventory order, FormID, weight nor name explains it.
- A broken item's components go into the **bench's** inventory, so a surplus stays there, in a settlement or outside
  one. This corrects the first reading of cases 1-5, which put them in the workshop stock: none of those left a surplus
  from junk.
- Shipments, items with the `FeaturedItem` keyword and a scripted quest part whose quest was not running are all broken
  like other junk. Weapons are not.
- An item that a running quest holds as a quest object is never broken, although the menu counts its components. A
  build that needs it is refused.

The replaced Standard Receiver returned to the player as a loose mod. Not traced: armor, and the order among junk of
equal value.

**Fallout 4 bench types** (`FURN` `WBDT`, `scripts/crafting-census.py fo4-pins`, `fo4-omod`). The Fallout 4 `WBDT` is
the Bench Type alone: the shipped data carries one byte, and xEdit's definition adds one unused byte that is optional
([FO4 xEdit `WBDT`](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO4.pas#L6821-L6836)),
so no skill is authored. Its enumeration is Skyrim's with two more: 1 Create Object, 2 Weapons, 5 Alchemy ("used for
Chemistry and Cooking"), 7 Armor, 8 Power Armor, 9 Robot Mod. The pinned item benches are the cooking stove
(`WorkbenchCookingStove`, `05`) and the chemistry lab; the pinned modification benches are `workbenchWeaponsB` (`02`)
and `WorkbenchArmorA` (`07`). Of the 598 furniture with a `WBDT`, 526 are type 0 (None): the engine reads a bench
from its type, never from a keyword's editor id.

**Fallout 4 modification recipes: the link to an item** ([#7665](https://github.com/matiaszanolli/ByroRedux/issues/7665)).
A recipe that creates an `OMOD` is listed for a selected item when all of
these hold. Sources: the CK pages
[*Object Mod*](https://falloutck.uesp.net/wiki/Object_Mod) and
[*Keyword*](https://falloutck.uesp.net/wiki/Keyword), and xEdit's
[`OMOD` and keyword-type definitions](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO4.pas#L12438-L12474).

1. **A recipe exists.** "An object mod must have a Constructible Object recipe
   for it to be listed in-game", and it may require no materials.
2. **Item class.** The `OMOD`'s Target Type (`DATA` form type: Armor, Weapon,
   Non-player character or None) matches the selected item's record.
3. **Attach point.** The `OMOD`'s attach point (a keyword of type Attach Point)
   is one of the item's attach parent slots (`APPR`). The CK says a mod's own
   Attach Parent Slots are the attach points that are part of the mod, so an
   installed mod extends the set; the census below exercises only the item's.
4. **Mod association.** Every keyword in the `OMOD`'s `MNAM` (Target Mod
   Association Keywords) is in the item's keywords: "the item to be modded must
   have all of the given keywords". A mod with none matches any item.
5. **Recipe conditions** ("Match Conditions") pass. In the shipped recipes
   these are `HasPerk` (1 109), `ModdedItemHasKeyword` (204, mostly the size
   keywords `co_condition_IsSizeA/B/C`, 66 each), `GetGlobalValue` (22) and
   `GetStageDone` (3).

Workbench keyword, recipe-filter category and station do not take part: all
1 481 modification recipes have neither a `BNAM` nor an `FNAM`. The attach point
is also the category the player sees ("the Display Name is what will be shown at
the modding workbenches as the mod category name"), ordered by the
`do_ModMenuSlotKeywordList` form list. Within a category, mods are ordered by
the value of their loose mod, and mods without one come last by name.

Checked on the shipped `Fallout4.esm` (`scripts/crafting-census.py fo4-omod`):

| Selected item | Attach points (`APPR`) | Mod associations (`KWDA`) | `OMOD`s matching class, attach point and association | Of those with a recipe |
|---|---|---|---|---|
| Weapon `10mm` | `ap_gun_receiver`, `ap_Legendary`, `ap_WeaponMaterial` | `ma_10mm`, `ma_BallisticGun`, `ma_CanHaveNullMuzzle`, `ma_WeaponMaterialSwaps` | 60 | 16 (15 receivers, 1 material) |
| Armor `Armor_Leather_Torso` | `ap_armor_Tier`, `ap_armor_Lining`, `ap_armor_Size`, `ap_Legendary`, `ap_armor_Paint` | `ma_armor_Leather_Torso`, `ma_armor_lining`, `ma_armor_Leather_Paint` | 50 | 18 (6 tier, 11 lining, 1 paint) |

The rest have no recipe (legendary effects, size variations that are mod
collections, and default materials), so a player is never offered them. Across
the whole master, the recipes' 26 attach points each serve one class: 759 weapon
recipes, 406 armor recipes and 316 at a power-armor attach point
(`ap_PowerArmor…`, which sit on armor records). 1 405 recipes link a loose mod
(`LNAM`) and 76 do not; the CK says those must be built each time.

What the sources do not settle, so the design keeps its interim rule
([design §8](crafting.md#8-modify-operations-the-equipment-contract)):

- **Which bench lists which class.** Fallout 4 has `FURN` Bench Types Weapons
  (2 furniture: `workbenchWeaponsA`, `workbenchWeaponsB`), Armor (1:
  `WorkbenchArmorA`) and Power Armor (61), and one Create Object bench. No
  source says how a bench type chooses the items it lists; the data only shows
  that no attach point spans classes.
- **Swap.** What happens to a mod an incoming one replaces.
- **Removal.** Whether a mod can be removed with no replacement and what it
  returns. The CK documents only the script calls `RemoveModFromInventoryItem`
  and `RemoveAllModsFromInventoryItem`.
- **Favorites and other copies.** The CK's inventory-item calls "won't work if
  the object it is called on has more than one of the item", so the mod acts on
  a single copy; what happens to the other copies' state is not documented.
  Changing an armor item's mods "causes it to be silently unequipped and
  re-equipped" ([`AttachMod`](https://falloutck.uesp.net/wiki/AttachMod_-_ObjectReference)),
  so the equipped state survives.

Benches. Fallout 4: workshop types (Furniture 143, Exterior 135, Settlement 76,
Power 25, Decorations 21, Crafting 9, others 2) are placement; `WorkbenchChemlab`
49, `WorkbenchCooking` 34 and `GeneralWorkBench` 1 are item benches.
Starfield: `WorkbenchWeaponKeyword` 1 014, ship building 768, outpost
categories (harvesters 204, furniture 130, decorations 84, displays 36, and
others), industrial 54, armor 51, cooking 50, chemlab 36.

Starfield research: all 82 `RSPJ` records name `WorkbenchResearchKeyword`
(`BNAM`), and both furniture records with Bench Type Research carry that
keyword (`WorkbenchResearch`, `WorkbenchResearchStation`). 987 recipe
conditions are `IsResearchComplete` (index 874); research gates through
conditions, not through the learn method.

**Starfield acceptance pins** ([#7667](https://github.com/matiaszanolli/ByroRedux/issues/7667);
`scripts/crafting-census.py starfield-pins`). The bring-up's walkable cell,
`CityCydoniaMainLevel`, places no research, industrial, armor or weapon bench
(`CityCydoniaMainLevel02` places an armor and a weapon bench only), so the
Starfield row pins a different interior. `POI064RedDevilHq01` (cell `0028DC4A`)
holds every bench the row needs; `SettleHopeTech` (`00295336`) holds research
and industrial benches only and is the second choice. 42 interior cells place
both a research and an industrial bench.

| Pin | Base form | Placed reference | Cell |
|---|---|---|---|
| Research bench | `WorkbenchResearch` (`0001A21B`) | `000E2243` (also `00015CA7`, `00010D30`) | `POI064RedDevilHq01` |
| Research station | `WorkbenchResearchStation` (`0018E3F6`) | `00034C51` (a persistent reference) | `POI064RedDevilHq01` |
| Industrial workbench | `WorkbenchIndustrial` (`001F50AD`) | `00084D79` | `POI064RedDevilHq01` |
| Armor workbench (the recipe's bench) | `WorkbenchArmor` (`002B6A62`) | `00094957` | `POI064RedDevilHq01` |
| Weapon workbench | `WorkbenchWeapon` (`002B6A63`) | `00094956` | `POI064RedDevilHq01` |

The cell loads with the current bring-up: `byroredux --game starfield --cell
POI064RedDevilHq01 --bench-frames 30` under Xvfb (2026-12-01) exited 0 with
143 709 entities, 5 536 meshes and 1 084 textures. The headless `--sf-smoke`
resolves 8 367 of the cell's 9 701 references (86.2%), 169 of them furniture,
plus 580 pack-in references that expand to 13 333 template children. That shows
the cell loads; it does not show each bench reference spawns or opens a menu,
which is Phase 4 work.

**The research-gated recipe.** One `COBJ` has an `IsResearchComplete`
condition naming `Equipment_Research_Backpack_01` (`RSPJ` `000C11A5`):
`co_mod_Backpack_Slot02_Medic` (`001CB593`). It creates the modification
`mod_Armor_Backpack_Slot02_Medic`, at `WorkbenchArmorKeyword`, with that one
condition, no perk requirement and two components of each of two forms
(`0000ABF9`, `00077829`). The project itself needs 5, 8, 10 and 10 of four
components (`00245785`, `00245788`, `000057D6`, `000057D8`) and rank 1 of
`Skill_SpacesuitDesign`; per xEdit's `RSPJ` definition it also names a created
item (`Spacesuit_Miner_Backpack`, an `ARMO`), a category keyword
(`Category_ResearchSuit`) and the researches it requires (`RNAM`; it is the
prerequisite of `Equipment_Research_Backpack_02`). So the pinned dependent
recipe is a modification recipe for that backpack: an armor-bench item rather
than a loose one, which needs the Phase 3 item-based selector
([design §8](crafting.md#8-modify-operations-the-equipment-contract)) extended
to Starfield, whose modification recipes do carry a bench keyword.

**Condition coverage.** Every function the recipes use, with its uses
(conditions / recipes) and whether the engine's condition catalog models it
for that game: catalogued in `crates/scripting/src/condition/catalog.rs` and not
in its `FOREIGN_INDICES` for the game, which is the static part of
`is_modeled`. Names are xEdit's. `scripts/crafting-census.py fo4` and
`starfield` reprint it from the catalog source.

| Fallout 4 index | Function | Uses | Modeled |
|---|---|---|---|
| 448 | `HasPerk` | 1 204 / 1 009 | yes |
| 749 | `ModdedItemHasKeyword` | 204 / 204 | yes (Phase 3: it reads the keywords of the copy being modded) |
| 74 | `GetGlobalValue` | 44 / 44 | yes |
| 562 | `LocationHasKeyword` | 42 / 41 | yes |
| 59 | `GetStageDone` | 37 / 33 | yes |
| 310, 71, 359, 47, 651 | `GetInWorldspace`, `GetInFaction`, `GetInCurrentLocation`, `GetItemCount`, `GetKeywordDataForCurrentLocation` | 5, 4, 3, 1, 1 | yes |
| 691 | `GetWorkshopObjectCount` | 3 / 3 | **no** |

| Starfield index | Function | Uses | Modeled |
|---|---|---|---|
| 874 | `IsResearchComplete` | 987 / 987 | **no** |
| 560 | `HasKeyword` | 810 / 810 | yes |
| 80 | `GetLevel` | 481 / 481 | yes |
| 74 | `GetGlobalValue` | 192 / 191 | yes |
| 507 | `GetPerkRank` | 19 / 19 | **no** |
| 543 | `GetQuestCompleted` | 14 / 14 | yes |
| 59, 448, 72, 14 | `GetStageDone`, `HasPerk`, `GetIsID`, `GetValue` (index 14, the catalog's `GetActorValue`) | 12, 10, 4, 1 | yes |
| 824 | `IsInSpaceship` | 5 / 5 | **no** |
| 858 | `BodyHasKeyword` | 2 / 2 | **no** |

Recipes with at least one unmodeled condition, the most CRFT-GATE-003 would
block until the function is modeled: Fallout 4 **3 of 2 161** (the 204 that
are `ModdedItemHasKeyword`, the modification gate, were unmodeled until Phase 3; 3 are `GetWorkshopObjectCount`); Starfield
**1 011 of 3 009** (987 are `IsResearchComplete`, so research-gated recipes need
it before Phase 4). Skyrim has none ([§3](#3-skyrim-stations-skill-and-conditions)).
The bound is an upper bound: a modeled arm can still decide an authored
expression. "Modeled" means catalogued and not foreign; none of these
functions is a script-VM getter, and the one dynamic case is index 14, which
needs its actor value to resolve to a loaded `AVIF`. Whether each modeled
function answers meaningfully in a crafting context (a keyword test on a
workbench or on a crafted item) is each phase's check.

**Fallout 76.** Not a target (PRD CRFT-NG-003): this is study material for
Starfield. xEdit's definitions at the PRD's pinned commit give every
recipe sub-record a meaning ([`COBJ`](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO76.pas#L12757-L12801), the learn-method enum
[`wbLRNM`](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO76.pas#L12748-L12755), [`CMPO`](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO76.pas#L15564-L15581)); each of the 27
sub-record types in the master has a definition.

| Sub-record | xEdit meaning | Census |
|---|---|---|
| `FVPA` | Components: component form, count, curve table (12-byte rows) | 13 006 recipes, all 12-byte rows |
| `CNAM` / `BNAM` | Created object / workbench keyword | 12 414 / 5 733; 9 064 recipes carry no keyword |
| `LRNM` | Learn method: 0 picked up or by script, 1 scrapping, 2 ingested, 3 known by default or when conditions are met, 4 plan, 5 challenge | 813 / 1 226 / 1 / 9 520 / 3 096 / 139 |
| `GNAM` | Learn recipe from: the item that teaches it | 5 275; **every one of the 3 096 plan recipes names one** |
| `LRNC` | Learn chance (a global) | 1 498 |
| `REPM`, `REPR`, `RCND` | Repair method (u8), repair components, repair condition | `REPM` 0: 14 127, 2: 51, 3: 41, 5: 576 |
| `DNAM` | Priority (float), created object count (u16) | count 1: 14 516, 0: 148, others fewer; `INTV` carries the same pair in 2 |
| `INAM`, `JNAM` | Camp maximum, workshop maximum (globals) | 627, 573: placement limits |
| `ESCR` | Scrap received | 79 |
| `FNAM`, `HNAM`, `CIFK`, `FTAG`, `ANAM` | Category keywords, build group name, instantiation filter keyword, form tags, menu art | 4 854, 1 829, 217, 130, 28 |
| `XALG`, `CVT0`, `YNAM`, `ZNAM` | Flags (u64), scrap bonus curve, pick-up and put-down sounds | 2 897, 2 001, 2 984, 3 025 |
| `RECF` | **Unknown**: xEdit says only 0x1, 0x2 and 0x3 matter | `0`: 14 764, `1`: 16, `2`: 15 |

Recipe conditions are mostly entitlement and learn gates: `HasEntitlement`
(index 859) 6 176 conditions, `HasLearnedRecipe` (853) 882, `GetGlobalValue` (74)
507, `HasKeyword` (560) 268, `IsTrueForConditionForm` (875) 100, then
`IsPlayerInCampOwned`, `IsInWorkshopPublic` and `GetValue`. By xEdit's name
`HasEntitlement` is an account entitlement check, so a preflight disposition for it
is "service-side" (CRFT-NG-003), not "unsupported"; what it tests is not
documented in the definition. Open: what `RECF` selects, and what a
created count of 0 means (148 recipes).

## 6. Per-title reward table

The crafting event and progression reward each operation emits (CRFT-TXN-007),
with the skill credited by the station (CRFT-DATA-009). **Sourced** means a
source of an accepted kind names the rule (the CK, GECK and UESP wikis, xEdit,
the shipped data, a shipped script). **Unsourced** means none does, and the
cell states the interim rule the design builds until a retail trace replaces it
([#7666](https://github.com/matiaszanolli/ByroRedux/issues/7666)).

| Title | Crafting event | Progression reward | Status |
|---|---|---|---|
| Skyrim | `CRFT` Story Manager event. The CK lists its data as the actor, the workbench, the bench's location and the created base object ([*Craft Item*](https://ck.uesp.net/wiki/Craft_Item)); the engine carries the bench in R1 and the location in L1 | Smithing XP at a forge, `3 × value^0.65 + 25` (the engine's `smithing_xp`), and for an improvement `3.8 × Δvalue^0.5 × ΔQ^0.5`, which UESP gives as approximate (the engine's `improvement_xp`); none at a smelter or tanning rack (UESP *Skyrim:Smithing*, "Gaining Skill XP"; their `WBDT` Uses Skill is -1, [§3](#3-skyrim-stations-skill-and-conditions)) | Sourced. The created object is not carried by the event today; the real `CRFT` quests read only the bench, and the CK says `OnStoryCraftItem` "appears to be broken" and never appears in Bethesda's scripts |
| Fallout 3 | none authored | `ModPCMiscStat "Weapons Created"` and, once all seven weapons are made, achievement 40; no XP, no skill advance ([§4](#4-fallout-3-the-workbench-is-a-script)) | Sourced (the shipped script) |
| New Vegas | none in the base game. The JIP extender's `SetOnCraftingEventHandler` calls a script with the crafted item's base form and a quantity ([GECK](https://geckwiki.com/index.php?title=SetOnCraftingEventHandler)) | The misc stat `Items Crafted` (index 32) exists, with a challenge filter of the same name ([GECK](https://geckwiki.com/index.php?title=Misc_Stat_Codes)). Crafting at any station raises it: the shipped challenges `NVChallengeCrafty` (20) and `NVChallengeCraftyVet` (100) are Miscellaneous Stat challenges on index 32 (xEdit's `CHAL` type 11), described "Craft (more) items at a Workbench, Campfire, Reloading Bench, or elsewhere", and no shipped script calls `ModPCMiscStat` on it (`scripts/crafting-census.py fnv-stats`). A recipe's skill and level are a gate: "NONE" removes the requirement ([GECK *Recipe Entry*](https://geckwiki.com/index.php?title=Recipe_Entry)). On experience: the GECK's list of every game setting with its default has XP rewards for kills, lockpicking, hacking, speech challenges, mine disarming and discovery, and none for crafting ([GECK *Complete List of GameSettings*](https://geckwiki.com/index.php?title=Complete_List_of_GameSettings)), so no setting awards craft XP; that does not rule out an amount fixed in the game itself. `NVChallengeCraftyVet` runs `player.RewardXP 75` on completion, a reward for the challenge and not for a craft. On skill advance: `fSkillUseExp` and the other skill-by-use settings are listed as confirmed unused ([GECK *Unused Game Settings*](https://geckwiki.com/index.php?title=Unused_Game_Settings)). The retail trace below found no XP and no skill change from a craft | Sourced (shipped data, GECK, retail trace [#7760](https://github.com/matiaszanolli/ByroRedux/issues/7760)): no XP, no skill advance; `Items Crafted` rises by one for each time the recipe runs, so a commit of N raises it by N. |
| Fallout 4 | none authored. `OnPlayerUseWorkBench` reports bench use, not a craft ([§9](#9-script-entry-points)) | The CK lists tracked stats `Chems Crafted`, `Food Cooked`, `Weapons Improved`, `Armor Improved`, `Objects Built` and `Items Scrapped` ([*List Of Tracked Stats*](https://falloutck.uesp.net/wiki/List_Of_Tracked_Stats)); xEdit also names `Items Crafted DLC03`. The original awards experience: the shipped help text lists "Crafting mods, chems, and food items" and "Building objects and structures in the Workshop" among the ways to gain XP, and `Fallout4.esm` authors `fWorkbenchExperience` Base 2, Mult 0.03, Max 50, `fCookingExp` 1, 0.15, 10 and `fWorkshopExperience` 2, 0.1, 25 (`scripts/crafting-census.py fo4-xp`). A community table of the experience per crafted item at Intelligence 1 ([*Chemistry station*](https://fallout.fandom.com/wiki/Chemistry_station_(Fallout_4)) and [*Cooking station*](https://fallout.fandom.com/wiki/Cooking_station_(Fallout_4)), read 2026-12-15) follows the **cooking** settings over the summed value of the recipe's ingredients, `floor(min(1 + 0.15 × value, 10))`: 49 of the 51 rows whose item has a recipe in `Fallout4.esm` (chems, food, grenades and Vegetable starch), against 7 of 51 under the workbench settings (`scripts/crafting-census.py fo4-xp-fit`). A component counts at its own `DATA` value, not its scrap item's (Cloth is 4 and its scrap item 1): with the scrap values the 43 `ALCH` rows fit in 37, not 41. The two that differ, the Mirelurk egg omelette and cake, both use `Mirelurk Egg`, whose stored value is 0 and is not flagged auto-calculated; the wiki's [*Intelligence*](https://fallout.fandom.com/wiki/Intelligence_(Fallout_4)) page gives the multiplier as 1 + 0.03 per point. No shipped script raises any of the six crafting stats: their names occur only where the achievements watch them (`achievementsscript` and the `Achievements` quest's properties, `scripts/crafting-census.py fo4-stats`), so the data does not say which operation raises which | Stat names, and that crafting and building give XP, sourced (shipped data). **Community level, accepted by the owner on 2026-12-15:** the amount for a chemistry or cooking craft, `floor(min(1 + 0.15 × the summed value of the recipe's ingredients, 10))`, the fit above; it is a reading of a wiki table against the shipped settings and not a trace. **Owner decision, 2026-12-15:** Intelligence's factor applies to that amount as it does to a script's reward, `fXPModBase` + `fXPModMult` × the player's current Intelligence. **Unsourced:** the amount for a weapon or armor modification and a settlement build (no table lists them, and nothing says the workbench and workshop settings cover them), the order of Intelligence's factor against the rounding (the engine floors the amount, then scales it and rounds), and which operation raises which stat ([#7761](https://github.com/matiaszanolli/ByroRedux/issues/7761)). Interim: a chemistry lab or cooking stove craft awards the accepted amount, queued as a modified grant, so the engine scales it by the Intelligence modifier it applies to a script's `RewardPlayerXP` (`fXPModBase` + `fXPModMult` × Intelligence, rounded); a weapon or armor modification and a settlement build award none until their amount is sourced; a chemistry lab craft (`WorkbenchChemlab`), a cooking stove craft (`WorkbenchCooking`), a weapon or armor modification, a settlement build and a scrap raise the stat named for them by 1 per commit; the two Alchemy benches are told apart by their keyword's editor id, the output's `Food Item` flag does not (14 of the 35 chemistry-lab items carry it), and a bench with another keyword raises none. Settlement builds and scraps are not built |
| Starfield | none authored. A perk's **Craft** activity is evaluated with the player, the created item and the workbench (xEdit's `PERK` activity tracker; the shipped evaluators name those arguments) | No XP per craft. Progression is perk activities: 21 **Craft** activities on 7 perks (4 count unique items only; repetitions 5 to 50), and 9 `Build Workshop Item` activities (xEdit also defines a `Research Completed` type, which no shipped perk uses). The same tracked-stat names as Fallout 4 exist in xEdit's Starfield definitions | Sourced from xEdit and the shipped `Starfield.esm` (`scripts/crafting-census.py starfield-perks`). **Unsourced:** whether a batch counts once or N times toward an activity |
| Fallout 76 | not executed (out of scope, PRD CRFT-NG-003) | none | n/a |

**New Vegas retail trace (2026-12-28,
[#7760](https://github.com/matiaszanolli/ByroRedux/issues/7760)).** Retail
`FalloutNV.exe` (the copy kept from before the 4 GB patch), no NVSE, no
plugins, `FalloutNV.esm` as installed, a level 1 character in a throwaway
prefix. The workbench recipe menu was opened from the console
(`player.ShowRecipeMenu 0013B2C1`); the recipe was
`RecipeConversionMFCtoECP` (1 Microfusion Cell in, 3 Electron Charge Packs
out). Values were read with `GetPCMiscStat "Items Crafted"`, `player.getav`
and `player.getitemcount`; `player.rewardxp 10` first moved the `XP` reading
from 0 to 10, so the reading does follow an award.

| | `Items Crafted` | XP | Cells | Packs | The 13 skills |
|---|---|---|---|---|---|
| Before | 0 | 10 | 40 | 0 | 15 each, Science 65 (set for the recipe) |
| After one commit of 1 | 1 | 10 | 39 | 3 | unchanged |
| After one commit of 5 | 6 | 10 | 34 | 18 | unchanged |

**Quantity.** Accept asks "How many?" on a slider that starts at the maximum,
also when the maximum is 1. With 300 cells and `RecipeConversionMFCtoSEC`
(2 per craft, 150 possible) the slider stopped at **100**. Not traced: a placed
campfire or reloading bench, hardcore mode, a perk that might change the
result, and how many script events a commit of N raises.

**Declared gap: a station using another skill.** Dragonborn's
`DLC2StaffEnchanter` is a Create object bench whose `WBDT` Uses Skill is
Enchanting. UESP *Skyrim:Staff Enchanter* says using it raises Enchanting, by an
amount that involves a hidden perk (`DLC2StaffEnchantingMult`), and gives no
formula. The engine banks XP only where the amount is sourced, so a craft there
credits nothing.

**Batches.** No source states whether a batch of N rewards N times, once, or by
another rule. Skyrim has no batch; the New Vegas handler receives one quantity
per craft event; Starfield's Craft activity counts "repetitions" without saying
how a batch counts. Interim rule: a batch is one commit, so it raises one event
(carrying the quantity where the title's event has one) and one reward.

**Perks that change a craft's cost or result (Starfield).** xEdit names the
entry points; the shipped `Starfield.esm` shows which perks use them:

| Entry point (index) | Perks |
|---|---|
| Mod Crafting Cost (225) | `Skill_ResearchMethods` |
| Mod Crafting Return Quantity (179) | `Skill_Chemistry` |
| Mod Crafting Freebie Chance (204) | `Skill_Gastronomy` |
| Mod Crafting Mod Freebie Chance (243) | `Skill_SpacesuitDesign`, `Perk_Clothing_Common` |
| Mod Research Cost (169) | `Skill_ResearchMethods`, `Perk_Chem_ReducedResearchCost` |
| Mod Research Crit Chance (168) | `Skill_ResearchMethods`, `Perk_Chem_ImprovedResearchCritChance`, `Perk_Clothing_Common` |
| Mod Workshop Build Cost (174) | `Skill_OutpostEngineering` |
| Mod Workshop Production Timer (161) | 9 perks (outpost crew and `Skill_OutpostManagement`) |
| Mod Crafting Dupe Chance (178), Creation Recipe Level (181), Workshop Repair Cost (175) | none |

The names say what each changes; the arithmetic (how the cost scales, what a
freebie is) is unsourced. Interim: Phase 4 shows a recipe's authored cost
unmodified, and preflight reports a mod or profile that depends on one of these
entry points as not modeled.

## 7. Verify register

Each PRD verify item is settled above or filed as a follow-up under #7655.

| PRD item | State | Settled by, or follow-up |
|---|---|---|
| FO3 vanilla flow, acquisition, upgrade, condition (§6 row 1, §7.1) | Settled | [§4](#4-fallout-3-the-workbench-is-a-script), the script text |
| `AddItemHealthPercent` scale | Settled | A fraction, per the GECK ([§4](#4-fallout-3-the-workbench-is-a-script)) |
| FO3 condition above 1.0 (a `…Note20` copy; the mines and grenades) | Settled | Stored as full health: a retail trace of 1.25 ([§4](#4-fallout-3-the-workbench-is-a-script), [#7661](https://github.com/matiaszanolli/ByroRedux/issues/7661)) |
| Skyrim LE vs SE `COBJ` / `FURN` (§7.1) | Settled | [§3](#3-skyrim-stations-skill-and-conditions): identical in every recipe-relevant field |
| Zero-cost recipe and default result quantity per format (CRFT-TXN-004) | Settled | Skyrim: no `CNTO` is a valid zero-cost recipe (the two Blade of Woe improvements; UESP lists the material as "Nothing"), so a translator must not drop a recipe for an empty ingredient list. New Vegas: none exist. Fallout 4 and Starfield author the count (`INTV`, `NNAM`) in every recipe, and xEdit's Fallout 4 `INTV` default is 1. Both Blade of Woe improvements need no material in retail ([UESP *Skyrim:Blade of Woe*](https://en.uesp.net/wiki/Skyrim:Blade_of_Woe)). The retail game offers none of the seven recipes with no created object ([§3](#3-skyrim-stations-skill-and-conditions), [#7662](https://github.com/matiaszanolli/ByroRedux/issues/7662)) |
| Skyrim recipes the permissive branch lets through (CRFT-GATE-003) | Settled | [§3](#3-skyrim-stations-skill-and-conditions): eight in `Skyrim.esm` and 43 in `Dragonborn.esm`, all modeled since |
| FO4 / Starfield condition coverage in the engine catalog | Settled | [§5](#5-fallout-4-starfield-and-fallout-76): Fallout 4 207 recipes and Starfield 1 011 have an unmodeled condition ([#7663](https://github.com/matiaszanolli/ByroRedux/issues/7663)) |
| FO4 material sources (CRFT-TXN-005) | Sources, junk choice, exclusions and surplus traced, in a settlement, outside one and over a supply line; equal values open. The engine follows the junk choice and keeps quest objects whole; bench and workshop inventories are not kept (PRD §6.1, rev 26) | Bench inventory, then workshop, then supply-linked workshops, then player (retail traces, [§5](#5-fallout-4-starfield-and-fallout-76); the CK says workbench first, then the player): junk is broken cheapest first, its components enter the bench's inventory and a surplus stays there; a quest object is counted but never broken. Still open on [#7664](https://github.com/matiaszanolli/ByroRedux/issues/7664): the order among equal values |
| FO4 modification station link, swap and removal (CRFT-TXN-006) | Link settled; swap, removal and the bench-to-class rule filed | The link is the five conditions in [§5](#5-fallout-4-starfield-and-fallout-76), from the CK and xEdit and checked on the 10mm pistol and the leather torso. A retail trace is still owed for swap, removal, which bench lists which class, and the other copies' state ([#7665](https://github.com/matiaszanolli/ByroRedux/issues/7665)) |
| FO4 modification stat effects (CRFT-TXN-006) | **Partly built, open** ([#7788](https://github.com/matiaszanolli/ByroRedux/issues/7788)): weapon Attack Damage and armor Weight are modelled at community level (the owner accepted the sum rule, 2026-12-06): float MUL+ADD rows with Value 2 = 0 are summed and the value is `base * (1 + sum)`; any other row on the property leaves the item at its authored value; default `OBTS` templates are not read (1 of 113 shipped weapons carries a damage row, 0 of 250 shipped armors a weight row; 83 of 113 weapons carry a weight row, so weapon weight is not modelled). Every other property stays unmodeled. One row's rule is sourced; how several modifications on one item combine is only community-sourced | Measured over the 2 409 `OMOD`s of `Fallout4.esm` (xEdit `wbDefinitionsFO4.pas`: property ids, value types, function types SET / MUL+ADD / ADD): weapon Attack Damage (28) has 208 rows, every one MUL+ADD (e.g. -0.25), and the CK says only "a damage multiplier added to the weapon"; weapon Weight (30) has 890 rows, all MUL+ADD, and armor Weight (4) 440 MUL+ADD against 151 ADD; armor Rating (6) has 271 rows, all ADD ([CK Object Mod](https://falloutck.uesp.net/wiki/Object_Mod): "changes physical damage resistance"); armor Damage Type Values (9) has 313 rows (ADD). The CK's Operations list says: "**Mul+Add**: Multiplies the value against the base value and then adds to the base value. The new value is then calculated against all other modifications when the item is upgraded" (Set sets a value; Add adds to the base value; Rem removes one; [CK *Object Mod*](https://falloutck.uesp.net/wiki/Object_Mod), read from an archived copy because the live page refuses automated fetches). Of the 6 433 float MUL+ADD rows in `Fallout4.esm`, 6 431 carry Value 2 = 0, so for them the sentence reads `base + base * Value 1` (a forum report of a base 85 with modifiers totalling 0.175 showing 99.875 agrees, and is not a source); two rows carry a nonzero Value 2 (weapon property 29, 0.2; property 30, 0.3) and no source says what Value 2 does. The file's function numbering is read off the data: on weapon Attack Damage and armor Weight, function 1 rows carry fractions (0.05 to 0.75, -0.8) and function 2 rows carry flat amounts (1.0, 2.625), matching xEdit's `MUL+ADD` and `ADD`; the F4SE `ObjectMod` constants number the operators differently (`Add` 1, `Mult_Add` 2) and are the script's, not the file's. Searched without finding the stacking rule: the CK *Object Mod*, *ObjectMod Script* and *PropertyModifier Struct* pages (the last is a placeholder), and a community xEdit description script that formats one record at a time and says its own Value 1 reading is its convention. Community evidence for summing (read 2026-12-06 from the Fallout wiki's *Fallout 4 weapon mods* and *10mm pistol (Fallout 4)* pages, via its MediaWiki API): VATS AP cost is `base AP cost x (1 + sum of mod AP multipliers)`, "now based on Creation Kit values and formula" after a video-based version; the 10mm page lists 21 AP ("base value is 28 internally, but its standard modifications reduce it to 21") and computes its extremes as sums (9.8 and 46.2, from -65% and +65%). Neither page says a number was read off the game, and the extremes are the editors' arithmetic, so they show the rule the wiki assumes, not what the engine does. Checked against the shipped data (AP cost is OMOD weapon property 79; the base is `WEAP` `DNAM` offset 112, equal to the page's base for all nine weapons checked; a default `OBTS` template has includes and no property rows): every default AP row is a float MUL+ADD with Value 2 = 0, and there is no ADD or SET row, so these items test only sum against product. Sum gives the page's figures for all of them (its per-mod table for the pistols and pipe weapons, its stats table for the rifles and laser gun: 10mm 21, .44 pistol 26.25, pipe gun 22.5, pipe revolver 26.25, pipe bolt-action 21.75, assault rifle 30.4, laser gun 20, combat and hunting rifle 22.5 and 25.2); a product gives 21.42, 26.775, 22.95, 26.775, 22.185, 30.24, 20.25 and so is off wherever two rows differ. The same page's older "Known weapon stats" table lists 22.4, 28 and 24 for the 10mm, .44 pistol and pipe gun, which is the sum with a -0.10 very short barrel (a product would be 22.68) and disagrees with the shipped -0.15; the 10mm page's text also says "-10% each from grip and barrel". Whether that table came from an older barrel value or from a miscalculation is not known, so the pistols' in-game value stays unmeasured. The owner supplied the page's wikitext, which lists each ballistic weapon's AP cost with each mod installed and that mod's loose-item Form ID (a `MISC` whose `OMOD` is reached by its `LNAM`). Mapping all 415 AP cells with an ID to the shipped data, with every other slot at the weapon's default template (`OBTS` block 0, whose header flags it the default), a cell is explained when its row set is all float MUL+ADD with Value 2 = 0: reading the pistol-class weapons' default barrel as -0.10 (which the page's own older table and the 10mm text imply, against the shipped -0.15), the sum matches 338 cells, including all 266 where a sum and a product differ, and a product alone matches none of them; without that reading the sum matches 207 and 198 match neither, nearly all pistol or pipe cells that carry the barrel. The 74 cells that still match neither are submachine gun, railway rifle and assault rifle cells whose default the page does not state. Because the page says its figures are "now based on Creation Kit values and formula", this shows the table was computed consistently with the sum, not that the game does; whether the older in-game figures it replaced came from measurement is not recorded on the page. The CommonLibF4 header (`BGSMod::Property::Mod`, a reverse-engineered extender layout) numbers the operators as the file does (set 0, 1 shared by mul / and / rem, 2 shared by add / or) and stores a float row's payload as a min and max pair; it names the fields and says nothing of what the second one does or how rows combine. The wiki is a community source, not the CK, xEdit or an extender. **Retail trace still owed ([#7788](https://github.com/matiaszanolli/ByroRedux/issues/7788)):** install one weapon mod with a MUL+ADD Attack Damage row (e.g. a receiver with Value 1 = -0.25) and record the weapon's damage before and after; install one MUL+ADD armor Weight mod and record the weight before and after; record what a SET row does to a stat the base already sets, and whether a swap restores the base value. Still unsourced: what a nonzero Value 2 does, how ADD and MUL+ADD rows on one property combine (armor Weight has 440 MUL+ADD and 151 ADD), where SET applies, and integer rounding. The CK sentence does not say how the modifications of several installed mods combine (summed multipliers or applied in turn), and an item with several modifications installed (weapon Weight alone has 890 rows) needs that rule, so the effect of a whole item stays unmodeled; and the engine has no Fallout 4 consumer of an armor rating (`character_rules.armor_rating()` is Oblivion's; Skyrim has its own). A mod's stat effects stay unmodeled until a retail trace or a documented rule settles how several modifications combine and what a nonzero Value 2 does |
| FO4 modified-item appearance (CRFT-TXN-006) | **Declared gap**: no attachment path exists | The CK: an `OMOD`'s model "will be added to the specified attach point. For example, attaching a scope to the receiver of a weapon", and the attach points "must be part of the 3D model", their node names starting "P-" ([CK *Object Mod*](https://falloutck.uesp.net/wiki/Object_Mod)). At HEAD the engine imports both and stamps `AttachPoints` / `ChildAttachConnections` on a placement root, and no system reads them (`rg` over `byroredux/` and `crates/` finds only the stamp, the component and tests); `ObjectModRecord` carries no `MODL`; a held Fallout 4 weapon has no hand to be drawn in. So a modified item draws as its base. The crafting transaction commits the installed modifications and the save keeps them; what it looks like is for a weapon-assembly feature to build, tracked in [#7791](https://github.com/matiaszanolli/ByroRedux/issues/7791) |
| Per-title reward payloads and batch rules (CRFT-TXN-007) | Settled where a source exists; the rest unsourced with an interim rule | [§6](#6-per-title-reward-table); a retail trace would replace the interim rules ([#7666](https://github.com/matiaszanolli/ByroRedux/issues/7666)) |
| New Vegas recipe menu quantity (CRFT-UI-002) | Settled: the menu asks for an amount, 1 to what the materials allow, at most 100 | Retail trace, 2026-12-28 ([§6](#6-per-title-reward-table), [#7760](https://github.com/matiaszanolli/ByroRedux/issues/7760)). `menus\recipe_menu.xml` has no quantity element, so the amount menu is opened from code |
| Starfield reachable bench and the research-gated equipment recipe | Settled | [§5](#5-fallout-4-starfield-and-fallout-76): bench references pinned in `POI064RedDevilHq01`, and the dependent recipe `co_mod_Backpack_Slot02_Medic` ([#7667](https://github.com/matiaszanolli/ByroRedux/issues/7667)) |
| Script entry points for preflight (CRFT-DATA-008) | Settled | [§9](#9-script-entry-points); the Starfield row stays a verify item (no readable source) ([#7668](https://github.com/matiaszanolli/ByroRedux/issues/7668)) |
| FO76 recipe sub-record meanings | Settled except two fields | [§5](#5-fallout-4-starfield-and-fallout-76), from [xEdit's FO76 definitions](https://github.com/TES5Edit/TES5Edit/blob/1c9630fd207fc645f1b3c3962fd027d1b26ffd1c/Core/wbDefinitionsFO76.pas#L12757-L12801); `RECF` and a created count of 0 stay unknown ([#7669](https://github.com/matiaszanolli/ByroRedux/issues/7669)) |
| CRAFT framework paths (Q2) | Settled | [§8](#8-the-craft-framework-q2), the pinned 1.25 files ([#7670](https://github.com/matiaszanolli/ByroRedux/issues/7670)) |

## 8. The CRAFT framework (Q2)

Profiled 2026-12-29 from the CRAFT 1.25 release files. The files were obtained
by hand (the Nexus site served a bot challenge) from the `modgames.net`
mirror at `https://modgames.net/download/377/`; the archive and every shipped
file are pinned below. The files are not committed to the repository. The
listings in the earlier Phase 0 pass (`CRAFT` is a master, add-ons state a
minimum version, the workbench uses dialogue) are confirmed by the files.

### 8.1 Pinned inputs

| File | Bytes | SHA-256 |
|---|---|---|
| `CRAFT1.25.zip` (archive) | 9 006 | `6d7c4241865e53531a313c257da6f05db773b7de5b52556d9b36473e66588dae` |
| `CRAFT.esm` | 3 188 | `bf953f05a5196afbaee90ecc0eee0b646bd27e88cd8e5a695404178e833b5414` |
| `CRAFT - Activation Perk.esp` | 2 365 | `75afab159faffef2e2f49cdf764d54e453cbd9f63857e10ecde84c3763636059` |
| `Stealthboy Recon Armor - CRAFT.esp` | 8 782 | `62e11068db3f5b23c7e84f03a906f198b002f1faac8cc87ce844f06d865d0b01` |
| `CRAFT_Rus.esp` | 2 059 | `f2f0f35dbfd8c94893ea71fc493df56cedef064ceb2982b37ac502c1b366cb06` |
| `Readme (Or you'll never learn).txt` | 3 128 | `5af9f11abef6b8556356390e7ff7a140d81925be118e2274468c59ce2bfa932d` |
| `Readme_rus.txt` | 565 | `14cb0cbe7b306688f99281a5b4eae6007e642fd7ecb43cc0679e28a3897ad77e` |

All four plugins are Fallout 3 format (`HEDR` 0.94). `CRAFT.esm` has the ESM
flag (`0x1`) and the single master `Fallout3.esm`. `CRAFT - Activation
Perk.esp`, `Stealthboy Recon Armor - CRAFT.esp`, and `CRAFT_Rus.esp` are
ESPs with masters `Fallout3.esm` and `CRAFT.esm`. The Form IDs below are
master-relative as parsed with a plugin's own masters loaded: CRAFT.esm's
records use `01…` (it loads directly after Fallout 3), while Activation
Perk's and the sample add-on's own records use `02…` when each is the third
plugin (they share that prefix; in a combined load order each takes the index
of its own slot). `CRAFT_Rus.esp` is an optional Russian localization
overriding `GREETING`, `CRAFTCancel`, their INFOs, and `CRAFTWorkBenchTACT`;
it is not a framework dependency.

### 8.2 Framework records and scripts

`CRAFT.esm` adds:

| Record | Form ID | Fields |
|---|---|---|
| `SCPT` | `0100369F` | `CRAFTWorkbenchTACTScript`, object script; one local `short forcegreet`; refs `Player` and `GREETING` |
| `TACT` | `01000EA8` | `CRAFTWorkBenchTACT`, `FULL` "Workbench", model `Furniture\workbench.nif`, script `0100369F`, `VNAM` `00019FDA` (`RobotProtectron`) |
| `CELL` | `01004A92` | `CRAFTWorkBenchTACTCell`, interior dummy cell |
| `REFR` | `01004A93` | `CRAFTWorkBenchTACTRef`, persistent (`flags 0x400`) reference to `01000EA8`, in `01004A92` |
| `QUST` | `01000EA6` | `CRAFTWorkbenchQuest`, flags `0x15` (Start Game Enabled among them), delay 0, no script/stages/objectives/aliases, dialogue condition `GetIsID 01000EA8 == 1` |
| `DIAL` | `000000C8` | overrides Fallout 3's `GREETING`, adding `QSTI 01000EA6`; adds INFO `01000EA7`, response "What would you like to build?", `QSTI 01000EA6`, condition `GetIsID 01000EA8 == 1` |
| `DIAL` | `0100154F` | `CRAFTCancel`, `FULL` "Done", `QSTI 01000EA6`, category Topic, top-level flag (`DATA` byte 1 `0x02`); INFO `0100229C`, response "Thank you for using the Workbench 3000.", condition `GetIsID 01000EA8 == 1`, INFO `flags1` bit 0 (Goodbye) |

`CRAFTWorkbenchTACTScript` (`0100369F`) is the periodic workbench driver:

```text
scn CRAFTWorkbenchTACTScript

short forcegreet

Begin OnActivate
	Activate
End

Begin GameMode
	if ( forcegreet == 1 )
		set forcegreet to 0
		StartConversation Player, GREETING
	endif
End
```

`CRAFT - Activation Perk.esp` adds:

| Record | Form ID | Fields |
|---|---|---|
| `SCPT` | `02000805` | `CRAFTAddHiddenPerksOnStartQuestScript`, quest script: `Begin GameMode`: `player.AddPerk CRAFTWorkbenchActivation`; `StopQuest CRAFTAddHiddenPerksOnStartQuest` |
| `QUST` | `02000806` | `CRAFTAddHiddenPerksOnStartQuest`, flags `0x11` (Start Game Enabled among them), delay 0, script `02000805`, no stages/objectives/aliases/conditions |
| `SCPT` | `0200229F` | `CRAFTPerkUninstallQuestScript`, quest script: `Begin GameMode`: `player.RemovePerk CRAFTWorkbenchActivation`; `ShowMessage CRAFTPerkUninstallMsg`; `StopQuest CRAFTPerkUninstall` |
| `QUST` | `020022A0` | `CRAFTPerkUninstall`, flags 0, delay 0.1, script `0200229F`, no stages/objectives/aliases/conditions |
| `PERK` | `02000802` | `CRAFTWorkbenchActivation`, hidden, not playable, 1 rank, level 0; entry point 27 (Activate), function 9 (Add Activate Choice), priority 0, `EPF2` label "CRAFT"; tab 1 condition `GetIsID 00075005 == 1` (the vanilla `WorkBench` base); embedded script below |
| `MESG` | `02002947` | `CRAFTPerkUninstallMsg`, `FULL` "CRAFT is ready to be uninstalled", message-box flag (`DNAM` bit 0), no `ITXT` buttons; text tells the player to save and uninstall or run `startquest CRAFTAddHiddenPerksOnStartQuest` |

The embedded activation-choice script has no standalone `SCPT` record; it is
stored in the PERK's entry (`SCDA`/`SCTX`) and names the hidden reference and
the local it sets:

```text
CRAFTWorkBenchTACTRef.MoveTo Player, 0, 0, -20000
set CRAFTWorkBenchTACTRef.forcegreet to 1
```

Flow: the start-game-enabled quest grants the hidden perk. Activating any
reference whose base is the vanilla `WorkBench` (`00075005`) offers the
normal activation plus a "CRAFT" button. Choosing "CRAFT" does not run the
workbench's own activation: it moves the hidden talking activator near the
player and sets its `forcegreet` local. The activator's `GameMode` then calls
`StartConversation Player, GREETING`; CRAFT's `GREETING` override supplies the
speaker line and the top-level `CRAFTCancel` ("Done") and add-on recipe topics
owned by `CRAFTWorkbenchQuest` form the menu. `CRAFTCancel` is a Goodbye
line. The vanilla workbench script remains reachable through the default
activation choice; 1.25 removed the old workbench-replacement plugin and the
vanilla message list now belongs to the default activation path.

### 8.3 How an add-on registers a recipe

CRAFT has no recipe form (`RCPE`, `COBJ`, or workbench keyword). An add-on
registers by adding dialogue records under `CRAFTWorkbenchQuest`; it does not
edit a CRAFT recipe record:

- **DIAL**: a Topic-category, top-level (`DATA` byte 1 `0x02`) topic with
  `QSTI 01000EA6` and an `INFO` also carrying `QSTI 01000EA6`.
- **INFO conditions**: `GetIsID 01000EA8 == 1` (the `CRAFTWorkBenchTACT`
  speaker) plus whatever item/note gates the recipe wants. The shipped sample
  uses three OR-chained `GetHasNote` (index 382) conditions on its base,
  `…Note10`, and `…Note20` notes, after the `GetIsID` (which is ANDed with the
  OR block).
- **INFO result script**: a Begin result script on the line. The shipped
  sample's script declares `short item1..item4` and `float weaponCondition`,
  reads `GetAV Repair`, checks `GetItemCount` on four ingredients, shows a
  success or failure `MESG`, removes the four ingredients with `RemoveItem`,
  scales the output condition by its `countStealthArmorBonus` global (clamped
  at 100), calls `AddItemHealthPercent` for its `ArmorReconStealth` armor,
  plays `UIRepairWeapon`, increments `Weapons Created` with `ModPCMiscStat`,
  and increments its `countStealthArmor` global.

The sample `Stealthboy Recon Armor - CRAFT.esp` shows the complete add-on
shape. Its registration records are `DIAL 02080B70`
(`CreateStealthboyReconArmor`, `FULL` "Stealthboy Recon Armor", `QSTI
01000EA6`, `DATA 00 02`) and `INFO 02080B71` (response "Creating...", `QSTI
01000EA6`, conditions as above). Its other records are its own forms:
`SCPT 0207F0D1` on `MISC 0207F7B8` (`SchematicsStealthArmorItem`),
`NOTE 0207F7DE`/`0207F7E7`/`0207F7DF` (base/v2/v3), `GLOB 0207FEBE`
(`countStealthArmor`, short) and `0207FEBB` (`countStealthArmorBonus`,
float), `MESG 02080B72`/`0207F7A3` (success/failure text),
`ARMO 0207F7BD` (`ArmorReconStealth`), `ENCH 0207F80D`
(`EnchReconArmorStealth`), `CONT 02080C25`, and `REFR`s
`02080C3C`/`02080C2E`/`02080C28` placed in vanilla cells. It overrides three
vanilla cells (`zDCint12RangerCompound` `000314AE`, `FortIndependence02`
`0003D444`, `CitadelLab` `00015157`) to place its schematic/container; that
is distribution, not recipe registration. Its item script `0207F0D1` is an
`OnAdd player` script: the first schematic adds the base note and removes the
item, a second upgrades to v2 (`countStealthArmorBonus = 1`), and a third
upgrades to v3 (`1.25`), each via `AddNote`/`RemoveNote` and `RemoveMe`.

### 8.4 Engine host catalog match

| CRAFT part | Engine host | Match |
|---|---|---|
| ESM/ESP master lists, FormID remap, load order | plugin parser and load-order merge | **Hosted.** CRAFT 1.25's four plugins and the add-on masters load in the stated order. |
| `TACT` base record `01000EA8`, `SCRI`, `OnActivate`/`GameMode` script | `TACT` is parsed into `cells.statics` (`crates/plugin/src/esm/records/parse.rs`), `EsmIndex::base_record_script` finds its `SCRI`, and `obscript_objects` attaches/runs the `SCPT`; `Activate` is the `obscript_actions` command | **Hosted for a spawned TACT.** The engine has no `TACT`-specific map, but the world-placement record carries its model, script, and base identity, so a loaded/spawned TACT runs both blocks. |
| Persistent `CRAFTWorkBenchTACTRef` `01004A93` in unloaded interior cell `01004A92` | `byroredux/src/cell_loader/references` spawns references of loaded interiors and worldspace persistent cells; it has no logical entity for a persistent REFR in an unloaded interior | **Gap / fixture prerequisite.** `MoveTo`, `set CRAFTWorkBenchTACTRef.forcegreet`, and the activator's `GameMode` need this reference to exist while the player is in a real cell. A fixture requires a persistent-reference host entity (or an equivalent loaded logical placement) for this record. |
| Hidden perk `CRAFTWorkbenchActivation` `02000802` | `crates/scripting/src/perk_entry_points.rs`, `perk_entry_points/activate.rs`, `byroredux/src/perk_activate.rs`; `PerkEntryTable` keeps the Activate/Add Activate Choice body and its embedded `ScriptRecord`; `compose_activate_choices`/`run_activate_choice` offer "CRAFT" and run the script in place of default activation | **Hosted.** Hook 27/function 9, `EPF2` label, tab 1 `GetIsID` target condition, and the embedded script's `MoveTo` offset and remote local-variable `Set` (`obscript_vm`) are modeled. The `GetIsID 00075005` condition means the choice appears only on references whose base is the vanilla `WorkBench`. |
| Start-game quest scripts `02000806` and `020022A0` | `crates/scripting/src/quest_stages.rs` (`install_start_game_quests`), `obscript_quests.rs` (`install_quest_scripts`, tick), `obscript_effects/actor_state.rs` (`AddPerk`/`RemovePerk`), `obscript_quests.rs` (`StopQuest`), `messages.rs` (`ShowMessage`) | **Hosted.** The start-game-enabled grant quest runs and stops itself; uninstall's quest script runs when started (e.g. `obscript.cmd 0x1036` in the debug console). `CRAFTPerkUninstallMsg` is a box with no authored buttons; `messages.rs` supplies its default "Done" button. |
| `GREETING` override, `CRAFTWorkbenchQuest`, `CRAFTCancel`, add-on DIAL/INFO | `crates/scripting/src/dialogue.rs` (`DialogueQuestConditions`, `select_first_info`), `byroredux/src/systems/npc_dialogue.rs` (FO3/FNV GREETING opening, top-level menu, Goodbye, INFO result scripts), `condition/catalog.rs` (`GetIsID` 72, `GetHasNote` 382), `obscript_results.rs` | **Hosted.** `GREETING`'s override merges the CRAFT INFO and quest edge, the quest condition gates INFOs on the speaker, top-level `CRAFTCancel`/add-on topics appear only with a passing INFO, and the Begin result script runs with the speaker as implicit reference. `StartConversation Player, GREETING` is also hosted (`obscript_effects/presentation.rs` → `systems/forcegreet.rs`), **provided the TACT reference exists**; the force-greet path accepts a non-actor speaker with a transform. |
| Sample add-on's item script, `GetAV Repair`, `GetItemCount`, `RemoveItem`, `AddItemHealthPercent`, `ShowMessage`, `PlaySound`, `ModPCMiscStat`, `AddNote`, `RemoveNote`, `GetHasNote`, `RemoveMe` | `obscript_actor_values.rs` (code 39 `Repair` → `AVRepair`), `obscript_effects/*`, `obscript_more/actions.rs`, `obscript_actions.rs`, `obscript_state.rs`, `obscript_objects.rs` (`OnAdd` item events) | **Hosted.** The sample's result and item scripts are ordinary ObScript; no CRAFT-only native is used. |
| Add-on forms `NOTE`/`MISC`/`ARMO`/`ENCH`/`GLOB`/`MESG`/`CONT`, cell overrides and `REFR`s | item/global/enchantment records, `messages.rs`, `cell_loader` reference merge/spawn | **Hosted as ordinary records.** They need only the existing item, global, message, and cell-placement loaders. |

### 8.5 What a CRAFT promotion fixture needs

Q2 promotes CRAFT only when its own fixture passes; wave 2's gate does not
depend on it. A fixture is `Fallout3.esm` + pinned `CRAFT.esm` + pinned
`CRAFT - Activation Perk.esp` + an add-on (the pinned `Stealthboy Recon Armor
- CRAFT.esp` or an independently authored add-on using the 8.3 shape), loaded
after Fallout 3 in that order. Before it can pass:

1. **Host the unloaded-interior persistent activator.** `CRAFTWorkBenchTACTRef`
   (`01004A93`) must exist with `FormID`, `Transform`, `SceneAliasCandidate`
   base `01000EA8`, and its attached `CRAFTWorkbenchTACTScript` while the
   player is in a real cell. Without this the "CRAFT" choice's `MoveTo` and
   remote local-variable write cannot reach it, and `GameMode` cannot call
   `StartConversation`. This is the only host item §8.4 finds missing; the
   fixture should pin it explicitly.
2. **Add-on recipe shape.** The add-on's recipe topic is top-level, owned by
   `CRAFTWorkbenchQuest` (`01000EA6`), with an INFO owned by the same quest
   whose conditions include `GetIsID 01000EA8 == 1` and its note/material
   gate; its Begin result script uses only hosted ObScript. The sample uses
   the note trio and `AddItemHealthPercent`; a minimal independent fixture can
   use one note and a `RemoveItem`/`AddItem` exchange. Because the hidden
   perk's condition is `GetIsID 00075005`, the fixture's station must be a
   reference whose base is the vanilla `WorkBench` (`00075005`) (the pinned
   `MegatonCratersideSupply` workbench `000BB001` is one).
3. **Expected authored path.** On load, `CRAFTAddHiddenPerksOnStartQuest`
   grants `CRAFTWorkbenchActivation` and stops; activating the workbench
   offers both the default choice and "CRAFT". The default choice still runs
   the vanilla workbench script. Choosing "CRAFT" does not run the workbench's
   `OnActivate`; it moves the activator and opens `GREETING` with the CRAFT
   speaker line. With no add-on note, only `CRAFTCancel` is offered; with a
   note, the add-on topic appears. Selecting the recipe line runs its Begin
   result script: a shortfall shows the failure message with exact counts and
   spends nothing; a success removes the exact ingredients, adds the output
   with the authored condition/count, plays the sound, raises `Weapons
   Created`, and updates the authored globals. `CRAFTCancel` is a Goodbye line
   that closes the conversation.
4. **Persistence and repeat use.** Hidden perk, note ownership, globals,
   inventory counts, item condition, and running/stopped quest state survive
   save and load, including an add-on whose FormIDs shift when another plugin
   loads ahead of it. Re-activating the workbench offers "CRAFT" again.
   `CRAFTPerkUninstall` removes the perk, shows the uninstall message, and
   stops its quest; after it, "CRAFT" is no longer offered.
5. **Transaction boundary.** CRAFT recipes are dialogue result scripts, not
   catalog recipes: `CRAFT.esm` defines no `RCPE`/`COBJ`/workbench keyword and
   its result scripts mutate inventory directly. Passing Q2's dialogue/script
   fixture verifies the authored CRAFT path through the ObScript runtime; it
   does not by itself make CRAFT add-ons appear in the engine's `craft`
   catalog. If promotion is to include catalog participation or the common
   crafting transaction, a separate recognizer/translator for CRAFT INFO
   result scripts is required (the existing `obscript_schematics` recognizer
   covers the vanilla `ShowMessage` workbench script, not these dialogue
   scripts).

Until both the persistent-activator host and the fixture pass, CRAFT is
profiled but not promoted, and wave 2 continues to ship on the independently
authored schematic fixture as Q2 decided.

## 9. Script entry points

The ways a script reaches crafting, per title, for preflight's crafting
section (CRFT-DATA-008). Each is sourced to the wiki that documents it and
matched to what the runtime hosts today. **Hosted** means a handler answers it;
**partly** says what is missing. The proposed disposition uses the PRD's terms:
*supported* (runs as the author wrote it), *unsupported* (the mod needs porting
or a later phase), and, for an extender function, *extender* (the engine runs
no extender binary, LMC-NG-001; a mod that calls it is reported against the
[extender catalog](extender-catalog.md)).

| Title | Entry point | Author-facing behavior and source | Hosted? | Proposed disposition |
|---|---|---|---|---|
| FNV | `ShowRecipeMenu <category>` (alias `Craft`) | Opens the recipe menu from an actor or activator ([GECK](https://geckwiki.com/index.php?title=ShowRecipeMenu)) | **Hosted.** The request opens the category page at the script's owner (`obscript_more/actions.rs`, `systems/script_requests.rs`) | Supported (CRFT-GATE-001) |
| FNV | Lutana recipe functions (22, e.g. `GetFormRecipes`, `AddRecipeInputForm`, `SetRecipeRequiredSkillLevel`) | Read and edit `RCPE` data at runtime ([GECK wiki](https://geckwiki.com/index.php?title=GetFormRecipes), origin `LU`) | No; no row in the extender catalog | Extender |
| FNV | JIP `GetRecipeMenuCategory`, `GetRecipeMenuSelection` | Read the open recipe menu's category and highlighted recipe ([GECK wiki](https://geckwiki.com/index.php?title=GetRecipeMenuCategory), origin `JIP`) | No; no row in the extender catalog | Extender |
| FO3 | Workbench `OnActivate` / `GameMode` script: `ShowMessage`, `GetButtonPressed`, `GetHasNote`, `GetItemCount`, `RemoveItem`, `AddItemHealthPercent`, `ModPCMiscStat`, `PlaySound`, `AddAchievement` ([corpus §4](#4-fallout-3-the-workbench-is-a-script)) | The vanilla workbench; every command is GECK1 ([GECK](https://geckwiki.com/index.php?title=AddItemHealthPercent)) | **Hosted.** `ShowMessage`: `obscript_effects/presentation.rs:175`; `GetButtonPressed`: `messages.rs`; notes: `obscript_state.rs`; `RemoveItem` / `AddItem`: `fragment/effects/inventory.rs`; `AddItemHealthPercent`: `obscript_more/actions.rs:166` (argument ×100, a fraction as the GECK says); `ModPCMiscStat`: `challenges.rs`; `PlaySound`: `obscript_actions.rs`; `AddAchievement`: `registration.rs` | Supported: the VM runs the script, and the crafting transaction makes a recognized branch's removal and addition (CRFT-DATA-007) |
| FO3 / FNV | `RewardXP`, `ModPCSkill` | Experience and skill rewards a mod script may add (GECK1: [RewardXP](https://geckwiki.com/index.php?title=RewardXP), [ModPCSkill](https://geckwiki.com/index.php?title=ModPCSkill)) | `RewardXP` hosted (`docs/engine/scripting.md`). `ModPCSkill`: only the Oblivion skill-use path (`oblivion_skill_use.rs`) was found, not shown for FO3 or FNV | Supported (`RewardXP`); unsupported until checked (`ModPCSkill`) |
| Skyrim | `OnStoryCraftItem(akBench, akLocation, akCreatedItem)`, the Story Manager `Craft Item` event | A quest starts when the player crafts; event data is the actor, bench, bench location and created base object ([CK Craft Item](https://ck.uesp.net/wiki/Craft_Item), [CK event](https://ck.uesp.net/wiki/OnStoryCraftItem_-_Quest)) | **Partly.** `systems/story_events.rs:342` raises it with the bench (R1) and location; the created item is not carried, as the event slots have none | Supported for quests that read the bench; unsupported for ones that read `akCreatedItem` |
| Skyrim | SKSE `ConstructibleObject` natives (`Get/SetNthIngredient`, `Get/SetResult`, `Get/SetWorkbenchKeyword`, and the quantity forms) | Read and edit a `COBJ` at runtime ([CK, SKSE member pages](https://ck.uesp.net/wiki/SetResult_-_ConstructibleObject)); the vanilla `ConstructibleObject` script has no members ([CK](https://ck.uesp.net/wiki/ConstructibleObject_Script)) | No; no row in the extender catalog | Extender |
| FO4 | `OnPlayerUseWorkBench(akWorkBench)` on the player | Event sent when the player uses a workbench ([FO4 CK](https://falloutck.uesp.net/wiki/OnPlayerUseWorkBench_-_Actor)); forum reports say it needs the remote-event form and is unreliable, so its behavior is **Phase 0: verify** | No; the name appears nowhere in the runtime | Unsupported |
| FO4 | F4SE `ConstructibleObject` natives (`Get/SetConstructibleComponents`, `Get/SetCreatedObject`, `Get/SetCreatedCount`, `Get/SetPriority`, `Get/SetWorkbenchKeyword`) | Read and edit a `COBJ` at runtime ([FO4 CK, F4SE member pages](https://falloutck.uesp.net/wiki/SetCreatedObject_-_ConstructibleObject)) | No; no row in the extender catalog | Extender |
| Starfield | Script crafting events and natives | No readable source: the Starfield Creation Kit's script reference was not available to this pass, and a search found no Starfield documentation for them | Not checked | **Phase 0: verify**; a recipe with no script entry is unaffected |

Notes. The recipe, bench and stat commands a mod script uses are the ObScript
VM's (M47.3); this table lists only the ones that reach crafting. A function
that no row in the extender catalog covers is reported "extender" until the
catalog gains the row (LMC-SCR-004). Phase 1 added no rows: preflight's
crafting section (`byroredux/src/crafting/report.rs`) lists these entry points
with their disposition (D1 works, D4 needs a port, D5 unsupported) for the
profile's title, whether or not a mod calls them.

## 10. Reproduce

```bash
python3 scripts/crafting-census.py all         # every title, ~25 s
python3 scripts/crafting-census.py skyrim      # one job
python3 scripts/crafting-census.py fo4-omod    # the modification-recipe link (#7665)
python3 scripts/crafting-census.py fnv-stats   # New Vegas Items Crafted: what raises it, and what the data says about XP (#7760)
python3 scripts/crafting-census.py fo4-xp      # that Fallout 4 gives XP for crafting (#7761)
python3 scripts/crafting-census.py fo4-xp-fit  # a community table of XP per crafted item against the cooking settings (#7761)
python3 scripts/crafting-census.py fo4-stats   # no shipped Fallout 4 script raises a crafting stat (#7761)
python3 scripts/crafting-census.py starfield-perks   # perk activities and crafting entry points (#7666)
python3 scripts/crafting-census.py starfield-pins    # bench placements and the research-gated recipe (#7667)
python3 scripts/crafting-census.py fnv-pins          # the §11 gate routes; also fo3-pins, fo4-pins
FO3_SCRIPT_DIR=/some/dir python3 scripts/crafting-census.py fo3   # also writes the schematic scripts as text
```

Paths come from `BYRO_STEAM` and `SKYRIM_LE_DATA`, defaulting to this
machine's install. A missing install skips its job (PRD §7.2).

## 11. Acceptance routes and the measurement baseline

**Routes (PRD §7.2).** Each playable row has a gate under `docs/smoke-tests/`,
built on [`lib/crafting.sh`](../smoke-tests/lib/crafting.sh): it boots the
pinned cell with `--bench-hold`, walks the player to a pinned bench reference
read from `craft benches`, and drives `craft list` / `craft make` over
`byro-dbg` with exact before and after counts (CRFT-UI-007). Until its phase
lands a gate exits 77 after its data check; the phase arms it by setting
`CRAFT_PHASE_LANDED=1`, after which a missing bench fails. The pins come from
`crafting-census.py <title>-pins`; the masters are the ones §1 pins.

| §7.2 row | Gate | Pinned route | Owner |
|---|---|---|---|
| Shared transaction | engine bin test target | Owned synthetic fixtures | Phase 1, [#7656](https://github.com/matiaszanolli/ByroRedux/issues/7656) |
| Mod wins and saved identity | engine bin test target ([`plugin_fixtures.rs`](../../byroredux/src/crafting/tests/plugin_fixtures.rs), [`saved.rs`](../../byroredux/src/crafting/tests/plugin_fixtures/saved.rs), [`fo4.rs`](../../byroredux/src/crafting/tests/plugin_fixtures/fo4.rs)), [`crafting-mods.sh`](../smoke-tests/crafting-mods.sh) | The test's mod plugin over a synthetic master (addition, whole override, deleted winner, deleted and added stations, equal output, a light plugin, two load orders), and the same writer over `Skyrim.esm` at Whiterun's rack; a New Vegas mod over a written master (scripted output, note, no sub-category); save and load through the `save` command with the mod's slot moved; Fallout 4: a mod's recipe cost, replaced loose item, deleted recipe and added modification win, and the installed modification follows the plugin when the load order shifts | Phase 1, [#7656](https://github.com/matiaszanolli/ByroRedux/issues/7656); Fallout 4 half Phase 3, [#7658](https://github.com/matiaszanolli/ByroRedux/issues/7658) |
| Vanilla Skyrim | [`m43-crafting.sh`](../smoke-tests/m43-crafting.sh), [`m43-tempering.sh`](../smoke-tests/m43-tempering.sh), engine bin ignored test ([`vanilla.rs`](../../byroredux/src/crafting/tests/vanilla.rs)) | Whiterun's rack; `HaltedStreamCamp01`'s grindstone; over the installed `Skyrim.esm` and `Update.esm`, the Steel Smithing armor at a forge, a beef stew, an iron ingot, leather strips, one of two swords sharpened and the free Blade of Woe improvement | The M43 gates and Phase 1's record cases, [#7656](https://github.com/matiaszanolli/ByroRedux/issues/7656) |
| FNV stations | [`crafting-fnv.sh`](../smoke-tests/crafting-fnv.sh) | Goodsprings `WastelandNV` (-17,0): workbench `00171B9B`, reloading bench `00171B9A`; the VCG03 campfire `000CDB95` (grid -16,-5); with `DeadMoney.esm`, the vending machine `010139E6` in `NVDLC01Lobby` | Phase 1, [#7656](https://github.com/matiaszanolli/ByroRedux/issues/7656); **armed and passing since slice 2b** (2026-12-01); the Dead Money route since slice 14. The vending machine's first use goes from its own message to the page since [#7772](https://github.com/matiaszanolli/ByroRedux/issues/7772) |
| FO3 schematics | [`crafting-fo3.sh`](../smoke-tests/crafting-fo3.sh); engine bin test target ([`schematic_mod.rs`](../../byroredux/src/crafting/tests/plugin_fixtures/schematic_mod.rs)) for the independently authored extension | `MegatonCratersideSupply` workbench `000BB001`: the Railway Rifle through its three tiers, a save and a load, then the other six branches (conditions, the mine's and cocktail's tier counts, the stat and achievement 40). The extension fixture is a written Fallout 3 master and a mod that overrides its workbench script and adds a workbench of its own, with a save and load that moves the mod's index | Phase 2, [#7657](https://github.com/matiaszanolli/ByroRedux/issues/7657); **armed and passing since Phase 2** (2026-12-06). A condition above 100% is stored as full health, as retail does ([§4](#4-fallout-3-the-workbench-is-a-script)). The CRAFT framework is a later promotion (Q2, [#7670](https://github.com/matiaszanolli/ByroRedux/issues/7670)) |
| FO4 components and gear | [`crafting-fo4.sh`](../smoke-tests/crafting-fo4.sh) | `RailroadHQ01`: stove `00070038`, weapons workbench `001AB76D`, armor workbench `001A0BE0` | Phase 3, [#7658](https://github.com/matiaszanolli/ByroRedux/issues/7658); passes live forced (stove, both modifications, the stats, the ledger shortfall, save and load); the retail ledger trace is [#7664](https://github.com/matiaszanolli/ByroRedux/issues/7664) and [#7665](https://github.com/matiaszanolli/ByroRedux/issues/7665) |
| Starfield workbench and research | [`crafting-starfield.sh`](../smoke-tests/crafting-starfield.sh) | `POI064RedDevilHq01` (§5 pins) | Phase 4, [#7659](https://github.com/matiaszanolli/ByroRedux/issues/7659) |
| Mod wins and saved identity | engine bin test target and a live gate | Two owned fixture plugins, authored with the rows they test | Phase 1, [#7656](https://github.com/matiaszanolli/ByroRedux/issues/7656) (its exit names the row) |

`crafting-fnv.sh` is armed (slice 2b): the workbench, reloading bench and
campfire list their own categories, refuse without skill or materials at no
cost, exchange the exact authored ledgers (the breakdown's four outputs
included), and `script.activate` on the workbench runs its own script, whose
`ShowRecipeMenu WorkbenchRecipes` opens the recipe page. The other three gates
stay unarmed until their phases.

**Reference machine and build (PRD §8).** AMD Ryzen 9 7950X (16 cores, 32
threads), 32 GB, NVIDIA RTX 4070 Ti (driver 580.178.04), Linux 7.3.0;
`cargo build --release` with the pinned rustc 1.100.0. Each published number
records the commit it was taken at.

**Protocol.**

| Metric | How it is taken |
|---|---|
| Menu CPU time | A timer around the station query and the snapshot build only (no disk I/O, no rendering). 100 warm-up samples, then 1 000 per case: cold open (the first query after a session begins), one dependency change (one ingredient count changes) and idle (frames with a session open and no change). Report p50, p95 and max. Fixtures: the synthetic catalog of the next row, and the Skyrim forge live (158 of `Skyrim.esm`'s 592 installed recipes). Ceiling 4 ms p95 (Q4). |
| Idle evaluations | A count of recipe eligibility evaluations per frame. Target 0 on a frame where nothing the station reads changed. |
| Station query complexity | Recipe candidates examined at a station with 100 relevant recipes in a 10 000-recipe catalog, against the same 100 alone. Target: equal. |
| Load cost | Catalog-construction time and peak resident memory at `Installed N crafting recipes`, against a run with the catalog skipped, per title and master set. |

**Baseline before Phase 1 slice 1 (2026-12-01, from the code and the data).**

- Station query: `recipes_at` scanned every installed recipe and kept those
  whose bench keyword the station carries, so it examined the whole catalog:
  592 candidates at any Skyrim station for `Skyrim.esm` alone, and 10 000
  against 100 in the complexity fixture. The target was not met.
- Idle: with no crafting session, `crafting::snapshot` returned before any
  query. With the page open, the frame's UI snapshot called `recipes_at` every
  frame: 158 evaluations per frame at a Skyrim forge with no change. The
  zero-idle target was not met.
- Catalog: rebuilt on every interior cell load.

**Measured after slice 1 (2026-12-01, commit `71991a0ff` plus the slice).**
`craft bench 2000` at the forge (ref `001048BA`) in `WarehouseCrafting` on the
reference machine, release build, three runs after a 100-sample warm-up; each
sample is one cold station query plus snapshot build, with no disk I/O or
rendering:

| Run | p50 | p95 | max |
|---|---|---|---|
| 1 | 91.9 µs | 100.5 µs | 173.6 µs |
| 2 | 90.9 µs | 96.5 µs | 143.0 µs |
| 3 | 90.5 µs | 106.5 µs | 155.6 µs |

That is about 2.5% of the 4 ms ceiling. The query examines the 158 recipes
at the forge's keywords (40 pass their conditions for a player with no perks)
out of the 592-recipe catalog, one catalog build after the cell load. Unit
tests pin the rest: 100 relevant recipes cost 100 evaluations with 10 000
unrelated ones present (CRFT-UI-004), fifty idle frames cost none and a change
to the inventory rebuilds the snapshot once (CRFT-UI-005), and three cell
loads over one load order build the catalog once (CRFT-UI-008). Not yet
measured: the dependency-change case with a perk or quest edit on a live
session, FNV and the other titles, and load cost against a no-catalog run.

**Measured at the end of Phase 1 (2026-12-05, commit `2daee241f`).** `craft bench
2000`, three runs each, release build on the reference machine. Another build was
running (1-minute load average 8 to 27), so these are not the machine's best.
Each case goes through the page's cache: *cold* is the first query of a session,
*one change* the first after one ingredient count moves, *idle* a query with
nothing changed. p50 and p95 give the range over the three runs, in µs.

| Station (candidates / listed / catalog) | Case | p50 | p95 | max |
|---|---|---|---|---|
| Skyrim forge `001048BA`, `WarehouseCrafting` (158 / 40 / 594) | cold | 121–122 | 128–137 | 239 |
| | one change | 132–133 | 137–147 | 224 |
| | idle | 12 | 12 | 30 |
| New Vegas reloading bench `00171B9A` (37 / 31 / 105) | cold | 61–62 | 68–70 | 131 |
| | one change | 72–73 | 81–96 | 198 |
| | idle | 10–11 | 13–14 | 34 |

The 2 000 idle queries made no eligibility evaluation. The worst p95 is under 4%
of the 4 ms ceiling. The cold query costs more than after slice 1 (121 µs
against 91 µs at the same forge): the listing now judges each recipe's blocking
reason and records what the cache must watch.

Load cost, taken with a temporary release test around catalog construction
(21 builds), which stands in for a run with the catalog skipped:

| Master set | Recipes | Parse | First install | Rebuild, median | Unchanged reinstall (a cell load) | Resident memory added |
|---|---|---|---|---|---|---|
| Skyrim, five masters | 1 378 | 2.3 s | 2.6 ms | 1.6 ms | 1.1 ms | about 1 MB |
| New Vegas and five add-ons | 285 | 1.7 s | 1.1 ms | 0.74 ms | 0.35 ms | about 1 MB |

Neither raised the process's peak resident memory, which the parse sets.

For CRFT-GATE-003, preflight over the five Skyrim masters reports no recipe as
unsupported: every condition function they use is modeled.
