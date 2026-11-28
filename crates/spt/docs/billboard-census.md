# `.spt` reference-billboard census

**Generated** by `crates/spt/examples/spt_billboard_census.rs`; do not edit. Measures:
`crates/spt/src/recon/silhouette.rs`. A pixel is opaque at alpha 128 or more.

- Definitions with a billboard: 157 (exact definition-and-image copies dropped: 2)
- Definitions with no billboard of their stem (0): 
- Canvas sizes (size: images): {(256, 256): 51, (256, 512): 1, (512, 512): 105}

## Framing

| Property | Images |
|---|---:|
| bottom gap ≤ 0.01 of the canvas | 156 of 157 |
| bottom gap ≤ 0.03 of the canvas | 156 of 157 |
| bottom gap ≤ 0.1 of the canvas | 157 of 157 |
| narrow base (< 0.15 wide): **base** centre within 0.02 of canvas centre | 128 of 137 |
| narrow base: **outline** centre within 0.02 of canvas centre | 86 of 137 |
| narrow base (< 0.15 wide): **base** centre within 0.05 of canvas centre | 135 of 137 |
| narrow base: **outline** centre within 0.05 of canvas centre | 116 of 137 |
| larger outline dimension ≥ 0.95 of the canvas | 138 of 157 |
| trunk-centred fill ≥ 0.95 | 142 of 157 |

Bottom gap above 0.01: wastelandundergrowth01 (0.062)

## Pair classes

| Class | Meaning | Ordered pairs |
|---|---|---:|
| season forms | same game, stems equal once the season suffix is removed | 64 |
| near-twins | different stem and main seed (2005), at most 8 shape values apart | 18 |
| other forms | same species by name, not a season pair | 604 |
| different species | different species by name | 23824 |

Season pairs sharing their main seed: 32 of 32.

### Near-twins

| A | B | Values apart | Tags that differ |
|---|---|---:|---|
| dbush08 | dbush09 | 4 | {6014, 6016, 15003} |
| dbush08 | dbush15 | 2 | {6014, 6016} |
| dbush09 | dbush15 | 3 | {6014, 15003} |
| dbush13 | dbush16 | 7 | {4002, 4004, 6014, 15003} |
| dbush15 | dbush16 | 8 | {3007, 4005, 6014, 6015, 6016, 15003} |
| dtree04 | dtree10 | 3 | {2003, 6010, 9008} |
| maniatree01 | maniatree02 | 8 | {2001, 2003, 4006, 9003, 9010, 9014} |
| maniatree02 | maniatree06 | 6 | {2001, 2003, 2006, 9008, 9010, 9014} |
| maniatree04 | maniatree09 | 6 | {2001, 2003, 2006, 9008, 9010, 9014} |

Tags 6013–6016 and 15002–15003 are leads for bark texture mapping; a pair differing
only in those and the seed shows what a different seed alone does.

## Outline measures

Median and 90th percentile of each.

| Measure | season forms | near-twins | other forms | different species |
|---|---|---|---|---|
| profile | 0.06 / 0.14 | 0.33 / 0.63 | 0.42 / 0.96 | 0.60 / 1.39 |
| height | 0.00 / 0.08 | 0.01 / 0.28 | 0.00 / 0.12 | 0.03 / 0.39 |
| width | 0.02 / 0.06 | 0.17 / 0.38 | 0.23 / 0.59 | 0.35 / 0.97 |
| crown base | 0.00 / 0.02 | 0.07 / 0.12 | 0.07 / 0.20 | 0.11 / 0.26 |
| cover | 0.03 / 0.15 | 0.12 / 0.37 | 0.35 / 0.93 | 0.43 / 1.37 |

Share of pairs passing **all five**, with each limit set at a percentile of one class:

| Limits from | season forms | near-twins | other forms | different species |
|---|---|---|---|---|
| season forms, p90 | 75.0 % | 0.0 % | 5.3 % | 0.3 % |
| season forms, p95 | 82.8 % | 0.0 % | 7.0 % | 1.2 % |
| near-twins, p75 | 75.0 % | 22.2 % | 15.2 % | 6.5 % |
| near-twins, p90 | 98.4 % | 61.1 % | 39.1 % | 18.6 % |

## Identification

For each ordered pair, the rank of the partner when every other image is sorted by closeness
to the first (1 is closest). "Different species" shows what chance looks like.
The measures were compared on this same data, so the best row is likely optimistic.

| Measure | season forms: median rank, top 5 | near-twins: median rank, top 5 | other forms: median rank, top 5 | different species: median rank, top 5 |
|---|---|---|---|---|
| outline: profile, width, crown base, cover | 1, 90.6 % | 29, 22.2 % | 47, 12.6 % | 79, 2.8 % |
| spread over height and trunk distance, 3 bands | 1, 85.9 % | 12, 44.4 % | 43, 15.1 % | 79, 2.7 % |
| spread over height and trunk distance, 5 bands | 1, 89.1 % | 11, 50.0 % | 41, 14.6 % | 80, 2.7 % |
| spread over height and trunk distance, 8 bands | 1, 90.6 % | 9, 44.4 % | 41, 15.9 % | 80, 2.7 % |
| spread over height and trunk distance, 12 bands | 1, 90.6 % | 9, 44.4 % | 39, 15.9 % | 80, 2.7 % |
