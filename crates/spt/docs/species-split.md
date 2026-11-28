# Tuning / held-out species split

**Generated** by `crates/spt/examples/spt_billboard_census.rs --split`; do not edit. It is a
**proposal** until the PRD's revision log records the owner's approval (TREE-VER-011).

## Rules

1. A species is its file stem without the `tree` / `shrub` prefix and the season, growth-form and colour suffixes (`recon/silhouette.rs`, `species_name`).
2. Species whose definitions come within 15 shape values of each other are one group.
3. Tuning is forced for the four Phase 2 species and for every group holding a near-twin pair
   the recognition measure was chosen on.
4. The rest are balanced by the count of models `TREE` records name, inside strata (the
   records naming a group are Oblivion's only, Fallout's only or both; third of median
   outline aspect), in the order of a fixed hash salted `TREE-VER-011` (`recon/split.rs`). The
   salt was fixed before the first run.

## Linked names

| Species | Species | Closest pair | Values apart |
|---|---|---|---:|
| canvas | willowoak | `treems14canvasfreesu` / `treems14willowoakfreesu` | 13 |
| dtree | maniatree | `dtree04leaves` / `maniatree06` | 14 |
| englishoak | sugarmaple | `treeenglishoaksaplingfa` / `treesugarmaplesaplingfa` | 8 |

## Totals (models named by `TREE` records, per game)

| Set | Groups | Models | Oblivion | Fallout 3 | Fallout: New Vegas |
|---|---:|---:|---:|---:|---:|
| Tuning | 23 | 86 | 77 | 6 | 3 |
| Held out | 26 | 65 | 62 | 3 | 0 |

## Tuning

`(unused)`: no `TREE` record names the definition. It follows its group and
is not counted.

| Group | Stratum | Why forced | Definitions |
|---|---|---|---|
| boxwood | Oblivion only, wide |  | obl:shrubboxwood, obl:shrubboxwoodfa, obl:shrubms14boxwood |
| dbush | Oblivion only, middle | near-twins the recognition measure was chosen on | obl:dbush03, obl:dbush04, obl:dbush08, obl:dbush09, obl:dbush13, obl:dbush15, obl:dbush16 |
| deodar | Oblivion only, middle |  | obl:treedeodar |
| dtree+maniatree | Oblivion only, narrow | near-twins the recognition measure was chosen on | obl:dtree01, obl:dtree01leaves, obl:dtree02, obl:dtree02leaves, obl:dtree04, obl:dtree04leaves, obl:dtree10, obl:dtree10leaves, obl:maniatree01, obl:maniatree02, obl:maniatree03, obl:maniatree04, obl:maniatree05, obl:maniatree06, obl:maniatree08, obl:maniatree09 |
| elderberry | Oblivion only, wide |  | obl:shrubelderberry, obl:shrubgenericelderberryfa, obl:shrubgenericelderberrysu |
| englishholly | Oblivion only, wide |  | obl:shrubenglishholly, obl:shrubenglishhollysnow, obl:treeenglishholly01 |
| englishoak+sugarmaple | Oblivion and Fallout, narrow |  | obl:treeenglishoakforest01fa, obl:treeenglishoakforest01su, obl:treeenglishoakforestfa, obl:treeenglishoakforestsu, obl:treeenglishoakfreesu, obl:treeenglishoaksaplingfa, obl:treeenglishoaksaplingsu, obl:treeenglishoakunique01su, obl:treeenglishoakyoungfa, obl:treeenglishoakyoungsu, obl:treesugarmapleforest01fa, obl:treesugarmapleforest01su, obl:treesugarmapleforestfa, obl:treesugarmapleforestsu, obl:treesugarmaplefreesu, obl:treesugarmaplesaplingfa, obl:treesugarmaplesaplingsu, obl:treesugarmapleyoungfa, obl:treesugarmapleyoungsu, fo3:sugarmaple01, fnv:sugarmaple01 (unused) |
| euonymus | Oblivion and Fallout, wide |  | obl:shrubeuonymussnow, obl:shrubeuonymussu, fo3:euonymusbush01, fnv:euonymusbush01 |
| forsythia | Oblivion only, middle |  | obl:shrubforsythiasu |
| ginkgo | Oblivion only, wide |  | obl:treecpginkgo, obl:treeginkgo |
| hydrangea | Oblivion only, wide |  | obl:shrubhydrangeabluesu |
| japanesemaple | Oblivion only, narrow |  | obl:treejapanesemaple |
| juniper | Oblivion only, narrow |  | obl:treejuniper01 |
| kvatch | Oblivion only, middle | Phase 2 species | obl:treekvatchburnt |
| maniabush | Oblivion only, middle |  | obl:maniabush01, obl:maniabush02, obl:maniabush03 |
| oasiselm | Fallout only, middle |  | fo3:oasiselm01, fo3:oasiselm02, fnv:oasiselm01 (unused), fnv:oasiselm02 (unused) |
| scotchpine | Oblivion only, narrow |  | obl:treescotchpineforest, obl:treescotchpineforestsnow |
| seabuckthorn | Oblivion only, wide |  | obl:shrubseabuckthornsu |
| wastelandshrub | Fallout only, wide | Phase 2 species | fo3:wastelandshrub01 |
| weepingwillow | Oblivion only, middle |  | obl:treeweepingwillowsu |
| whiteoak | Fallout only, narrow | Phase 2 species | fo3:whiteoak01, fnv:whiteoak01 |
| whitepine | Oblivion only, narrow | Phase 2 species | obl:treewhitepineforest, obl:treewhitepineforest01, obl:treewhitepineforest01fa, obl:treewhitepineforestfa, obl:treewhitepinefree, obl:treewhitepinesnow, obl:treewhitepineyoung, obl:treewhitepineyoungfa |
| yew | Oblivion only, wide |  | obl:treeyewforest |

