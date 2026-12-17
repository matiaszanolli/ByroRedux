# RCG Phase 1 — the random launch order in the real update shader (2026-12-17)

Follow-up to [the order experiment](RCG_phase1_order_experiment_2026-12-17.md), which found that the order the GPU launches the
update threads in picks the sample the cache's last-writer update keeps, and measured a random order on a throwaway patch. This file
measures the same order built into `radiance_cache_update.comp` (`updateBlockOfThread`, commit `8f2fc9ac4`; the sweep ran on the
working tree that became it). Raw rows: [sweeps](RCG_phase1_launch_order_fix_8f2fc9ac4.tsv).

RTX 4070 Ti, release build, box rung (`lambert-box`), tier 2, `indirect_only`, cache on (`--rt-test-lod-telemetry`), level scheme as
built, six seeds per arm, one run of each, [`a7_seed_sweep.py`](../../scripts/m-light/a7_seed_sweep.py), reference cache warm. The
as-built control is a binary of the previous shader (`5598edc50`) run in the same session after the new one, the cache-off control
the new binary with the cache off.

## Result

The built order reproduces the experiment's permuted arm: the A7 mean on all three regions is within 0.5 standard errors of it and
within 0.4 of the summed mean. The as-built control in the same session lands where the earlier as-built runs did, so the shift of
+0.24 to +0.50 is the shader's, not the session's. The seed spread is not removed.

## A7

Energy deficit against the 1024 spp reference (1 − engine ÷ reference; negative = engine above it), mean ± standard deviation over
six seeds, with the standard error of the mean (standard deviation ÷ √5, the order experiment's convention).

| Arm | box_floor | box_back | box_ceiling |
|---|---|---|---|
| **built order (this shader)** | +0.226 ± 0.100 (se 0.045) | +0.250 ± 0.123 (se 0.055) | +0.135 ± 0.098 (se 0.044) |
| as-built control, same session | −0.010 ± 0.273 (se 0.122) | −0.247 ± 0.222 (se 0.099) | −0.180 ± 0.257 (se 0.115) |
| as built, three earlier runs pooled (18 seeds) | −0.054 ± 0.195 (se 0.047) | −0.286 ± 0.222 (se 0.054) | −0.227 ± 0.185 (se 0.045) |
| experiment's permuted arm | +0.243 ± 0.151 (se 0.067) | +0.285 ± 0.089 (se 0.040) | +0.139 ± 0.140 (se 0.062) |
| summed (overwrite experiment) | +0.235 ± 0.002 | +0.227 ± 0.002 | +0.130 ± 0.002 |
| cache off | +0.419 | +0.424 | +0.328 |

Differences, in standard errors of the difference:

| | box_floor | box_back | box_ceiling |
|---|---|---|---|
| built − experiment's permuted arm | −0.017 (0.2) | −0.035 (0.5) | −0.004 (0.1) |
| built − summed | −0.009 (0.2) | +0.023 (0.4) | +0.005 (0.1) |
| built − as-built control, same session | +0.236 (1.8) | +0.498 (4.4) | +0.315 (2.6) |
| built − as built, pooled | +0.280 (4.3) | +0.536 (7.0) | +0.362 (5.7) |
| as-built control − as built, pooled (session drift) | +0.044 (0.3) | +0.039 (0.3) | +0.047 (0.4) |

The cache-off rows reproduce the earlier harness values to the digit, so the reference and the scene did not move.

## Per-pixel relative error

Mean and 95th percentile of |engine − reference| ÷ the region's mean reference, averaged over the six seeds.

| Arm | box_floor | box_back | box_ceiling |
|---|---|---|---|
| built order | 0.323 / 0.726 | 0.307 / 0.639 | 0.235 / 0.645 |
| as-built control, same session | 0.350 / 0.862 | 0.348 / 0.758 | 0.279 / 0.657 |
| experiment's permuted arm | 0.337 / 0.735 | 0.319 / 0.666 | 0.261 / 0.694 |
| cache off | 0.419 / 0.761 | 0.424 / 0.679 | 0.330 / 0.635 |

The per-pixel figures carry no standard error here and the arms sit within a few hundredths of each other. I read no ranking out of
them.

## What it shows

- The shader as built agrees with the throwaway patch it came from: same A7 mean, to within the noise, on all three regions. That
  is the check the experiment's numbers carry over to the code at HEAD.
- With the bias gone the cache leaves a deficit of 0.135 to 0.250 on this rung. It recovers 46 %, 41 % and 59 % of the cache-off
  deficit on the floor, back wall and ceiling. The as-built reading, above the reference on every region, came with the survivor
  bias the order experiment measured.
- The six-seed standard deviations (0.100, 0.123, 0.098) read about half the pooled as-built ones (0.195, 0.222, 0.185). A
  six-seed standard deviation is uncertain by about 30 %, the experiment's permuted arm read 0.09 to 0.15, and the same-session
  control read 0.22 to 0.27, so I do not read a change in the spread out of this. The per-seed floor deficits still range from
  +0.096 to +0.397. Against the summed update's 0.002, one sample per voxel per frame is still the cache's noise, and a budget
  comparison of its A7 rows is still not possible on this rung.

## What it does not show

- **The survivor probe was not repeated.** The 0.92 ± 0.12 ratio of the survivor to the voxel's mean is the experiment patch's. Here
  the A7 means agree with it; I did not read the sample ratio back from the real shader.
- **Tier 2 only, one run, one GPU, driver and resolution.** The Phase 1 rows at tiers 1 and 3, the RCG-LOD-001 band, the
  RCG-PERF-004 flatness figure and the RCG-VAL-003 variance in [the Phase 1 measurements](RCG_phase1_cache_measurements_2026-12-17.md)
  were taken with the previous order and were not re-measured.
- **The pass's GPU cost.** The mapping adds a 64-bit remainder per update thread (about 37 000 threads at 1280 × 720, tier 2). I did
  not time it.
- **Why a late-launched sample ran brighter**, and the last-quarter arm that disagreed with the summed mean, stay as the order
  experiment left them.
- **Any gate.** The budgets are the owner's (Q6); nothing here is a pass or a fail.

## Reproduce

`cargo build --release -p byroredux`, then `a7_seed_sweep.py REPO OUTDIR REFERENCE_CACHE cache,control 6` as the script's header
says. The as-built control is the same command against a binary built from `5598edc50`. Unit tests for the mapping are in
`crates/renderer/src/vulkan/radiance_cache.rs` (`the_update_launch_order_*`, `the_last_launched_threads_*`).
