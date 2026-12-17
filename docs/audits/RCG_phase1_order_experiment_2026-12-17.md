# RCG Phase 1 — why the last-writer update is biased: the launch order picks the survivor (2026-12-17)

Follow-up to [the overwrite experiment](RCG_phase1_overwrite_experiment_2026-12-17.md), which showed that the include's
`radianceCacheUpdateHit` (last writer wins) moves the A7 mean by +0.26 to +0.62 against summing every sample, and left the cause
untested. Raw rows: [sweeps](RCG_phase1_order_experiment_81ffb2ce8.tsv), [per-sample probes](RCG_phase1_order_probe_81ffb2ce8.tsv).
HEAD `81ffb2ce8` plus throwaway shader patches, RTX 4070 Ti, release build, box rung (`lambert-box`), tier 2, `indirect_only`, cache on
(`--rt-test-lod-telemetry`), level scheme as built (8 entries). Sweeps are six seeds, one run of each arm. The probes read `gi.cache` 40
or 60 times from a held, static run.

## Result

Which sample survives the race is set by the order the GPU launches the update threads in. With the as-built row-major launch the
surviving sample comes from the end of the dispatch and is on average 37 % brighter than the mean of the samples that landed in its
voxel. A random launch order removes the bias (the A7 mean is then the summed mean's, within the noise), and a reversed order flips it (the survivor
is 19 % dimmer). Why a late-launched sample is the brighter one is not shown, and one arm is not explained (below).

## A7: the launch order alone moves the mean

Energy deficit against the 1024 spp reference (1 − engine ÷ reference; negative = engine above it), mean ± standard deviation over
six seeds. The same blocks trace and every sample is the same in all rows; only the order in which the update threads reach the
cache's write changes.

| Arm | Update | Blocks that trace | Launch order | box_floor | box_back | box_ceiling |
|---|---|---|---|---|---|---|
| as built, three runs pooled (18 seeds) | overwrite | all | as built | −0.054 ± 0.195 | −0.286 ± 0.222 | −0.227 ± 0.185 |
| as built, this experiment's run | overwrite | all | as built | −0.103 ± 0.170 | −0.293 ± 0.150 | −0.254 ± 0.145 |
| permuted | overwrite | all | random per frame | +0.243 ± 0.151 | +0.285 ± 0.089 | +0.139 ± 0.140 |
| reversed | overwrite | all | reversed | +0.387 ± 0.115 | +0.220 ± 0.188 | +0.237 ± 0.142 |
| summed (overwrite experiment) | accumulate | all | – | +0.235 ± 0.002 | +0.227 ± 0.002 | +0.130 ± 0.002 |
| last-quarter rows, as built | overwrite | last quarter of the block rows | as built | −0.094 ± 0.190 | −0.070 ± 0.096 | −0.188 ± 0.161 |
| last-quarter rows, permuted | overwrite | last quarter | random per frame | +0.401 ± 0.040 | +0.296 ± 0.080 | +0.258 ± 0.034 |
| last-quarter rows, summed | accumulate | last quarter | – | +0.234 ± 0.004 | +0.132 ± 0.004 | +0.099 ± 0.003 |
| first-quarter rows, summed | accumulate | first quarter | – | +0.366 ± 0.004 | +0.253 ± 0.004 | +0.231 ± 0.005 |

Standard errors of the pooled as-built mean: 0.047, 0.054 and 0.045.

- **Permuted against as built:** the mean moves by +0.30, +0.57 and +0.37, which is 3.6, 8.5 and 4.8 standard errors. It sits within
  0.01, 0.06 and 0.01 of the summed mean (0.1, 1.4 and 0.2 standard errors): with a random order the last writer is an unbiased pick
  of the voxel's samples on this scene.
- **Reversed against as built:** +0.44, +0.51 and +0.46 (6.3, 5.1 and 6.0 standard errors). Against permuted it differs by +0.14,
  −0.06 and +0.10 (1.7, 0.7 and 1.1 standard errors), the sign a survivor from the other end would give; individually not significant.
- **First-quarter rows, summed** reproduce the reversed overwrite to within 0.02, 0.03 and 0.01 (under 0.4 standard errors): where the
  survivors come from (the first rows, below) predicts the mean there.
- **Last-quarter rows, summed** do not reproduce the as-built overwrite. Restricting the sum to the rows the survivors come from moves
  the mean by 0.00, −0.10 and −0.03, which is 1 %, 19 % and 8 % of the as-built shift (−0.29, −0.51, −0.36 from the summed mean). The
  survivor is not just a typical sample of the rows it comes from.
