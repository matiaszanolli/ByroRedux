# SpeedTree `.spt` parameter coverage

**Generated** by `crates/spt/examples/spt_census.rs`; do not edit. The command is in
that file's header. Method and provenance: `crates/spt/src/recon/coverage.rs`.

## Corpus

| Archive | `.spt` files |
|---|---:|
| `Fallout New Vegas/Data/Fallout - Meshes.bsa` | 10 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa` | 10 |
| `Oblivion/Data/Oblivion - Meshes.bsa` | 113 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa` | 26 |

## Walk coverage

| Game | Corpus files | Walked to the end | Walk coverage |
|---|---:|---:|---:|
| Fallout New Vegas | 10 | 10 | 100.0 % |
| Fallout 3 goty | 10 | 10 | 100.0 % |
| Oblivion | 139 | 139 | 100.0 % |

## Tags by state, per game and family

Unwalked is `?` where a walk stopped: the number of tags past a stop is unknown.
Parameter coverage is Consumed ÷ tags present, with the Provisional share beside it.

### Fallout New Vegas

| Family | Tags present | Consumed | Provisional | Decoded | Raw | Unwalked | Parameter coverage |
|---|---:|---:|---:|---:|---:|---:|---|
| 1. bark and leaf texture paths | 41 | 0 | 0 | 0 | 41 | 0 | 0.0 % (Provisional 0.0 %) |
| 2. seeds, size and level count | 324 | 0 | 0 | 254 | 70 | 0 | 0.0 % (Provisional 0.0 %) |
| 3. leaf placement and lighting | 327 | 0 | 0 | 0 | 327 | 0 | 0.0 % (Provisional 0.0 %) |
| 4. per-level branch settings | 738 | 0 | 0 | 462 | 276 | 0 | 0.0 % (Provisional 0.0 %) |
| 5. materials and lighting | 100 | 0 | 0 | 20 | 80 | 0 | 0.0 % (Provisional 0.0 %) |
| 6. detail levels | 150 | 0 | 0 | 40 | 110 | 0 | 0.0 % (Provisional 0.0 %) |
| 7. texture-coordinate quads | 50 | 0 | 0 | 20 | 30 | 0 | 0.0 % (Provisional 0.0 %) |
| 8. wind weighting and collision | 36 | 0 | 0 | 22 | 14 | 0 | 0.0 % (Provisional 0.0 %) |
| 9. frond settings (13000s) | 140 | 0 | 0 | 30 | 110 | 0 | 0.0 % (Provisional 0.0 %) |
| 10. 14000 and up | 863 | 0 | 0 | 120 | 743 | 0 | 0.0 % (Provisional 0.0 %) |
| 11. unnamed block (5000s) | 70 | 0 | 0 | 0 | 70 | 0 | 0.0 % (Provisional 0.0 %) |
| **All** | 2839 | 0 | 0 | 968 | 1871 | 0 | 0.0 % (Provisional 0.0 %) |

### Fallout 3 goty

| Family | Tags present | Consumed | Provisional | Decoded | Raw | Unwalked | Parameter coverage |
|---|---:|---:|---:|---:|---:|---:|---|
| 1. bark and leaf texture paths | 41 | 0 | 0 | 0 | 41 | 0 | 0.0 % (Provisional 0.0 %) |
| 2. seeds, size and level count | 324 | 0 | 0 | 254 | 70 | 0 | 0.0 % (Provisional 0.0 %) |
| 3. leaf placement and lighting | 327 | 0 | 0 | 0 | 327 | 0 | 0.0 % (Provisional 0.0 %) |
| 4. per-level branch settings | 738 | 0 | 0 | 462 | 276 | 0 | 0.0 % (Provisional 0.0 %) |
| 5. materials and lighting | 100 | 0 | 0 | 20 | 80 | 0 | 0.0 % (Provisional 0.0 %) |
| 6. detail levels | 150 | 0 | 0 | 40 | 110 | 0 | 0.0 % (Provisional 0.0 %) |
| 7. texture-coordinate quads | 50 | 0 | 0 | 20 | 30 | 0 | 0.0 % (Provisional 0.0 %) |
| 8. wind weighting and collision | 36 | 0 | 0 | 22 | 14 | 0 | 0.0 % (Provisional 0.0 %) |
| 9. frond settings (13000s) | 140 | 0 | 0 | 30 | 110 | 0 | 0.0 % (Provisional 0.0 %) |
| 10. 14000 and up | 863 | 0 | 0 | 120 | 743 | 0 | 0.0 % (Provisional 0.0 %) |
| 11. unnamed block (5000s) | 70 | 0 | 0 | 0 | 70 | 0 | 0.0 % (Provisional 0.0 %) |
| **All** | 2839 | 0 | 0 | 968 | 1871 | 0 | 0.0 % (Provisional 0.0 %) |

### Oblivion

