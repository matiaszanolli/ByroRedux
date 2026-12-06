# Shadow-filter storage noise and the A5 contact film (#7781, #7782)

Dated 2026-12-06, reference-lighting PRD revision 67. The owner approved the A4 re-freeze
and the film wording in revision 68.

## #7781: the filtered direct view read below the reference on lit floor

The shadow ratio images (`accum`, the filter's ping-pong images and `outDelta`)
are `rgba16f`. On the test GPU (RTX 4070 Ti, driver 580.196.07) the float-to-half
conversion rounds toward zero. Near 1.0 a half-float step is 2^-11 below and
2^-10 above, so a lit pixel the filter leaves alone stores about 0.9995. The
correction `U * strength * (filtered - raw)` is then slightly negative, and the
composite's own half-float write truncates `direct + correction` to a whole step
of the shaded value, about 6e-4 of it.

Measured in one single-frame capture: 622,452 of 669,230 pixels were exactly one
step under the `direct_only` view.

`shadow_filter.comp` now takes `SHADOW_FILTER_RATIO_DEADBAND` (2^-10, in
`shader_constants_data.rs`) off the size of the difference before it writes the
correction. A change inside the storage resolution is not a filter result. The
lit offset on the contact floor goes from about 8e-4 below the reference to about
0.

## #7782: the block's contact shadow edge

The reference film was `<rfilter type="box"/>`, a one-pixel area average. The
engine is point-sampled under `--rt-test-no-jitter`. At a contact edge sharper
than a pixel the two differ, and the block band's worst pixel read 0.144.

The A5 contact rungs (`contact`, `contact-flat`) now export a Gaussian film
filter (`RungMeasurements::point_film`, `POINT_FILM_STDDEV_PX` in
`mitsuba_export.rs`). Mitsuba's box filter takes no radius, so a near-point
filter is a narrow Gaussian. The other rungs keep the box.

A pure point is not the best match: the engine's edge-aware shadow filter spreads
an edge over a fraction of a pixel. One engine capture (filtered direct, tier 3,
seed 0) against references at several widths, 16384 samples:

| Film | Block worst px | Block px > 0.01 | Plank mean | Plank p95 |
|---|---|---|---|---|
| box | 0.144 | 46 | 0.00124 | 0.00762 |
| Gaussian 0.05 px | 0.058 | 43 | 0.00281 | 0.01805 |
| 0.10 px | 0.026 | 25 | 0.00178 | 0.01151 |
| **0.15 px** | **0.055** | **21** | **0.00149** | **0.00949** |
| 0.20 px | 0.085 | 26 | 0.00135 | 0.00844 |
| 0.25 px | 0.114 | 36 | 0.00127 | 0.00785 |
| 0.30 px | 0.140 | 46 | 0.00123 | 0.00751 |
| 0.50 px | 0.213 | 98 | 0.00119 | 0.00689 |

The plank p95 threshold is 0.0101, so 0.10 px fails it and 0.15 px is the
narrowest swept width inside it. The choice is fitted, not derived. At 0.15 px
the cube band's worst pixel is 0.028 (box 0.082) and the proxy's 0.031 (box
0.078); the panel band keeps 3 or more pixels above 0.05 at every width from 0.15 px up and at the box.

#7782's criterion was a worst pixel of at most 0.05. The block band is one pixel
over (0.055) at 0.15 px; the finer sweep below moves the width to 0.14 px.

## Runs

Tier 3, 64 engine frames, seeds 0 and 1, Mitsuba 3.9.1 `cuda_ad_rgb`, RTX 4070
Ti, driver 580.196.07, release build.

| Manifest | Revision | Gates | Result |
|---|---|---|---|
| [confirmation](MLIGHT_filter_storage_noise_2026-12-06.tsv) | `e5b1d7d16b95` | A2, A4, A5 | every judged row passes the table in this commit |

Before the A4 re-freeze, the same code with the dead band failed one row: A4
`penumbra` `lit_band` p95. Its value was 0.000673 (threshold 0.002), but the seed
floor was 7.33e-06 against a drift limit of 3 x 1.48e-06 + 1e-6 = 5.4e-06. The
old baseline, 0.000898, held the 8e-4 darkening. The row is re-frozen at the
new reading, baseline 0.000673 and floor 7.33e-06, with the 0.002 budget kept.

The A5 rows were not re-frozen: every one passes its existing limit, which is
looser than the new readings (block mean 0.000193 against 0.00089; plank p95
0.00949 against 0.0101). Tightening them is the owner's call.

A5 tier 3, filtered direct, before (box film, no dead band, 14a118d5c) and after:

| Band, metric | Before | After |
|---|---|---|
| block mean / p95 | 0.000879 / 0.00108 | 0.000193 / 0.000497 |
| cube mean / p95 | 0.00104 / 0.00109 | 0.000161 / 0.000457 |
| plank mean / p95 | 0.00153 / 0.0075 | 0.00149 / 0.00949 |
| panel mean / p95 | 0.00086 / 0.00110 | 0.000280 / 0.000521 |
| proxy mean / p95 | 0.00066 / 0.000975 | 0.000185 / 0.000438 |

"Before" is the frozen baseline column of the thresholds table.

## A finer film width: 0.14 px

0.10 px passes the block criterion and fails the plank p95 limit; 0.15 px does
the reverse. A sweep of 0.10 to 0.15 px in steps of 0.01 against one engine
capture (filtered direct, tier 3, seed 0; reference seed 0, 16384 samples; the
0.10 and 0.15 rows reproduce the table above) reads:

| Film | Block worst px | Plank p95 (limit 0.0101) | Flat-floor plank p95 | Panel px > 0.05 |
|---|---|---|---|---|
| 0.10 px | 0.026 | 0.0115 | 0.0115 | 4 |
| 0.11 px | 0.031 | 0.0109 | 0.0108 | 4 |
| 0.12 px | 0.037 | 0.0104 | 0.0103 | 3 |
| 0.13 px | 0.043 | 0.00999 | 0.00994 | 3 |
| **0.14 px** | **0.049** | **0.00970** | 0.00967 | 3 |
| 0.15 px | 0.055 | 0.00949 | 0.00946 | 3 |

The cube and proxy bands stay below 0.05 at every width (worst 0.029 and
0.041). The panel band's worst pixel is 0.066 at every width from 0.11 px up;
it is not part of #7782's criterion. 0.13 px also passes both, but its plank
p95 sits 1 % under its limit, so 0.14 px is the width: the widest that keeps the
block band under 0.05. A band's worst pixel is a single-pixel statistic, so the
0.049 carries seed-to-seed noise (per-pixel engine differences peak at 0.022);
the gated rows carry the limit.

`POINT_FILM_STDDEV_PX` is 0.14. The A5 gate on that build passes every judged
row ([manifest](MLIGHT_filter_storage_noise_2026-12-06_film_0.14.tsv), A5 and V9
rows; tier 3, 64 engine frames, seeds 0 and 1, release build, working tree
on top of `44021853ce12`): block mean / p95 0.000190 / 0.000497, cube
0.000156 / 0.000464, plank 0.00153 / 0.00970 (limit 0.0101), panel
0.000283 / 0.000521, proxy 0.000185 / 0.000440, every band's excluded pixels 0.
The A5 rows were not re-frozen: each passes its existing limit.
