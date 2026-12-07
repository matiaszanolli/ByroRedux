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
(the owner, 2026-12-07, pine, oak and shrub sheets): leaves on every childless branch. **Kept by the owner,
not by this rule:** a gravity turn of 45° and a disturbance turn of 1°.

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
| target height | generated height ÷ size (2006) | 63 | 1656.14 | 38 % | 15 | 0 |
| target height | generated height | 63 | 9.97 | 8 % | 47 | 47 |
| target height | larger of generated height and width | 63 | 9.09 | 14 % | 39 | 31 |
| `BNAM` height | size (2006) | 63 | 7.50 | 25 % | 20 | 18 |
| `BNAM` height | trunk length | 63 | 12.69 | 34 % | 15 | 21 |
| `BNAM` height | generated height ÷ size (2006) | 63 | 1492.12 | 34 % | 10 | 0 |
| `BNAM` height | generated height | 63 | 10.32 | 11 % | 41 | 40 |
| `BNAM` height | larger of generated height and width | 63 | 9.37 | 12 % | 42 | 39 |
| framing height | size (2006) | 63 | 7.77 | 21 % | 26 | 18 |
| framing height | trunk length | 63 | 13.56 | 30 % | 15 | 21 |
| framing height | generated height ÷ size (2006) | 63 | 1672.32 | 37 % | 14 | 0 |
| framing height | generated height | 63 | 10.41 | 11 % | 41 | 40 |
| framing height | larger of generated height and width | 63 | 9.43 | 11 % | 43 | 39 |

## The search (#7460)

Round 1 starts from the values the generator was first built with, except what the owner
chose: which branches carry leaves and the turn per unit of gravity. The search moves neither,
nor the turn per unit of disturbance. Each row changes one thing from the choices in use in its
round. *Grown*: models whose every scoring seed has
geometry, of 84. *Scale*: the row's own fitted world scale. *Height*: models within the
height limit at it. *Ground*, *Cover*: scoring seeds within those limits. *Distance*: spread
distance from each model's own reference over the models both grew, in use → rival (lower
is closer), as the mean over species groups of each group's mean. *Difference*: the same,
± twice its standard error across the groups.

### Round 1

Nothing is adopted: the search ends.

| What | Reading | Grown | Scale | Height | Ground | Cover | Models (groups) | Distance | Difference | Verdict |
|---|---|---:|---:|---:|---:|---:|---|---|---|---|
| **In use** | | 63 | 9.97 | 47 | 432 | 504 | | | | |
| Curve header `a b` | base and scale | 63 | 5.82 | 32 | 433 | 504 | 63 (18) | 0.285 → 0.466 | +0.1809 ± 0.0401 | worse |
| Curve header `c` | a share of the value | 63 | 10.03 | 48 | 408 | 504 | 63 (18) | 0.285 → 0.289 | +0.0037 ± 0.0101 | not decided |
| Curve points | straight lines | 63 | 10.25 | 45 | 434 | 504 | 63 (18) | 0.285 → 0.304 | +0.0195 ± 0.0197 | not decided |
| Where a child's curves are read | along the whole parent | 63 | 9.98 | 48 | 427 | 504 | 63 (18) | 0.285 → 0.309 | +0.0238 ± 0.0131 | worse |
| Tag 6012 counts | per parent | 4 | 9.48 | 4 | 32 | 32 | 4 (1) | 0.171 → 0.451 | +0.2801 | not decided |
| Tag 6012 counts | per parent length | 39 | 10.05 | 26 | 186 | 312 | 25 (10) | 0.243 → 0.188 | -0.0553 ± 0.0809 | not decided |
| Positive gravity | turns down | 63 | 10.39 | 39 | 384 | 504 | 63 (18) | 0.285 → 0.264 | -0.0211 ± 0.0138 | closer, but loses models or heights |
| Leaf block 6004 | is not applied | 63 | 9.97 | 47 | 434 | 504 | 63 (18) | 0.285 → 0.294 | +0.0094 ± 0.0072 | worse |
| Branches carrying leaves | the last branch level | 63 | 9.92 | 47 | 449 | 504 | 63 (18) | 0.285 → 0.281 | -0.0044 ± 0.0065 | not decided |
| Branches carrying leaves | every branch above the trunk | 63 | 10.02 | 46 | 429 | 504 | 63 (18) | 0.285 → 0.285 | +0.0000 ± 0.0061 | not decided |
| Turn per unit of gravity | 0° | 63 | 10.13 | 45 | 424 | 504 | 63 (18) | 0.285 → 0.274 | -0.0114 ± 0.0064 | closer, but loses models or heights |
| Turn per unit of gravity | 22.5° | 63 | 10.09 | 46 | 429 | 504 | 63 (18) | 0.285 → 0.276 | -0.0089 ± 0.0036 | closer, but loses models or heights |
| Turn per unit of gravity | 90° | 63 | 9.90 | 47 | 440 | 504 | 63 (18) | 0.285 → 0.293 | +0.0081 ± 0.0048 | worse |
| Turn per unit of disturbance | 0° | 63 | 9.95 | 47 | 444 | 504 | 63 (18) | 0.285 → 0.285 | -0.0004 ± 0.0022 | not decided |
| Turn per unit of disturbance | 0.5° | 63 | 9.99 | 47 | 437 | 504 | 63 (18) | 0.285 → 0.283 | -0.0020 ± 0.0020 | passes; held by the owner's choice |
| Turn per unit of disturbance | 2° | 63 | 10.25 | 47 | 404 | 504 | 63 (18) | 0.285 → 0.275 | -0.0096 ± 0.0057 | passes; held by the owner's choice |

The generator's defaults are where the search ends, at a world scale of 10.
