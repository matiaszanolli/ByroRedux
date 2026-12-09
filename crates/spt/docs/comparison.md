# SpeedTree `.spt` comparison with the reference billboards

**Generated** by `crates/spt/examples/spt_compare.rs`; do not edit. The command is in that file's
header. Method: `crates/spt/src/recon/compare.rs`; design: [EXAL Trees §11](../../../docs/engine/exal-trees.md#11-resemblance-tool-and-metrics).

Compared: the four Phase 2 species. All are in the tuning set. Counting a model once
for each game that has it, 4 of 6 pass the per-tree checks.

The generator ran with its default choices (`generate/readings.rs`), a world scale of 10 among
them (#7459). The outline measures and ranks are taken in the reference framing, so a tree of
the wrong height scores badly in them whatever its shape.

## Models

| Game | Model | Species group | Variants passing | Model passes |
|---|---|---|---|---|
| Oblivion | `treekvatchburnt` | kvatch | 5 of 5 | yes |
| Oblivion | `treewhitepineforest` | whitepine | 4 of 4 | yes |
| Fallout 3 | `wastelandshrub01` | wastelandshrub | 1 of 1 | yes |
| Fallout: New Vegas | `wastelandshrub01` | wastelandshrub | 1 of 1 | yes |
| Fallout 3 | `whiteoak01` | whiteoak | 1 of 5 | no |
| Fallout: New Vegas | `whiteoak01` | whiteoak | 1 of 5 | no |

## Per-tree checks

Limits (PRD §8.1): height error at most 15 %; no wood more than 3 % of the
tree's height below the ground and the lowest vertex at most 1 % above it; trunk
base within 2 % of it from the axis; smallest ÷ largest cover over 8 azimuths at
least 0.5; bark and any foliage textured. Height is read from the ground to the highest
drawn pixel.

| Game | `TREE` | Seed | Outcome | Frame | Height: target | generated (error) | Ground: lowest (wood) | Axis | Cover ratio | Textured | Checks failed |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Oblivion | TreeKvatchBurnt | 130719 | Generated | 1300 `BNAM` | 1295 | 1370 (6 %) | +0.0 % (+0.0 %) | 0.2 % | 0.96 | yes | none |
| Oblivion | TreeKvatchBurnt | 266237 | Generated | 1300 `BNAM` | 1295 | 1267 (2 %) | +0.0 % (+0.0 %) | 0.2 % | 0.96 | yes | none |
| Oblivion | TreeKvatchBurnt | 611559 | Generated | 1300 `BNAM` | 1295 | 1288 (1 %) | +0.0 % (+0.0 %) | 0.2 % | 0.93 | yes | none |
| Oblivion | TreeKvatchBurnt | 641282 | Generated | 1300 `BNAM` | 1295 | 1296 (0 %) | +0.0 % (+0.0 %) | 0.1 % | 0.99 | yes | none |
| Oblivion | TreeKvatchBurnt | 978690 | Generated | 1300 `BNAM` | 1295 | 1275 (2 %) | +0.0 % (+0.0 %) | 0.1 % | 0.89 | yes | none |
| Oblivion | TreeWhitePineForest | 648537 | Generated | 1600 `BNAM` | 1594 | 1628 (2 %) | +0.0 % (+0.0 %) | 0.0 % | 0.99 | yes | none |
| Oblivion | TreeWhitePineForest | 890956 | Generated | 1600 `BNAM` | 1594 | 1653 (4 %) | +0.0 % (+0.0 %) | 0.0 % | 0.93 | yes | none |
| Oblivion | TreeWhitePineForest | 953971 | Generated | 1600 `BNAM` | 1594 | 1488 (7 %) | +0.0 % (+0.0 %) | 0.0 % | 0.95 | yes | none |
| Oblivion | TreeWhitePineForest | 971981 | Generated | 1600 `BNAM` | 1594 | 1736 (9 %) | +0.0 % (+0.0 %) | 0.0 % | 0.98 | yes | none |
| Fallout 3 | WastelandShrub01 | 171677 | Generated | 175 `OBND` | 108 | 94 (13 %) | -23.3 % (-0.4 %) | 0.0 % | 0.90 | yes | none |
| Fallout: New Vegas | WastelandShrub01 | 171677 | Generated | 175 `OBND` | 108 | 94 (13 %) | -23.3 % (-0.4 %) | 0.0 % | 0.90 | yes | none |
| Fallout 3 | WhiteOak01 | 301409 | Generated | 1567 `OBND` | 1552 | 1220 (21 %) | +0.0 % (+0.0 %) | 0.1 % | 0.94 | yes | height |
| Fallout 3 | WhiteOak01 | 363767 | Generated | 1567 `OBND` | 1552 | 1167 (25 %) | +0.0 % (+0.0 %) | 0.1 % | 0.95 | yes | height |
| Fallout 3 | WhiteOak01 | 554776 | Generated | 1567 `OBND` | 1552 | 1477 (5 %) | +0.0 % (+0.0 %) | 0.3 % | 0.97 | yes | none |
| Fallout 3 | WhiteOak01 | 603335 | Generated | 1567 `OBND` | 1552 | 1283 (17 %) | +0.0 % (+0.0 %) | 0.3 % | 0.93 | yes | height |
| Fallout 3 | WhiteOak01 | 844198 | Generated | 1567 `OBND` | 1552 | 1042 (33 %) | +0.0 % (+0.0 %) | 0.6 % | 0.94 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 301409 | Generated | 1567 `OBND` | 1552 | 1220 (21 %) | +0.0 % (+0.0 %) | 0.1 % | 0.94 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 363767 | Generated | 1567 `OBND` | 1552 | 1167 (25 %) | +0.0 % (+0.0 %) | 0.1 % | 0.95 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 554776 | Generated | 1567 `OBND` | 1552 | 1477 (5 %) | +0.0 % (+0.0 %) | 0.3 % | 0.97 | yes | none |
| Fallout: New Vegas | WhiteOak01 | 603335 | Generated | 1567 `OBND` | 1552 | 1283 (17 %) | +0.0 % (+0.0 %) | 0.3 % | 0.93 | yes | height |
| Fallout: New Vegas | WhiteOak01 | 844198 | Generated | 1567 `OBND` | 1552 | 1042 (33 %) | +0.0 % (+0.0 %) | 0.6 % | 0.94 | yes | height |

## Outline measures

Reported, never a pass rule. Each compares the view at 0° in the reference framing, so
what falls outside the canvas is not counted.

| Game | `TREE` | Seed | Profile error | Width error | Crown base error | Cover ÷ reference |
|---|---|---|---|---|---|---|
| Oblivion | TreeKvatchBurnt | 130719 | 0.50 | 0.66 | 0.30 | 0.51 |
| Oblivion | TreeKvatchBurnt | 266237 | 0.50 | 0.69 | 0.00 | 0.51 |
| Oblivion | TreeKvatchBurnt | 611559 | 0.51 | 0.63 | 0.30 | 0.49 |
| Oblivion | TreeKvatchBurnt | 641282 | 0.49 | 0.65 | 0.00 | 0.50 |
| Oblivion | TreeKvatchBurnt | 978690 | 0.52 | 0.69 | 0.25 | 0.48 |
| Oblivion | TreeWhitePineForest | 648537 | 0.28 | 0.25 | 0.04 | 0.62 |
| Oblivion | TreeWhitePineForest | 890956 | 0.28 | 0.26 | 0.04 | 0.58 |
| Oblivion | TreeWhitePineForest | 953971 | 0.35 | 0.29 | 0.02 | 0.55 |
| Oblivion | TreeWhitePineForest | 971981 | 0.24 | 0.26 | 0.06 | 0.65 |
| Fallout 3 | WastelandShrub01 | 171677 | 0.23 | 0.18 | 0.03 | 0.76 |
| Fallout: New Vegas | WastelandShrub01 | 171677 | 0.23 | 0.18 | 0.03 | 0.76 |
| Fallout 3 | WhiteOak01 | 301409 | 0.66 | 0.29 | 0.17 | 0.64 |
| Fallout 3 | WhiteOak01 | 363767 | 0.73 | 0.33 | 0.21 | 0.60 |
| Fallout 3 | WhiteOak01 | 554776 | 0.47 | 0.37 | 0.12 | 0.68 |
| Fallout 3 | WhiteOak01 | 603335 | 0.59 | 0.39 | 0.17 | 0.63 |
| Fallout 3 | WhiteOak01 | 844198 | 0.83 | 0.33 | 0.20 | 0.50 |
| Fallout: New Vegas | WhiteOak01 | 301409 | 0.66 | 0.29 | 0.17 | 0.64 |
| Fallout: New Vegas | WhiteOak01 | 363767 | 0.73 | 0.33 | 0.21 | 0.60 |
| Fallout: New Vegas | WhiteOak01 | 554776 | 0.47 | 0.37 | 0.12 | 0.68 |
| Fallout: New Vegas | WhiteOak01 | 603335 | 0.59 | 0.39 | 0.17 | 0.63 |
| Fallout: New Vegas | WhiteOak01 | 844198 | 0.83 | 0.33 | 0.20 | 0.50 |

## Recognition ranks

Each model's own reference, ranked by spread distance among all references not exempt
(exact definition-and-image copies counted once). Its spread is the mean over engine seeds
1 to 8 and 8 azimuths, in the framing of the record named. Rank 1 is closest. The last
three columns are what a random order would give. No recognition bar applies to this
report: it is too few models for self-recognition.

| Model | Games | `TREE` | Distance | Own rank | Best of group | Group (references) | Chance: median rank | Chance: top five | Chance: best of group |
|---|---|---|---|---|---|---|---|---|---|
| `treekvatchburnt` | Oblivion | TreeKvatchBurnt | 0.317 | 4 of 144 | 4 | kvatch (1) | 72 | 3.5 % | 72 |
| `treewhitepineforest` | Oblivion | TreeWhitePineForest | 0.261 | 25 of 144 | 3 | whitepine (8) | 72 | 3.5 % | 16 |
| `wastelandshrub01` | Fallout 3, Fallout: New Vegas | WastelandShrub01 | 0.074 | 1 of 144 | 1 | wastelandshrub (1) | 72 | 3.5 % | 72 |
| `whiteoak01` | Fallout 3 | WhiteOak01 | 0.307 | 61 of 144 | 60 | whiteoak (2) | 72 | 3.5 % | 48 |
| `whiteoak01` | Fallout: New Vegas | WhiteOak01 | 0.307 | 61 of 144 | 60 | whiteoak (2) | 72 | 3.5 % | 48 |

## Exemptions

The owner-approved list (TREE-VER-009). Each: the reference image is a painted picture, not a render of the geometry: excused from the height check (TREE-GEN-008) and left out of the recognition score. Every other check
and owner review still apply.

| Model | Reference image |
|---|---|
| `shrubms14boxwood` | dark flat blobs, nearly solid |
| `treems14canvasfreesu` | blank canvas in a tree's shape |
| `treems14willowoakforest01su` | brush-textured shape |
| `treems14willowoakforestsu` | brush-textured shape |
| `treems14willowoakfreesu` | brush-textured shape, nearly solid |
| `treems14willowoakyoungsu` | flat blobs |
