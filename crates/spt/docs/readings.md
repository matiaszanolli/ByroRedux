# SpeedTree `.spt` readings against their rivals

**Generated** by `crates/spt/examples/spt_compare.rs --readings`; do not edit. Method and
rule: `crates/spt/src/recon/fit.rs`.

84 distinct tuning-set models, none exempt, each with the first record that names it
(0 more could not be read or framed). No held-out model is grown. **This is evidence
for choosing defaults, not a verification of any name** (TREE-VER-010 runs on held-out
species).

The rule, set before any rival was run: a rival passes if, with its own fitted world
scale, its spread distance is lower than the reading in use by more than twice the standard
error across species groups, it grows no fewer models, and it brings no fewer within the
height limit. **Added after the first round was seen:** of the rivals that pass, only the
clearest is adopted, and all are tried again from there until none passes.

## What one constant explains (#7459)

63 of 84 models have geometry on every scoring seed. Heights and widths are means over those
seeds at world scale 1. *Constant*: the median ratio of the height wanted to the quantity.
*Off by*: the median share a model's own ratio is off it. The last two columns count models
within 15 % at that constant and at the world scale in use, 10. `BNAM` is record data that no
image enters; the target is the reference's height (TREE-GEN-008).

| Height wanted | From | Models | Constant | Off by | Within, at it | Within, at 10 |
|---|---|---:|---:|---:|---:|---:|
| target height | size (2006) | 63 | 7.74 | 21 % | 28 | 13 |
| target height | trunk length | 63 | 13.38 | 27 % | 17 | 21 |
| target height | generated height ÷ size (2006) | 63 | 1655.85 | 38 % | 15 | 0 |
| target height | generated height | 63 | 10.05 | 8 % | 48 | 48 |
| target height | larger of generated height and width | 63 | 9.11 | 15 % | 35 | 31 |
| `BNAM` height | size (2006) | 63 | 7.50 | 25 % | 20 | 18 |
| `BNAM` height | trunk length | 63 | 12.69 | 34 % | 15 | 21 |
| `BNAM` height | generated height ÷ size (2006) | 63 | 1492.37 | 34 % | 10 | 0 |
| `BNAM` height | generated height | 63 | 10.34 | 11 % | 41 | 41 |
| `BNAM` height | larger of generated height and width | 63 | 9.35 | 11 % | 42 | 39 |
| framing height | size (2006) | 63 | 7.77 | 21 % | 26 | 18 |
| framing height | trunk length | 63 | 13.56 | 30 % | 15 | 21 |
| framing height | generated height ÷ size (2006) | 63 | 1683.50 | 40 % | 17 | 0 |
| framing height | generated height | 63 | 10.58 | 12 % | 39 | 41 |
| framing height | larger of generated height and width | 63 | 9.35 | 11 % | 42 | 39 |

## The search (#7460)

Round 1 starts from the values the generator was first built with. Each row changes one
thing from the choices in use in its round. *Grown*: models whose every scoring seed has
geometry, of 84. *Scale*: the row's own fitted world scale. *Height*: models within the
height limit at it. *Ground*, *Cover*: scoring seeds within those limits. *Distance*: spread
distance from each model's own reference over the models both grew, in use → rival (lower
is closer), as the mean over species groups of each group's mean. *Difference*: the same,
± twice its standard error across the groups.

### Round 1

Adopted: turn per unit of gravity, 45°.