- **The noise is not the order's.** The permuted and reversed spreads (0.09–0.19) are similar to the as-built order's (0.15–0.22);
  only summing removes them (0.002). The permutation fixes the bias and leaves a single sample per voxel per frame.

## Which sample survives, measured

Patched builds put the surviving sample's block row (and in one run its column) into `radiance.w`, and the resolve pass added it to the
`gi.cache` eviction counter, 0 in this scene otherwise. In these row and column traces every read has all 8 entries written that
frame and occupancy 8.

| Launch order | Survivor's block row (0 = first, 1 = last), mean of 40 reads | Range of the reads |
|---|---|---|
| as built | 0.884 | 0.81–0.93 |
| permuted | 0.475 | 0.29–0.72 |
| reversed | 0.069 | 0.01–0.17 |

The as-built survivor's block column averages 0.541 (0.30–0.75): no side is favoured, the row is.

A second pair of patched builds keeps the include's last-writer write and also sums every sample in the voxel (the overwrite
experiment's accumulators), then reads both back through the two telemetry counters: the survivor's mean channel value and the
sum's, over the 8 entries, per frame. Ratio of the two, mean of 60 reads ± standard error (the reads are treated as independent;
single-frame ratios range from 0.3 to 11, so a few reads carry the mean):

| Launch order | Blocks that trace | Survivor | All samples | Survivor ÷ all samples |
|---|---|---|---|---|
| as built | all | 0.500 | 0.366 | **1.37 ± 0.18** |
| permuted | all | 0.340 | 0.369 | 0.92 ± 0.12 |
| reversed | all | 0.299 | 0.368 | 0.81 ± 0.05 |
| as built | last quarter | 0.529 | 0.384 | 1.39 ± 0.23 |
| permuted | last quarter | 0.392 | 0.384 | 1.04 ± 0.19 |

The same ratio for the as-built order restricted to one band of rows:

| Rows traced | 0–25 % | 25–50 % | 50–75 % | 75–90 % | 90–100 % |
|---|---|---|---|---|---|
| mean of all samples | 0.340 | 0.407 | 0.376 | 0.359 | 0.369 |
| survivor ÷ all samples | 1.15 ± 0.17 | 0.95 ± 0.10 | 1.05 ± 0.14 | 1.21 ± 0.16 | 1.55 ± 0.24 |

- The sample level agrees with the A7 level: as built the survivor is brighter than its voxel's mean, reversed it is dimmer, and a random
  order gives a ratio the data cannot tell from 1.
- **It is not that the last rows are bright.** The mean of all samples varies little across the bands (0.34–0.41), and the last
  quarter's is 5 % above the whole frame's. The survivors in the as-built order are 39 % brighter than their own last-quarter population, and the ratio is
  above 1 in four of the five bands, though only the last (1.55 ± 0.24) is more than two standard errors from 1. Over the whole
  dispatch the survivor launched last is the brighter (1.37 ± 0.18), and with the order reversed it is the dimmer (0.81 ± 0.05): the
  sign follows the launch direction.
- That fits the survivor being a particular part of the voxel rather than a random one: where in a voxel a path's bounce lands depends
  on where on screen the path starts, so a voxel's samples would vary systematically with the launch order. It is consistent with
  the data and was not measured; the band-to-band differences are at most 2.3 standard errors (1.55 against 0.95).

## Ruled out, or not needed

- **Lookup order.** `dispatch` runs update, a barrier, resolve, a barrier, then the main pass, so the main pass never reads a raw survivor.
- **The update pass reading the cache.** It does not: `radianceCacheQuery` is called only from `triangle.frag`, so there is no feedback
  inside the dispatch.
- **Torn writes.** The permuted order uses the same non-atomic writes and loses the bias, so tearing cannot by itself make the
  as-built one biased. Whether it adds noise was not measured.
- **Columns.** The survivors have no column preference.

## Not explained

