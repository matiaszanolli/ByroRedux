# #7960: PERF-2026-12-09-D7-02: `distant_water_cells` decodes every LAND record of the worldspace, serially, on the frame thread, to read one minimum height per cell

**Labels**: medium,performance,water,terrain-exterior,bug
**Report**: docs/audits/AUDIT_PERFORMANCE_2026-12-09.md

From `docs/audits/AUDIT_PERFORMANCE_2026-12-09.md` (audited HEAD `724642b5e`; code re-checked at `05c83883c`).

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

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (every other `CellData::terrain()` consumer: `update_terrain_seam_stats`, `spawn_lod_block`, `apply_job`)
- [ ] **TESTS**: A regression test pins this specific fix