| What | Reading | Grown | Scale | Height | Ground | Cover | Models (groups) | Distance | Difference | Verdict |
|---|---|---:|---:|---:|---:|---:|---|---|---|---|
| **In use** | | 63 | 9.96 | 48 | 451 | 504 | | | | |
| Curve header `a b` | base and scale | 63 | 5.76 | 33 | 456 | 504 | 63 (18) | 0.283 → 0.472 | +0.1896 ± 0.0409 | worse |
| Curve header `c` | a share of the value | 63 | 10.07 | 47 | 421 | 504 | 63 (18) | 0.283 → 0.290 | +0.0070 ± 0.0124 | not decided |
| Curve points | straight lines | 63 | 10.11 | 46 | 455 | 504 | 63 (18) | 0.283 → 0.310 | +0.0269 ± 0.0210 | worse |
| Where a child's curves are read | along the whole parent | 63 | 9.97 | 48 | 448 | 504 | 63 (18) | 0.283 → 0.306 | +0.0239 ± 0.0129 | worse |
| Tag 6012 counts | per parent | 4 | 9.25 | 4 | 32 | 32 | 4 (1) | 0.180 → 0.435 | +0.2548 | not decided |
| Tag 6012 counts | per parent length | 39 | 9.92 | 26 | 225 | 312 | 25 (10) | 0.240 → 0.189 | -0.0511 ± 0.0738 | not decided |
| Positive gravity | turns down | 63 | 11.17 | 32 | 353 | 504 | 63 (18) | 0.283 → 0.258 | -0.0246 ± 0.0334 | not decided |
| Leaf block 6004 | is not applied | 63 | 10.04 | 48 | 456 | 504 | 63 (18) | 0.283 → 0.292 | +0.0092 ± 0.0120 | not decided |
| Turn per unit of gravity | 0° | 63 | 10.16 | 45 | 427 | 504 | 63 (18) | 0.283 → 0.266 | -0.0163 ± 0.0109 | closer, but loses models or heights |
| Turn per unit of gravity | 45° | 63 | 10.05 | 48 | 441 | 504 | 63 (18) | 0.283 → 0.274 | -0.0090 ± 0.0050 | **adopted** |
| Turn per unit of gravity | 180° | 63 | 9.92 | 49 | 456 | 504 | 63 (18) | 0.283 → 0.300 | +0.0175 ± 0.0084 | worse |
| Turn per unit of disturbance | 0° | 63 | 9.91 | 48 | 456 | 504 | 63 (18) | 0.283 → 0.287 | +0.0044 ± 0.0023 | worse |
| Turn per unit of disturbance | 0.5° | 63 | 9.94 | 48 | 457 | 504 | 63 (18) | 0.283 → 0.285 | +0.0026 ± 0.0016 | worse |
| Turn per unit of disturbance | 2° | 63 | 10.15 | 48 | 426 | 504 | 63 (18) | 0.283 → 0.275 | -0.0077 ± 0.0049 | passes; not the clearest |

### Round 2

Nothing passes: the search ends.

| What | Reading | Grown | Scale | Height | Ground | Cover | Models (groups) | Distance | Difference | Verdict |
|---|---|---:|---:|---:|---:|---:|---|---|---|---|
| **In use** | | 63 | 10.05 | 48 | 441 | 504 | | | | |
| Curve header `a b` | base and scale | 63 | 5.79 | 32 | 437 | 504 | 63 (18) | 0.274 → 0.467 | +0.1933 ± 0.0418 | worse |
| Curve header `c` | a share of the value | 63 | 10.10 | 46 | 418 | 504 | 63 (18) | 0.274 → 0.282 | +0.0086 ± 0.0127 | not decided |
| Curve points | straight lines | 63 | 10.21 | 45 | 440 | 504 | 63 (18) | 0.274 → 0.297 | +0.0237 ± 0.0202 | worse |
| Where a child's curves are read | along the whole parent | 63 | 10.09 | 48 | 440 | 504 | 63 (18) | 0.274 → 0.296 | +0.0225 ± 0.0126 | worse |
| Tag 6012 counts | per parent | 4 | 9.48 | 4 | 32 | 32 | 4 (1) | 0.171 → 0.451 | +0.2794 | not decided |
| Tag 6012 counts | per parent length | 39 | 10.05 | 26 | 186 | 312 | 25 (10) | 0.231 → 0.188 | -0.0431 ± 0.0807 | not decided |
| Positive gravity | turns down | 63 | 10.44 | 41 | 410 | 504 | 63 (18) | 0.274 → 0.260 | -0.0141 ± 0.0149 | not decided |
| Leaf block 6004 | is not applied | 63 | 10.06 | 48 | 447 | 504 | 63 (18) | 0.274 → 0.285 | +0.0116 ± 0.0115 | worse |
| Turn per unit of gravity | 0° | 63 | 10.16 | 45 | 427 | 504 | 63 (18) | 0.274 → 0.266 | -0.0073 ± 0.0061 | closer, but loses models or heights |
| Turn per unit of gravity | 22.5° | 63 | 10.14 | 45 | 438 | 504 | 63 (18) | 0.274 → 0.268 | -0.0058 ± 0.0035 | closer, but loses models or heights |
| Turn per unit of gravity | 90° | 63 | 9.96 | 48 | 451 | 504 | 63 (18) | 0.274 → 0.283 | +0.0090 ± 0.0050 | worse |
| Turn per unit of disturbance | 0° | 63 | 9.97 | 47 | 451 | 504 | 63 (18) | 0.274 → 0.277 | +0.0035 ± 0.0021 | worse |
| Turn per unit of disturbance | 0.5° | 63 | 10.02 | 47 | 448 | 504 | 63 (18) | 0.274 → 0.275 | +0.0012 ± 0.0014 | not decided |
| Turn per unit of disturbance | 2° | 63 | 10.28 | 47 | 413 | 504 | 63 (18) | 0.274 → 0.268 | -0.0059 ± 0.0056 | closer, but loses models or heights |

The generator's defaults are where the search ends, at a world scale of 10.
