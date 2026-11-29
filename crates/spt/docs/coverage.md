# SpeedTree `.spt` coverage

**Generated** by `crates/spt/examples/spt_census.rs`; do not edit. The command is in
that file's header. Method and provenance: `crates/spt/src/recon/coverage.rs`.

## Corpus

| Archive | `.spt` files |
|---|---:|
| `Oblivion/Data/Oblivion - Meshes.bsa` | 113 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa` | 26 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa` | 10 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa` | 10 |

## Walk coverage

| Game | Corpus files | Walked to the end | Walk coverage |
|---|---:|---:|---:|
| Oblivion | 139 | 139 | 100.0 % |
| Fallout 3 | 10 | 10 | 100.0 % |
| Fallout: New Vegas | 10 | 10 | 100.0 % |

## Tags by state, per game and family

Unwalked is `?` where a walk stopped: the number of tags past a stop is unknown.
Parameter coverage is Consumed ÷ tags present, with the Provisional share beside it.

### Oblivion

| Family | Tags present | Consumed | Provisional | Decoded | Raw | Unwalked | Parameter coverage |
|---|---:|---:|---:|---:|---:|---:|---|
| 1. bark and leaf texture paths | 604 | 0 | 139 | 0 | 465 | 0 | 0.0 % (Provisional 23.0 %) |
| 2. seeds, size and level count | 4512 | 278 | 417 | 3400 | 417 | 0 | 6.2 % (Provisional 9.2 %) |
| 3. leaf placement and lighting | 4784 | 0 | 1395 | 0 | 3389 | 0 | 0.0 % (Provisional 29.2 %) |
| 4. per-level branch settings | 9720 | 0 | 6555 | 1914 | 1251 | 0 | 0.0 % (Provisional 67.4 %) |
| 5. materials and lighting | 1390 | 0 | 0 | 278 | 1112 | 0 | 0.0 % (Provisional 0.0 %) |
| 6. detail levels | 2085 | 0 | 0 | 556 | 1529 | 0 | 0.0 % (Provisional 0.0 %) |
| 7. texture-coordinate quads | 695 | 0 | 278 | 278 | 139 | 0 | 0.0 % (Provisional 40.0 %) |
| 8. wind weighting and collision | 453 | 0 | 0 | 296 | 157 | 0 | 0.0 % (Provisional 0.0 %) |
| 9. frond settings (13000s) | 1946 | 0 | 139 | 417 | 1390 | 0 | 0.0 % (Provisional 7.1 %) |
| 10. 14000 and up | 11601 | 0 | 2470 | 1668 | 7463 | 0 | 0.0 % (Provisional 21.3 %) |
| 11. unnamed block (5000s) | 973 | 0 | 0 | 0 | 973 | 0 | 0.0 % (Provisional 0.0 %) |
| **All** | 38763 | 278 | 11393 | 8807 | 18285 | 0 | 0.7 % (Provisional 29.4 %) |

### Fallout 3

| Family | Tags present | Consumed | Provisional | Decoded | Raw | Unwalked | Parameter coverage |
|---|---:|---:|---:|---:|---:|---:|---|
| 1. bark and leaf texture paths | 41 | 0 | 10 | 0 | 31 | 0 | 0.0 % (Provisional 24.4 %) |
| 2. seeds, size and level count | 324 | 20 | 30 | 244 | 30 | 0 | 6.2 % (Provisional 9.3 %) |
| 3. leaf placement and lighting | 327 | 0 | 93 | 0 | 234 | 0 | 0.0 % (Provisional 28.4 %) |
| 4. per-level branch settings | 738 | 0 | 506 | 142 | 90 | 0 | 0.0 % (Provisional 68.6 %) |
| 5. materials and lighting | 100 | 0 | 0 | 20 | 80 | 0 | 0.0 % (Provisional 0.0 %) |
| 6. detail levels | 150 | 0 | 0 | 40 | 110 | 0 | 0.0 % (Provisional 0.0 %) |
| 7. texture-coordinate quads | 50 | 0 | 20 | 20 | 10 | 0 | 0.0 % (Provisional 40.0 %) |
| 8. wind weighting and collision | 36 | 0 | 0 | 22 | 14 | 0 | 0.0 % (Provisional 0.0 %) |
| 9. frond settings (13000s) | 140 | 0 | 10 | 30 | 100 | 0 | 0.0 % (Provisional 7.1 %) |
| 10. 14000 and up | 863 | 0 | 182 | 120 | 561 | 0 | 0.0 % (Provisional 21.1 %) |
| 11. unnamed block (5000s) | 70 | 0 | 0 | 0 | 70 | 0 | 0.0 % (Provisional 0.0 %) |
| **All** | 2839 | 20 | 851 | 638 | 1330 | 0 | 0.7 % (Provisional 30.0 %) |

### Fallout: New Vegas

| Family | Tags present | Consumed | Provisional | Decoded | Raw | Unwalked | Parameter coverage |
|---|---:|---:|---:|---:|---:|---:|---|
| 1. bark and leaf texture paths | 41 | 0 | 10 | 0 | 31 | 0 | 0.0 % (Provisional 24.4 %) |
| 2. seeds, size and level count | 324 | 20 | 30 | 244 | 30 | 0 | 6.2 % (Provisional 9.3 %) |
| 3. leaf placement and lighting | 327 | 0 | 93 | 0 | 234 | 0 | 0.0 % (Provisional 28.4 %) |
| 4. per-level branch settings | 738 | 0 | 506 | 142 | 90 | 0 | 0.0 % (Provisional 68.6 %) |
| 5. materials and lighting | 100 | 0 | 0 | 20 | 80 | 0 | 0.0 % (Provisional 0.0 %) |
| 6. detail levels | 150 | 0 | 0 | 40 | 110 | 0 | 0.0 % (Provisional 0.0 %) |
| 7. texture-coordinate quads | 50 | 0 | 20 | 20 | 10 | 0 | 0.0 % (Provisional 40.0 %) |
| 8. wind weighting and collision | 36 | 0 | 0 | 22 | 14 | 0 | 0.0 % (Provisional 0.0 %) |
| 9. frond settings (13000s) | 140 | 0 | 10 | 30 | 100 | 0 | 0.0 % (Provisional 7.1 %) |
| 10. 14000 and up | 863 | 0 | 182 | 120 | 561 | 0 | 0.0 % (Provisional 21.1 %) |
| 11. unnamed block (5000s) | 70 | 0 | 0 | 0 | 70 | 0 | 0.0 % (Provisional 0.0 %) |
| **All** | 2839 | 20 | 851 | 638 | 1330 | 0 | 0.7 % (Provisional 30.0 %) |

## Parameters the generator reads

Every name came from a lead (`crates/spt/src/names.rs`). A Consumed name was then verified, by the
evidence shown; a Provisional one is read but not verified.

| Tag | Name | Name source | State | Evidence |
|---:|---|---|---|---|
| 1006 | number of leaf texture maps | spttools lead | Consumed | structural (LeafMapCount) |
| 1014 | number of levels | spttools lead | Consumed | structural (LevelCount) |
| 2000 | trunk and branch texture | spttools lead | Provisional |  |
| 2005 | main seed | spttools lead | Provisional |  |
| 2006 | size | spttools lead | Provisional |  |
| 2007 | size variance | spttools lead | Provisional |  |
| 4002 | leaf orientation variance | spttools lead | Provisional |  |
| 4004 | leaf texture origin | spttools lead | Provisional |  |
| 4005 | leaf card size / 100 | spttools lead | Provisional |  |
| 6000 | disturbance curve | spttools lead | Provisional |  |
| 6001 | gravity curve | spttools lead | Provisional |  |
| 6004 | length curve (leaf block: placement distance) | spttools lead | Provisional |  |
| 6005 | radius curve | spttools lead | Provisional |  |
| 6006 | radius profile curve | spttools lead | Provisional |  |
| 6007 | start angle curve | spttools lead | Provisional |  |
| 6008 | cross-section segments | spttools lead | Provisional |  |
| 6009 | length segments | spttools lead | Provisional |  |
| 6010 | next level: first generation point | spttools lead | Provisional |  |
| 6011 | next level: last generation point | spttools lead | Provisional |  |
| 6012 | next level: frequency | spttools lead | Provisional |  |
| 6013 | bark U tiling | spttools lead | Provisional |  |
| 6014 | bark V tiling | spttools lead | Provisional |  |
| 6015 | bark U absolute | spttools lead | Provisional |  |
| 6016 | bark V absolute | spttools lead | Provisional |  |
| 6017 | gravity profile curve | spttools lead | Provisional |  |
| 10002 | leaf texture quads | spttools lead | Provisional |  |
| 10004 | frond texture quads | spttools lead | Provisional |  |
| 13007 | fronds enabled | spttools lead | Provisional |  |
| 14002 | frond texture of one frond map | spttools lead | Provisional |  |
| 15002 | random bark V offset | spttools lead | Provisional |  |
| 15003 | bark twist | spttools lead | Provisional |  |
| 16003 | flare count | spttools lead | Provisional |  |
| 16004 | flare balance | spttools lead | Provisional |  |
| 16005 | flare radial influence | spttools lead | Provisional |  |
| 16006 | flare radial influence variance | spttools lead | Provisional |  |
| 16007 | flare radial exponent | spttools lead | Provisional |  |
| 16008 | flare radial distance | spttools lead | Provisional |  |
| 16009 | flare radial distance variance | spttools lead | Provisional |  |
| 16010 | flare length distance | spttools lead | Provisional |  |
| 16011 | flare length distance variance | spttools lead | Provisional |  |
| 16012 | flare length exponent | spttools lead | Provisional |  |
| 16013 | flare seed | spttools lead | Provisional |  |

## Why each Decoded tag is not read

| Reason | Distinct tags | Occurrences |
|---|---:|---:|
| section marker: it carries no value | 40 | 7726 |
| curve, parsed into control points: the generator does not read it (wind bending, or the frond profile) | 9 | 2357 |

## Per file

Each cell is Consumed/Provisional/Decoded/Raw/Unwalked for one family, numbered as above;
`-` is a family the file has no tag of.

| File | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubazaleafa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubazaleapinksu.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubazaleasu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubboxwood.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubboxwoodfa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubcamoranparadise01.spt` | 0/1/0/2/0 | 2/3/20/3/0 | 0/6/0/19/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubdaphnesu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/3/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubdeadbush.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/52/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubelderberry.spt` | 0/1/0/4/0 | 2/3/24/3/0 | 0/12/0/27/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubenglishholly.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubenglishhollysnow.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubeuonymussnow.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubeuonymussu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubforsythiasu.spt` | 0/1/0/2/0 | 2/3/20/3/0 | 0/6/0/19/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericbuckthornfa.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericbuckthornsu.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericdaphnefa.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/3/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericdaphnesu.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/3/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericelderberryfa.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericelderberrysu.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericinkberryfa.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericinkberrysu.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubhydrangeabluesu.spt` | 0/1/0/5/0 | 2/3/28/3/0 | 0/15/0/31/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/3/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubinkberrysu.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubjaphoneysucklesu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/3/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubms14boxwood.spt` | 0/1/0/2/0 | 2/3/20/3/0 | 0/6/0/19/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubmugopine.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubmugopinefa.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubrhododendronsu.spt` | 0/1/0/5/0 | 2/3/28/3/0 | 0/15/0/31/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/3/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubseabuckthornsu.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubvinemaplesnow.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/3/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubvinemaplesu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/3/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeblacklocust.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecamoranparadise01.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecamoranparadise02.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecamoranparadise04.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecottonwoodsu.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecpginkgo.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecpsnowgum.spt` | 0/1/0/5/0 | 2/3/28/3/0 | 0/15/0/31/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecpswampcypressforest01.spt` | 0/1/0/4/0 | 2/3/24/3/0 | 0/12/0/27/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treedeodar.spt` | 0/1/0/4/0 | 2/3/24/3/0 | 0/12/0/27/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treedogwoodsu.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/3/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeeasthemlock.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeeasthemlockfa.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeeasthemlocksnow.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishholly01.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakforest01fa.spt` | 0/1/0/4/0 | 2/3/28/3/0 | 0/12/0/27/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakforest01su.spt` | 0/1/0/4/0 | 2/3/28/3/0 | 0/12/0/27/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakforestfa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakforestsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakfreesu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoaksaplingfa.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoaksaplingsu.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakunique01su.spt` | 0/1/0/6/0 | 2/3/32/3/0 | 0/18/0/35/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakyoungfa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakyoungsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treegcsycamoresu.spt` | 0/1/0/4/0 | 2/3/28/3/0 | 0/12/0/27/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeginkgo.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treegreypoplarforestsu.spt` | 0/1/0/2/0 | 2/3/24/3/0 | 0/6/0/19/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeironwoodsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeironwoodwi.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treejapanesemaple.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treejuniper01.spt` | 0/1/0/4/0 | 2/3/24/3/0 | 0/12/0/27/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treekvatchburnt.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/52/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treems14canvasfreesu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treems14willowoakforest01su.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treems14willowoakforestsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treems14willowoakfreesu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treems14willowoakyoungsu.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenforest01fa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenforest01su.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenforestfa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenforestsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenfreesu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenyoungfa.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenyoungsu.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeredwoodlarge.spt` | 0/1/0/4/0 | 2/3/24/3/0 | 0/12/0/27/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeredwoodsmall.spt` | 0/1/0/4/0 | 2/3/24/3/0 | 0/12/0/27/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treescotchpineforest.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treescotchpineforestsnow.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchforest01fa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchforest01su.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchforestfa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchforestsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchfreesu.spt` | 0/1/0/4/0 | 2/3/28/3/0 | 0/12/0/27/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchyoungfa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchyoungsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesnowgumfree.spt` | 0/1/0/5/0 | 2/3/28/3/0 | 0/15/0/31/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleforest01fa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleforest01su.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleforestfa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleforestsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmaplefreesu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmaplesaplingfa.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmaplesaplingsu.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleyoungfa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleyoungsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeswampcypressforest.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeswampcypressforestfg08.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeweepingwillowsu.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineforest.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineforest01.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineforest01fa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineforestfa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepinefree.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepinesnow.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineyoung.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineyoungfa.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewillowoakforest01su.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewillowoakforestsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewillowoakfreesu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewillowoakyoungsu.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeyewforest.spt` | 0/1/0/3/0 | 2/3/22/3/0 | 0/9/0/23/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush03.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush04.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush08.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush09.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush13.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush15.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush16.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree01.spt` | 0/1/0/1/0 | 2/3/20/3/0 | 0/3/0/15/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree01leaves.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree02.spt` | 0/1/0/0/0 | 2/3/18/3/0 | 0/0/0/11/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree02leaves.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree04.spt` | 0/1/0/1/0 | 2/3/20/3/0 | 0/3/0/15/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree04leaves.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree10.spt` | 0/1/0/1/0 | 2/3/20/3/0 | 0/3/0/15/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree10leaves.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniabush01.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniabush02.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniabush03.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree01.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree02.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree03.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree04.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree05.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree06.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree08.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree09.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\euonymusbush01.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\oasiselm01.spt` | 0/1/0/4/0 | 2/3/28/3/0 | 0/12/0/27/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\oasiselm02.spt` | 0/1/0/4/0 | 2/3/28/3/0 | 0/12/0/27/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\oasistreetop01.spt` | 0/1/0/4/0 | 2/3/28/3/0 | 0/12/0/27/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\pine01.spt` | 0/1/0/2/0 | 2/3/20/3/0 | 0/6/0/19/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\sugarmaple01.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\sycamore01.spt` | 0/1/0/2/0 | 2/3/20/3/0 | 0/6/0/19/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\wastelandshrub01.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\wastelandundergrowth01.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\whiteoak01.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/5/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\euonymusbush01.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\oasiselm01.spt` | 0/1/0/4/0 | 2/3/28/3/0 | 0/12/0/27/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\oasiselm02.spt` | 0/1/0/4/0 | 2/3/28/3/0 | 0/12/0/27/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\oasistreetop01.spt` | 0/1/0/4/0 | 2/3/28/3/0 | 0/12/0/27/0 | 0/65/16/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/20/12/66/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\pine01.spt` | 0/1/0/2/0 | 2/3/20/3/0 | 0/6/0/19/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\sugarmaple01.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\sycamore01.spt` | 0/1/0/2/0 | 2/3/20/3/0 | 0/6/0/19/0 | 0/33/12/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/16/12/44/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\wastelandshrub01.spt` | 0/1/0/4/0 | 2/3/26/3/0 | 0/12/0/27/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\wastelandundergrowth01.spt` | 0/1/0/2/0 | 2/3/22/3/0 | 0/6/0/19/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/2/1/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\whiteoak01.spt` | 0/1/0/3/0 | 2/3/24/3/0 | 0/9/0/23/0 | 0/49/14/9/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/2/2/1/0 | 0/0/4/5/0 | 0/1/3/10/0 | 0/18/12/55/0 | 0/0/0/7/0 |

