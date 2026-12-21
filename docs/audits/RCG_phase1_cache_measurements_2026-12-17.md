# RCG Phase 1 — the cache's measurements (2026-12-17)

Evidence for [radiance-cache-gi-coverage](../prd/radiance-cache-gi-coverage.md) Phase 1 (#7072), exit clause "A7 is published
at tiers 1 to 3 on the box rung split by region, the memory-budget row and both bench brackets exist, and the numbers Phase 1
owes are published". The memory-budget row and the two brackets already exist (`80c4448f7`, `e482410ad`); this file is the
rest. Nothing here is a pass or a fail: the budgets are the owner's (Q6).

HEAD `35ad5fa2d` (the resolve pass accumulates), plus the gate additions of the commit that carries this file. RTX 4070 Ti,
driver 580.196.07, release build, Mitsuba 3.9.1 `cuda_ad_rgb`, reference cache warm (the 20 references of
[the A7 control](RCG_phase1_A7_control_2026-11-19.md), none re-rendered). Raw rows:
[A7](RCG_phase1_cache_A7_35ad5fa2d.tsv), [flatness](RCG_phase1_cache_FLAT_35ad5fa2d.tsv),
[lab gates](RCG_phase1_cache_lab_35ad5fa2d.tsv).

The cache runs only under `--rt-test-lod-telemetry`, so every "cache" row adds that flag and every "control" row is the same
case without it. The footprint gate and the distance fade are gone since `a6d9cd83f`, so the control is not the 2026-11-19
control: it traces everywhere with no cache.

Every cache row below was taken with the update threads launched in grid order. The random launch order built in `8f2fc9ac4` changes the
A7 mean at tier 2 on the box rung by +0.24 to +0.50 ([launch-order fix](RCG_phase1_launch_order_fix_2026-12-17.md)); these rows were
not re-measured, at tier 2 or at tiers 1 and 3.

## What is published and what is not

| Owed | State |
|---|---|
| A7 at tiers 1–3 by region | Published below, with the control. The cache rows carry seed floors as large as the values. |
| RCG-LOD-001 band | **Not publishable.** The scheme holds no band: voxel edge ÷ distance spans 2.6 to 6,630 (below). |
| RCG-LOD-002 threshold | **Not publishable.** The lab shows no cache step above the seed noise, and the metric reads 5.4 on the control, so it cannot resolve a smaller step. **Correction (2026-12-21):** the lab never reached the cache; steps measured with a canopy are in [the level-step note](RCG_phase1_level_step_2026-12-21.md). |
| RCG-UPD-002 frame count | **Not publishable.** No sun-step harness exists, and the cold-start proxy never settles inside 5 % (the cache's own noise is 11–16 %). |
| RCG-VAL-003 budget | The measurement is published (below); the budget is the owner's. |
| RCG-PERF-004 figure | Published: spread 0.80 ms, flatness 0.49, noise floor 1.64 ms. |

## A7 — GI energy deficit (1 − engine ÷ reference; 1.000 = no traced GI, negative = engine above the reference)

Command: `scripts/m-light-gates.sh --gates A7 --profile release --out target/m-light-rcg-p1-cache --cache target/m-light-a7/reference-cache`
(64 engine frames, 1024 spp references, seeds 0 and 1 on both sides). In parentheses, the combined seed and reference floor.

| Case | box_floor | box_back | box_ceiling |
|---|---|---|---|
| tier 1, control | 0.569 (±0.0003) | 0.635 (±0.0002) | 0.580 (±0.00001) |
| tier 2, control | 0.419 (±0.0004) | 0.424 (±0.0003) | 0.328 (±0.00004) |
| tier 3, control | 0.419 (±0.0004) | 0.424 (±0.0003) | 0.328 (±0.00004) |
| tier 1, cache | 0.205 (±0.058) | 0.424 (±0.56) | 0.214 (±0.21) |
| tier 2, cache | 0.063 (±0.53) | −0.144 (±0.65) | −0.113 (±0.56) |
| tier 3, cache | −0.087 (±0.31) | −0.324 (±0.21) | −0.267 (±0.30) |

- The control instrument reproduces: tiers 2 and 3 equal the 2026-11-19 "RT-LOD gate off" row (0.419, 0.424, 0.328) to three
  digits, as they should now the gate is gone, and `tier3-no-rt-lod` equals tier 3 in this run.
- With the cache, the two seeds of one case differ by 0.06 to 0.65 of the reference. At tiers 2 and 3 the floor is as large as
  the deficit, so those rows cannot be compared with a budget; the sign flips between regions and tiers. `rel_error_mean` and
  `rel_error_p95` are in the TSV.
- Tier 3 reads lower than tier 2 in every region (further above the reference), though each difference is inside the floors.

## RCG-PERF-004 — flatness of the traced-share cost

Command: `scripts/m-light-gates.sh --gates RCG-FLAT --profile release --out target/m-light-rcg-p1-flat`. Camera straight down at
2, 8, 32, 128, 512 and 2048 m over the receding-plane lab, tier 3, five interleaved runs per bucket and side.

| Height | 2 m | 8 m | 32 m | 128 m | 512 m | 2048 m |
|---|---|---|---|---|---|---|
| GI cost, main pass (ms) | 1.13 | 1.14 | 0.99 | 0.34 | 0.49 | 0.46 |
| traced fraction | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 | 1.00 |

Spread 0.80 ms; `cost_flatness` 0.49; noise floor 1.64 ms. The spread is below the floor, so the data cannot show the cost is
anything but flat; it does fall by about two thirds past 128 m. The pre-cache control read a 1.16 ms spread with only the 2 m
bucket traced; now every bucket traces. The first run of each bucket from 2 to 128 m reads 1 to 2.4 ms low (2.5 ms against 3.5 to 4.8 ms at 2 m),
which is most of the floor; the figures use the median of five. The cache's update and resolve passes are outside the main
pass and are not in this cost; their brackets read `gpu_cache_update` 0.003 ms and `gpu_cache_resolve` 0.135 ms on one
Cornell run at `35ad5fa2d` (validation on, not a timing run).

## RCG-LOD-001 — the voxel-to-distance band

`radiance_cache::voxel_edge_per_distance_band` (CPU mirror, `cargo test -p byroredux-renderer radiance_cache`) over the engine's
range, 5 BU near plane to 400,000 BU far plane, eight levels, the constants of `shader_constants_data.rs` (scale 64, base 4,
bias 8):

| Level | Voxel edge (BU) | Distances (BU) | Edge ÷ distance |
|---|---|---|---|
| 2 | 1,024 | 5 – 13.9 | 74 – 205 |
| 3 | 4,096 | 13.9 – 35.2 | 116 – 296 |
| 4 | 16,384 | 35.2 – 68.6 | 239 – 465 |
| 5 | 65,536 | 68.6 – 110.6 | 592 – 955 |
| 6 | 262,144 | 110.6 – 158.2 | 1,660 – 2,370 |
| 7 | 1,048,576 | 158.2 – 400,000 | 2.6 – 6,630 |

At the near plane the level is already 2 (a 1,024 BU voxel, about 15 m), and level 7 starts at 158 BU, about 2.3 m: past that
the whole scene shares one voxel width. Across the range the ratio spans ×2,500, and within one level ×1.4 to ×2.8. The
smallest ratio is 74 at the near plane, so a voxel is never smaller than 74 times its distance from the camera. The Cornell
harness agrees: `gi.cache` reads occupancy 12 at tier 2.

## RCG-LOD-002 — level steps on the receding plane

`--gates RCG-STEP`: the lab at 0.3 m over the plane, looking 0.1 below level, tier 2, 64 frames averaged, central half of the
columns; the plane's rows below the horizon, the largest `|Δ|` over the mean of the three differences either side.

| | ratio | seed floor | row |
|---|---|---|---|
| cache | 5.57 | 1.98 | 445 |
| control | 5.42 | 1.89 | 445 |

The largest step is the same row on both sides and the excess is 0.15, under a tenth of the seed floor: no step is
attributable to the cache. The metric reads 5.4 on the control, so it cannot resolve a step smaller than about that; a threshold published from
it would be arbitrary. I did not check where on the plane the lookups resolve (the Cornell-box counters say a lookup is made at
the bounce hit, and the lab's plane has one).

**Correction (2026-12-21).** The check was needed: on the plain lab the cache resolves 657 of 459,520 fragments, because a
bounce off a flat plane under open sky reaches no surface and the lookup is at the bounce hit, so "no step attributable to the
cache" is true of a cache that was not read. The step is re-measured on a lab with a strip canopy in
[RCG_phase1_level_step_2026-12-21.md](RCG_phase1_level_step_2026-12-21.md); this section's numbers are not used.

## RCG-VAL-003 — temporal stability, camera parked

`--gates RCG-STAB`: box rung, tier 2, TAA without jitter, frames 192 to 254 every second frame (a single-frame capture takes
two frames to read back, so consecutive frames cannot be captured), two seeds. Relative temporal variance, var ÷ mean², of the
pixel luminance, averaged over a region's pixels (the square root is the relative standard deviation).

| View, side | box_floor | box_back | box_ceiling |
|---|---|---|---|
| final, cache | 1.5e-4 (1.2 %) | 2.8e-4 (1.7 %) | 1.1e-4 (1.0 %) |
| final, control | 3.7e-6 (0.19 %) | 2.7e-6 (0.16 %) | 3.0e-6 (0.17 %) |
| indirect_only, cache | 1.00 | 0.49 | 0.96 |
| indirect_only, control | 4.18 | 2.70 | 2.32 |

On the final image the cache adds about 40 to 100 times the control's temporal variance: SVGF and TAA settle the path-traced control
to 0.2 % and leave the cache at 1 to 2 %. On the raw single-frame indirect the cache is steadier than the control, as a lookup
should be. Seed floors are in the TSV (up to 61 % of the cache values on `final`).

## RCG-UPD-002 — cold-start convergence, not the sun step

`--gates RCG-CONV`: box rung, tier 2, `indirect_only`, 15 single-frame captures from frame 2 to frame 254; "converged" is the
mean of the frames from 192.

| Region | settled cache ÷ control | cache std ÷ mean, frames ≥ 192 | within 5 % | within 10 % |
|---|---|---|---|---|
| box_floor | 1.56 | 0.16 | never | 128 |
| box_back | 2.31 | 0.11 | never | 128 |
| box_ceiling | 1.67 | 0.12 | 128 | 128 |

The control is constant from frame 2 (std 0.00). The cache's region mean wanders by 11 to 16 % of itself after it has had 192
frames, so "within 5 %" or "within 10 %" of the converged value is decided by which sample happens to land inside, and 128 is
that, not a convergence time. The sun-step figure RCG-UPD-002 names needs a harness that steps the sun during a run
(`time.set` exists in the debug CLI; a stepped bench frame does not); none is built here.

## What this says, and what it does not

Measured: the cache as it stands gives a deficit that depends on the seed as much as on the tier, lands 56 to 131 % above the
cache-less indirect once settled, flickers at 1 to 2 % on the final image, and its voxels are far larger than the view. Not
measured, so hypotheses: (1) the voxel scale is why 12 entries cover the box, and why the settled values sit so far above the
control; (2) `radianceCacheUpdateHit` is an overwrite, so of the thousands of update paths that land in one voxel in a frame
only the last writer's sample reaches resolve, which would put the per-frame noise in each entry at one path's variance and
share it across every pixel that reads the voxel. The first was tested afterwards, in a throwaway worktree
([voxel-scale experiment](RCG_phase1_voxel_scale_experiment_2026-12-17.md)): at 25 cm voxels the cache-on seed spread falls about
a hundredfold and the cache matches the control to within 0.02 of the reference, so the voxel scale accounts for the A7 spread
and bias on the box rung; the second was not tested. That document also finds that the 26 % "miss" figure quoted here includes
paths that reach no surface, so it is an upper bound on the lookup miss rate.

Limits: one GPU, tier 2 for the lab gates (tiers 2 and 3 differ only in the ray budget), the box rung and the plane lab only
(no game scene, so the A13 delta, RCG-PERF-005 and RCG-COV are untouched), single runs of the lab gates.

Reproduce: `scripts/m-light-gates.sh --gates RCG-STEP,RCG-STAB,RCG-CONV --profile release` and the two commands above, each
under `env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a`, with `BYROREDUX_MITSUBA_PYTHON` set.
