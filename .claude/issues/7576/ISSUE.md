# #7576 — EXT-D3-2026-11-30-01: Comments and one doc still say a BTXT-only LAND cell has no terrain tile (false since #7149)

**Labels**: low,terrain-exterior,shaders,doc-rot,documentation

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW (doc rot)
- **Dimension**: Ground-cover pipeline
- **Location**: `crates/renderer/shaders/groundcover_blade.frag:162-165,227-228`; `crates/renderer/shaders/groundcover_blade.vert:183-184`; `crates/renderer/shaders/include/groundcover_scene.glsl:45-47`; `crates/renderer/src/vulkan/groundcover.rs:102,111`; `byroredux/src/render/groundcover.rs:604-607,768`; `byroredux/src/components/terrain.rs:102-110`; `crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs:8426`; `docs/engine/exal-groundcover.md:687-689`
- **Tier Violated**: n/a
- **Game Affected**: n/a (all)
- **Status**: NEW (open issues searched; the only related closed one is #5174, which these comments describe)
- **Description**: `60f92630d` (#7149) made every drawn LAND cell request a terrain tile, BTXT-only cells included (`cell_loader/terrain.rs:1531-1541`). It updated the first `groundcover_scene.glsl` field comment, `terrain-displacement.md` and one place in `exal-groundcover.md`, but left the sites above saying such a cell has no tile, so the `vTerrainBaseIndex` path serves it. The same struct in `groundcover_scene.glsl` now contradicts itself between line 38 and line 47.
- **Evidence**: `groundcover_blade.frag:162-165` "A cell with a base and no ATXT paint has no terrain tile; its blades couple to the base alone"; against `cell_loader/terrain.rs:1531` "#7149 — every drawn LAND cell gets a terrain tile slot, splat layers or not". The commit message states that a tile is now missing only when the table is full, and that the resident set tops out at 729 cells against `MAX_TERRAIN_TILES` = 1024 (`scene_buffer/constants.rs:275`).
- **Impact**: No runtime effect: a BTXT-only tile takes the `baseDiffuseIndex` arm and composes to the base colour. A reader will believe the no-tile arm is the normal BTXT-only path, when it is now a table-full fallback, and could tune or test the wrong arm. `blade_ground_colour_uses_the_shared_terrain_splat_chain` still pins that arm with the old reason.
- **Related**: #7149, #5174; #7486 (open, separate stale `GpuTerrainTile` size text).
- **Suggested Fix**: Restate these sites as "no tile only when the tile table is full"; keep the fallback arm.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The cited shader, Rust and doc sites still carry the old wording, against the #7149 comment in `cell_loader/terrain.rs`.

## Completeness Checks
- [ ] **SIBLING**: Other places carrying the same stale wording are checked
