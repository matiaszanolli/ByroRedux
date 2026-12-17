# RCG Phase 1 — does the voxel scale explain the cache's A7 behaviour? (2026-12-17)

Follow-up to [the Phase 1 measurements](RCG_phase1_cache_measurements_2026-12-17.md), which offered two untested causes for
the cache's seed-dependent, biased A7 rows: the voxel scale, and the update pass's overwrite. This tests the first. Raw rows:
[RCG_phase1_voxel_scale_35ad5fa2d.tsv](RCG_phase1_voxel_scale_35ad5fa2d.tsv). HEAD `35ad5fa2d`, RTX 4070 Ti, release build,
box rung (`lambert-box`), tier 2, `indirect_only`, cache on (`--rt-test-lod-telemetry`).

## Result

*Qualified by [the overwrite experiment](RCG_phase1_overwrite_experiment_2026-12-17.md): with the same coarse voxels and an update
that sums every sample, the seed spread is 0.002 and the engine sits below the reference, so the spread and the over-bright rows
below come from the voxel size together with the last-writer update, not the voxel size alone.*

Making the voxels smaller removes the seed spread and the bias. At 25 cm voxels the cache reproduces the cache-less indirect
to within 0.02 of the reference.

| Voxel edge | Entries | box_floor | box_back | box_ceiling |
|---|---|---|---|---|
| level scheme as built (top level, 1,048,576 BU, at these distances) | 8 | −0.035 ± 0.224 | −0.174 ± 0.191 | −0.184 ± 0.193 |
| 280 BU (4 m, the room's width) | 8 | −0.098 ± 0.183 | −0.247 ± 0.160 | −0.233 ± 0.168 |
| 70 BU (1 m) | 112 | +0.230 ± 0.029 | +0.282 ± 0.027 | +0.455 ± 0.023 |
| 17.5 BU (25 cm) | 2,198 | +0.399 ± 0.002 | +0.401 ± 0.002 | +0.310 ± 0.006 |
| cache off (control) | – | +0.419 ± 0.000 | +0.424 ± 0.000 | +0.328 ± 0.000 |

Energy deficit against the 1024 spp reference (1 − engine ÷ reference; negative = engine above it), mean ± standard deviation
over six seeds. The first row repeats the 2026-12-17 measurement (its A7 case read 0.063 / −0.144 / −0.113 on two seeds; the
six-seed means are within one standard deviation of that).

- **Seed spread** falls from 0.16–0.22 to 0.02–0.03 (1 m) to 0.002–0.006 (25 cm): a factor of about 100.
- **Bias.** The scheme as built and the 4 m grid put the engine above the reference, 1.03 to 1.25 times it. The 1 m grid has
  more energy than the control on the floor and back wall and less on the ceiling, a mix of signs, as a voxel that straddles
  surfaces would give. The 25 cm grid sits 0.02 of the reference above the control (more energy) in every region.
- **The cache does not close the A7 deficit.** At 25 cm the engine's indirect is 60 % of the reference's, as with no cache. That
  deficit is a separate question (`tier3-no-gi-clamp` reads 0.21, from the first document).
- **Entries.** 8 at the scale as built and at 4 m, 2,198 at 25 cm, of 1,048,576 slots. The camera stands 5 to 7 m (350 to
  490 BU) from the room, past the 158 BU where the scheme as built reaches its top level, one voxel of 1,048,576 BU (about
  15 km); 8 entries is what the eight octants around the origin would give if the room straddles them (not checked).
- **Hypothesis 2 was not isolated here.** Finer voxels get fewer update samples each, which an overwrite that keeps one sample
  would make noisier; the spread fell instead. The overwrite may still add noise this scene cannot show, because the voxels that
  shrank also stopped mixing the red wall, the green wall and the lit floor into one entry. [The overwrite
  experiment](RCG_phase1_overwrite_experiment_2026-12-17.md) tested it on its own: accumulating every sample takes the spread at
  the scheme as built from 0.18–0.26 to 0.002.

## The miss fraction is not a lookup miss rate

`gi.cache` reads a miss fraction of 0.2577 to 0.2578 at every size above, from 8 to 2,198 entries, and `cache_resolved` moves
by under 0.1 %. A fraction that does not follow the number of voxels is not voxels missing. `triangle.frag` counts a miss for
every traced fragment where `path.hasSurface && radianceCacheQuery(...)` is false, so a path that leaves the room without
reaching a surface (the box is open at +Z) is a "miss" with no lookup made. That fits the constant fraction; it was not
separated by an extra counter. RCG-COV-003 and RCG-DBG-002 define the miss as a failed lookup, so the counter and the
requirement differ, and the 26 % this series and the first document quote is an upper bound on the lookup miss rate.

## What this does not show

- **Not a level scheme.** The variants saturate the level (scale 0.0171, 0.00427, 0.00107 with bias 0 puts every distance past
  about 0.1 BU at the top level, an edge of `scale × 4⁷`), so they are uniform grids. A uniform 25 cm grid over an exterior is not
  proposed: the entry count and the update fraction per voxel would not hold. What is measured is the dependence on voxel size,
  not a replacement for RCG-LOD-001's logarithmic series.
- One scene (a 4 m room, everything inside 7 m of the camera), tier 2, six seeds, one run of each; no game scene, no timing, no
  temporal-variance run for the variants (the 2026-12-17 `RCG-STAB` numbers are for the scheme as built).
- The variants rebuilt the renderer and recompiled `triangle.frag`, `triangle_early.frag` and `radiance_cache_update.comp`
  in a throwaway worktree with a private target directory; nothing in the tree changed.

## Reproduce

In a worktree (never the shared checkout): set `RADIANCE_CACHE_SCENE_SCALE` and `RADIANCE_CACHE_LEVEL_BIAS` in
`crates/renderer/src/shader_constants_data.rs`, run `cargo build --release -p byroredux-renderer` (it regenerates
`shader_constants.glsl`), recompile the three shaders with `glslangValidator -V -I crates/renderer/shaders` (the early variant with
`-DBYRO_OPAQUE_EARLY_TESTS=1`), `cargo build --release -p byroredux`, then run
[`scripts/m-light/a7_seed_sweep.py`](../../scripts/m-light/a7_seed_sweep.py) with `cache,control` and 6 seeds.