## Held out

`(unused)`: no `TREE` record names the definition. It follows its group and
is not counted.

| Group | Stratum | Why forced | Definitions |
|---|---|---|---|
| azalea | Oblivion only, wide |  | obl:shrubazaleafa, obl:shrubazaleapinksu, obl:shrubazaleasu |
| blacklocust | Oblivion only, middle |  | obl:treeblacklocust |
| buckthorn | Oblivion only, wide |  | obl:shrubgenericbuckthornfa, obl:shrubgenericbuckthornsu |
| camoranparadise | Oblivion only, middle |  | obl:shrubcamoranparadise01, obl:treecamoranparadise01, obl:treecamoranparadise02, obl:treecamoranparadise04 |
| canvas+willowoak | Oblivion only, narrow |  | obl:treems14canvasfreesu, obl:treems14willowoakforest01su, obl:treems14willowoakforestsu, obl:treems14willowoakfreesu, obl:treems14willowoakyoungsu, obl:treewillowoakforest01su, obl:treewillowoakforestsu, obl:treewillowoakfreesu, obl:treewillowoakyoungsu |
| cottonwood | Oblivion only, wide |  | obl:treecottonwoodsu |
| daphne | Oblivion only, wide |  | obl:shrubdaphnesu, obl:shrubgenericdaphnefa, obl:shrubgenericdaphnesu |
| dead | Oblivion only, middle |  | obl:shrubdeadbush |
| dogwood | Oblivion only, middle |  | obl:treedogwoodsu |
| easthemlock | Oblivion only, narrow |  | obl:treeeasthemlock, obl:treeeasthemlockfa, obl:treeeasthemlocksnow |
| greypoplar | Oblivion only, narrow |  | obl:treegreypoplarforestsu |
| inkberry | Oblivion only, wide |  | obl:shrubgenericinkberryfa, obl:shrubgenericinkberrysu, obl:shrubinkberrysu |
| ironwood | Oblivion only, middle |  | obl:treeironwoodsu, obl:treeironwoodwi |
| japhoneysuckle | Oblivion only, middle |  | obl:shrubjaphoneysucklesu |
| mugopine | Oblivion only, middle |  | obl:shrubmugopine, obl:shrubmugopinefa |
| oasistreetop | Fallout only, narrow |  | fo3:oasistreetop01 (unused), fnv:oasistreetop01 (unused) |
| pine | Fallout only, narrow |  | fo3:pine01, fnv:pine01 (unused) |
| quakingaspen | Oblivion only, narrow |  | obl:treequakingaspenforest01fa, obl:treequakingaspenforest01su, obl:treequakingaspenforestfa, obl:treequakingaspenforestsu, obl:treequakingaspenfreesu, obl:treequakingaspenyoungfa, obl:treequakingaspenyoungsu |
| redwood | Oblivion only, narrow |  | obl:treeredwoodlarge, obl:treeredwoodsmall |
| rhododendron | Oblivion only, middle |  | obl:shrubrhododendronsu |
| silverbirch | Oblivion only, narrow |  | obl:treesilverbirchforest01fa, obl:treesilverbirchforest01su, obl:treesilverbirchforestfa, obl:treesilverbirchforestsu, obl:treesilverbirchfreesu, obl:treesilverbirchyoungfa, obl:treesilverbirchyoungsu |
| snowgum | Oblivion only, middle |  | obl:treecpsnowgum, obl:treesnowgumfree |
| swampcypress | Oblivion only, narrow |  | obl:treecpswampcypressforest01, obl:treeswampcypressforest, obl:treeswampcypressforestfg08 |
| sycamore | Oblivion and Fallout, narrow |  | obl:treegcsycamoresu, fo3:sycamore01, fnv:sycamore01 (unused) |
| vinemaple | Oblivion only, wide |  | obl:shrubvinemaplesnow, obl:shrubvinemaplesu |
| wastelandundergrowth | Fallout only, wide |  | fo3:wastelandundergrowth01 |

## What this split cannot undo

Before it was drawn, every reference image, held-out ones included, had been used: the
framing rule, the outline statistics, the choice of the spread measure and its pair classes were
computed over all of them, they were all looked at on one contact sheet, and this split's shape
strata come from them. No generator reading or constant has been chosen yet; from approval
on, held-out groups are not used to choose one.

This is the third draw, all with one salt and before any generator existed. The first
balanced by definition files, unused ones included, so its totals did not describe the
models that are scored. The second balanced by named models. It held out no species that
only Fallout games name, so the owner chose, before this draw was run, to balance those
species separately. That rule was changed after its outcome had been seen.