| Family | Tags present | Consumed | Provisional | Decoded | Raw | Unwalked | Parameter coverage |
|---|---:|---:|---:|---:|---:|---:|---|
| 1. bark and leaf texture paths | 604 | 0 | 0 | 0 | 604 | 0 | 0.0 % (Provisional 0.0 %) |
| 2. seeds, size and level count | 4512 | 0 | 0 | 3539 | 973 | 0 | 0.0 % (Provisional 0.0 %) |
| 3. leaf placement and lighting | 4784 | 0 | 0 | 0 | 4784 | 0 | 0.0 % (Provisional 0.0 %) |
| 4. per-level branch settings | 9720 | 0 | 0 | 6063 | 3657 | 0 | 0.0 % (Provisional 0.0 %) |
| 5. materials and lighting | 1390 | 0 | 0 | 278 | 1112 | 0 | 0.0 % (Provisional 0.0 %) |
| 6. detail levels | 2085 | 0 | 0 | 556 | 1529 | 0 | 0.0 % (Provisional 0.0 %) |
| 7. texture-coordinate quads | 695 | 0 | 0 | 278 | 417 | 0 | 0.0 % (Provisional 0.0 %) |
| 8. wind weighting and collision | 453 | 0 | 0 | 296 | 157 | 0 | 0.0 % (Provisional 0.0 %) |
| 9. frond settings (13000s) | 1946 | 0 | 0 | 417 | 1529 | 0 | 0.0 % (Provisional 0.0 %) |
| 10. 14000 and up | 11601 | 0 | 0 | 1668 | 9933 | 0 | 0.0 % (Provisional 0.0 %) |
| 11. unnamed block (5000s) | 973 | 0 | 0 | 0 | 973 | 0 | 0.0 % (Provisional 0.0 %) |
| **All** | 38763 | 0 | 0 | 13095 | 25668 | 0 | 0.0 % (Provisional 0.0 %) |

## Why each Decoded tag is not read

| Reason | Distinct tags | Occurrences |
|---|---:|---:|
| section marker: it carries no value | 40 | 7726 |
| curve, parsed into control points: no generator yet (Phase 2) | 10 | 5757 |
| level count: the reader groups levels by it; no generator yet (Phase 2) | 1 | 159 |
| generation value of the next level, read as a number: no generator yet (Phase 2) | 3 | 1389 |

## Per file

Each cell is Consumed/Provisional/Decoded/Raw/Unwalked for one family, numbered as above;
`-` is a family the file has no tag of.