## Variant outcomes

One variant per `TREE` record and seed (the record's `SNAM` values, or the definition's
main seed without any). Outcomes are those of the TREE PRD §3. A model counts toward
generation coverage only when every variant of every record naming it is Generated. Nothing
here judges a shape: the per-tree checks are in the [comparison report](comparison.md).

| Game | Set | Models | Variants | Generated | Partial | Fallback | Models all Generated |
|---|---|---:|---:|---:|---:|---:|---:|
| Oblivion | tuning | 77 | 201 | 180 | 0 | 21 | 60 |
| Oblivion | held out | 62 | 170 | 146 | 0 | 24 | 48 |
| Fallout 3 | tuning | 6 | 10 | 7 | 0 | 3 | 3 |
| Fallout 3 | held out | 3 | 3 | 3 | 0 | 0 | 3 |
| Fallout: New Vegas | tuning | 3 | 7 | 6 | 0 | 1 | 2 |
| Fallout: New Vegas | held out | 0 | 0 | 0 | 0 | 0 | 0 |

### Tuning-set variants

| Game | `TREE` | Model | Seeds | Outcome | Why not Generated | Left out |
|---|---|---|---|---|---|---|
| Oblivion | DBush03 | `dbush03` | 301409 | Generated |  |  |
| Oblivion | Dbush04 | `dbush04` | 498620 | Generated |  |  |
| Oblivion | Dbush08 | `dbush08` | 298233 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | Dbush09 | `dbush09` | 981559 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | Dbush15 | `dbush15` | 942163 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | DementiaTree01 | `dtree01` | 581987 | Generated |  |  |
| Oblivion | DementiaTree01L | `dtree01leaves` | 581987 | Generated |  |  |
| Oblivion | DementiaTree02 | `dtree02` | 661279 | Generated |  |  |
| Oblivion | DementiaTree02L | `dtree02leaves` | 661279 | Generated |  |  |
| Oblivion | DementiaTree04 | `dtree04` | 847784 | Generated |  |  |
| Oblivion | DementiaTree04L | `dtree04leaves` | 847784 | Generated |  |  |
| Oblivion | DementiaTree10 | `dtree10` | 590014 | Generated |  |  |
| Oblivion | DementiaTree10L | `dtree10leaves` | 590014 | Generated |  |  |
| Oblivion | ManiaBush01 | `maniabush01` | 301409 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | ManiaBush02 | `maniabush02` | 301409 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | ManiaBush03 | `maniabush03` | 813409 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | ManiaTree01 | `maniatree01` | 474830 | Generated |  |  |
| Oblivion | ManiaTree02 | `maniatree02` | 301409 | Generated |  |  |
| Oblivion | ManiaTree03 | `maniatree03` | 301409 | Generated |  |  |
| Oblivion | ManiaTree04 | `maniatree04` | 301409 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | ManiaTree05 | `maniatree05` | 900975 | Generated |  |  |
| Oblivion | ManiaTree06 | `maniatree06` | 232439 | Generated |  |  |
| Oblivion | ManiaTree08 | `maniatree08` | 301409 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | ManiaTree09 | `maniatree09` | 476427 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | Mbush13 | `dbush13` | 158037 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | Mbush16 | `dbush16` | 985926 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | ShrubBoxwood | `shrubboxwood` | 171677, 301409, 375069, 709258, 73585 | Generated |  |  |
| Oblivion | ShrubBoxwoodFA | `shrubboxwoodfa` | 171677, 301409, 375069, 709258, 73585 | Generated |  |  |
| Oblivion | ShrubElderberry | `shrubelderberry` | 322725 | Generated |  |  |
| Oblivion | ShrubEnglishHolly | `shrubenglishholly` | 123959, 278471, 461806, 462864, 765734 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | ShrubEnglishHollySnow | `shrubenglishhollysnow` | 322725 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | ShrubEuonymusSU | `shrubeuonymussu` | 66540, 738470, 776265, 849053, 911301 | Generated |  |  |
| Oblivion | ShrubEuonymusSnow | `shrubeuonymussnow` | 776265 | Generated |  |  |
| Oblivion | ShrubForsythiaSU | `shrubforsythiasu` | 301409 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | ShrubGenericElderberryFA | `shrubgenericelderberryfa` | 322725 | Generated |  |  |
| Oblivion | ShrubGenericElderberrySU | `shrubgenericelderberrysu` | 322725 | Generated |  |  |
| Oblivion | ShrubHydrangeaBlueSU | `shrubhydrangeabluesu` | 360018 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | ShrubMS14Boxwood | `shrubms14boxwood` | 301409 | Generated |  |  |
| Oblivion | ShrubSeaBuckthornSU | `shrubseabuckthornsu` | 322725 | Generated |  |  |
| Oblivion | TestToddTree02 | `treesugarmapleforestsu` | 653174 | Generated |  |  |
| Oblivion | TreeCPGinkgo | `treecpginkgo` | 552389 | Generated |  |  |
| Oblivion | TreeDeodar | `treedeodar` | 293247, 387418, 552389, 588007, 713028, 723835, 773253 | Generated |  |  |
| Oblivion | TreeEnglishHolly01 | `treeenglishholly01` | 134306, 20137, 427823, 451966, 477512 | Generated |  |  |
| Oblivion | TreeEnglishOakForest01FA | `treeenglishoakforest01fa` | 137303, 299422, 636017, 907229, 987961 | Generated |  |  |
| Oblivion | TreeEnglishOakForest01SU | `treeenglishoakforest01su` | 137303, 299422, 636017, 907229, 987961 | Generated |  |  |
| Oblivion | TreeEnglishOakForestFA | `treeenglishoakforestfa` | 231828, 267331, 334955, 369683, 375296 | Generated |  |  |
| Oblivion | TreeEnglishOakForestSU | `treeenglishoakforestsu` | 231828, 267331, 334955, 369683, 375296 | Generated |  |  |
| Oblivion | TreeEnglishOakFreeSU | `treeenglishoakfreesu` | 400326, 402502, 57640, 597804 | Generated |  |  |
| Oblivion | TreeEnglishOakSaplingFA | `treeenglishoaksaplingfa` | 200093 | Generated |  |  |
| Oblivion | TreeEnglishOakSaplingSU | `treeenglishoaksaplingsu` | 200093 | Generated |  |  |
| Oblivion | TreeEnglishOakUnique01SU | `treeenglishoakunique01su` | 645082 | Fallback | over the Triangles budget of 20000 |  |
| Oblivion | TreeEnglishOakYoungFA | `treeenglishoakyoungfa` | 200093, 578666, 598650, 634912, 653062 | Generated |  |  |
| Oblivion | TreeEnglishOakYoungSU | `treeenglishoakyoungsu` | 200093, 578666, 598650, 634912, 653062 | Generated |  |  |
| Oblivion | TreeGinkgo | `treeginkgo` | 552389 | Generated |  |  |
| Oblivion | TreeJapaneseMaple | `treejapanesemaple` | 5644 | Generated |  |  |
| Oblivion | TreeJuniper01 | `treejuniper01` | 953971 | Generated |  |  |
| Oblivion | TreeKvatchBurnt | `treekvatchburnt` | 130719, 266237, 611559, 641282, 978690 | Generated |  |  |
| Oblivion | TreeScotchPineForest | `treescotchpineforest` | 158398, 206815, 411382, 473450, 720514, 953971 | Generated |  |  |
| Oblivion | TreeScotchPineForestSnow | `treescotchpineforestsnow` | 265602, 499090, 605056, 953971 | Generated |  |  |
| Oblivion | TreeSugarMapleForest01FA | `treesugarmapleforest01fa` | 106500, 222522, 247528, 774369, 891289 | Generated |  |  |
| Oblivion | TreeSugarMapleForest01SU | `treesugarmapleforest01su` | 106500, 222522, 247528, 774369, 891289 | Generated |  |  |
| Oblivion | TreeSugarMapleForestFA | `treesugarmapleforestfa` | 22275, 482286, 653174, 947645, 989712 | Generated |  |  |
| Oblivion | TreeSugarMapleForestSU | `treesugarmapleforestsu` | 22275, 482286, 653174, 947645, 989712 | Generated |  |  |
| Oblivion | TreeSugarMapleFreeSU | `treesugarmaplefreesu` | 106304, 205930, 297730, 5644, 568860 | Generated |  |  |
| Oblivion | TreeSugarMapleSaplingFA | `treesugarmaplesaplingfa` | 200093 | Generated |  |  |
| Oblivion | TreeSugarMapleSaplingSU | `treesugarmaplesaplingsu` | 200093 | Generated |  |  |
| Oblivion | TreeSugarMapleYoungFA | `treesugarmapleyoungfa` | 209219, 247528, 643565, 771749, 853499 | Generated |  |  |
| Oblivion | TreeSugarMapleYoungSU | `treesugarmapleyoungsu` | 209219, 247528, 643565, 771749, 853499 | Generated |  |  |
| Oblivion | TreeWeepingWillowSU | `treeweepingwillowsu` | 216980 | Generated |  |  |
| Oblivion | TreeWhitePineForest | `treewhitepineforest` | 648537, 890956, 953971, 971981 | Generated |  |  |
| Oblivion | TreeWhitePineForest01 | `treewhitepineforest01` | 375264, 544677, 555138, 640788, 953971 | Generated |  |  |
| Oblivion | TreeWhitePineForest01FA | `treewhitepineforest01fa` | 375264, 544677, 555138, 640788, 953971 | Generated |  |  |
| Oblivion | TreeWhitePineForestFA | `treewhitepineforestfa` | 405143, 648537, 890956, 953971, 971981 | Generated |  |  |
| Oblivion | TreeWhitePineFree | `treewhitepinefree` | 374449, 503926, 576944, 596496, 777362 | Generated |  |  |
| Oblivion | TreeWhitePineSnow | `treewhitepinesnow` | 648537, 890956, 953971, 971981 | Generated |  |  |
| Oblivion | TreeWhitePineYoung | `treewhitepineyoung` | 341422, 349531, 459423, 479062, 953971 | Generated |  |  |
| Oblivion | TreeWhitePineYoungFA | `treewhitepineyoungfa` | 341422, 349531, 459423, 479062, 953971 | Generated |  |  |
| Oblivion | TreeYewForest | `treeyewforest` | 737791 | Fallback | over the Triangles budget of 20000 |  |
| Fallout 3 | EuonymusBush01 | `euonymusbush01` | 301409 | Fallback | over the Triangles budget of 20000 |  |
| Fallout 3 | OasisElm01 | `oasiselm01` | 301409 | Fallback | over the Triangles budget of 20000 |  |
| Fallout 3 | OasisElm02 | `oasiselm02` | 301409 | Fallback | over the Triangles budget of 20000 |  |
| Fallout 3 | SugarMaple01 | `sugarmaple01` | 301409 | Generated |  |  |
| Fallout 3 | WastelandShrub01 | `wastelandshrub01` | 171677 | Generated |  |  |
| Fallout 3 | WhiteOak01 | `whiteoak01` | 301409, 363767, 554776, 603335, 844198 | Generated |  |  |
| Fallout: New Vegas | EuonymusBush01 | `euonymusbush01` | 301409 | Fallback | over the Triangles budget of 20000 |  |
| Fallout: New Vegas | WastelandShrub01 | `wastelandshrub01` | 171677 | Generated |  |  |
| Fallout: New Vegas | WhiteOak01 | `whiteoak01` | 301409, 363767, 554776, 603335, 844198 | Generated |  |  |

### Held-out variants

Only counted above. `--name-held-out` lists each with its reason; using one held-out
model's result to change the generator moves its group to the tuning set (TREE-VER-013).
