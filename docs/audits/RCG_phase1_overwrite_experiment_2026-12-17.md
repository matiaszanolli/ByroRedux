# RCG Phase 1 — does the update pass's overwrite explain the cache's A7 behaviour? (2026-12-17)

Follow-up to [the voxel-scale experiment](RCG_phase1_voxel_scale_experiment_2026-12-17.md), which left hypothesis 2 untested: the
include's `radianceCacheUpdateHit` overwrites an entry (last writer wins), so one sample per voxel per frame reaches resolve. This
tests it as an A/B at fixed voxel size. Raw rows: [RCG_phase1_overwrite_35ad5fa2d.tsv](RCG_phase1_overwrite_35ad5fa2d.tsv). HEAD
`35ad5fa2d` plus the experiment patch below, RTX 4070 Ti, release build, box rung (`lambert-box`), tier 2, `indirect_only`, cache on
(`--rt-test-lod-telemetry`), six seeds, one run of each arm.

## Result

At the level scheme as built, summing every sample that lands in a voxel removes the seed spread (a hundredfold) and also moves
the mean: the cache goes from above the reference to below it. At the scheme as built the overwrite accounts for the whole seed
spread and for a 0.26 to 0.62 shift in the mean. At 25 cm voxels it makes a difference of 0.01 to 0.04.

Energy deficit against the 1024 spp reference (1 − engine ÷ reference; negative = engine above it), mean ± standard deviation over
six seeds. "Overwrite" is the include as built; "accumulate" is the patch.

| Voxel edge (entries) | Update | box_floor | box_back | box_ceiling |
|---|---|---|---|---|
| level scheme as built (8) | overwrite | −0.023 ± 0.176 | −0.389 ± 0.258 | −0.242 ± 0.204 |
| | accumulate | +0.235 ± 0.002 | +0.227 ± 0.002 | +0.130 ± 0.002 |
| 70 BU, 1 m (111–112) | overwrite | +0.254 ± 0.012 | +0.279 ± 0.013 | +0.450 ± 0.013 |
| | accumulate | +0.162 ± 0.001 | +0.238 ± 0.001 | +0.377 ± 0.002 |
| 17.5 BU, 25 cm (2,195) | overwrite | +0.398 ± 0.003 | +0.402 ± 0.002 | +0.313 ± 0.005 |
| | accumulate | +0.391 ± 0.001 | +0.392 ± 0.001 | +0.271 ± 0.003 |
| cache off (control, from the voxel-scale document) | – | +0.419 | +0.424 | +0.328 |

Mean per-pixel relative error against the seed-0 reference (`|engine − reference| ÷ region mean of the reference`, 95th percentile in
brackets), averaged over the six seeds:

| Voxel edge | Update | box_floor | box_back | box_ceiling |
|---|---|---|---|---|
| as built | overwrite | 0.320 (1.018) | 0.448 (1.050) | 0.293 (0.879) |
| | accumulate | 0.303 (0.686) | 0.271 (0.605) | 0.192 (0.585) |
| 1 m | overwrite | 0.261 (0.607) | 0.283 (0.528) | 0.450 (0.877) |
| | accumulate | 0.191 (0.492) | 0.243 (0.466) | 0.377 (0.755) |
| 25 cm | overwrite | 0.398 (0.725) | 0.402 (0.641) | 0.314 (0.592) |
| | accumulate | 0.391 (0.711) | 0.392 (0.624) | 0.272 (0.518) |

- **Seed spread.** Accumulating takes it from 0.18–0.26 to 0.002 at the scheme as built, from 0.012–0.013 to 0.001–0.002 at 1 m, and
  from 0.002–0.005 to 0.001–0.003 at 25 cm. With the overwrite the spread falls as the voxels shrink (about 0.2, 0.013, 0.003), the
  dependence the voxel-scale document measured; with accumulation it is about 0.002 at every size. The two together fit an
  overwrite whose noise grows with how different the samples inside one voxel are (a coarse voxel mixes the red wall, the green wall
  and the lit floor). That reading is consistent with the data; no per-voxel sample count was logged to check it directly.
- **Mean shift.** At the scheme as built the accumulate arm's mean deficit is higher by 0.26 (floor), 0.62 (back) and 0.37 (ceiling).
  The standard error of each overwrite mean is 0.07, 0.11 and 0.08 (the six-seed standard deviation over √6), so the shift is 3.6, 5.9
  and 4.5 of those. At 1 m it is −0.09, −0.04 and −0.07 (the accumulate arm has more energy), and at 25 cm −0.01, −0.01 and −0.04. The
  overwrite arm re-measured here does not repeat the voxel-scale document's as-built row exactly (back wall −0.389 now, −0.174 there),
  and the two differ by about 1.6 of their combined standard errors; the floor and ceiling rows agree within one.
