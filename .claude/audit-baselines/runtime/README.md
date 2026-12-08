# Runtime Telemetry Baselines

Per-game-per-cell baseline scalars used by
[`.claude/commands/audit-runtime/SKILL.md`](../../commands/audit-runtime/SKILL.md).
Each file is `<game>-<cell>.tsv`, one tab-separated `key<TAB>value` per
line with a leading `# regenerated: YYYY-MM-DD` header.

## Regeneration

After an intentional change that legitimately moves the numbers (texture
loader fix, new lighting pass, etc.), regenerate the affected baselines:

```bash
/audit-runtime --game <name> --regen
# or for the full matrix
/audit-runtime --game all --regen
```

Commit the resulting TSV diff in the SAME commit as the engine change —
reviewer needs to see "this metric moved because of THIS change."

## Schema

```
# regenerated: 2026-09-16 (#4417 — renderer-static capture)
bench_mode	renderer-static
bench_camera_pos	2400.775,13712.000,-1199.975
bench_camera_forward	0.000000,0.000000,-1.000000
entities_total	5885
entities_scene	4770
entities_logical	1115
tex_missing_base_color	0
tex_missing_all_slots	0
mesh_cache_failed_count	0
light_count_spot	0
light_count_point	12
light_count_directional	1
skin_pool_live	686
skin_pool_max	1365
skin_pool_overflow_attempts	0
skin_bound_bones_live	1240
skin_reserved_bones_live	15264
skin_bound_bones_dirty	0
skin_reserved_bones_dirty	0
skin_copy_bytes	0
bench_fps_p50	48.7
bench_fps_avg	49.1
bench_draws_cmds	1183
bench_draws_raster_cmds	256
bench_draws_batches	96
bench_draws_gpu_calls	9
```

The key set above mirrors the committed TSVs exactly.

- **`bench_mode`** (#4417) is the only non-numeric row. It names the
  `--bench-mode` the capture ran under, and must equal `capture.sh`'s pinned
  `BENCH_MODE` (`renderer-static`). The mode decides the camera, so it decides
  the frustum and the whole draw split. A baseline from another mode can't be
  compared at all. `every_baseline_records_the_harness_bench_mode`
  (`byroredux/src/bench.rs`) enforces the match.
- **`bench_camera_pos` / `bench_camera_forward`** (#5125) are the pose the
  draw split was measured from, as `x,y,z`, read from the `bench:` line's
  `camera_pos=` / `camera_forward=` tokens. In `renderer-static` the
  camera is the authored spawn pose, so a spawn-placement change moves it:
  `b9e961eeb`'s interior spawn ladder moved every draw row 3-130x (and one
  FO4 cell across the parallel draw-sort threshold) with entity and light
  counts identical. A pose mismatch makes the draw rows incomparable; it is
  reported as a stale baseline, never as a batching regression.
  `every_baseline_records_the_bench_camera_pose` (`byroredux/src/bench.rs`)
  enforces the rows.
- **`entities_scene` / `entities_logical`** (#7854) split `entities_total`.
  Logical identities are persistent actors that exist without a body
  (XCT-LOC-005); they follow the load order's actor list, not the cell, and
  reach 63% of a total, so one ±2 % band over the sum hid scene changes. Both
  rows gate; `entities_total` is their sum and is informational.
  `every_baseline_splits_entities_into_scene_and_logical`
  (`byroredux/src/bench.rs`) enforces the sum.
- **`skin_pool_*`** are read from the `bench:` line's trailing `skin=L/M+S`
  token (#4417), not from the once-per-second `engine::stats` line. That line
  never fires inside a frozen-`dt` bench window.
- **`light_count_point`** is the count of `kind=Point` rows in `light.dump`,
  not its `LightSource emitters: N` total, which includes directional
  emitters (#4419).
- **`light_count_spot`** (#5132) is the count of `kind=Spot` rows in the same
  `light.dump`. It exists so a Point -> Spot reclassification (`b9e961eeb`)
  reads as a reclassification, not as a point-count regression.

- **`tex_missing_base_color` / `tex_missing_all_slots`** (#3550, RT-4) — split
  from the single old `tex_missing_unique_paths` row. `#3349` widened
  `tex.missing` from a base-color-only walk to the full 26-role
  `MaterialTextureHandles` walk; comparing the new 26-slot total against a
  1-slot baseline produced false regressions on every game. `_base_color` is
  the strict, baseline-comparable gate; `_all_slots` is informational only
  (no comparable pre-#3349 baseline exists for it yet). See
  `.claude/commands/audit-runtime/SKILL.md` §Phase 3.
- **`light_count_point`** (#3556, RT-10) — IS now diffed, contrary to what an
  earlier revision of this doc said (it used to claim `light.dump` surfaces
  only the directional sun with no per-point tally, and that no baseline
  carries this row — both stale as of the `5f970bae` per-emitter dump and
  the RT-10 regen). `light_count_directional` was **also** stale in a
  different way pre-RT-10: it used to be derived from the mere presence of a
  `CellLightingRes` block, so it always read `1` and could never fail
  (#3424). Both rows are now the real measured counts from the per-emitter
  dump.
- `bench_draw_calls_total` (a single draw-call total) never existed as a
  real row — the draw count has always been the three-way
  `bench_draws_{cmds,batches,gpu_calls}` split. See #1622.
- **`skin_pool_live`** (#3553, RT-7) is advisory, not a hard gate — it
  creeps for the same benign reason as `entities_scene`. The pair that
  actually signals a `SkinSlotPool` (#1284) problem is
  `skin_pool_overflow_attempts` (`== 0`) and `skin_pool_max` (exact).
- **`skin_bound_bones_*` / `skin_reserved_bones_*` / `skin_copy_bytes`**
  (#7674, bone-palette packing BPP-TEL-004) come from the `bench:` line's
  `skin_bones_live=bound/reserved`, `skin_bones_dirty=bound/reserved` and
  `skin_copy_bytes=` tokens. `1 − bound/reserved` is the palette padding
  fraction, over the live skinned entities and over the spans the frame's
  `bone_world` staging copy moved. All five are advisory, like
  `skin_pool_live`: they follow the skinned population. In `renderer-static`
  (`dt = 0`) the dirty and copy rows are usually 0; the upload figures need a
  `renderer-stepped` run (PRD §7.2).

`bench_fps_p50` / `bench_fps_avg` are still stored (for the visibility Δ) but
are **advisory, not gating** as of #1701 (RT-2): the headless `wall_fps` is an
`xvfb-run` wall-clock number whose jitter dominates on small fast cells, so a
move there is reported, never raised as a regression. Only the structural
metrics gate. See `.claude/commands/audit-runtime/SKILL.md` §Phase 3 (the
advisory note) + §Phase 4.

See `.claude/commands/audit-runtime/SKILL.md` §Phase 3 for the canonical metric
list and direction rules.

## What NOT to commit here

- `*.engine.log` / `*.telem.txt` — those live under `/tmp/audit/runtime/`
  and are purged at the end of each run.
- Per-developer-machine artifacts — baselines should be reproducible on
  any machine with the same game data, not pinned to one rig.
