# RCG Phase 1 — the level-0 and level-1 miss share, and the two levers that cut it (2026-12-21)

[The occupancy note](RCG_phase1_occupancy_2026-12-17.md) found that the finer level band leaves some level-0 and level-1 lookups
with no entry to hit, about 12 % of lookups at tier 2 in a 1280×720 window. This measures what lowers that share: the update
stride and the stale-frame limit. Raw rows: [RCG_phase1_miss_share_2026-12-21.tsv](RCG_phase1_miss_share_2026-12-21.tsv).
RTX 4070 Ti, release builds, headless under xvfb, `--rt-test-lod-telemetry`, tier pinned.

**Result.** Both levers cut it, and the owner chose both: `RADIANCE_CACHE_STALE_FRAMES` 4 to 8 and `CACHE_UPDATE_STRIDE_BY_TIER`
[8, 6, 5, 4] to [7, 5, 4, 3]. On the build with both, the derived miss share is 4.8 % at tier 2 and 2.8 % at tier 3 in 1280×720
(12.0 % and 8.1 % before), and 0.5 % at tier 3 in 3840×2160 (0.9 % before). Occupancy stays at 2.6 % to 4.4 % of the table. The update
pass costs more where the window is large: tier 3 in 4K reads 3.6 ms before and 6.2 ms after, for 0.4 points of miss share.

## What was measured

FNV `--grid 0,0 --radius 12`, the horizon pose of the occupancy note (eye (2048, 8327.28, −1848), `--camera-forward 0,0,-1`),
default window unless stated. Per cell: three `gi.cache` reads a few seconds apart, then `render.debug radiance_cache`, one screenshot,
classified pixel by pixel as in the occupancy note. The **derived miss share** counts black pixels above the 2.60 % sky baseline
(the pre-band capture, whose black is all sky) as level-0 misses, plus the grey level-1+ misses, over all lookups. That counts as a lookup
every hit, miss and above-baseline black pixel. Lookups were 33.2 % to 33.7 % of pixels in every cell, which the baseline predicts.

Three binaries, all of `b007a20ed`'s tree:

- **probe 1**: the tree plus two environment overrides in a throwaway worktree (`BYRO_PROBE_STRIDE` in `current_ray_budget`,
  `BYRO_PROBE_STALE` in the header write).
- **probe 2**: probe 1 plus the stride override where `reset_ray_budget` writes the GPU word.
- **real**: `target/release/byroredux` of the working tree with the two constants changed (uncommitted when measured).

The probes were never in the real tree.

## The stride probe was wrong the first time

The update shader reads the stride from the GPU ray-budget word that `reset_ray_budget` writes. Probe 1 overrode only the value that
sizes the dispatch and the telemetry, so its stride cells launched a different thread grid while the shader still used stride 5.
Those cells read 11.9 % to 12.2 %, flat against the 12.0 % control, with occupancy unchanged at 18.6k, and are marked INVALID in the
TSV. Probe 2 fixed it; its stride-4 cell (8.2 %, 22.1k entries) agrees with the real tier 3 at stride 4 measured earlier (8.1 %, 22.1k to 22.3k).
The stale cells of probe 1 are valid: the stale limit is one header word the resolve pass reads.

## Stride, at stale 4 (probe 2)

| Stride | Update paths per frame | Derived miss share | Occupancy | `gpu_cache_update` (ms) |
|---|---|---|---|---|
| 5 | 1/25 | 12.0 % | 18.6k to 18.7k | 0.35 |
| 4 | 1/16 | 8.2 % | 22.1k to 22.2k | 0.46 |
| 3 | 1/9 | 4.8 % | 26.7k to 26.8k | 0.73 |
| 2 | 1/4 | 2.5 % | 32.8k to 33.0k | 1.89 |
| 1 | 1 | 1.0 % | 42.2k to 42.3k | 5.66 |

A same-binary control at stride 5 read 12.0 % and an earlier probe-1 control 12.0 % and 12.1 %, so the noise floor is about 0.1 point.

## The stale limit, at stride 5 (probe 1)

