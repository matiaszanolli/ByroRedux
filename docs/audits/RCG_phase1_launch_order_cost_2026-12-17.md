# RCG Phase 1 — what the random launch order costs the update pass (2026-12-17)

Follow-up to [the launch-order fix](RCG_phase1_launch_order_fix_2026-12-17.md), whose "what it does not show" left the update pass's
GPU time unmeasured. This file times the pass on the shader as committed (`8f2fc9ac4`, `updateBlockOfThread`) against the same
shader with the old thread-to-block identity. Raw rows: [paired results](RCG_phase1_launch_order_cost_15993f2c2.tsv).

RTX 4070 Ti, release build, headless (`xvfb-run`), `--bench-mode renderer-static`, `--rt-test-lod-telemetry`, tier pinned with
`--rt-test-ray-quality-tier`. Two scenes: the box rung (`lambert-box`) at tiers 1 to 3 and the FNV exterior smoke scene (grid 0,0,
radius 2: 2956 draws, 2847 TLAS instances) at tier 2. Nothing here is a pass or a fail.

## Result

The built order costs the update pass 0.005 to 0.029 ms on this GPU: +7 % at tier 2 on the box rung, +42 % and +12 % at tiers 1 and 3,
and +16 % on the FNV exterior at tier 2. The permuted half is the slower one in 61 to 65 of 65 cycles on the box rung and 52 of 52
on the FNV exterior. The unchanged passes read within about 1 % between the two halves. In absolute terms the delta is 0.1 to 0.5 %
of the main pass.

## Method

The update pass's GPU time is the bracket the engine already carries (`gpu_cache_update`). Its `bench:` line value is one
snapshot from the end of the run, so I read the per-frame value instead: a read-only `eprintln` after the timer harvest, in a
throwaway worktree at `15993f2c2`, printing the frame number the harvested slot was recorded on (the harvest at the top of frame N
reads frame N − 2), the update, resolve and main-render times. One binary alternates the two orderings by frame bit 4: 16 frames
with the identity mapping, 16 with the built permutation, repeating. Both halves of a cycle therefore share the same GPU state.

- The first 300 frames are dropped, and the first and last two frames of every 16-frame half (the frame-number mapping is exact only
  to a frame or two).
- Per 32-frame cycle: the median of each half, then the difference (permuted − identity). The table gives the median of those
  differences over the cycles and its bootstrap 95 % interval (resampling cycles, 5000 draws).
