# `TREE` record and placement census

**Generated** by `crates/plugin/examples/dump_tree_stats.rs`; do not edit. Base masters only.
Placement counts are references as authored: they include any that start disabled.

## Oblivion

### Records

- `TREE` records: 142; naming a `.spt`: 142; distinct models: 139
- Size fields present: `MODB` 142, `OBND` 0, `BNAM` 142
- No `ICON` (6): DementiaTree01, DementiaTree02, DementiaTree04, DementiaTree10, ShrubDeadBush, TreeKvatchBurnt
- `SNAM` values per record (count of values: records): {0: 2, 1: 83, 4: 4, 5: 49, 6: 3, 7: 1}; distinct record–value pairs: 369
- Definition tag 2005 against the record's `SNAM`: listed 130, not listed 10, no `SNAM` 2
  - Not listed: ShrubEnglishHollySnow, TestToddTree, TreeKvatchBurnt, TreeMS14CanvasFreeSU, TreeMS14WillowOakForest01SU, TreeMS14WillowOakForestSU, TreeMS14WillowOakFreeSU, TreeRedwoodLarge, TreeWhitePineForest, TreeWhitePineSnow
- `CNAM` of 8 words: 142 of 142

| `CNAM` word (UESP order) | Values |
|---|---|
| Leaf Curvature | 2.5 to 2.5 |
| Minimum Leaf Angle | 5 to 5 |
| Maximum Leaf Angle | 85 to 85 |
| Branch Dimming Value | 0.2 to 0.5 |
| Leaf Dimming Value | 0.5 to 0.7 |
| Shadow Radius (integer) | 40 to 1150 in 124 records; zero in 10; `0xCDCDCDC0` in 7; other values above 10000: {48846700} |
| Rock Speed | 1 to 1 |
| Rustle Speed | 1 to 1.4 |

### Placements

- Direct references to `.spt` bases: 141522 (interior 71, streamed exterior 141448, worldspace-persistent 3)
- `REFR` records naming a `.spt` base anywhere in the file: 141612; in cells the cell walker does not keep: 90
- Streamed exterior references whose position falls in their own cell: 141446 of 141448

| Densest | Worldspace or cell | Centre | Tree references |
|---|---|---|---:|
| interior cell | `cheydinhalcastlecountyhall` | — | 28 |
| exterior 1×1 cells, main world | `tamriel` | 29,31 | 54 |
| exterior 1×1 cells, any world | `toddland` | 2,3 | 80 |
| exterior 3×3 cells, main world | `tamriel` | -8,6 | 424 |
| exterior 3×3 cells, any world | `toddland` | -2,-1 | 479 |
| exterior 25×25 cells, main world | `tamriel` | -18,9 | 16795 |

## Fallout 3

### Records

- `TREE` records: 9; naming a `.spt`: 9; distinct models: 9
- Size fields present: `MODB` 0, `OBND` 9, `BNAM` 9
- No `ICON` (0): 
- `SNAM` values per record (count of values: records): {1: 8, 5: 1}; distinct record–value pairs: 13
- Definition tag 2005 against the record's `SNAM`: listed 9, not listed 0, no `SNAM` 0
- `CNAM` of 8 words: 9 of 9

| `CNAM` word (UESP order) | Values |
|---|---|
| Leaf Curvature | 2 to 2.5 |
| Minimum Leaf Angle | 5 to 5 |
| Maximum Leaf Angle | 85 to 85 |
| Branch Dimming Value | 0.2 to 0.5 |
| Leaf Dimming Value | 0 to 0.7 |
| Shadow Radius (integer) | 64 to 512 in 9 records; zero in 0; `0xCDCDCDC0` in 0; other values above 10000: {} |
| Rock Speed | 0.07 to 1 |
| Rustle Speed | 0.35 to 1 |

### Placements

- Direct references to `.spt` bases: 39811 (interior 154, streamed exterior 39657, worldspace-persistent 0)
- `REFR` records naming a `.spt` base anywhere in the file: 39811; in cells the cell walker does not keep: 0
- Streamed exterior references whose position falls in their own cell: 39648 of 39657

| Densest | Worldspace or cell | Centre | Tree references |
|---|---|---|---:|
| interior cell | `tenpenny01` | — | 30 |
| exterior 1×1 cells, main world | `wasteland` | 18,24 | 93 |
| exterior 3×3 cells, main world | `wasteland` | -4,9 | 438 |
| exterior 25×25 cells, main world | `wasteland` | 8,12 | 13008 |

## Fallout: New Vegas

### Records

- `TREE` records: 3; naming a `.spt`: 3; distinct models: 3
- Size fields present: `MODB` 0, `OBND` 3, `BNAM` 3
- No `ICON` (0): 
- `SNAM` values per record (count of values: records): {1: 2, 5: 1}; distinct record–value pairs: 7
- Definition tag 2005 against the record's `SNAM`: listed 3, not listed 0, no `SNAM` 0
- `CNAM` of 8 words: 3 of 3

| `CNAM` word (UESP order) | Values |
|---|---|
| Leaf Curvature | 2 to 2.5 |
| Minimum Leaf Angle | 5 to 5 |
| Maximum Leaf Angle | 85 to 85 |
| Branch Dimming Value | 0.2 to 0.5 |
| Leaf Dimming Value | 0.05 to 0.7 |
| Shadow Radius (integer) | 64 to 128 in 3 records; zero in 0; `0xCDCDCDC0` in 0; other values above 10000: {} |
| Rock Speed | 0.07 to 1 |
| Rustle Speed | 0.35 to 1 |

### Placements

- Direct references to `.spt` bases: 18418 (interior 34, streamed exterior 18384, worldspace-persistent 0)
- `REFR` records naming a `.spt` base anywhere in the file: 18418; in cells the cell walker does not keep: 0
- Streamed exterior references whose position falls in their own cell: 18379 of 18384

| Densest | Worldspace or cell | Centre | Tree references |
|---|---|---|---:|
| interior cell | `vault22e` | — | 19 |
| exterior 1×1 cells, main world | `wastelandnv` | 4,3 | 70 |
| exterior 3×3 cells, main world | `wastelandnv` | 2,7 | 379 |
| exterior 25×25 cells, main world | `wastelandnv` | -2,0 | 7506 |

## Later games: what `TREE.MODL` names

| Master | `TREE` records | `MODL` extension: records |
|---|---:|---|
| Skyrim SE | 154 | nif: 154 |
| Fallout 4 | 1 | nif: 1 |
| Fallout 76 | 0 |  |
| Starfield | 0 |  |
