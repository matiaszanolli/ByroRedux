# A5: re-freeze on the linear contact-floor normal map (#7671)

Dated 2026-12-05, reference-lighting PRD revision 57. The owner approved
re-freezing all ten A5 rows and adding a limit on dropped pixels.

## Cause

The contact floor's normal map is linear data but was uploaded as sRGB. At
amplitude 0.6 a quarter of its texels also clamped to *z* = 0, where Mitsuba's
`normalmap` BSDF returns nothing for a normal turned past the view. Commit
`0602df765` uploads it as UNORM and lowers the amplitude to 0.5 on the
validation plane and the contact floor.

The old map left patches of the floor black, nearly all of them in the engine
and the reference alike. A visibility band drops a pixel too dark to divide by
(PRD §2), and A5 did not record how many. `band_pixels` is the mask size, so
the loss did not show.

## Runs

Tier 3, 64 engine frames, seeds 0 and 1, Mitsuba 3.9.1 `cuda_ad_rgb`, RTX 4070
Ti, driver 580.196.07, release build.

| Manifest | Revision in the manifest | Gates | Result |
|---|---|---|---|
| [old map](MLIGHT_a5_refreeze_2026-12-05_old-map.tsv) | `b6832c818d49` | A5 | every judged row passes |
| [source of the new rows](MLIGHT_a5_refreeze_2026-12-05_source.tsv) | `31c64a867275` | A15, A5 | A15 48 of 48 pass; one A5 row fails the old table |
| [confirmation](MLIGHT_a5_refreeze_2026-12-05_confirm.tsv) | `4e80aa294dbb` | A5 | every judged row passes the new table, the dropped-pixel rows included |

The last two revisions are the pre-rebase hashes of `0602df765` and
`2b5c91092`. The 74 A5 rows the source and confirmation runs share are
bit-identical.

The row that fails the old table is the block mean: 0.000879 against 0.000723,
with a seed floor of 1.02e-5 against a ceiling of 1.84e-6.

The A15 normal-plane ratios (engine over reference) read 1.0007, 1.0004 and
1.00018 at the three azimuths.

## Pixels each band measured

Filtered direct view, tier 3. "Shadowed" counts measured pixels where the
reference visibility is below 0.98.

| Band | Pixels in mask | Old map: measured (shadowed) | New map: measured (shadowed) |
|---|---|---|---|
| block | 5714 | 2700, 47 % (0) | 5714 (858) |
| cube | 1960 | 1960 (82) | 1960 (82) |
| plank | 7270 | 4051, 56 % (3234) | 7270 (3241) |
| panel | 4595 | 2676, 58 % (76) | 4595 (280) |
| proxy | 6513 | 3563, 55 % (1899) | 6513 (1899) |

The old block baseline held no shadowed pixel.

## Rows

Visibility error. "Old" and "new" are this day's readings on each map. The old
limits were frozen from earlier runs, so they differ from the "old" column.

| Band, metric | Old | New | Old limit | New limit |
|---|---|---|---|---|
| plank mean | 0.00215 | 0.00153 | 0.00216 | 0.00204 |
| plank p95 | 0.0100 | 0.0075 | 0.0113 | 0.0101 |
| block mean | 0.00068 | 0.00088 | 0.000723 | **0.00089** |
| block p95 | 0.00115 | 0.00108 | 0.00117 | 0.0011 |
| cube mean | 0.00093 | 0.00104 | 0.00126 | 0.00105 |
| cube p95 | 0.00124 | 0.00109 | 0.00128 | 0.00114 |
| panel mean | 0.00091 | 0.00086 | 0.00143 | 0.000873 |
| panel p95 | 0.00142 | 0.00110 | 0.00144 | 0.00113 |
| proxy mean | 0.00064 | 0.00066 | 0.00123 | 0.000672 |
| proxy p95 | 0.00128 | 0.00097 | 0.00618 | 0.000992 |

The plank keeps its budget (mean 0.002, p95 0.01). The other eight rows are
`done` rows, whose baselines are now the new readings. The block mean is the
one limit that loosens.

The plank's lower readings come from the newly counted pixels, which are mostly
easy lit floor. On the 4051 pixels both maps measure, its mean is unchanged
(0.002150 to 0.002173).

The flat-floor plank control, which has no normal map, reads the same in both
runs (mean 0.001604, p95 0.007434).

## Why the block mean rose

The mean rose by 0.00020, from two parts. Neither cause is traced.

- **0.00012 on the 2700 pixels both maps measure** (0.000680 to 0.000798). On
  the lit floor the filtered view reads below the reference, and more so on the
  new map: the signed mean goes from -0.000675 to -0.000798 (cube: -0.000632
  to -0.000766). The unfiltered `direct_only` view shows no such offset
  (below 0.00001).
- **0.00008 from the newly counted pixels**, which include the shadow edge. 46
  pixels differ by more than 0.01, the largest by 0.144. The unfiltered view
  has the same differences (its block mean goes from 0.000203 to 0.000346).

The block mean's seed floor went from 2.8e-7 to 1.02e-5, past the drift margin,
which makes this a budget change (RLT-REF-006). The old set of pixels had no
shadow edge.

## Dropped-pixel limit

Each A5 band now records `excluded_pixels` and fails when more than 1 % of its
mask is dropped on either side (`scripts/m-light/gates.py`, commit
`6650321a0`). The 1 % is the implementation's choice. The old map would have
failed it on the block, plank, panel and proxy bands: the block band lost 3014
pixels against a limit of 57. On the new map every band drops none.
