# SpeedTree `.spt` comparison with the reference billboards

**Generated** by `crates/spt/examples/spt_compare.rs`; do not edit. The command is in that file's
header. Method: `crates/spt/src/recon/compare.rs`; design: [EXAL Trees §11](../../../docs/engine/exal-trees.md#11-resemblance-tool-and-metrics).

Compared: the four Phase 2 species. All are in the tuning set. Counting a model once
for each game that has it, 2 of 6 pass the per-tree checks.

The generator ran with its default choices (`generate/readings.rs`), a world scale of 10 among
them (#7459). The outline measures and ranks are taken in the reference framing, so a tree of
the wrong height scores badly in them whatever its shape.

## Models

| Game | Model | Species group | Variants passing | Model passes |
|---|---|---|---|---|
| Oblivion | `treekvatchburnt` | kvatch | 5 of 5 | yes |
| Oblivion | `treewhitepineforest` | whitepine | 4 of 4 | yes |
| Fallout 3 | `wastelandshrub01` | wastelandshrub | 0 of 1 | no |
| Fallout: New Vegas | `wastelandshrub01` | wastelandshrub | 0 of 1 | no |
| Fallout 3 | `whiteoak01` | whiteoak | 2 of 5 | no |
| Fallout: New Vegas | `whiteoak01` | whiteoak | 2 of 5 | no |

## Per-tree checks

Limits (PRD §8.1): height error at most 15 %; lowest vertex -3 % to +1 % of the
tree's height; trunk base within 2 % of it from the axis; smallest ÷ largest cover over
8 azimuths at least 0.5; bark and any foliage textured. Height is read from the ground to
the highest drawn pixel.

| Game | `TREE` | Seed | Outcome | Frame | Height: target | generated (error) | Ground | Axis | Cover ratio | Textured | Checks failed |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Oblivion | TreeKvatchBurnt | 130719 | Generated | 1300 `BNAM` | 1295 | 1370 (6 %) | +0.0 % | 0.2 % | 0.96 | yes | none |
| Oblivion | TreeKvatchBurnt | 266237 | Generated | 1300 `BNAM` | 1295 | 1267 (2 %) | +0.0 % | 0.2 % | 0.96 | yes | none |
| Oblivion | TreeKvatchBurnt | 611559 | Generated | 1300 `BNAM` | 1295 | 1288 (1 %) | +0.0 % | 0.2 % | 0.93 | yes | none |
| Oblivion | TreeKvatchBurnt | 641282 | Generated | 1300 `BNAM` | 1295 | 1296 (0 %) | +0.0 % | 0.1 % | 0.99 | yes | none |
| Oblivion | TreeKvatchBurnt | 978690 | Generated | 1300 `BNAM` | 1295 | 1275 (2 %) | +0.0 % | 0.1 % | 0.89 | yes | none |
| Oblivion | TreeWhitePineForest | 648537 | Generated | 1600 `BNAM` | 1594 | 1598 (0 %) | +0.0 % | 0.0 % | 0.95 | yes | none |
| Oblivion | TreeWhitePineForest | 890956 | Generated | 1600 `BNAM` | 1594 | 1617 (1 %) | +0.0 % | 0.0 % | 0.96 | yes | none |
| Oblivion | TreeWhitePineForest | 953971 | Generated | 1600 `BNAM` | 1594 | 1465 (8 %) | +0.0 % | 0.0 % | 0.99 | yes | none |
| Oblivion | TreeWhitePineForest | 971981 | Generated | 1600 `BNAM` | 1594 | 1761 (11 %) | +0.0 % | 0.0 % | 0.94 | yes | none |
| Fallout 3 | WastelandShrub01 | 171677 | Generated | 175 `OBND` | 108 | 102 (6 %) | -24.7 % | 0.0 % | 0.90 | yes | ground |
| Fallout: New Vegas | WastelandShrub01 | 171677 | Generated | 175 `OBND` | 108 | 102 (6 %) | -24.7 % | 0.0 % | 0.90 | yes | ground |
| Fallout 3 | WhiteOak01 | 301409 | Generated | 1567 `OBND` | 1552 | 1241 (20 %) | +0.0 % | 0.1 % | 0.90 | yes | height |
| Fallout 3 | WhiteOak01 | 363767 | Generated | 1567 `OBND` | 1552 | 1058 (32 %) | +0.0 % | 0.2 % | 0.97 | yes | height |
| Fallout 3 | WhiteOak01 | 554776 | Generated | 1567 `OBND` | 1552 | 1442 (7 %) | +0.0 % | 0.3 % | 0.89 | yes | none |
| Fallout 3 | WhiteOak01 | 603335 | Generated | 1567 `OBND` | 1552 | 1332 (14 %) | +0.0 % | 0.3 % | 0.86 | yes | none |
| Fallout 3 | WhiteOak01 | 844198 | Generated | 1567 `OBND` | 1552 | 1049 (32 %) | +0.0 % | 0.6 % | 0.89 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 301409 | Generated | 1567 `OBND` | 1552 | 1241 (20 %) | +0.0 % | 0.1 % | 0.90 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 363767 | Generated | 1567 `OBND` | 1552 | 1058 (32 %) | +0.0 % | 0.2 % | 0.97 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 554776 | Generated | 1567 `OBND` | 1552 | 1442 (7 %) | +0.0 % | 0.3 % | 0.89 | yes | none |
| Fallout: New Vegas | WhiteOak01 | 603335 | Generated | 1567 `OBND` | 1552 | 1332 (14 %) | +0.0 % | 0.3 % | 0.86 | yes | none |
| Fallout: New Vegas | WhiteOak01 | 844198 | Generated | 1567 `OBND` | 1552 | 1049 (32 %) | +0.0 % | 0.6 % | 0.89 | yes | height |

## Outline measures

Reported, never a pass rule. Each compares the view at 0° in the reference framing, so
what falls outside the canvas is not counted.

| Game | `TREE` | Seed | Profile error | Width error | Crown base error | Cover ÷ reference |
|---|---|---|---|---|---|---|
| Oblivion | TreeKvatchBurnt | 130719 | 0.50 | 0.66 | 0.30 | 0.51 |
| Oblivion | TreeKvatchBurnt | 266237 | 0.50 | 0.69 | 0.00 | 0.51 |
| Oblivion | TreeKvatchBurnt | 611559 | 0.51 | 0.63 | 0.30 | 0.50 |
| Oblivion | TreeKvatchBurnt | 641282 | 0.49 | 0.65 | 0.00 | 0.50 |
| Oblivion | TreeKvatchBurnt | 978690 | 0.52 | 0.69 | 0.25 | 0.48 |
| Oblivion | TreeWhitePineForest | 648537 | 0.36 | 0.31 | 0.05 | 0.54 |
| Oblivion | TreeWhitePineForest | 890956 | 0.34 | 0.28 | 0.06 | 0.54 |
| Oblivion | TreeWhitePineForest | 953971 | 0.43 | 0.29 | 0.02 | 0.51 |
| Oblivion | TreeWhitePineForest | 971981 | 0.32 | 0.26 | 0.07 | 0.59 |
| Fallout 3 | WastelandShrub01 | 171677 | 0.19 | 0.11 | 0.03 | 0.85 |
| Fallout: New Vegas | WastelandShrub01 | 171677 | 0.19 | 0.11 | 0.03 | 0.85 |
| Fallout 3 | WhiteOak01 | 301409 | 0.63 | 0.29 | 0.18 | 0.59 |
| Fallout 3 | WhiteOak01 | 363767 | 0.74 | 0.36 | 0.19 | 0.55 |
| Fallout 3 | WhiteOak01 | 554776 | 0.36 | 0.23 | 0.02 | 0.66 |
| Fallout 3 | WhiteOak01 | 603335 | 0.56 | 0.37 | 0.17 | 0.59 |
| Fallout 3 | WhiteOak01 | 844198 | 0.71 | 0.35 | 0.15 | 0.50 |
| Fallout: New Vegas | WhiteOak01 | 301409 | 0.63 | 0.29 | 0.18 | 0.59 |
| Fallout: New Vegas | WhiteOak01 | 363767 | 0.74 | 0.36 | 0.19 | 0.55 |
| Fallout: New Vegas | WhiteOak01 | 554776 | 0.36 | 0.23 | 0.02 | 0.66 |
| Fallout: New Vegas | WhiteOak01 | 603335 | 0.56 | 0.37 | 0.17 | 0.59 |
| Fallout: New Vegas | WhiteOak01 | 844198 | 0.71 | 0.35 | 0.15 | 0.50 |

## Recognition ranks

Each model's own reference, ranked by spread distance among all references not exempt
(exact definition-and-image copies counted once). Its spread is the mean over engine seeds
1 to 8 and 8 azimuths, in the framing of the record named. Rank 1 is closest. The last
three columns are what a random order would give. No recognition bar applies to this
report: it is too few models for self-recognition.

| Model | Games | `TREE` | Distance | Own rank | Best of group | Group (references) | Chance: median rank | Chance: top five | Chance: best of group |
|---|---|---|---|---|---|---|---|---|---|
| `treekvatchburnt` | Oblivion | TreeKvatchBurnt | 0.317 | 4 of 144 | 4 | kvatch (1) | 72 | 3.5 % | 72 |
| `treewhitepineforest` | Oblivion | TreeWhitePineForest | 0.301 | 27 of 144 | 3 | whitepine (8) | 72 | 3.5 % | 16 |
| `wastelandshrub01` | Fallout 3, Fallout: New Vegas | WastelandShrub01 | 0.065 | 3 of 144 | 3 | wastelandshrub (1) | 72 | 3.5 % | 72 |
| `whiteoak01` | Fallout 3 | WhiteOak01 | 0.308 | 67 of 144 | 66 | whiteoak (2) | 72 | 3.5 % | 48 |
| `whiteoak01` | Fallout: New Vegas | WhiteOak01 | 0.308 | 67 of 144 | 66 | whiteoak (2) | 72 | 3.5 % | 48 |