- **So the voxel-scale document's bias claim needs a qualification.** It read the engine sitting above the reference at the
  scheme as built and at 4 m as an effect of voxel size. With the same coarse voxels and accumulation the engine is *below* the
  reference (+0.13 to +0.24). Coarse voxels alone do not produce the over-bright cache; coarse voxels with a last-writer update do.
  The 4 m grid was not re-run with accumulation, so for that row this is an inference from the scheme as built.
- **The cache does not close the A7 deficit this way either.** Accumulate at the scheme as built reads 0.13–0.24 against the
  control's 0.33–0.42, so the engine is brighter than with no cache, by 0.18, 0.20 and 0.20 of the reference. Whether that energy is
  the missing indirect or a voxel average spilled onto surfaces it does not belong to is not separated here. The accumulate deficit is not monotone in
  voxel size (floor 0.39, 0.16, 0.24 and ceiling 0.27, 0.38, 0.13 from 25 cm to 1 m to the scheme as built; only the back wall
  falls steadily), so no single reading of "coarser fills more" is supported. The hit rate was not measured, because the `gi.cache`
  miss counter includes paths that reach no surface (see the voxel-scale document).
- **Per-pixel structure.** The relative error exceeds the region's absolute mean deficit by 0.04–0.07 for accumulate at the scheme as
  built, by 0.00–0.03 at 1 m and by 0.00–0.001 at 25 cm: a coarse voxel blurs structure inside a region that the region mean hides.
  For the overwrite arm that excess also carries the seed-to-seed variance, so the two are not a like-for-like pair.
- **Entries.** 8, 111–112 and 2,195 of 1,048,576 slots as read by `gi.cache` at the end of a held run; the same in both arms at each
  size, except 111 against 112 at 1 m.
- **Not tested: why a last-writer update would be biased.** The experiment shows that it is (the shift exceeds the seed noise) and
  not why. Candidates, none checked: invocation order within a frame correlates with screen position, so the surviving sample is not
  a uniform draw from the voxel's paths; the include's write is not atomic, so a torn write can pair one writer's radiance with
  another's key or age; the accumulate arm claims the slot with a compare-and-swap and the include does not (a slot collision is
  negligible with this many entries).

## The patch (experiment only)

Applied inside a throwaway worktree with a private `CARGO_TARGET_DIR`; nothing in the tree changed, including the owner's
`include/radiance_cache.glsl`.

- `RadianceCacheEntry` gains four `uint` fields (`acc0`, `acc1`, `acc2`, `accCount`), 48 B to 64 B, which is the stride the buffer
  already reserves (`CACHE_ENTRY_STRIDE`). The include and the resolve shader's copy both change.
- The update shader replaces its `radianceCacheUpdateHit` call with: compute the key as the include does, claim the slot with
  `atomicCompSwap(key, 0, key)` (skip when the slot holds another key), `atomicAdd` the sample in fixed point (scale 256, each
  component clamped to 1024) into `acc0..2`, `atomicAdd` 1 to `accCount`, and store `age = cacheFrame`. Non-finite samples are dropped.
- Resolve's fresh branch takes `sample = acc ÷ (256 × accCount)` for an entry written this frame with `accCount > 0`, zeroes the
  accumulators, and folds the sample into the running average exactly as before.

## What this does not show

- One scene (a 4 m room, everything inside 7 m of the camera), tier 2, six seeds, one run of each arm; no game scene, no timing and no
  temporal-variance run (`RCG-STAB`) for the accumulate arm. The atomics add traffic; the `gpu_cache_update` cost was not measured.
- The fixed point resolves 1/256 per sample per component. Rounding is to nearest, so it adds noise rather than a systematic shift;
  the typical radiance in this scene was not read, so how large that noise is against the signal is not known. At 25 cm the two arms
  differ by 0.01 (floor, back wall) and 0.04 (ceiling), an upper bound on the effect of both changes together there.
- Uniform grids (the level saturated at the top, as in the voxel-scale document), not the logarithmic series. The scheme as built is
  the one non-uniform-by-construction row, and at these distances it too sits at its top level (8 entries).
- Accumulation is an experiment, not a proposal. The cache's include is the owner's; whether its update pass should sum samples, keep
  a per-voxel count, or do something else is theirs to decide.

## Reproduce

In a worktree with its own target directory (never the shared checkout): as in the voxel-scale document, then for the accumulate arms
apply the patch described above to `include/radiance_cache.glsl`, `radiance_cache_update.comp` and `radiance_cache_resolve.comp`, and
recompile those two shaders plus `triangle.frag` and `triangle_early.frag` (`-DBYRO_OPAQUE_EARLY_TESTS=1`, `-I crates/renderer/shaders`)
before `cargo build --release -p byroredux`. Run [`scripts/m-light/a7_seed_sweep.py`](../../scripts/m-light/a7_seed_sweep.py) with
`cache` and 6 seeds; it prints the per-region mean, standard deviation and per-pixel relative error used above.
