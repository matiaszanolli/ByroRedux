# #7959: PERF-2026-12-09-D7-01: the terrain seam diagnostic inflates two LAND records per adjacent cell pair on every frame a cell lands or unloads

**Labels**: high,performance,terrain-exterior,bug
**Report**: docs/audits/AUDIT_PERFORMANCE_2026-12-09.md

From `docs/audits/AUDIT_PERFORMANCE_2026-12-09.md` (audited HEAD `724642b5e`; code re-checked at `05c83883c`).

> **Regression note**: closed #3688 (PERF-D7-2026-08-30-03) bounded this diagnostic by gating it on `loaded_residency_changed`. #7719 (`0c7eeea0b`) made each gated recompute decode LAND records, so the diagnostic cost #3688 removed is back on the same settle frames.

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

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (every other `CellData::terrain()` consumer: `distant_water_cells`, `spawn_lod_block`, `apply_job`)
- [ ] **TESTS**: A regression test pins this specific fix
- [ ] **LOCK_ORDER**: If the stats move to the console command or a cached map, TypeId-sorted acquisition is preserved
