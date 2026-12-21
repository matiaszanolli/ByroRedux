# RCG Phase 1 — how fast the radiance cache follows a sun step, at stale 4 and stale 8 (2026-12-21)

[The miss-share note](RCG_phase1_miss_share_2026-12-21.md) raised the stale limit from 4 to 8 frames and the tier strides to
[7, 5, 4, 3], and listed "no reconvergence measurement at stale 8" as open. This measures it: it steps the game clock once and
follows the cache's mean entry value frame by frame. Raw rows: [RCG_phase1_reconvergence_2026-12-21.tsv](RCG_phase1_reconvergence_2026-12-21.tsv).
RTX 4070 Ti, release build, headless under xvfb, FNV `--grid 0,0 --radius 12`, tier 2 pinned.

**Result.** At the committed setting (tier 2: stride 4, stale 8) the cache's mean entry value comes within 10 % of its settled value
**9 frames** after a sun step from hour 9 to hour 15, within 5 % after **23** and within 2 % after **36 to 37** (three runs, equal to
the frame within one). Before the miss-share change (stride 5, stale 4) the same marks took 3, 5 and 6 frames. Both changes
contribute: stride 5 to 4 alone moves the within-2 % mark from 6 to 15 to 18 frames, then stale 4 to 8 moves the within-5 % mark from
6 to 23 and the within-2 % mark to 36 to 37, and stale 16 gives 44 to 46 and 75 to 77. The numbers describe a mean over live entries, one pose, one game and one sun step; no Q6
budget exists to read them against.

## What was measured

At bench frame 200 the engine sets the game clock to a new hour and resamples the weather and sun state once, as `time.set` does.
`--bench-mode renderer-static` freezes game time otherwise, so nothing else moves. The pose is the horizon pose of the earlier
notes (eye (2048, 8327.28, −1848), forward (0, 0, −1)), 1280×720, `--rt-test-ray-quality-tier 2`, 400 bench frames, boot hour
set with `BYRO_HOUR`.

The measured quantity is the **mean luminance of the live cache entries**, recorded every frame. The resolve pass, which already
counts live entries for `gi.cache`, also sums each live entry's resolved value (Rec. 709 luminance of the value the main pass would
read) in 1/1024 fixed point, and the host reads the sum back with the occupancy, tagged with the bench frame it was recorded in.
The mean is the sum over occupancy: 0.038 to 0.055 in the clean runs, in the radiance units the entries store.

Two readings of each run's series *m*ₖ, with *m*pre the mean over frames 150 to 199 and *m*post the mean over frames 340 to 399 of the
same run (the run's own settled level, 140 or more frames after the step):

- **Within *x* of the settled value**: the first frame, counted from the step frame (0), from which the three-frame mean of *m* stays
  within *x* of *m*post for ten frames. This is the form RCG-UPD-002 states, a distance from the converged value.
- **To *p* of the step**: the response (*m*ₖ − *m*pre) / (*m*post − *m*pre) first reaches *p* and stays above 98 % of *p* for ten frames.
  At 95 % the gap left is 5 % of the step, which is about 1 % of the settled value here (the steps are 20 % to 33 % of it), not 5 %
  of it.

Frame-to-frame noise in the mean is 0.25 % to 0.7 % of its level (the `sd` columns of the TSV), against steps of 20 % to 33 % of the
settled value in the clean runs. A settled response therefore reads about 0.97 to 1.03, which fits the old setting's overshoot to
1.03, and the within-1 % column of the TSV is noise-limited and is not read here.

The tools were a throwaway worktree at `75b6698dd` with a private target dir, never the real tree: a luminance sum and a bench-frame
tag in two spare header words of the resolve shader's copy of the cache header (entries still start at byte 32, so
`include/radiance_cache.glsl` was not touched), the telemetry readback widened from 8 to 16 bytes, the app stamping the bench frame
and stepping the clock, and environment overrides for the stale limit (`BYRO_PROBE_STALE`) and update stride (`BYRO_PROBE_STRIDE`,
applied where `reset_ray_budget` writes the GPU word, the lesson of the miss-share note). Probe timings are not reported.

## Sun step up, hour 9 to hour 15

Runs whose settled level matched their repeats. Stride 4 unless stated; "before" and "committed" are the old and current tier 2.
Where a cell has repeats, the cell lists each run.

