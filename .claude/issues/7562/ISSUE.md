# #7562 — EXT-D2-2026-11-30-01: The terrain-patch compute and the ground-cover scatter read a cell's terrain vertices before they are in the bound geometry buffer

**Labels**: critical,terrain-exterior,renderer,safety,bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: CRITICAL. This is the "BLAS built with wrong geometry" floor plus an out-of-bounds storage-buffer read, the same class as #5187 (closed, labelled critical). **The GPU outcome has not been observed.**
- **Dimension**: Terrain, splatting, LTEX/GNAM (second site: Ground-cover pipeline)
- **Location**: patches: `crates/renderer/src/vulkan/terrain_patch.rs:695-714`, `byroredux/src/terrain_patches.rs` (`nearby_cells`, `emit_patch_draws`, `push_terrain_patches`), `byroredux/src/app_frame.rs:473` and `:532-546`, `crates/renderer/src/vulkan/context/dispatch_skin_and_cluster.rs:594-624`. Ground cover: `byroredux/src/render/groundcover.rs:466-480`, `crates/renderer/src/vulkan/context/resources.rs:788-808` (`prepare_groundcover`), `crates/renderer/shaders/include/terrain_sample.glsl:74-133`
- **Status**: NEW. Searched the open issues, closed issues and `docs/audits/`. #5187 (skin chain) and #3372 (compaction latecomers) are closed, and neither gate covers these two passes. The 11-22 incremental and 11-23 concurrency audits of the patch code do not mention residency.
- **Tier Violated**: n/a
- **Game Affected**: every game with LAND (Oblivion, FO3, FNV, Skyrim, FO4). Patches and ground cover are on by default on RT devices (the Low preset turns patches off).
- **Description**: Streaming appends a new cell's terrain mesh to the CPU geometry pool at once. The bound `global_vertex_buffer` is allocated at exactly the size it was last built with (`mesh/geometry_ssbo.rs:329-358`, no slack) and is rebuilt later: deferred while `geometry_batch_in_progress()` (`pending` cells, an active or persistent apply, or `lod_reconcile_pending`) for up to 15 s, then possibly copied in chunks over several frames. Until then `MeshRegistry::is_geometry_resident` is false and the cell's `global_vertex_offset` lies past the end of the bound buffer. Two compute paths never ask:
  1. **Terrain patches.** `nearby_cells` takes every entity with `TerrainCellOrigin`, `MeshHandle` and `TerrainTileSlot`. `push_terrain_patches` stages every assigned slot, whether or not a draw was emitted for it. `TerrainPatchPass::record` resolves `base.global_vertex_offset` and checks only `vertex_count`; `record_terrain_patches` checks only that a vertex buffer exists. `terrain_patch.comp` then reads `vertexData[]` at that offset, with `robustBufferAccess` off (no robustness feature is enabled in `device.rs`). The `app_frame.rs` residency mask tests `command.mesh_handle`, which for a patch draw is the reserved **patch** mesh, resident since the first build. So the base cell's own draw is masked while its patch clones stay in raster and TLAS, and the patch BLAS is built the same frame from the vertices computed from that read.
  2. **Ground cover.** `collect_groundcover_frame` copies `gpu_mesh.global_vertex_offset` into each cell record with no residency or dirty test, and `prepare_groundcover` binds the same global vertex buffer. `byroSampleTerrain` reads `vertexData[]` at that offset from the scatter, LOD and model passes. Its reach is the view wedge out to 8,000 units, far wider than the patches' few metres, so any non-resident cell in the wedge is sampled. No BLAS is built from it.
- **Trigger conditions**: an exterior cell that is applied but not yet resident, near the camera (patches: within about 7 m; ground cover: in the wedge). The main case is a mid-session exterior arrival (door transition or `debug_load`): `ExteriorBootstrapMode::ForegroundFirst` applies the arrival cell and returns with peripheral cells pending and `lod_reconcile_pending = true`, and the only in-session rebuild call is `app_frame.rs:521`, which is deferred while that batch is open. The camera therefore stands on a non-resident cell. Chunked rebuild windows are also exposed. Ordinary walking at a normal load radius should not reach it. A loading-stage cover turns ground cover off (#6608) but not the patches: it filters patch draws after the compute has been staged.
- **Evidence**:
  ```rust
  // terrain_patch.rs: no residency test on either handle
  if base.vertex_count != LAND_GRID_VERTS.pow(2) || patch.vertex_count != slot.vertex_count() { continue; }
  pushes.push((TerrainPatchPush::new(&params, slot, patch.global_vertex_offset, base.global_vertex_offset), ..));
  // app_frame.rs: the mask is keyed on the draw's own mesh
  if !ctx.mesh_registry.is_geometry_resident(command.mesh_handle) { command.in_raster = false; command.in_tlas = false; }
  ```
  The only production callers of `is_geometry_resident` are `context/resources.rs:589`, `context/skinned_blas_refit.rs:424` and `app_frame.rs:539,545`.
- **Impact**: undefined behaviour on the graphics queue (an MMU fault or device loss is possible; #6608 is a precedent for exterior compute reading a stale geometry buffer). Garbage or zero patch vertices under the camera can be drawn and built into TLAS-resident BLAS, so shadow, GI and reflection rays can hit them, until the rebuild lands. Ground cover can place blades and authored plants from garbage heights. On the #3372 compaction path the offset can instead land inside the old buffer and read another mesh's vertices.
- **Related**: #5187, #3372, #6608. EXT-D6 checked the distant-LOD paths and found no similar gap there.
- **Suggested Fix**: apply one residency predicate to both staging paths, after the rebuild step in `app_frame.rs` (residency can change there): drop patch slots whose `base_mesh` is not resident from the staged compute **and** mask their patch draws (gating `record()` alone would leave the draw showing stale vertices), and skip non-resident cells in ground-cover collection. Add pins beside `skin_dispatch_collection_skips_non_resident_geometry`.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The code path was traced a second time: exact buffer sizing, no robustness device feature, the geometry rebuild callers, the staged-frame path, and both consumers (the ground-cover site was traced in that second pass). **Not reproduced on a GPU.** An interior-to-exterior door transition under `BYRO_VALIDATION=1` with GPU-assisted validation would settle it.

## Completeness Checks
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
