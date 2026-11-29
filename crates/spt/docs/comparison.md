# SpeedTree `.spt` comparison with the reference billboards

**Generated** by `crates/spt/examples/spt_compare.rs`; do not edit. The command is in that file's
header. Method: `crates/spt/src/recon/compare.rs`; design: [EXAL Trees §11](../../../docs/engine/exal-trees.md#11-resemblance-tool-and-metrics).

Compared: the four Phase 2 species. All are in the tuning set. Counting a model once
for each game that has it, 0 of 6 pass the per-tree checks.

The generator ran with its default choices (`generate/readings.rs`), a world scale of 1 among
them (#7459). The outline measures and ranks are taken in the reference framing, so a tree of
the wrong height scores badly in them whatever its shape.

## Models

| Game | Model | Species group | Variants passing | Model passes |
|---|---|---|---|---|
| Oblivion | `treekvatchburnt` | kvatch | 0 of 5 | no |
| Oblivion | `treewhitepineforest` | whitepine | 0 of 4 | no |
| Fallout 3 | `wastelandshrub01` | wastelandshrub | 0 of 1 | no |
| Fallout: New Vegas | `wastelandshrub01` | wastelandshrub | 0 of 1 | no |
| Fallout 3 | `whiteoak01` | whiteoak | 0 of 5 | no |
| Fallout: New Vegas | `whiteoak01` | whiteoak | 0 of 5 | no |

## Per-tree checks

Limits (PRD §8.1): height error at most 15 %; lowest vertex -3 % to +1 % of the
tree's height; trunk base within 2 % of it from the axis; smallest ÷ largest cover over
8 azimuths at least 0.5; bark and any foliage textured. Height is read from the ground to
the highest drawn pixel.

| Game | `TREE` | Seed | Outcome | Frame | Height: target | generated (error) | Ground | Axis | Cover ratio | Textured | Checks failed |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Oblivion | TreeKvatchBurnt | 130719 | Generated | 1300 `BNAM` | 1295 | 137 (89 %) | +0.0 % | 0.2 % | 0.96 | yes | height |
| Oblivion | TreeKvatchBurnt | 266237 | Generated | 1300 `BNAM` | 1295 | 129 (90 %) | +0.0 % | 0.2 % | 0.97 | yes | height |
| Oblivion | TreeKvatchBurnt | 611559 | Generated | 1300 `BNAM` | 1295 | 127 (90 %) | +0.0 % | 0.2 % | 0.92 | yes | height |
| Oblivion | TreeKvatchBurnt | 641282 | Generated | 1300 `BNAM` | 1295 | 129 (90 %) | +0.0 % | 0.1 % | 0.99 | yes | height |
| Oblivion | TreeKvatchBurnt | 978690 | Generated | 1300 `BNAM` | 1295 | 128 (90 %) | +0.0 % | 0.1 % | 0.90 | yes | height |
| Oblivion | TreeWhitePineForest | 648537 | Generated | 1600 `BNAM` | 1594 | 160 (90 %) | +0.0 % | 0.0 % | 0.96 | yes | height |
| Oblivion | TreeWhitePineForest | 890956 | Generated | 1600 `BNAM` | 1594 | 162 (90 %) | +0.0 % | 0.0 % | 0.96 | yes | height |
| Oblivion | TreeWhitePineForest | 953971 | Generated | 1600 `BNAM` | 1594 | 146 (91 %) | +0.0 % | 0.0 % | 0.99 | yes | height |
| Oblivion | TreeWhitePineForest | 971981 | Generated | 1600 `BNAM` | 1594 | 176 (89 %) | +0.0 % | 0.0 % | 0.94 | yes | height |
| Fallout 3 | WastelandShrub01 | 171677 | Generated | 175 `OBND` | 108 | 10 (91 %) | -22.1 % | 0.0 % | 0.90 | yes | height, ground |
| Fallout: New Vegas | WastelandShrub01 | 171677 | Generated | 175 `OBND` | 108 | 10 (91 %) | -22.1 % | 0.0 % | 0.90 | yes | height, ground |
| Fallout 3 | WhiteOak01 | 301409 | Generated | 1567 `OBND` | 1552 | 124 (92 %) | +0.0 % | 0.1 % | 0.92 | yes | height |
| Fallout 3 | WhiteOak01 | 363767 | Generated | 1567 `OBND` | 1552 | 106 (93 %) | +0.0 % | 0.2 % | 0.96 | yes | height |
| Fallout 3 | WhiteOak01 | 554776 | Generated | 1567 `OBND` | 1552 | 144 (91 %) | +0.0 % | 0.3 % | 0.93 | yes | height |
| Fallout 3 | WhiteOak01 | 603335 | Generated | 1567 `OBND` | 1552 | 133 (91 %) | +0.0 % | 0.3 % | 0.87 | yes | height |
| Fallout 3 | WhiteOak01 | 844198 | Generated | 1567 `OBND` | 1552 | 103 (93 %) | +0.0 % | 0.6 % | 0.90 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 301409 | Generated | 1567 `OBND` | 1552 | 124 (92 %) | +0.0 % | 0.1 % | 0.92 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 363767 | Generated | 1567 `OBND` | 1552 | 106 (93 %) | +0.0 % | 0.2 % | 0.96 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 554776 | Generated | 1567 `OBND` | 1552 | 144 (91 %) | +0.0 % | 0.3 % | 0.93 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 603335 | Generated | 1567 `OBND` | 1552 | 133 (91 %) | +0.0 % | 0.3 % | 0.87 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 844198 | Generated | 1567 `OBND` | 1552 | 103 (93 %) | +0.0 % | 0.6 % | 0.90 | yes | height |

## Outline measures

Reported, never a pass rule. Each compares the view at 0° in the reference framing, so
what falls outside the canvas is not counted.

| Game | `TREE` | Seed | Profile error | Width error | Crown base error | Cover ÷ reference |
|---|---|---|---|---|---|---|
| Oblivion | TreeKvatchBurnt | 130719 | 1.00 | 0.97 | 0.00 | 0.01 |
| Oblivion | TreeKvatchBurnt | 266237 | 1.00 | 0.98 | 0.00 | 0.00 |
| Oblivion | TreeKvatchBurnt | 611559 | 1.00 | 0.97 | 0.00 | 0.01 |
| Oblivion | TreeKvatchBurnt | 641282 | 1.00 | 0.97 | 0.00 | 0.01 |
| Oblivion | TreeKvatchBurnt | 978690 | 1.00 | 0.98 | 0.00 | 0.00 |
| Oblivion | TreeWhitePineForest | 648537 | 0.99 | 0.93 | 0.20 | 0.01 |
| Oblivion | TreeWhitePineForest | 890956 | 0.99 | 0.93 | 0.20 | 0.01 |
| Oblivion | TreeWhitePineForest | 953971 | 1.00 | 0.93 | 0.21 | 0.00 |
| Oblivion | TreeWhitePineForest | 971981 | 0.99 | 0.93 | 0.20 | 0.01 |
| Fallout 3 | WastelandShrub01 | 171677 | 0.99 | 0.92 | 0.03 | 0.01 |
| Fallout: New Vegas | WastelandShrub01 | 171677 | 0.99 | 0.92 | 0.03 | 0.01 |
| Fallout 3 | WhiteOak01 | 301409 | 0.99 | 0.93 | 0.27 | 0.01 |
| Fallout 3 | WhiteOak01 | 363767 | 0.99 | 0.94 | 0.27 | 0.01 |
| Fallout 3 | WhiteOak01 | 554776 | 0.99 | 0.93 | 0.25 | 0.01 |
| Fallout 3 | WhiteOak01 | 603335 | 0.99 | 0.94 | 0.27 | 0.01 |
| Fallout 3 | WhiteOak01 | 844198 | 1.00 | 0.94 | 0.26 | 0.00 |
| Fallout: New Vegas | WhiteOak01 | 301409 | 0.99 | 0.93 | 0.27 | 0.01 |
| Fallout: New Vegas | WhiteOak01 | 363767 | 0.99 | 0.94 | 0.27 | 0.01 |
| Fallout: New Vegas | WhiteOak01 | 554776 | 0.99 | 0.93 | 0.25 | 0.01 |
| Fallout: New Vegas | WhiteOak01 | 603335 | 0.99 | 0.94 | 0.27 | 0.01 |
| Fallout: New Vegas | WhiteOak01 | 844198 | 1.00 | 0.94 | 0.26 | 0.00 |

## Recognition ranks

Each model's own reference, ranked by spread distance among all references not exempt
(exact definition-and-image copies counted once). Its spread is the mean over engine seeds
1 to 8 and 8 azimuths, in the framing of the record named. Rank 1 is closest. The last
three columns are what a random order would give. No recognition bar applies to this
report: it is too few models for self-recognition.

| Model | Games | `TREE` | Distance | Own rank | Best of group | Group (references) | Chance: median rank | Chance: top five | Chance: best of group |
|---|---|---|---|---|---|---|---|---|---|
| `treekvatchburnt` | Oblivion | TreeKvatchBurnt | 0.990 | 7 of 144 | 7 | kvatch (1) | 72 | 3.5 % | 72 |
| `treewhitepineforest` | Oblivion | TreeWhitePineForest | 0.989 | 38 of 144 | 14 | whitepine (8) | 72 | 3.5 % | 16 |
| `wastelandshrub01` | Fallout 3, Fallout: New Vegas | WastelandShrub01 | 0.979 | 88 of 144 | 88 | wastelandshrub (1) | 72 | 3.5 % | 72 |
| `whiteoak01` | Fallout 3 | WhiteOak01 | 0.988 | 86 of 144 | 85 | whiteoak (2) | 72 | 3.5 % | 48 |
| `whiteoak01` | Fallout: New Vegas | WhiteOak01 | 0.988 | 86 of 144 | 85 | whiteoak (2) | 72 | 3.5 % | 48 |