| Setting | Runs | Step as % of settled value | Within 10 % | Within 5 % | Within 2 % |
|---|---|---|---|---|---|
| stride 5, stale 4 (before) | 2 | 19.9 | 3, 3 | 5, 5 | 6, 6 |
| stride 4, stale 4 | 2 | 21.5 to 21.6 | 4, 4 | 6, 6 | 15, 18 |
| **stride 4, stale 8 (committed)** | 3 | 24.3 to 24.6 | 9, 9, 9 | 23, 23, 23 | 37, 37, 36 |
| stride 4, stale 16 | 2 | 26.4 to 27.9 | 23, 25 | 44, 46 | 75, 77 |
| stride 3, stale 8 (tier 3's setting, run at tier 2) | 1 | 27.2 | 14 | 32 | 58 |

The same runs read as a share of the step:

| Setting | To 50 % | To 90 % | To 95 % | Response at +5 / +10 / +20 / +40 frames |
|---|---|---|---|---|
| stride 5, stale 4 (before) | 3, 3 | 6, 6 | 7, 8 | 0.91 to 0.92 / 1.02 to 1.03 / 1.03 / 1.01 |
| stride 4, stale 4 | 4, 4 | 13, 15 | 20, 20 | 0.84 / 0.88 to 0.89 / 0.98 to 0.99 / 1.02 |
| **stride 4, stale 8 (committed)** | 7, 7, 7 | 35, 35, 35 | 62, 62, 62 | 0.47 / 0.67 / 0.78 / 0.93 |
| stride 4, stale 16 | 15, 16 | 72, 72 | 85, 85 | 0.23 to 0.24 / 0.38 to 0.39 / 0.60 / 0.80 |
| stride 3, stale 8 | 9 | 54 | 79 | 0.38 / 0.58 / 0.73 / 0.88 |

Occupancy over the same runs is 18.6k, 22.2k, 26.8k, 31.7k and 31.3k entries, in table order: equal to the integer across repeats,
and within 0.2 % before and after the step. The three committed-setting runs agree to the frame within one; one of them is the first
smoke run, made before the runner was changed to wait for the bench frame.

## Sun step down, hour 15 to hour 9

| Setting | Clean runs | Step as % of settled value | Within 10 % | Within 5 % | Within 2 % | To 95 % of the step |
|---|---|---|---|---|---|---|
| stride 4, stale 4 | 1 of 3 | 27.8 | 5 | 9 | 12 | 14 |
| stride 4, stale 8 | 1 of 2 | 32.8 | 13 | 28 | 57 | 65 |

The other down-step runs are flagged below. The two clean runs read the same way as the up-step: the within-5 % mark is 9 frames at
stale 4 and 28 at stale 8.

## Runs that went somewhere else

Four of the 16 step runs are flagged `level_flag` in the TSV. Three settled at about 0.029 where their repeats settled at 0.042
(hour 9) or 0.054 (hour 15): `up_s4_st16_a` (an up-step that ended darker than it began), `dn_s4_st4_a` and `dn_s4_st4_b`. A fourth,
`dn_s4_st8_b`, started at 0.0467 where its repeat started at 0.0537. Within each run the level was steady until the step. The two
dark down-steps had steps of 85 % and 89 % of their settled value against 28 % for the clean run, and read 38 and 39 frames to within
5 % against 9; the dark up-step's step was 35 % against 26 % to 28 %, and it read 57 frames to within 5 % against 44 and 46 (its
95 %-of-the-step mark, 96, is near its repeats' 85). All four are left out of the tables above.

I did not find the cause. Four no-step controls, held for 400 frames at hour 9 and hour 15 with stale 4 and stale 8, stayed
within 0.5 % of their mean in every 50-frame block (0.0418 to 0.0420, 0.0518 to 0.0520, 0.0396 to 0.0399, 0.0544 to 0.0546), so the
cache does not drift by itself. I did not check whether the weather or the light list differed in the flagged runs, and I opened no
issue. Occupancy in the flagged runs matched the clean runs' to the integer. The flagged runs show that the same step can
produce a different settled level from one run to the next; here it costs the down-step rows their repeats.

## Reading

- **The head is fast, the tail is slow.** At the committed setting the cache covers 47 % of the step in 5 frames and 67 % in 10,
  and is within 10 % of its settled value after 9 frames; the within-5 % and within-2 % marks take 23 and 36 to 37, about five and six
  times as many frames as before (5 and 6). Reaching 95 % of the step takes 62 frames against 7 to 8.
- **Both changes lengthen it.** Stride 5 to 4 at stale 4 leaves the within-5 % mark at 5 to 6 but moves the within-2 % mark from 6 to
  15 to 18. Stale 4 to 8 at stride 4 moves them to 23 and 36 to 37, and stale 16 to 44 to 46 and 75 to 77. The marks rise with the
  stale limit in every comparison measured, up and down.
- **A hypothesis that fits, not tested here:** a longer limit keeps entries that few update paths reach, with their history, and the
  running average then folds up to 16 samples before the new sun dominates; at stale 4 those entries were evicted and restarted from
  a fresh sample. The extra live entries (18.6k to 26.8k) are consistent with it. Stride 3 at stale 8 was no faster than stride 4
  (within 5 % at 32 against 23, one run), which would also fit more retained entries, but one run is no basis for the explanation.
- **Frames, not seconds.** The cache's age, stale limit and history all count frames. This harness ran at about 160 ms per frame
  (CPU-bound at radius 12), so 23 and 37 frames are about 3.7 s and 5.9 s here; at 60 frames per second the same counts are about
  0.4 s and 0.6 s.

## What this does not show

- **No budget.** Q6's reconvergence budget is the owner's to write. The table decides nothing against it, and RCG-UPD-002's published
  frame count is not set by this note.
- **A mean over entries, not a pixel.** The mean includes entries that appear or disappear while it runs, and it does not include
  anything downstream of the cache: the denoiser and temporal history add their own lag to what a screen shows, and none of it was
  measured. A 5 % error in this mean is not a 5 % error in any pixel.
- **"Settled" is the run's own level.** *m*post is the cache's mean 140 to 199 frames after the step, not an independent reference
  for the true converged radiance. A bias the cache keeps at its settled state is not seen here.
- **The lighting's own lag is not separated.** The sun and weather state are resampled in one frame, but whatever bake or history sits
  upstream of the cache (the sky cube, the shadow filter) is inside this response, and the table cannot say how much.
- **One pose, one game, one step pair.** FNV at one horizon pose, hours 9 and 15. No blocker step (RCG-UPD-003), no interior, no FO4,
  no other sun elevations. The steps differ in size (20 % to 33 % of the settled value in the clean runs), which moves a distance-form
  mark: the same response curve reaches "within 5 %" sooner after a smaller step.
- **Few repeats for most cells.** Two or three per up-step setting, one for stride 3, one clean run per down-step setting. Repeats
  agree to the frame or within 3 frames in the cells that have them, apart from the flagged runs.
- **A 1 % bias in the level.** The fixed-point sum truncates each entry, about 0.0005 low on a mean near 0.04. It is the same
  amount in *m*pre and *m*post, so the normalised response is unchanged and the distance form's denominator moves by about 1 %.

## Reproduce

None of this is in the repository. In a worktree at `75b6698dd`: add `cacheLumSum` and `cacheProbeTag` after `cacheEvictions` in
`radiance_cache_resolve.comp`'s header block and add each live entry's luminance to a shared total flushed with one atomic per
workgroup; recompile with `glslangValidator -V`; write eight header words and read sixteen telemetry bytes in
`crates/renderer/src/vulkan/radiance_cache.rs`; in `byroredux/src/app_frame.rs` store the bench frame and, at the step frame, call
`GameTimeRes::set_hour` and `weather_system(world, 0.0)`. Then from the worktree root, with `RUST_LOG=warn`, `BYRO_HOUR=9`,
`BYRO_PROBE_STALE=8`, `BYRO_PROBE_STEP_FRAME=200`, `BYRO_PROBE_STEP_HOUR=15`:

```
xvfb-run -a target/release/byroredux --esm FalloutNV.esm --grid 0,0 --radius 12 --bsa "Fallout - Meshes.bsa" \
  --textures-bsa "Fallout - Textures.bsa" --rt-test-lod-telemetry --camera-pos 2048,8327.28,-1848 \
  --camera-forward 0,0,-1 --rt-test-ray-quality-tier 2 --bench-frames 400 --bench-mode renderer-static --bench-hold
```

and read the `PROBE_CACHE bench_frame=… occ=… ev=… lumsum=…` lines on stderr.