- Medians, because the per-frame update time has spikes: in the tier-2 box runs of the cross-run attempt below, 10 to 22 % of
  frames read 3 to 9 times the typical value, in both orderings, with no pattern by frame index that I could see. A mean or the
  single `bench:` snapshot would show them (the earlier probe runs' snapshot read 0.10 ms in two runs and 0.48 ms in two).
- The resolve and main-render passes are unchanged between the halves, so they are the control for an effect of position in the
  cycle (clock drift, the second half always being the permuted one).

## Results

Update pass, median of the per-cycle medians, ms:

| Scene | Tier | Stride | Threads | Identity | Permuted | Paired median difference (bootstrap 95 %) | Ratio | Permuted slower in |
|---|---|---|---|---|---|---|---|---|
| box rung | 1 | 6 | 25 920 | 0.0512 | 0.0727 | +0.0220 (+0.0204 to +0.0231) | 1.42 | 65 of 65 cycles |
| box rung | 2 | 5 | 36 864 | 0.0922 | 0.0988 | +0.0057 (+0.0051 to +0.0062) | 1.07 | 63 of 65 |
| box rung | 2, second run | 5 | 36 864 | 0.0815 | 0.0870 | +0.0052 (+0.0051 to +0.0057) | 1.07 | 62 of 65 |
| box rung | 3 | 4 | 58 880 | 0.0891 | 0.0998 | +0.0113 (+0.0103 to +0.0117) | 1.12 | 61 of 65 |
| FNV exterior | 2 | 5 | 36 864 | 0.1742 | 0.2022 | +0.0276 (+0.0261 to +0.0297) | 1.16 | 52 of 52 |
| FNV exterior, second run | 2 | 5 | 36 864 | 0.1736 | 0.2021 | +0.0286 (+0.0269 to +0.0297) | 1.16 | 52 of 52 |

Controls, same cycles:

| Scene | Tier | Resolve, identity / permuted (ms) | Main render, paired median difference (bootstrap 95 %) (ms) |
|---|---|---|---|
| box rung | 1 | 0.2755 / 0.2744 | +0.038 (−0.025 to +0.151) of 4.28 |
| box rung | 2 | 0.2785 / 0.2780 | +0.058 (+0.035 to +0.086) of 6.12 |
| box rung | 2, second run | 0.2724 / 0.2734 | +0.059 (−0.022 to +0.130) of 5.21 |
| box rung | 3 | 0.2729 / 0.2724 | +0.070 (−0.063 to +0.208) of 5.18 |
| FNV exterior | 2 | 0.1398 / 0.1398 | +0.021 (−0.062 to +0.099) of 21.16 |
| FNV exterior, second run | 2 | 0.1394 / 0.1392 | +0.014 (−0.075 to +0.066) of 21.48 |

- **The delta is in the update pass.** The resolve pass differs by about 0.001 ms or less. The main pass reads +0.014 to +0.070 ms in the
  permuted half (about +1 % on the box rung, +0.1 % on FNV); the interval excludes zero in one of six runs. A position-in-cycle
  effect of that size cannot make +7 % to +42 % of a 0.05 to 0.20 ms pass, though it may account for a small part of the
  smallest deltas.
- **Scale.** The update pass reads 0.07 to 0.20 ms with the built order and the resolve pass 0.14 to 0.28 ms, against a main pass of
  4 to 21 ms. The delta is 0.5 % of the main pass at tier 1 on the box, 0.09 % at tier 2, 0.2 % at tier 3 and 0.13 % on the FNV exterior.
- **Agreement with the cross-run attempt.** Interleaving four separate binaries (real, identity, identity, real) on the box rung
  read +43 % at tier 1, +4 % at tier 2 and +9 % at tier 3 (medians of 1198 frames per run), consistent with the paired
  figures at tiers 1 and 3 and unresolved at tier 2. The same attempt on the FNV exterior was unusable: with an identical scene
  (same entity, mesh, TLAS and draw counts, same camera) one identity run read every pass about 2× faster than the other
  three (median main render 10.3 ms against 20.2 to 21.1, median update 0.104 against 0.172 to 0.202). A GPU power-state difference
  between runs would explain that kind of shift; I did not measure it. That is why the paired design exists.

## What it does not show

- **Why the permuted order is slower.** Two things differ per thread: a 64-bit remainder and the lost locality (a warp of 32
  consecutive threads now traces blocks scattered across the screen instead of, for an 8 × 8 workgroup, roughly an 8 × 4 patch of neighbours). I did not separate them,
  for example with a tile-wise permutation that keeps the in-tile layout.
- **Why tier 1 costs the most.** Its delta (+0.022 ms, +42 %) is larger than tier 2's or tier 3's in both absolute and relative terms,
  though it has the fewest threads. I did not test any explanation.
- **Absolute times.** The box runs' end-of-run clock reads were 1.5 to 2.0 GHz (P3) and the FNV runs' 2.85 GHz (P0), the frames are CPU-bound, and the
  same pass read twice as fast in one cross-run attempt. Read the paired deltas, not the box and FNV absolutes against each other.
- **Any other scene.** One GPU, driver and resolution; the box rung at tiers 1 to 3 and one FNV exterior at tier 2 from the authored
  pose; no interior, no other game, no Starfield. A scene with a larger or deeper BVH than the FNV exterior could cost more.
- **A frame time.** The main pass control reads within about 1 % between the halves, but this is a per-pass GPU bracket, not an A13 frame-time delta.
- **The probe builds.** The survivor-ratio probe adds atomics to the update pass; none of the timings here come from it.

## Reproduce

In a worktree of `15993f2c2`: add the per-frame `eprintln` after the `last_snapshot` assignment in `GpuPerFrameTimers::read_and_reset`
(`crates/renderer/src/vulkan/gpu_timers.rs`), store `self.frame_counter` into a static before that call in
`sync_and_acquire_frame.rs`, and change `radiance_cache_update.comp`'s `uvec2 block = updateBlockOfThread(...)` to take
`gl_GlobalInvocationID.xy` when `((frame >> 4u) & 1u) == 0u`. Recompile the `.spv`, build with a private `CARGO_TARGET_DIR`, then run

```
env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE xvfb-run -a BIN --cornell-reference lambert-box --rt-test-no-dust-floor \
  --bench-frames 2400 --bench-mode renderer-static --rt-test-ray-quality-tier 2 --rt-test-lod-telemetry
```

(the FNV runs replace the cornell flags with `--esm .../FalloutNV.esm --grid 0,0 --radius 2 --bsa ... --textures-bsa ...` and use
2000 frames) and pair the `GPUT f=` lines by `(f >> 5)` and `(f >> 4) & 1` as above. The patch scripts are not committed.