| File | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\euonymusbush01.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\oasiselm01.spt` | 0/0/0/5/0 | 0/0/29/7/0 | 0/0/0/39/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\oasiselm02.spt` | 0/0/0/5/0 | 0/0/29/7/0 | 0/0/0/39/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\oasistreetop01.spt` | 0/0/0/5/0 | 0/0/29/7/0 | 0/0/0/39/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\pine01.spt` | 0/0/0/3/0 | 0/0/21/7/0 | 0/0/0/25/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\sugarmaple01.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\sycamore01.spt` | 0/0/0/3/0 | 0/0/21/7/0 | 0/0/0/25/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\wastelandshrub01.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\wastelandundergrowth01.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Fallout New Vegas/Data/Fallout - Meshes.bsa: trees\whiteoak01.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/5/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\euonymusbush01.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\oasiselm01.spt` | 0/0/0/5/0 | 0/0/29/7/0 | 0/0/0/39/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\oasiselm02.spt` | 0/0/0/5/0 | 0/0/29/7/0 | 0/0/0/39/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\oasistreetop01.spt` | 0/0/0/5/0 | 0/0/29/7/0 | 0/0/0/39/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\pine01.spt` | 0/0/0/3/0 | 0/0/21/7/0 | 0/0/0/25/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\sugarmaple01.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\sycamore01.spt` | 0/0/0/3/0 | 0/0/21/7/0 | 0/0/0/25/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\wastelandshrub01.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\wastelandundergrowth01.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Fallout 3 goty/Data/Fallout - Meshes.bsa: trees\whiteoak01.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/5/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubazaleafa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubazaleapinksu.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubazaleasu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubboxwood.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubboxwoodfa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubcamoranparadise01.spt` | 0/0/0/3/0 | 0/0/21/7/0 | 0/0/0/25/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubdaphnesu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/3/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubdeadbush.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/70/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubelderberry.spt` | 0/0/0/5/0 | 0/0/25/7/0 | 0/0/0/39/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubenglishholly.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubenglishhollysnow.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubeuonymussnow.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubeuonymussu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubforsythiasu.spt` | 0/0/0/3/0 | 0/0/21/7/0 | 0/0/0/25/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericbuckthornfa.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericbuckthornsu.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericdaphnefa.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/3/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericdaphnesu.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/3/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericelderberryfa.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericelderberrysu.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericinkberryfa.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubgenericinkberrysu.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubhydrangeabluesu.spt` | 0/0/0/6/0 | 0/0/29/7/0 | 0/0/0/46/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/3/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubinkberrysu.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubjaphoneysucklesu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/3/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubms14boxwood.spt` | 0/0/0/3/0 | 0/0/21/7/0 | 0/0/0/25/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubmugopine.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubmugopinefa.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubrhododendronsu.spt` | 0/0/0/6/0 | 0/0/29/7/0 | 0/0/0/46/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/3/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubseabuckthornsu.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubvinemaplesnow.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/3/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\shrubvinemaplesu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/3/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeblacklocust.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecamoranparadise01.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecamoranparadise02.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecamoranparadise04.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecottonwoodsu.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecpginkgo.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecpsnowgum.spt` | 0/0/0/6/0 | 0/0/29/7/0 | 0/0/0/46/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treecpswampcypressforest01.spt` | 0/0/0/5/0 | 0/0/25/7/0 | 0/0/0/39/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treedeodar.spt` | 0/0/0/5/0 | 0/0/25/7/0 | 0/0/0/39/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treedogwoodsu.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/4/3/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeeasthemlock.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeeasthemlockfa.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeeasthemlocksnow.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishholly01.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakforest01fa.spt` | 0/0/0/5/0 | 0/0/29/7/0 | 0/0/0/39/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakforest01su.spt` | 0/0/0/5/0 | 0/0/29/7/0 | 0/0/0/39/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakforestfa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakforestsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakfreesu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoaksaplingfa.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoaksaplingsu.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakunique01su.spt` | 0/0/0/7/0 | 0/0/33/7/0 | 0/0/0/53/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakyoungfa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeenglishoakyoungsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treegcsycamoresu.spt` | 0/0/0/5/0 | 0/0/29/7/0 | 0/0/0/39/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeginkgo.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treegreypoplarforestsu.spt` | 0/0/0/3/0 | 0/0/25/7/0 | 0/0/0/25/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeironwoodsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeironwoodwi.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treejapanesemaple.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treejuniper01.spt` | 0/0/0/5/0 | 0/0/25/7/0 | 0/0/0/39/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treekvatchburnt.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/70/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treems14canvasfreesu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treems14willowoakforest01su.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treems14willowoakforestsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treems14willowoakfreesu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treems14willowoakyoungsu.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenforest01fa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenforest01su.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenforestfa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenforestsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenfreesu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenyoungfa.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treequakingaspenyoungsu.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeredwoodlarge.spt` | 0/0/0/5/0 | 0/0/25/7/0 | 0/0/0/39/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeredwoodsmall.spt` | 0/0/0/5/0 | 0/0/25/7/0 | 0/0/0/39/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treescotchpineforest.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treescotchpineforestsnow.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchforest01fa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchforest01su.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchforestfa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchforestsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchfreesu.spt` | 0/0/0/5/0 | 0/0/29/7/0 | 0/0/0/39/0 | 0/0/57/33/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/86/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchyoungfa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesilverbirchyoungsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesnowgumfree.spt` | 0/0/0/6/0 | 0/0/29/7/0 | 0/0/0/46/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleforest01fa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleforest01su.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleforestfa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleforestsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmaplefreesu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmaplesaplingfa.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmaplesaplingsu.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleyoungfa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treesugarmapleyoungsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeswampcypressforest.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeswampcypressforestfg08.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeweepingwillowsu.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineforest.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineforest01.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineforest01fa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineforestfa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepinefree.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepinesnow.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineyoung.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewhitepineyoungfa.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewillowoakforest01su.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewillowoakforestsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewillowoakfreesu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treewillowoakyoungsu.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/Oblivion - Meshes.bsa: trees\treeyewforest.spt` | 0/0/0/4/0 | 0/0/23/7/0 | 0/0/0/32/0 | 0/0/33/21/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/60/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush03.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush04.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush08.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush09.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush13.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush15.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dbush16.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree01.spt` | 0/0/0/2/0 | 0/0/21/7/0 | 0/0/0/18/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree01leaves.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree02.spt` | 0/0/0/1/0 | 0/0/19/7/0 | 0/0/0/11/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree02leaves.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree04.spt` | 0/0/0/2/0 | 0/0/21/7/0 | 0/0/0/18/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree04leaves.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree10.spt` | 0/0/0/2/0 | 0/0/21/7/0 | 0/0/0/18/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\dtree10leaves.spt` | 0/0/0/5/0 | 0/0/27/7/0 | 0/0/0/39/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniabush01.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniabush02.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniabush03.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree01.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree02.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree03.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree04.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree05.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree06.spt` | 0/0/0/4/0 | 0/0/25/7/0 | 0/0/0/32/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree08.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
| `Oblivion/Data/DLCShiveringIsles - Meshes.bsa: trees\maniatree09.spt` | 0/0/0/3/0 | 0/0/23/7/0 | 0/0/0/25/0 | 0/0/45/27/0 | 0/0/2/8/0 | 0/0/4/11/0 | 0/0/2/3/0 | 0/0/2/1/0 | 0/0/3/11/0 | 0/0/12/73/0 | 0/0/0/7/0 |
