# RCG Phase 1 — the random launch order in the real update shader (2026-12-17)

Follow-up to [the order experiment](RCG_phase1_order_experiment_2026-12-17.md), which found that the order the GPU launches the
update threads in picks the sample the cache's last-writer update keeps, and measured a random order on a throwaway patch. This file
measures the same order built into `radiance_cache_update.comp` (`updateBlockOfThread`, commit `8f2fc9ac4`; the sweep ran on the
working tree that became it). Raw rows: [sweeps](RCG_phase1_launch_order_fix_8f2fc9ac4.tsv), [survivor probe](RCG_phase1_launch_order_fix_probe_40fd300d4.tsv).

RTX 4070 Ti, release build, box rung (`lambert-box`), tier 2, `indirect_only`, cache on (`--rt-test-lod-telemetry`), level scheme as
built, six seeds per arm, one run of each, [`a7_seed_sweep.py`](../../scripts/m-light/a7_seed_sweep.py), reference cache warm. The
as-built control is a binary of the previous shader (`5598edc50`) run in the same session after the new one, the cache-off control
the new binary with the cache off.

## Result

The built order reproduces the experiment's permuted arm: the A7 mean on all three regions is within 0.5 standard errors of it and
within 0.4 of the summed mean. The as-built control in the same session lands where the earlier as-built runs did, so the shift of
+0.24 to +0.50 is the shader's, not the session's. The seed spread is not removed. Read back from the cache, the sample the built
shader keeps is 0.94 times the mean of the samples that landed in its voxel (1.30 with the old order in the same session).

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

## The survivor against the voxel's mean

The order experiment's probe, unchanged ([patch](RCG_phase1_order_experiment_2026-12-17.md#the-patches-experiment-only)): the update
pass also sums every sample that lands in a voxel in fixed point, and the resolve pass reads back the survivor's channel mean and the
mean of all the voxel's samples through the `gi.cache` counters. The ratio is the survivor's mean over the 8 entries ÷ the all-sample
mean over the 8 entries, per read. It ran in a
throwaway worktree at `40fd300d4` with its own build directory, on the real shader (random order) and on the same shader with the
old thread-to-block identity restored, same session, `--cornell-reference lambert-box --rt-test-ray-quality-tier 2
--rt-test-lod-telemetry --bench-hold`, a held static frame, 60 `gi.cache` reads per run, seed offsets 0 and 1.

| Arm | Run | Survivor ÷ voxel mean, mean of the 60 per-read ratios ± se | Ratio of the means | Survivor mean | All-sample mean |
|---|---|---|---|---|---|
| built order | seed 0 | 0.893 ± 0.093 | 0.892 | 0.3277 | 0.3675 |
| built order | seed 1 | 0.993 ± 0.112 | 0.991 | 0.3620 | 0.3651 |
| **built order, pooled (120 reads)** | | **0.943 ± 0.073** | **0.941** (bootstrap 95 % 0.81 to 1.09) | 0.3449 | 0.3663 |
| old identity order | seed 0 | 1.374 ± 0.198 | 1.367 | 0.5013 | 0.3668 |
| old identity order | seed 1 | 1.224 ± 0.179 | 1.233 | 0.4513 | 0.3660 |
| **old identity order, pooled (120 reads)** | | **1.299 ± 0.133** | **1.300** (bootstrap 95 % 1.06 to 1.58) | 0.4763 | 0.3664 |

- **Built against the experiment's patch:** 0.943 ± 0.073 against 0.92 ± 0.12; the old order reproduces the earlier as-built
  1.37 ± 0.18 (1.37 and 1.22 here).
- **Built against the old order:** the ratio of the means differs by +0.36 (bootstrap 95 % +0.07 to +0.67; resampling the reads
  gave a difference at or below zero in 0.7 % of draws). The all-sample mean is the same in all four runs (0.3651 to 0.3675), so
  the difference is in the survivor alone.
- **Built against 1:** the interval includes 1, so the built order's pick reads as unbiased on this scene; it does not read
  as exactly 1, and 0.89 and 0.99 are the two runs.
- **Spread:** the per-read ratio is heavy-tailed (standard deviation 0.72 and 0.87 built, 1.54 and 1.39 old; largest read 4.5 built,
  7.6 old), which is why the intervals are wide. One sample per voxel per frame is still one sample.

## What it shows

- The shader as built agrees with the throwaway patch it came from: same A7 mean, to within the noise, on all three regions, and the
  same survivor ratio (0.94 ± 0.07 against 0.92 ± 0.12). That is the check the experiment's numbers carry over to the code at HEAD.
- With the bias gone the cache leaves a deficit of 0.135 to 0.250 on this rung. It recovers 46 %, 41 % and 59 % of the cache-off
  deficit on the floor, back wall and ceiling. The as-built reading, above the reference on every region, came with the survivor
  bias the order experiment measured.
- The six-seed standard deviations (0.100, 0.123, 0.098) read about half the pooled as-built ones (0.195, 0.222, 0.185). A
  six-seed standard deviation is uncertain by about 30 %, the experiment's permuted arm read 0.09 to 0.15, and the same-session
  control read 0.22 to 0.27, so I do not read a change in the spread out of this. The per-seed floor deficits still range from
  +0.096 to +0.397. Against the summed update's 0.002, one sample per voxel per frame is still the cache's noise, and a budget
  comparison of its A7 rows is still not possible on this rung.

## What it does not show

- **The probe adds atomics to the update pass**, as it did in the order experiment, so it times and orders the threads a little
  differently from the shader as committed; the ratio is read from a probe build, not from `8f2fc9ac4` itself. The bench line's
  `gpu_cache_update` read 0.10 ms in two of the four runs and 0.48 to 0.49 ms in the other two, split evenly between the arms, and
  the held run is CPU-bound, so it is no reading of the order's cost. The cost is timed separately, per frame and in paired
  halves of one run: [launch-order cost](RCG_phase1_launch_order_cost_2026-12-17.md).
- **One scene, one held frame, two seeds per arm**, and the ratio pools the 8 entries; whether each entry is unbiased on its own
  was not read.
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
says. The survivor probe is the order experiment's patch and held run, applied to a worktree of this commit. The as-built control is the same command against a binary built from `5598edc50`. Unit tests for the mapping are in
`crates/renderer/src/vulkan/radiance_cache.rs` (`the_update_launch_order_*`, `the_last_launched_threads_*`).