- **Last-quarter rows with a random order** read +0.401, +0.296 and +0.258, which is 0.17, 0.16 and 0.16 *above* the summed last-quarter
  mean (9.2, 4.6 and 10.2 standard errors), between that mean and the cache-off control (+0.419, +0.424, +0.328), while the
  sample-level ratio for that arm is 1.04 ± 0.19. If the survivors there were an unbiased pick of the same samples the two would agree. The probe's
  standard error is too wide to see an effect of that size, so the disagreement is not resolved. The same restriction with the
  as-built order reproduces the as-built mean on the floor and ceiling (0.04 apart, under 0.5 standard errors) but not on the back wall
  (0.22, 3.1 standard errors), so the permuted arm is the odd one. Until it is explained, "a random order gives an unbiased pick" is shown for the full dispatch only.
- **Why the late-launched sample is brighter** (above).
- **Whether the size and sign survive another GPU, driver or resolution.** The effect follows the order in which this GPU runs the
  threads, which no spec fixes. That it differs elsewhere is an inference from this, not a measurement.

## What this means for the cache

These are measurements, not proposals; the include is the owner's.

- The as-built update's bias is real and large on this scene (+37 % on the sample, +0.26 to +0.62 on the A7 mean) and is set by
  scheduling, so it need not be stable.
- A random launch order removes the bias at the cost of a few shader lines and no atomics, and leaves the spread (0.09–0.15 against
  0.002 summed). It is built since (`8f2fc9ac4`); [its sweep](RCG_phase1_launch_order_fix_2026-12-17.md) reproduces this arm's mean. Summing removes both and costs atomics whose price was not measured.
- The first measurements document could not compare the cache's A7 rows against a budget because two seeds differed by up to
  0.65. With the sum the spread on this rung is 0.002, so such a comparison would be possible there; with the update as built it is not.

## What this does not show

- One scene (a 4 m room, everything inside 7 m of the camera), tier 2, the level scheme as built (8 voxels), six seeds per arm, one
  run of each; the as-built control is pooled over three runs, whose back-wall means differ by 0.2.
- The probes read the latest frame's counters from a held run, 40 or 60 times; the telemetry packs two quantities into two counters,
  so the occupancy and eviction figures are not available in those runs. The accumulators add atomic traffic that may shift the write
  order slightly; the permuted and reversed probes agree in sign with the sweeps that carry no accumulators.
- No timing, no game scene, no run with another voxel size (the as-built scheme is one level here).

## The patches (experiment only)

Applied inside a throwaway worktree with a private `CARGO_TARGET_DIR`; nothing in the tree changed, including the owner's
`include/radiance_cache.glsl` (only the probe builds add four fields to its struct, as in the overwrite experiment).

- **Order.** With `tw = 8 × workgroups.x`, `th = 8 × workgroups.y`, `n = tw × th` and the thread's linear index `l = gid.y × tw + gid.x`:
  permuted `p = (a × l + h(frame)) mod n` in 64-bit integers, `a` one of four primes just under 2³² chosen by `frame mod 4`
  (4294967291, 4294967279, 4294967231, 4294967197) and `h` a 32-bit integer hash of the frame; reversed `p = n − 1 − l`; the thread
  traces block `(p mod tw, p div tw)`. A prime above `n` is coprime to it, so the map is a bijection; the correlation between launch
  index and block row falls from 1.0 to under 0.01 (checked in numpy for 256×144 and 384×216 blocks).
- **Rows.** A thread whose block row lies outside a band returns before tracing (`last` = rows from 75 %, `first` = rows below 25 %,
  `a-b` = a band in percent of the block rows), applied after the order remap.
- **Row and column trace.** The include is called with `radiance.w = 1 + block.y × 255 ÷ rows` (or `block.x`); resolve adds
  `4096 + (w − 1)` to the eviction counter for each entry written this frame.
- **Survivor against all samples.** The overwrite experiment's accumulators are added next to the include's write; resolve adds the
  survivor's channel mean × 1024 ÷ 3 to the eviction counter and the sum's to the occupancy counter, then clears the accumulators.

## Reproduce

In a worktree with its own target directory (never the shared checkout): apply the patches above to
`radiance_cache_update.comp` (and, for the probes, `radiance_cache_resolve.comp` and the include's struct), recompile them with
`glslangValidator -V -I crates/renderer/shaders` (plus `triangle.frag` and its early variant when the struct changes), run
`cargo build --release -p byroredux`, then [`scripts/m-light/a7_seed_sweep.py`](../../scripts/m-light/a7_seed_sweep.py) with `cache` and 6
seeds for the sweeps, or a held `--cornell-reference lambert-box --bench-hold --rt-test-ray-quality-tier 2 --rt-test-lod-telemetry` run
read with repeated `gi.cache` for the probes.
