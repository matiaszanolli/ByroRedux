# RCG Phase 1 — the level band, and what two bands do to A7 (2026-12-17)

[The Phase 1 measurements](RCG_phase1_cache_measurements_2026-12-17.md) found that the level scheme holds no band (voxel edge
÷ distance spans 2.6 to 6,630). This records the replacement, a logarithmic series, and a six-seed A7 sweep of two bands on the
box rung. Raw rows: [RCG_phase1_level_band_10dbf012e.tsv](RCG_phase1_level_band_10dbf012e.tsv). RTX 4070 Ti, release build, box
rung (`lambert-box`), tier 2, `indirect_only`, cache on (`--rt-test-lod-telemetry`), 20 warm-up and 64 captured frames, six seeds.

## The scheme

`radianceCacheLevel` is `floor(log_BASE(dist / BIAS))`, never below 0 and bounded by the header's `cacheLevelCount` (8). The voxel
edge of level k is `SCENE_SCALE × BASE^k`. From `BIAS` outward the ratio of voxel edge to distance lies in
`(SCENE_SCALE / (BIAS × BASE), SCENE_SCALE / BIAS]`, a band one `BASE` wide. Nearer than `BIAS` the minimum voxel, `SCENE_SCALE`,
holds and the ratio rises above the band, to 3.5 at the 5 BU near plane for a 17.5 BU voxel.

| | SCENE_SCALE | BASE | BIAS | Band (edge ÷ distance) | Level at 400,000 BU |
|---|---|---|---|---|---|
| Before (2026-12-13 refit) | 64 | 4 | 8 | 2.6 to 6,630, no band | 7 (top, from 158 BU) |
| Measured, first | 17.5 | 4 | 87.5 | 0.05 to 0.2 | 6 |
| **Built (`10dbf012e`)** | 17.5 | 4 | 350 | 0.0125 to 0.05 | 5 |

17.5 BU is 25 cm at 70 BU per metre. The first band was the recommended one; the second was chosen after the sweep below showed the
box rung on 1 m voxels under the first.

## Which level the box rung's lookups land on

Read from the `radiance_cache` debug view (`a06cc54c2`) on `lambert-box`, tier 2, 90 frames, the central 1,020 columns:

| Bias | Level 0 (17.5 BU) | Level 1 (70 BU) | No lookup |
|---|---|---|---|
| 87.5 | 22.8 % | 53.3 % | 24.0 % |
| 350 | 76.0 % | none | 24.0 % |

The camera stands 350 to 490 BU from the room. The 24 % that make no lookup are traced paths that reach no surface (the box is
open at +Z).

## A7 on the box rung

Energy deficit against the 1024 spp reference (1 − engine ÷ reference; negative = engine above it), mean ± standard deviation over
six seeds.

| Arm | box_floor | box_back | box_ceiling |
|---|---|---|---|
| Built, bias 350 (25 cm voxels) | +0.392 ± 0.001 | +0.394 ± 0.005 | +0.272 ± 0.006 |
| Bias 87.5 (25 cm and 1 m voxels) | +0.237 ± 0.012 | +0.257 ± 0.013 | +0.363 ± 0.013 |
| Before, built launch order ([launch-order fix](RCG_phase1_launch_order_fix_2026-12-17.md)) | +0.226 ± 0.100 | +0.250 ± 0.123 | +0.135 ± 0.098 |
| Cache off | +0.419 | +0.424 | +0.328 |

The cache-off rows reproduce the earlier harness values to the digit, so the reference and the scene did not move.

Against the cache-off control (deficit − control; negative = the cache adds energy):

| Arm | box_floor | box_back | box_ceiling |
|---|---|---|---|
| Built, bias 350 | −0.027 | −0.030 | −0.056 |
| Bias 87.5 | −0.182 | −0.167 | +0.035 |

Per-pixel relative error, mean / 95th percentile of |engine − reference| ÷ the region's mean reference, over the six seeds:

| Arm | box_floor | box_back | box_ceiling |
|---|---|---|---|
| Built, bias 350 | 0.392 / 0.709 | 0.394 / 0.629 | 0.273 / 0.528 |
| Bias 87.5 | 0.246 / 0.553 | 0.260 / 0.493 | 0.363 / 0.744 |
| Cache off | 0.419 / 0.761 | 0.424 / 0.679 | 0.330 / 0.635 |

## Reading

- **Seed spread.** Both bands remove most of it: 0.10 to 0.12 before, 0.012 to 0.013 at bias 87.5, 0.001 to 0.006 at bias 350.
- **Agreement with the cache-less path.** At bias 350 the cache sits 0.03 to 0.06 of the reference above the control in every
  region, close to the 25 cm result of the [voxel-scale experiment](RCG_phase1_voxel_scale_experiment_2026-12-17.md) (within 0.02).
  At bias 87.5 the signs mix: 0.17 to 0.18 above the control on the floor and back wall, 0.04 below it on the ceiling, as 1 m
  voxels that straddle surfaces would give.
- **The A7 deficit is not closed.** At bias 350 the deficit stays at 0.39 on the floor and back wall. At bias 87.5 it is lower
  there (0.24 to 0.26) and the per-pixel error is lower too, but it is a worse match to the control and the ceiling moves the
  other way. That the lower deficit comes from voxels blurring the lit floor and the coloured walls into one entry was not tested.
- **The owner chose the finer band**, 0.0125 to 0.05, after seeing these two sweeps; the reason is not recorded here.
  RCG-CACHE-005's A7 budget is the owner's to write at Phase 2 entry and is not decided here.

## What this does not show

- **One scene.** A 4 m room, everything within 7 m of the camera, tier 2, six seeds, one run of each. No exterior, no game scene,
  no tier 1 or 3, no timing.
- **No entry count or update fraction at the finer voxels.** The finer band puts level 0 out to 1,400 BU (20 m); on an exterior it
  means many more voxels per frame, each with fewer update samples. The 2^20-entry table was not stressed.
- **No level steps.** RCG-LOD-002's receding-plane step was not re-measured under the new levels. A level boundary now falls every
  factor of four from 1,400 BU.
- **The sweeps ran on a pre-commit tree.** The bias-87.5 sweep ran on the working tree at `f516fbcab` with the level patch; the
  bias-350 sweep ran in a worktree of `f516fbcab` with the same patch and the bias changed. `10dbf012e` differs from that code in
  comments and tests only; its SPIR-V was not compared byte for byte, and its debug-view histogram agrees with the worktree's
  (76.0 % at level 0).

## Reproduce

`cargo build --release -p byroredux`, then `a7_seed_sweep.py REPO OUTDIR REFERENCE_CACHE cache 6` as the script's header says. The
view histogram is `--cornell-reference lambert-box --render-debug-mode radiance_cache --bench-frames 90 --bench-mode
renderer-static --rt-test-ray-quality-tier 2 --rt-test-lod-telemetry --rt-test-no-dust-floor --screenshot PATH`, then a count of
the hue per level (`hue = (1 − level / 7) × 2 / 3`, sRGB-encoded). The unit tests are in `crates/renderer/src/radiance_cache.rs`
(`the_voxel_to_distance_band_holds_from_the_bias_to_the_far_plane`, `the_minimum_voxel_is_level_zero_inside_the_bias`,
`the_level_constants_agree_with_the_published_band`).
