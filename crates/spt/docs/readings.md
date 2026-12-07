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
clearest is adopted, and all are tried again from there until none passes. **Added after the Phase 2 sheets were
seen:** the rivals for which branches carry leaves. **Chosen by eye, not by this rule**
(the owner, 2026-12-07, pine, oak and shrub sheets): leaves on every childless branch.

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
| target height | generated height ÷ size (2006) | 63 | 1654.06 | 38 % | 15 | 0 |
| target height | generated height | 63 | 10.06 | 8 % | 48 | 48 |
| target height | larger of generated height and width | 63 | 9.26 | 14 % | 35 | 31 |
| `BNAM` height | size (2006) | 63 | 7.50 | 25 % | 20 | 18 |
| `BNAM` height | trunk length | 63 | 12.69 | 34 % | 15 | 21 |
| `BNAM` height | generated height ÷ size (2006) | 63 | 1491.65 | 33 % | 10 | 0 |
| `BNAM` height | generated height | 63 | 10.31 | 11 % | 41 | 41 |
| `BNAM` height | larger of generated height and width | 63 | 9.35 | 11 % | 41 | 39 |
| framing height | size (2006) | 63 | 7.77 | 21 % | 26 | 18 |
| framing height | trunk length | 63 | 13.56 | 30 % | 15 | 21 |
| framing height | generated height ÷ size (2006) | 63 | 1679.25 | 40 % | 15 | 0 |
| framing height | generated height | 63 | 10.37 | 11 % | 41 | 41 |
| framing height | larger of generated height and width | 63 | 9.47 | 12 % | 44 | 39 |

## The search (#7460)

Round 1 starts from the values the generator was first built with, except which branches
carry leaves, which the owner chose by eye. Each row changes one thing from the choices in use in its round. *Grown*: models whose every scoring seed has
geometry, of 84. *Scale*: the row's own fitted world scale. *Height*: models within the
height limit at it. *Ground*, *Cover*: scoring seeds within those limits. *Distance*: spread
distance from each model's own reference over the models both grew, in use → rival (lower
is closer), as the mean over species groups of each group's mean. *Difference*: the same,
± twice its standard error across the groups.

### Round 1

Adopted: turn per unit of gravity, 45°.

| What | Reading | Grown | Scale | Height | Ground | Cover | Models (groups) | Distance | Difference | Verdict |
|---|---|---:|---:|---:|---:|---:|---|---|---|---|
| **In use** | | 63 | 9.90 | 48 | 452 | 504 | | | | |
| Curve header `a b` | base and scale | 63 | 5.76 | 33 | 453 | 504 | 63 (18) | 0.294 → 0.476 | +0.1821 ± 0.0400 | worse |
| Curve header `c` | a share of the value | 63 | 9.87 | 48 | 418 | 504 | 63 (18) | 0.294 → 0.304 | +0.0102 ± 0.0104 | not decided |
| Curve points | straight lines | 63 | 10.13 | 46 | 442 | 504 | 63 (18) | 0.294 → 0.317 | +0.0232 ± 0.0211 | worse |
| Where a child's curves are read | along the whole parent | 63 | 9.84 | 48 | 449 | 504 | 63 (18) | 0.294 → 0.322 | +0.0283 ± 0.0126 | worse |
| Tag 6012 counts | per parent | 4 | 9.25 | 4 | 32 | 32 | 4 (1) | 0.177 → 0.435 | +0.2577 | not decided |
| Tag 6012 counts | per parent length | 39 | 9.92 | 26 | 225 | 312 | 25 (10) | 0.253 → 0.189 | -0.0637 ± 0.0740 | not decided |
| Positive gravity | turns down | 63 | 11.19 | 33 | 358 | 504 | 63 (18) | 0.294 → 0.260 | -0.0341 ± 0.0316 | closer, but loses models or heights |
| Leaf block 6004 | is not applied | 63 | 9.90 | 48 | 453 | 504 | 63 (18) | 0.294 → 0.304 | +0.0105 ± 0.0083 | worse |
| Branches carrying leaves | the last branch level | 63 | 9.96 | 48 | 451 | 504 | 63 (18) | 0.294 → 0.283 | -0.0111 ± 0.0077 | passes; held by the owner's choice |
| Branches carrying leaves | every branch above the trunk | 63 | 10.00 | 48 | 431 | 504 | 63 (18) | 0.294 → 0.291 | -0.0029 ± 0.0073 | not decided |
| Turn per unit of gravity | 0° | 63 | 10.15 | 45 | 427 | 504 | 63 (18) | 0.294 → 0.273 | -0.0207 ± 0.0110 | closer, but loses models or heights |
| Turn per unit of gravity | 45° | 63 | 10.06 | 48 | 443 | 504 | 63 (18) | 0.294 → 0.280 | -0.0137 ± 0.0059 | **adopted** |
| Turn per unit of gravity | 180° | 63 | 9.88 | 48 | 456 | 504 | 63 (18) | 0.294 → 0.310 | +0.0163 ± 0.0077 | worse |
| Turn per unit of disturbance | 0° | 63 | 9.89 | 48 | 455 | 504 | 63 (18) | 0.294 → 0.295 | +0.0014 ± 0.0021 | not decided |
| Turn per unit of disturbance | 0.5° | 63 | 9.88 | 48 | 455 | 504 | 63 (18) | 0.294 → 0.295 | +0.0017 ± 0.0016 | worse |
| Turn per unit of disturbance | 2° | 63 | 10.13 | 47 | 426 | 504 | 63 (18) | 0.294 → 0.283 | -0.0104 ± 0.0055 | closer, but loses models or heights |

