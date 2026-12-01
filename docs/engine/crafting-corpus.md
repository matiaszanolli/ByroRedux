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
8. `GetQuestCompleted` (index 543) is the only one the engine's condition
catalog lacks, and it gates exactly eight recipes: the Dark Brotherhood armor
tempering set (`TemperArmorDB…` Shrouded and plain, four pieces each).
`conditions_met` returns true as soon as one condition of a recipe is
unmodeled, so these eight pass whatever the quest state. This is the measured
baseline for CRFT-GATE-003.

**Shapes the translation has to handle.** `from_index` drops a recipe with no
`CNTO` or no `CNAM`:

| Shape | Count | Recipes |
|---|---|---|
| No ingredients (`CNTO`) | 2 | `TemperWeaponDBBladeOfWoeReward`, `TemperWeaponDBBladeOfWoeAstrid`: free tempering at the sharpening wheel |
| No created object (`CNAM`) | 7 | six `TemperArmor…` pieces (Gilded Elven, Steel Plate shield, DA03 mask) and `RecipeArmorSteelPlateShield` |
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

Which step the engine needs from the crafting transaction is in the
[design](crafting.md#6-fallout-3-script-derived-operations). The script text is
the authority for the flow; whether `AddItemHealthPercent` reads
`Repair / 100` as a fraction or a percent is not settled by it ([§7](#7-verify-register)).

## 5. Fallout 4, Starfield and Fallout 76

| Measure | Fallout 4 | Starfield |
|---|---|---|
| Recipes | 2 161 | 3 009 |
| Create an `OMOD` (a modification) | 1 481 | 1 073 |
| No components (`FVPA`) | 76, **all without a workbench keyword** | 1 016 |
| No workbench keyword (NULL) | 76 | 483 |
| Output count field | `INTV`, present in all | `NNAM` (required), present in all |
| Required perks (`RQPK`) | 0 | 422 |
| Learn method (`LRNM`) | none | 3 (known by default or when conditions are met) in all 3 009 |
| Furniture with `WBDT` (type: count) | None 526, Create 1, Weapons 2, Alchemy 7, Armor 1, Power Armor 61 | None 882, Weapons 1, Alchemy 12, Armor 1, Robot Mod 1, Research 2 |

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

Fallout 4 conditions: `HasPerk` 1 204, `ModdedItemHasKeyword` 204,
`GetGlobalValue` 44, `LocationHasKeyword` 42, `GetStageDone` 37, others
fewer than 6. Starfield: `IsResearchComplete` 987, `HasKeyword` 810,
`GetLevel` 481, `GetGlobalValue` 192, `GetPerkRank` 19, `GetQuestCompleted` 14.
Whether the engine catalog models each is not measured here ([§7](#7-verify-register)).

Fallout 76 is decoded and counted only: its recipe sub-records differ from
Fallout 4's, and no xEdit definition for them is pinned, so what `LRNM`,
`REPM` and `RECF` mean is not claimed here.

## 6. Per-title reward table

The crafting event and progression reward each operation emits (CRFT-TXN-007),
with the skill credited by the station (CRFT-DATA-009). **Verified** means a
source in this repository's references names the rule; the rest stays a
Phase 0 verify item with a filed follow-up.

| Title | Crafting event | Progression reward | Status |
|---|---|---|---|
| Skyrim | `CRFT` Story Manager event with the bench in R1 (the existing M43 gate) | Smithing XP at a forge: `3 × value^0.65 + 25` (UESP *Skyrim:Smithing*, the engine's `smithing_xp`); none at a smelter, tanning rack or cook station (their `WBDT` Uses Skill is -1, [§3](#3-skyrim-stations-skill-and-conditions)) | Skill credit and the rack's `-1` verified; the improve-path XP and event payload need a retail trace |
| Fallout 3 | none authored | `ModPCMiscStat "Weapons Created"` and, once all seven weapons are made, achievement 40; no XP, no skill advance ([§4](#4-fallout-3-the-workbench-is-a-script)) | Verified from the shipped script |
| New Vegas | not established | `RCPE` `DATA` carries the required skill and level (a gate, not a reward) | Reward unverified |
| Fallout 4 | not established | Whether crafting awards XP is unverified (PRD CRFT-TXN-007) | Unverified |
| Starfield | not established | Perks name crafting effects (PRD CRFT-TXN-007); the rule is unverified | Unverified |
| Fallout 76 | not executed (data-only title) | none | n/a |

## 7. Verify register

Each PRD verify item is either settled above or filed. The follow-ups are
issues under #7654; a row gets its number when filed.

| PRD item | State | Settled by or follow-up |
|---|---|---|
| FO3 vanilla flow, acquisition, upgrade, condition (§6 row 1, §7.1) | Settled | [§4](#4-fallout-3-the-workbench-is-a-script), the script text |
| `AddItemHealthPercent` percent versus fraction | Filed | Needs a retail trace of a created weapon's condition |
| Skyrim LE vs SE `COBJ` / `FURN` (§7.1) | Settled | [§3](#3-skyrim-stations-skill-and-conditions): identical in every recipe-relevant field |
| Zero-cost recipe and default result quantity per format (CRFT-TXN-004) | Settled for data; engine behavior filed | Skyrim: no `CNTO` is zero cost (2 vanilla recipes). New Vegas: none exist. Fallout 4 and Starfield author the count (`INTV`, `NNAM`) in every recipe, and xEdit's Fallout 4 `INTV` default is 1. Whether the original offers a zero-cost recipe is not shown |
| Skyrim recipes the permissive branch lets through (CRFT-GATE-003) | Settled | [§3](#3-skyrim-stations-skill-and-conditions): eight |
| FO4 / Starfield condition coverage in the engine catalog | Filed | A Phase 1 and Phase 3 measurement |
| FO4 material-source precedence and surplus (CRFT-TXN-005) | Filed | Needs a retail trace |
| FO4 modification family, swap and removal (CRFT-TXN-006) | Filed | Needs retail data |
| Per-title reward payloads and batch rules (CRFT-TXN-007) | Partly settled | [§6](#6-per-title-reward-table); FNV, FO4, Starfield filed |
| Starfield reachable bench and the research-gated equipment recipe | Filed | Needs a loaded Starfield station (Phase 4) |
| Script hooks for preflight (CRFT-DATA-008) | Filed | Against the original game and the host catalog |
| FO76 recipe sub-record meanings | Filed | No xEdit definition is pinned |

## 8. The CRAFT framework (Q2)

Profiled from public Nexus listings (a search, 2026-11-30); the files
themselves were not readable (the site served a bot challenge), so the
dialogue and script paths are not inventoried.

| Observation | Source |
|---|---|
| CRAFT is a master file; add-ons need it loaded first | [CRAFT docs](https://www.nexusmods.com/fallout3/mods/4447?tab=docs), [add-on 19161](https://www.nexusmods.com/fallout3/mods/19161) |
| Add-ons list a minimum CRAFT version (one needs 1.25) | [add-on 20552](https://www.nexusmods.com/fallout3/mods/20552?tab=docs) |
| It has workbench dialogue (a changelog fixes dialogue that vanished) | [CRAFT changelog](https://www.nexusmods.com/fallout3/mods/4447/.popup-topic) |
| A port of New Vegas' recipe menu is a separate framework | [mod 23762](https://nexusmods.com/fallout3/mods/23762) |

The paths CRAFT needs stay a follow-up (filed), as Q2 requires: wave 2 ships
without it.

## 9. Reproduce

```bash
python3 scripts/crafting-census.py all         # every title, ~15 s
python3 scripts/crafting-census.py skyrim      # one job
FO3_SCRIPT_DIR=/some/dir python3 scripts/crafting-census.py fo3   # also writes the schematic scripts as text
```

Paths come from `BYRO_STEAM` and `SKYRIM_LE_DATA`, defaulting to this
machine's install. A missing install skips its job (PRD §7.2).
