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

83 of 84 models have geometry on every scoring seed. Heights and widths are means over those
seeds at world scale 1. *Constant*: the median ratio of the height wanted to the quantity.
*Off by*: the median share a model's own ratio is off it. The last two columns count models
within 15 % at that constant and at the world scale in use, 10. `BNAM` is record data that no
image enters; the target is the reference's height (TREE-GEN-008).

| Height wanted | From | Models | Constant | Off by | Within, at it | Within, at 10 |
|---|---|---:|---:|---:|---:|---:|
| target height | size (2006) | 83 | 6.64 | 30 % | 17 | 13 |
| target height | trunk length | 83 | 15.47 | 43 % | 21 | 21 |
| target height | generated height ÷ size (2006) | 83 | 1402.75 | 44 % | 6 | 0 |
| target height | generated height | 83 | 10.21 | 9 % | 60 | 60 |
| target height | larger of generated height and width | 83 | 8.46 | 18 % | 40 | 36 |
| `BNAM` height | size (2006) | 83 | 6.67 | 33 % | 16 | 18 |
| `BNAM` height | trunk length | 83 | 15.99 | 56 % | 18 | 21 |
| `BNAM` height | generated height ÷ size (2006) | 83 | 1411.02 | 42 % | 5 | 0 |
| `BNAM` height | generated height | 83 | 10.66 | 13 % | 46 | 50 |
| `BNAM` height | larger of generated height and width | 83 | 9.29 | 15 % | 45 | 43 |
| framing height | size (2006) | 83 | 6.67 | 31 % | 18 | 18 |
| framing height | trunk length | 83 | 15.99 | 56 % | 20 | 21 |
| framing height | generated height ÷ size (2006) | 83 | 1659.38 | 48 % | 15 | 0 |
| framing height | generated height | 83 | 10.68 | 14 % | 48 | 50 |
| framing height | larger of generated height and width | 83 | 9.33 | 14 % | 46 | 43 |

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
| **In use** | | 83 | 10.21 | 60 | 651 | 664 | | | | |
| Curve header `a b` | base and scale | 83 | 6.24 | 34 | 573 | 664 | 83 (22) | 0.271 → 0.417 | +0.1461 ± 0.0409 | worse |
| Curve header `c` | a share of the value | 83 | 10.14 | 58 | 520 | 664 | 83 (22) | 0.271 → 0.288 | +0.0173 ± 0.0143 | worse |
| Curve points | straight lines | 83 | 10.46 | 63 | 651 | 664 | 83 (22) | 0.271 → 0.291 | +0.0203 ± 0.0174 | worse |
| Where a child's curves are read | along the whole parent | 83 | 10.21 | 55 | 631 | 664 | 83 (22) | 0.271 → 0.296 | +0.0252 ± 0.0217 | worse |
| Tag 6012 counts | per parent | 6 | 9.49 | 6 | 48 | 48 | 6 (2) | 0.262 → 0.359 | +0.0972 ± 0.2715 | not decided |
| Tag 6012 counts | per parent length | 42 | 9.91 | 29 | 324 | 336 | 42 (15) | 0.264 → 0.182 | -0.0815 ± 0.0772 | closer, but loses models or heights |
| Positive gravity | turns down | 83 | 10.59 | 53 | 534 | 664 | 83 (22) | 0.271 → 0.253 | -0.0183 ± 0.0150 | closer, but loses models or heights |
| Leaf block 6004 | is not applied | 83 | 10.21 | 60 | 651 | 664 | 83 (22) | 0.271 → 0.280 | +0.0088 ± 0.0068 | worse |
| Branches carrying leaves | the last branch level | 83 | 10.13 | 60 | 651 | 664 | 83 (22) | 0.271 → 0.262 | -0.0086 ± 0.0146 | not decided |
| Branches carrying leaves | every branch above the trunk | 83 | 10.21 | 60 | 651 | 664 | 83 (22) | 0.271 → 0.273 | +0.0024 ± 0.0038 | not decided |
| Turn per unit of gravity | 0° | 83 | 10.29 | 59 | 642 | 664 | 83 (22) | 0.271 → 0.262 | -0.0089 ± 0.0065 | closer, but loses models or heights |
| Turn per unit of gravity | 22.5° | 83 | 10.18 | 59 | 648 | 664 | 83 (22) | 0.271 → 0.268 | -0.0025 ± 0.0028 | not decided |
| Turn per unit of gravity | 90° | 83 | 10.10 | 60 | 664 | 664 | 83 (22) | 0.271 → 0.281 | +0.0103 ± 0.0056 | worse |
| Turn per unit of disturbance | 0° | 83 | 10.04 | 59 | 664 | 664 | 83 (22) | 0.271 → 0.279 | +0.0086 ± 0.0046 | worse |
| Turn per unit of disturbance | 0.5° | 83 | 10.10 | 60 | 662 | 664 | 83 (22) | 0.271 → 0.276 | +0.0056 ± 0.0036 | worse |
| Turn per unit of disturbance | 2° | 83 | 10.46 | 60 | 520 | 664 | 83 (22) | 0.271 → 0.261 | -0.0098 ± 0.0093 | passes; held by the owner's choice |

The generator's defaults are where the search ends, at a world scale of 10.
