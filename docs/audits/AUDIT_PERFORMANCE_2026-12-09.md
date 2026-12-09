**HEAD**: 724642b5e (plus `b83efe25f`, #7848, read from `origin/main`) · **Baseline**: `docs/audits/AUDIT_PERFORMANCE_2026-12-07.md` (HEAD `325a9f05f`; 213 commits to `724642b5e`) · **Audited**: Dims 1-5, 7, 8 · **Unchanged since baseline (skimmed)**: Dim 6

# Performance Audit - 2026-12-09

**Mode**: static. Another session's engine was running on this machine, so no engine was launched, and no bench or frame time was measured inside the engine. Dim 7 timed the two terrain findings with throwaway probe crates in a scratch directory. Those crates are path dependencies on `byroredux-plugin` and `byroredux-physics`, built in release with their own target dir, single runs, against vanilla `FalloutNV.esm`. Every figure below is labelled *measured* (by those probes or a test run), *recorded* (from a checked-in doc or commit) or *derived*.

**Tree**: the working tree held another session's uncommitted edits, so dirty files were read through `git show HEAD:<path>`. Six commits landed on `main` while the audit ran (`639ee07ec..329f9fd1e`: #7843, #7842, #7721 and two refactors). They were not audited. The location of every finding below was re-checked at `329f9fd1e`; none of those six commits touches a finding's code.

**Depth**: Dims 1, 3, 5 and 7 traced the delta's hot spots. Dims 2, 4 and 8 traced the few commits that reach their paths. Dim 6 had no commits since the baseline and got a guard check only.

## Executive Summary

| Severity | NEW | Eroded guard |
|---|---:|---:|
| CRITICAL | 0 | 0 |
| HIGH | 1 | 0 |
| MEDIUM | 1 | 0 |
| LOW | 7 | 0 |

- **Terrain held as stored LAND records (#7719, `0c7eeea0b`) made two consumers decode on the frame thread at a cost nobody measured.** `CellData::terrain()` now inflates and decodes the record on every call.
  - `update_terrain_seam_stats` calls it twice per adjacent cell pair on every frame a cell lands or unloads: *measured* 59.4 ms per pass at the default radius 12, for a console-only diagnostic (D7-01).
  - `distant_water_cells` calls it on every cell of the worldspace at exterior entry: *measured* 755 ms for `WastelandNV` (D7-02).
- **The once-a-second ownership sampler now walks every physics collider** (#7720, `70251a454`), outside any scheduler timer (D1-01). The `mem` report does the same walk three times (D8-01).
- **The guards hold.** No guard is eroded across the eight dimensions.
  - Tests run, all passing:
    - renderer `--lib` guard filters: Dim 3's 293, Dim 4's 31, and Dims 2, 5, 6 and 8's named guards;
    - the bin crate's `draw_sort_key` / `sort_key` (35 passed, 2 ignored manual benches), `skin_dispatch_ran_rollback_scope_tests`, `bench_gpu`, `atw_bracket`, `memory_report` and `ownership_sample`;
    - `metrics_response_mirrors_core_snapshot` in the debug server;
    - the plugin `PlacedRef` and stored-LAND bounds;
    - physics `shape_cache`.
  - `scripts/check-shader-artifacts.sh` passes: all 44 shaders plus the opaque early-test variant are byte-identical.
- **Observed vs ROADMAP**: no delta can be stated, because no bench was run.
  - The live record is `6805b264b` (2026-12-01). R6a-regress-24 (HEAD slower than its control on four of five scenes, ray tier unpinned) and R6a-stale-23 are still open, and nothing here attributes them.
  - `scripts/check-bench-harness-provenance.sh 6805b264b` now reads **DIVERGED**, with one edit since the record: `a92cdcc74` (2026-12-09, `--a20`). Its printed disposition: it "adds the a20-bike and a20-interior scenes and a scene_env function ... fsr-bench-matrix.sh runs neither scene and never calls scene_env, so no run arguments, gates or arithmetic changed". By that disposition the record's run shape is unchanged. A re-bench is still the only apples-to-apples comparison.
- **Prior findings**:
  - PERF-2026-12-07-D7-01 → #7848: fixed by `b83efe25f`, closed. The read now runs on the `legacy_mask` job; Dim 7 traced it.
  - PERF-2026-12-07-D1-01 → #7891: fixed by `4c750ee11`, closed. Its guard holds.
  - PERF-2026-12-07-D5-01 → #7849: **still open**, and its shape is unchanged at HEAD (see Checked, not filed).

## Hot Path Analysis

RT quality tier: not applicable; nothing was rendered.

| Site | Cost shape | Cadence | Figure |
|---|---|---|---|
| `update_terrain_seam_stats` (D7-01) | 2 LAND inflate + decode per adjacent resident pair, frame thread | every frame a cell lands or unloads | *measured* 4.0 ms at radius 3 (84 pairs), 20.1 ms at radius 7 (420), 59.4 ms at radius 12 (1,200) |
| `distant_water_cells` (D7-02) | 1 LAND decode per worldspace cell, serial, frame thread | each exterior session entry | *measured* 754.9 ms for `WastelandNV` (16,388 cells, 46 µs per cell); 121-158 ms for the 4,096-cell worldspaces |
| `register_newcomers_and_refresh_queries` in `unload_cells` (D7-03) | transform propagation + newcomer scan + query-pipeline re-leaf, untimed | each unload batch | *measured* 0.16 / 0.73-1.10 / 0.87-1.17 ms at 3 k / 9 k / 16 k idle bodies |
| `shape_census` in `sample_ecs_owners` (D1-01) | O(colliders) walk + `FxHashSet` probe, `PhysicsWorld` read lock held | once per wall-clock second | unmeasured; *derived* a few tenths of a ms to ~1 ms at 16-30 k colliders |
| #7948 pane through-ray (D5-01) | up to 8 closest-hit queries per blended architectural-glass pixel | every frame, every scene with such panes | unmeasured |
| `gi_sky_aperture_planes` (D5-02) | 1-2 `Vec` collects + sort | every interior frame with marked apertures | *derived* a few hundred ns, ≤ 24 KiB |
| `mem` report collider walks (D8-01) | 3 × `shape_census` + 2 × ECS storage walk | per `mem` command / bench summary / soak cycle | unmeasured; report-time only |
| Radiance cache scaffold (#7849, open) | update: one invocation per render pixel; resolve: 2^20-entry table | every frame | unmeasured (`cache_update_ms`, `cache_resolve_ms`) |

## Findings

### Eroded guards
None found.

### New issues

### PERF-2026-12-09-D7-01: the terrain seam diagnostic inflates two LAND records per adjacent cell pair on every frame a cell lands or unloads
- **Severity**: HIGH
- **Dimension**: Streaming & Cells
- **Location**: `byroredux/src/streaming_helpers.rs:556-639` (`update_terrain_seam_stats`, the `check_pair` closure at 577-583); gate at `streaming_helpers.rs:338-344`
- **Status**: NEW. A regression introduced by `0c7eeea0b` (#7719, closed). Dim 3 found the same site (its D3-01, merged here).
- **Description**: Since #7719 the index holds terrain as the stored LAND record, and `CellData::terrain()` → `StoredLandscape::get` returns `Cow::Owned(record.decode())` (zlib inflate plus `decode_land_subs`: heights, normals, colours, quadrants) on every call.
  - `check_pair` calls `terrain()` for both cells of every east and north neighbour pair in `state.loaded`. A pass decodes 2 records per pair, so each inner cell is decoded about four times.
  - The pass is gated only on `loaded_residency_changed`. That flag is set on every cell landing (`streaming_helpers.rs:1380`, `:1486`) and every unload batch (`app_step/streaming.rs:72`, `:176`), so the pass re-runs over the whole resident set once per landing frame.
  - Its only reader is the `terrain.seams` console command.
  - The function's doc ("`O(33)` `check_seam` call per actually-adjacent pair", "cheap key-set/pair scan") describes the cost before #7719.
  - The commit text counted "a seam check twice a pair", and `memory-budget.md` § ESM Index repeats that count, but neither counts how often the pass runs.
- **Evidence**:
  ```rust
  let mut check_pair = |a: (i32, i32), b: (i32, i32), direction: cell_loader::SeamDirection| {
      let (Some(land_a), Some(land_b)) = (
          cells.get(&a).and_then(|c| c.terrain()),
          cells.get(&b).and_then(|c| c.terrain()),
      ) else { return; };
  ```
  ```rust
  // crates/plugin/src/esm/cell/landscape.rs:142-147
  Repr::Stored(record) => Cow::Owned(record.decode()),
  ```
  - *Measured* (probe, densest 25×25 window of `WastelandNV`, the function's access pattern): 4.0 ms at radius 3, 20.1 ms at radius 7, 59.4 ms at radius 12. 38-53 µs per decode.
  - *Derived*: a boundary crossing at radius 12 lands 25 cells and unloads 25, so 25-50 such frames each carry up to ~59 ms. That is about 1.5-3 s of main-thread CPU per crossing, delivered as hitches of roughly 3.5 frames each.
- **Impact**: every cell landing at the default radius stalls the frame thread for tens of milliseconds, for numbers no one reads in a normal session. The cold-start ring fill is worse, because the pass grows with the ring. On the 7950X target a CPU stall is a bug. This is rated HIGH because it repeats on every crossing at default settings.
  - The figure comes from a probe, not the engine. The engine run under Measurement owed confirms the stall end to end.
- **Related**: #7719 / MRS-IDX-003; #3688 (the gate); D7-02 (same root).
- **Suggested Fix**: make the stats lazy.
  - Compute them when `terrain.seams` runs, or on a coarse timer once the resident set has been stable for N frames.
  - Or keep each cell's four edge strips (33 heights plus normal edge bytes), captured at the one decode the spawn already does (`apply_job.rs:110`).
  - At minimum, decode each cell once per pass into a map, instead of once per pair side.

### PERF-2026-12-09-D7-02: `distant_water_cells` decodes every LAND record of the worldspace, serially, on the frame thread, to read one minimum height per cell
- **Severity**: MEDIUM
- **Dimension**: Streaming & Cells
- **Location**: `byroredux/src/cell_loader/water.rs:1062-1077` (`distant_water_cells`). Called at `water.rs:1145` from `spawn_lod_water_plane`, which `WorldStreamingState::spawn_lod_water` reaches (`streaming/mod.rs`).
- **Status**: NEW. A regression introduced by `0c7eeea0b`; same root as D7-01. Dim 3 found the same site (its D3-02, merged here).
- **Description**:
  - `land_min` comes from `cell.terrain().map(|land| land.heights.iter().fold(f32::min))` over **every** exterior cell of the worldspace, not only the ring.
  - Before #7719 the heights were decoded during parse, on the rayon walk, and this was a cheap fold. Now the decode runs here, one cell after another.
  - The comment ("Decoded here, once a worldspace") is right about how often and silent about the cost.
  - The rebuild path correctly reuses the projection (`lod_water_rebuild_reuses_the_spawn_time_projection`, #5289), so this cost is paid once per entry.
- **Evidence**: *measured* decode of all LAND cells:
  - `WastelandNV`: 754.9 ms for 16,388 cells (46.1 µs per cell);
  - `WastelandNVmini`: 158 ms for 4,096;
  - `Lucky38World`: 150 ms for 4,096;
  - `TheStripWorldNew`: 121 ms for 4,096.
  - The fold itself is negligible.
- **Impact**: a stall of about 0.75 s on the frame thread at every cold start into `WastelandNV` and every door-out to it. It sits next to the initial ring load, so a loading cover may hide it on cold start, which is why it is MEDIUM rather than HIGH. Skyrim's Tamriel and FO4's Commonwealth were not measured.
- **Related**: D7-01; #5289.
- **Suggested Fix**: record each cell's minimum LAND height at parse as one `f32` beside the stored record, next to `water_height`. The walk already decodes each LAND once to drop a bad one. As a stop-gap, `par_iter` the projection on the rayon pool.

### PERF-2026-12-09-D1-01: the once-a-second ownership sampler walks every physics collider on the frame thread
- **Severity**: LOW
- **Dimension**: Telemetry & Origin Cost
- **Location**: `byroredux/src/ownership_sample.rs:57-61` (call); `crates/physics/src/world/memory.rs:58-78` (`shape_census`); `byroredux/src/app_events/telemetry.rs:109`, `:270-283` (cadence)
- **Status**: NEW
- **Description**: `70251a454` (Refs #7720, MRS-COL-003) fills `collider_bytes` from `physics.shape_census().shape_bytes`.
  - `sample_ecs_owners` runs from `sample_all`, which `about_to_wait` calls once per wall-clock second in every run (`crosses_one_second_boundary`), not only under bench or soak.
  - `shape_census` iterates every collider, probes a fresh `FxHashSet` with each shape pointer, and sizes every distinct shape: trimesh BVH, pseudo-normals, and compound children recursively.
  - Its own doc says "For a report or a console command, not a frame".
  - The sampler's module doc (`ownership_sample.rs:14-15`, "cheap enough") and the comment at `telemetry.rs:270-274` ("a handful of `len()` calls") no longer describe it.
- **Evidence**: `out.collider_bytes = physics.shape_census().shape_bytes as u64;` inside `if let Some(physics) = world.try_resource::<PhysicsWorld>()`. *Recorded*: FO4 Commonwealth 0,0 r1 holds 15,941 bodies (`crates/physics/src/sync.rs` comment).
- **Impact**: O(colliders) work once a second while the `PhysicsWorld` read lock is held, in `about_to_wait`, outside `top_systems_ms`.
  - *Derived*: a few tenths of a millisecond to about 1 ms at 16-30 k colliders.
  - That is a 1 Hz spike no scheduler timer attributes: a likely p99 outlier in any bench.
  - No quantitative guard covers this site.
- **Related**: #7720; D8-01; `memory-budget.md` § Collision Shapes.
- **Suggested Fix**: keep a running `shape_bytes` total in `ShapeCache`, added on `insert` and subtracted when `sweep` drops a dead entry, and have the sampler read it. Leave the full walk to the report and console paths. Correct the two stale comments in the same commit.

### PERF-2026-12-09-D7-03: `unload_cells` runs the full newcomer registration and query refresh on every unload batch, outside `UnloadPhaseTimings`
- **Severity**: LOW
- **Dimension**: Streaming & Cells
- **Location**: `byroredux/src/cell_loader/unload.rs:325-326` (the call precedes `phase_started`); `crates/physics/src/sync.rs:220-239`; `crates/physics/src/world/queries.rs:138-144` (`update_query_pipeline`)
- **Status**: NEW. The cost of the #6632 fix (`dcef344e6`), which is itself correct.
- **Description**: the call runs before the first timing bracket, on every boundary unload, even when it registers nothing. It does three things:
  - a second full transform propagation;
  - `collect_newcomers`;
  - `update_query_pipeline`, which re-leafs every enabled collider through `set_query_leaf`. That is the whole-set pass #2864 removed from per-frame registration.
  - None of it appears in `UnloadPhaseTimings` or the `unload:` line.
- **Evidence**: *measured* probe, flat hierarchy, idle second call registering 0, static trimesh bodies:
  - 3,000 bodies: 0.16 ms;
  - 9,000 bodies: 0.73-1.10 ms;
  - 16,000 bodies: 0.87-1.17 ms.
  - Deeper hierarchies make the propagation term larger, so these are floors.
- **Impact**: about 1 ms per crossing at the FO4 exterior body count. It buys the 17-body leak fix, so this asks for a timer and a trim, not a revert.
- **Related**: #6632, #2864.
- **Suggested Fix**: move the call inside the `ownership_index` bracket, or add a `physics_register` field to `UnloadPhaseTimings`. Skip `update_query_pipeline` here, since releasing the victims needs no query.

### PERF-2026-12-09-D5-01: #7948's pane through-ray runs on every blended architectural-glass pixel in every scene, not only where a daylight backdrop exists
- **Severity**: LOW
- **Dimension**: GPU Pipeline
- **Location**: `crates/renderer/shaders/triangle.frag:1963-1980`
- **Status**: NEW
- **Description**: `93c214510` traces `traceClosestCoveredHit` from every fragment that passes `isGlass && isArchitecturalGlass && isAlphaBlend && rtEnabled`.
  - Each trace is up to `MAX_ALPHA_SKIP_LAYERS` (8) closest-hit queries with a coverage fetch, 4 × `WINDOW_CARD_PANE_DEPTH_BU` along `-V`.
  - It looks for a `MAT_FLAG_DAYLIGHT_BACKDROP` surface behind the pane. That flag exists only on interior FO3/FNV window cards and the Nellis shell.
  - Exteriors, other games' interiors and every other pane pay for the trace, and the answer is always "no".
  - The CPU already knows the answer each frame: `StaticMeshSummary::saw_daylight_backdrop` → `SkyParams::interior_daylight_backdrop` (`c119c39c8`). No uniform bit carries it to the fragment shader.
  - The ray sits above the `aaRoughness` hoist, so helper lanes also trace it. That is consistent with the other glass rays, and the helper-lane guard holds.
- **Evidence**:
  ```glsl
  if (isGlass && isArchitecturalGlass && isAlphaBlend && rtEnabled) {
      CoveredHit behind;
      traceClosestCoveredHit(offsetRayOriginForDirection(fragWorldPos, N_bias, -V),
          -V, 4.0 * WINDOW_CARD_PANE_DEPTH_BU, fragInstanceIndex, behind);
  ```
- **Impact**: one extra ray walk per blended pane pixel at every ray tier; the gate is `rtEnabled`. Panes are a small share of the screen, and they already trace reflection and refraction rays. The cost is **unmeasured**.
- **Related**: #7948, `c119c39c8`, #7261.
- **Suggested Fix**: carry `interior_daylight_backdrop` in a spare bit of an existing per-frame uniform and test it first. Measure with a `main_render_ms` A/B on a window-heavy FNV interior: pinned ray tier, same seed, null control first.

### PERF-2026-12-09-D5-02: `gi_sky_aperture_planes` collects one or two `Vec`s per interior frame, beside the allocation-free composite seam
- **Severity**: LOW
- **Dimension**: CPU Hot Paths
- **Location**: `crates/renderer/src/vulkan/context/sky_apertures.rs:25-58`; called at `crates/renderer/src/vulkan/context/build_and_upload_instances.rs:1592`
- **Status**: NEW. The file is unchanged since `84104564e`; Dim 5 found this while checking the aperture guard.
- **Description**: #6841 / #6753 made the composite's aperture selection (`NearestApertures`) allocation-free. The sibling for the GI escape test (binding 27, RLT-IBL-006) still does the following:
  - `filter` / `filter_map` / `collect::<Vec<(f32, GpuSkyAperturePlane)>>()`;
  - `sort_by`, then `truncate`;
  - `into_iter().map(..).collect::<Vec<_>>()` again.
  - Since #7391 every loaded interior with sky params reads the bounded mode, so any interior with marked aperture volumes allocates on every frame.
- **Impact**: at most 256 × 96 B planes (24 KiB or less), one or two small heap allocations per frame. No dhat guard covers per-frame render paths.
- **Related**: #6841, #6753 (closed; the composite half of the same pattern).
- **Suggested Fix**: select into a kept array the way `NearestApertures` does, and write the planes straight into the mapped SSBO slice that `upload_sky_apertures` fills.

### PERF-2026-12-09-D8-01: one `mem` report walks every collider's shape three times, and `OtherParts` runs the whole ECS owner sample for two audio fields
- **Severity**: LOW
- **Dimension**: Telemetry & Origin Cost
- **Location**: `byroredux/src/memory_report/other.rs:34-36`; `byroredux/src/memory_report/mod.rs:280-285`; `byroredux/src/commands/memory.rs:15-17`; `byroredux/src/app_events/harness.rs:291-294`
- **Status**: NEW. Next to D1-01, on a different call path.
- **Description**: `OtherParts::take` builds a throwaway `OwnershipSnapshot` with `sample_ecs_owners` only to read `sound_cache_bytes + voice_cache_bytes`. Since `70251a454` that sample includes `shape_census`. One report therefore walks the collider set three times:
  1. `memory_report::collect` runs `CollisionCensus::take`, which calls `shape_census` (`collision.rs:93`).
  2. `collect` then runs `OtherParts::take(world).total()`, a second walk.
  3. The `mem` command and the bench summary call `OtherParts::take(..).line()` again, a third walk.
  - That third call also walks every ECS storage a second time for `storage_heap_bytes`.
- **Impact**: report-time only: the bench summary after the timed window, the `mem` command, and `p5-soak.sh`'s poll each cycle. Unmeasured; it scales with collider count.
- **Related**: D1-01, #7720.
- **Suggested Fix**: read the two sound caches directly in `OtherParts::take`, and reuse one `OtherParts` value for both the owner total and the `mem.other:` line. Once D1-01 takes the census out of the sampler, two of the three walks go with it.

### PERF-2026-12-09-D8-02: `mem.other: handle_slot_tables_mib` prints `0.0`, not `?`, before the first ownership sample or without a renderer
- **Severity**: LOW
- **Dimension**: Telemetry & Origin Cost
- **Location**: `byroredux/src/memory_report/other.rs:50-52` (read), `:67-82` (`line`)
- **Status**: NEW
- **Description**: the field is read with `map_or(0, |t| t.current.handle_slot_table_bytes)` from `OwnershipTelemetry`, whose default `current` is all zeros until the first once-a-second sample.
  - A report in the first second, or from a run with no renderer (where `sample_all` skips `sample_gpu_owners`), prints `handle_slot_tables_mib=0.0` and sums the zero into `Owner::Other`.
  - The report's contract is that an unmeasured value prints `?`. `line()` wraps every part in `Some`, so it has no way to print `?`.
- **Impact**: a wrong-looking value in the first second and in renderer-less runs. A telemetry accuracy defect with no cost on the frame.
- **Suggested Fix**: make `handle_slot_tables` an `Option<u64>` that stays `None` until a sample with a renderer has run. Print `?` for `None` and count it as 0 in `total()`. That keeps the key set stable for the soak's column parser (`the_cache_lines_print_every_key_with_no_resources`).

### PERF-2026-12-09-D3-03: the physics shape cache outlives a cell unload but has no row in "What can grow"
- **Severity**: LOW
- **Dimension**: GPU Memory Pressure (host RAM, MRS-GRW-004)
- **Location**: `docs/engine/memory-budget.md` § What can grow (MRS-GRW-004); the structure is `crates/physics/src/world/shape_cache.rs`
- **Status**: NEW. Confirmed at `329f9fd1e`: #7721's edits to that doc add no such row.
- **Description**: MRS-GRW-004, and the skill's Dim 3 host-RAM rule, require every structure that outlives a cell unload to have a row there: "a new such structure with no row there ... is the finding". `ShapeCache` (`PhysicsWorld.shape_cache`, `70251a454`) is one.
  - Its map persists across unloads.
  - A dead entry keeps its shape's `Arc` allocation header until the next `sweep()`, which runs only at the head of `register_newcomers`.
  - The bound is real: live keys plus the dead ones since the last registration batch.
  - But the table's "Physics world" row names only bodies and `collision_mib`, and no `mem:` field counts the entries.
- **Impact**: documentation gap. A future change that dropped the sweep would pass the soak gate unnoticed.
- **Related**: #7718, #7720.
- **Suggested Fix**: add a "Physics shape cache" row (weak entries, swept each registration batch, bounded by distinct live keys plus one batch). Optionally add a `shape_cache_entries` field to `mem.caches:`.

## Prioritized Fix Order

1. **D7-01**: make the seam stats lazy, or decode once per cell. It removes a hitch of tens of milliseconds from every cell landing at the default radius.
2. **D7-02**: store a minimum height per cell at parse. It removes a 0.75 s stall on WastelandNV entry. Same root as D7-01, so one change can fix both.
3. **D1-01 with D8-01**: keep a running byte total in `ShapeCache`, and read the sound caches directly in `OtherParts`. That removes the 1 Hz walk and two of the three report-time walks, and corrects the two stale comments.
4. **#7849** (open, carried from the baseline): gate the radiance-cache scaffold and its two ungated counters until the traced update lands.
5. **D7-03**: add a timer and skip the query refresh.
6. **D5-01**: one uniform bit. Measure first.
7. **D5-02, D8-02, D3-03**: cleanup.

## Checked, not filed

- **#7849, the radiance cache scaffold (open)**: unchanged at HEAD.
  - `rc.dispatch(..)` is still called every frame from `draw.rs:205-221`. The update pass is one invocation per render pixel, the resolve pass is `CACHE_ENTRY_COUNT.div_ceil(256)` groups, and `stale_frames` is still 4.
  - The telemetry readback and its two barriers are also unconditional.
  - `atomicAdd(rtCacheResolved / rtCacheMisses)` at `triangle.frag:5193` and `:5201` is still not gated on `rtLodTelemetryEnabled`.
  - The only delta commits are `cd6d248ce` (8 B readback per frame slot) and `ed5d88b5f` (init failure path).
- **Cloud Styles Phase 1 (`3592dd30c`, `b4f7ba965`)**:
  - *Derived*: texture fetches per in-cloud step in the view march rose about 2-2.3×, which matches the recorded rain ratio of 2.2-2.8×.
  - The new ceiling offsets that: it cuts cheap iterations on a clear-column ray by 4-7×.
  - *Recorded* (harness, `skyal.md` §2.6.6): worst view 1.020 → 0.858 ms; cloud-shadow bake 0.073-0.18 ms (was 0.033-0.043).
  - Boot noise is a once-per-process `OnceLock`, threaded.
  - No engine reading exists yet (see Measurement owed).
- **Draw batching (Dim 2)**: `saw_daylight_backdrop` is one bit test inside the existing push loop. It touches no sort or batch key.
  - All five baseline TSV cells are below `DRAW_SORT_PARALLEL_THRESHOLD` (3000); the largest is 2,104 raster draws, so all take the serial sort.
  - The FNV TSV still carries a 2026-08 comment about "109 batches"; the row now reads 505.
- **SSBO layout (Dim 4)**: no `GpuMaterial`, `GpuInstance` or `GpuLight` field, hashed lane or buffer size changed. `MAT_FLAG_DAYLIGHT_BACKDROP` is bit 26 of the existing flags word.
  - *Recorded*: the scene-buffer constants match `memory-budget.md`, about 155 MB at starting capacity and about 243 MB at the instance ceiling.
- **Geometry pool (Dim 3, `44973ee6b`)**: the chunked rebuild copies device ranges buffer to buffer and uploads only the tail. The read-back path runs only when two generations don't fit, or when `BYROREDUX_GEOMETRY_REBUILD_READBACK=1` is set.
  - Compaction now leaves a non-ascending or tail-straddling layout uncompacted (warn once) instead of making an allocating copy.
  - SHA-256 registration per fresh mesh: *recorded* p95 not worse on the A13 crossing.
- **#7720 shared parry shapes**: `ShapeKey::of` hashes every vertex with two SipHash passes.
  - *Measured*: 7.6 µs at 200 vertices, 77.8 µs at 2,000, 384 µs at 10,000.
  - It runs inside `into_par_iter` per newcomer batch: a net win over building a shape per placement.
  - The key could come from the `Arc` buffer address instead. Not filed: the gain is small and unmeasured end to end.
- **#7848 (`b83efe25f`)**: the remaining main-thread work is an `ArchiveSet` clone plus a `declared_size` probe for each normal map not yet resolved. Microseconds, *derived*.
- **#7859 (`3d924405a`)**: the cross-cell memo for `grow_cell_variants` holds.
- **Other #7719 consumers**: `apply_job.rs:110` decodes once per spawned cell (46 µs). `spawn_lod_block` decodes each cell of a block once into a map, at most 16 per finest block, about 0.7 ms *derived*. No per-vertex or per-frame `terrain()` call exists.
- **Movement schedule modules (`7d3f5d179`, `dbdb2db1f`, `2d7c13c83`)**: not compiled or registered at HEAD, so their per-frame cost is 0.
  - `gait_selection_system` builds a std `HashSet` every frame and takes `query_mut::<WalkAnimation>` while holding a read guard on the same storage.
  - `transition_system` takes `query_mut::<AnimationStack>` while holding the read guard `stack_query`.
  - Both become findings, and a lock re-entry for the concurrency audit, the moment they are registered.
- **Water vertex shader (`9f35e1180`)**: about 25-27 transcendentals per displaced vertex, against about 6 before (*derived*). Vertex stage only, on tessellated water planes.
- **Column-threshold sort**: 14.1-19.5 ms (*recorded*), single-threaded, on the first rendered frame (`frame_params.rs:1172`). One-time.
- **Memory report and NVML**: `collect`, `OtherParts` and `CacheEntries` run only on demand. `MemoryMark::now()` (NVML) runs per load or crossing, never per frame. A second NVML handle in `systems/metrics.rs` duplicates the device match; noted, not filed.
- **Skinning and BLAS (Dim 6)**: no commits since the baseline. Every guard holds, and the four named tests pass.

## Measurement owed

- **D7-01, end to end in the engine**: FNV `--grid 0,0 --radius 12`, `--bench-frames 600 --bench-hold`, pinned `--camera-pos`, walking one cell east. Read the `cpu_ms:` split on landing frames, then repeat with the seam update stubbed. Pin `--rt-test-ray-quality-tier`, take a null control first, and do it when no other engine instance is live.
- **D7-02 on a door-out**: wall time of `spawn_lod_water` at an interior → `WastelandNV` transition; also Skyrim Tamriel and FO4 Commonwealth.
- **D1-01 / D8-01**: time `shape_census` around `ownership_sample.rs:60`, and time `mem` over `byro-dbg`, on FO4 Commonwealth 0,0 r1 (15,941 bodies). Take the running-total fix above ~0.3 ms per call.
- **D7-03 on real worlds**: add the call to `UnloadPhaseTimings` and read it on the FO4 exterior soak (`docs/smoke-tests/p5-soak.sh`).
- **D5-01**: a `main_render_ms` A/B on a window-heavy FNV interior.
- **#7849**: `cache_update_ms` / `cache_resolve_ms` on any bench scene at a pinned tier. Carried from the baseline.
- **Cloud Styles Phase 1 in the engine**: `composite_ms`, `sky_cube_ms` and `cloud_shadow_ms` on a rain sky and a cloudy sky, at 1280×720 and 4K, within one run.
  - The interior cloud-shadow gate is now worth 2.2-5.3× what #6316 weighed. Measure `cloud_shadow_ms` in an FNV interior.
- **`volumetrics_inject_ms` in an FNV window-card interior**: HEAD against `325a9f05f`. #7948 turned the backdrop flag on in every such interior, not only the Nellis hangars.
- **Nellis hangars**: batch count and material intern ratio with and without the backdrop flag (`ctx.scratch`, `bench_draws_*`).
- **Scripting exclusives on a Skyrim load order**: `quest_script_init_system`, `check_quest_own_scripts` (file only above ~0.1 ms per frame), and the `required_event_slots` copy in `story_manager_dispatch_system` around a `CLOC` event.
- **`ShapeKey::of` across a real FO4 registration**: `register_newcomers` wall time against the parent of `70251a454`.
- **Geometry pool**: the stall of a read-back rebuild (`BYROREDUX_GEOMETRY_REBUILD_READBACK=1`), the full-pool device copy per rebuild, and SHA-256 time per mesh at registration.
- **`process_vram()` latency** at boundary crossings and door loads: file only above about 1 ms.
- **Parallel draw sort**: the arm is unexercised by any baseline cell. Run `manual_bench_draw_sort_serial_vs_parallel` on a cell above 3000 raster draws.

## Stale skill premises

`.claude/commands/audit-performance/SKILL.md`:
- **Dim 3, host-RAM bullet**:
  - "a consumer reads it once and keeps the value" is not true of `update_terrain_seam_stats` (D7-01).
  - The bullet should say that `CellData::terrain()` decodes on every call: *measured* 38-53 µs per decode on FNV.
  - "every structure that outlives a cell unload has a row" is not true of the shape cache (D3-03).
- **Dim 3, geometry bullet**:
  - The read-back path uses one buffer per pass, not "one reused buffer".
  - Compaction now leaves a non-ascending layout uncompacted instead of making an allocating copy.
- **Dim 5, sky-cube bullet**:
  - The "0.4-0.8 ms `sky_cube_ms` / 0.1 `cloud_shadow_ms`" engine readings (`skyal.md` §2.6.2) predate Phase 1. No engine reading after Phase 1 exists; the post-Phase-1 figures are harness-only (§2.6.6).
  - The column-threshold sort runs on the first rendered frame, not at boot. `skyal.md` §2.6.6 says the same wrong thing.
- **Dim 5, aperture sentence**:
  - "the volumetrics seam allocates nothing per frame" overstates it, given D5-02.
  - `sky_apertures.rs` is named without its `crates/renderer/src/vulkan/context/` directory.
- **Dim 6**:
  - The skip gate the skill attributes to `refit_skinned_blas` lives in `record_skinned_refits` (`context/skinned_blas_refit.rs:975-1014`).
  - The paths `acceleration/blas_skinned.rs`, `shaders/{skin_palette,skin_vertices}.comp` and `context/{skinned_blas_refit,dispatch_skin_and_cluster}.rs` lack their `crates/renderer/...` prefixes.
- **Dim 7, worker-pool bullet**: still calls the legacy-mask source read a main-thread read. #7848 (`b83efe25f`) moved it onto the job. Only a path that no archive declares stays on the main thread.
- **Dim 7, batched-teardown bullet**: should add that the #6632 call precedes `phase_started` and is not timed (D7-03).
- **Dim 2** (omission only): `StaticMeshSummary` now also carries `saw_daylight_backdrop`.

Outside the skill:
- `populate_archetype_idles` is gone (`3c9951abe`: `prepare_archetype_idles` / `submit_archetype_idles` / `deliver_archetype_idles`). It is still named at `.claude/commands/audit-starfield/SKILL.md:81`, `byroredux/src/systems/archetype_idle.rs:3` and `docs/engine/scripting.md:1651`.
- `update_terrain_seam_stats`' doc (`streaming_helpers.rs:547-555`) describes the cost before #7719.
- The sampler comments at `ownership_sample.rs:14-15` and `app_events/telemetry.rs:270-274` should be fixed with D1-01.