| Stale | Derived miss share | Occupancy | Evictions per frame |
|---|---|---|---|
| 4 | 12.0 %, 12.1 % | 18.5k to 18.8k | 1,407 to 1,475 |
| 8 | 7.3 % | 23.3k to 23.5k | 827 to 853 |
| 16 | 4.2 % | 28.4k | 425 to 465 |

`gpu_cache_update` read 0.26 to 0.38 ms in all of them.

## The two together

| Build | Tier | Stride | Stale | Window | Miss share | Occupancy | `gpu_cache_update` (ms), before to after |
|---|---|---|---|---|---|---|---|
| probe 2 | 2 | 3 | 8 | 1280×720 | 2.9 % | 31.2k to 31.4k | — |
| real | 2 | 4 | 8 | 1280×720 | 4.8 % | 26.8k to 26.9k | 0.43 to 0.50 |
| real | 3 | 3 | 8 | 1280×720 | 2.8 % | 31.3k to 31.5k | 0.56 to 1.29 |
| real | 3 | 3 | 8 | 3840×2160 | 0.5 % | 45.8k | 3.62 to 6.19 |

"Before" is the occupancy note's run of the same tier and window, on the previous table and stale limit. The one-step table puts tier 2 at
stride 4, so its 4.8 % is the stride-4 cell with stale 8; the 2.9 % row is stride 3 and belongs to tier 3's setting.

## Reading

- **The miss share falls with the update paths per frame and with the stale limit**, not with anything about occupancy, which stays
  under 4.4 % of the table throughout. A hypothesis that fits, not tested here: a level-0 voxel is 25 cm wide and a frame lands few update
  paths on it, so with 4 frames of memory a voxel is often empty when looked up; more paths or a longer memory fill it.
- **The stale limit is the cheaper lever.** Stale 8 at stride 5 reaches 7.3 % and stale 16 reaches 4.2 %, at no measured change in the
  update pass. Stride 3 at stale 4 reaches 4.8 % for about twice the update-pass time.
- **A pixel stride scales with the window.** The same stride gives about nine times the paths in 4K and misses under 1 % there before the
  change. The one-step table buys 0.4 points at tier 3 in 4K for about 2.6 ms more, in line with the 16/9 times more paths, and 5.3 points
  at 720p.
- **Lookups that miss fall back as before.** RCG-COV-003 still applies: the pixel takes the untraced share for that frame.

## What this does not show

- **No reconvergence measurement at stale 8.** A longer limit keeps an entry that no update path has refreshed for up to 8 frames; whether
  that slows reconvergence after a sun or blocker change (RCG-UPD-002, RCG-UPD-003) was not measured, and the frame count RCG-UPD-002
  publishes was set before it.
- **One pose, one game.** FNV cell (0, 0) at one horizon pose, tier 2 for the matrix and tiers 2 and 3 for the real build. FO4 and an
  interior were not re-measured, and the Cornell box has no misses to cut.
- **The miss share is derived.** It counts black above the sky baseline as level-0 misses. The 4K cell's baseline is the 1280×720 one:
  its black is 2.60 %, equal to it, so its level-0 estimate is zero.
- **Timing is indicative.** Frames are CPU-bound at 160 to 550 ms, and the bracket varied between runs at one setting (stride 3 read 0.73
  to 1.29 ms across builds). The stride-1 run's resolve pass read 0.98 ms against 0.18 to 0.19 elsewhere, so its GPU clocks differed and
  its 5.66 ms is an upper-end figure.
- **No budget.** Q6's miss-fraction budget is the owner's to write; the table decides nothing against one, and RCG-PERF-004's cost figure
  is unmeasured for the new strides.
- **Short holds.** Each cell followed 120 bench frames plus a few seconds; reads within a cell agree within 1 %.

## Reproduce

As the occupancy note, from the repo root with the real binary: `--camera-pos 2048,8327.28,-1848 --camera-forward 0,0,-1
--rt-test-ray-quality-tier 2 --rt-test-lod-telemetry --bench-frames 120 --bench-mode renderer-static --bench-hold`, then `gi.cache`,
`render.debug radiance_cache`, `screenshot <name>.png`. The stride and stale matrix needs the two overrides above, which are not in
the repository.