### Round 2

Nothing passes: the search ends.

| What | Reading | Grown | Scale | Height | Ground | Cover | Models (groups) | Distance | Difference | Verdict |
|---|---|---:|---:|---:|---:|---:|---|---|---|---|
| **In use** | | 63 | 10.06 | 48 | 443 | 504 | | | | |
| Curve header `a b` | base and scale | 63 | 5.79 | 32 | 435 | 504 | 63 (18) | 0.280 → 0.470 | +0.1904 ± 0.0410 | worse |
| Curve header `c` | a share of the value | 63 | 10.06 | 47 | 417 | 504 | 63 (18) | 0.280 → 0.288 | +0.0076 ± 0.0095 | not decided |
| Curve points | straight lines | 63 | 10.30 | 45 | 431 | 504 | 63 (18) | 0.280 → 0.302 | +0.0216 ± 0.0204 | worse |
| Where a child's curves are read | along the whole parent | 63 | 10.08 | 48 | 442 | 504 | 63 (18) | 0.280 → 0.304 | +0.0241 ± 0.0123 | worse |
| Tag 6012 counts | per parent | 4 | 9.48 | 4 | 32 | 32 | 4 (1) | 0.172 → 0.451 | +0.2788 | not decided |
| Tag 6012 counts | per parent length | 39 | 10.05 | 26 | 186 | 312 | 25 (10) | 0.239 → 0.188 | -0.0507 ± 0.0807 | not decided |
| Positive gravity | turns down | 63 | 10.45 | 42 | 411 | 504 | 63 (18) | 0.280 → 0.263 | -0.0171 ± 0.0133 | closer, but loses models or heights |
| Leaf block 6004 | is not applied | 63 | 10.06 | 48 | 444 | 504 | 63 (18) | 0.280 → 0.289 | +0.0094 ± 0.0072 | worse |
| Branches carrying leaves | the last branch level | 63 | 10.05 | 48 | 441 | 504 | 63 (18) | 0.280 → 0.274 | -0.0064 ± 0.0075 | not decided |
| Branches carrying leaves | every branch above the trunk | 63 | 10.04 | 47 | 424 | 504 | 63 (18) | 0.280 → 0.284 | +0.0040 ± 0.0077 | not decided |
| Turn per unit of gravity | 0° | 63 | 10.15 | 45 | 427 | 504 | 63 (18) | 0.280 → 0.273 | -0.0070 ± 0.0053 | closer, but loses models or heights |
| Turn per unit of gravity | 22.5° | 63 | 10.14 | 46 | 438 | 504 | 63 (18) | 0.280 → 0.275 | -0.0054 ± 0.0029 | closer, but loses models or heights |
| Turn per unit of gravity | 90° | 63 | 9.90 | 48 | 452 | 504 | 63 (18) | 0.280 → 0.294 | +0.0137 ± 0.0059 | worse |
| Turn per unit of disturbance | 0° | 63 | 9.97 | 48 | 450 | 504 | 63 (18) | 0.280 → 0.284 | +0.0038 ± 0.0026 | worse |
| Turn per unit of disturbance | 0.5° | 63 | 10.02 | 48 | 447 | 504 | 63 (18) | 0.280 → 0.282 | +0.0019 ± 0.0017 | worse |
| Turn per unit of disturbance | 2° | 63 | 10.30 | 47 | 416 | 504 | 63 (18) | 0.280 → 0.273 | -0.0065 ± 0.0059 | closer, but loses models or heights |

The generator's defaults are where the search ends, at a world scale of 10.
