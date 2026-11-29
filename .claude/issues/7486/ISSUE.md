# #7486: TD3-2026-11-28-01: Three present-tense sites still give `GpuTerrainTile` as 224 B after #7390 closed

https://github.com/matiaszanolli/ByroRedux/issues/7486
labels: medium, renderer, shaders, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

**Regression of #7390** (closed): the fix was incomplete.

- **Severity**: MEDIUM
- **Dimension**: 3
- **Location**: `crates/renderer/src/vulkan/scene_buffer/gpu_types.rs:90`, `crates/renderer/shaders/include/terrain_sample.glsl:20`, `docs/engine/exal-groundcover.md:1012-1013`
- **Age**: text from b81a434438 (2026-10-22); stale since d4fcb4c69 (2026-11-23, 224 to 240 B); 3bb8e9bfa (#7390) missed these. **Effort**: trivial
- **Description**: The record is 240 B.
- **Evidence**: Stale: "pads the record to its 224-byte std430 stride" (`gpu_types.rs:90`); "`GpuTerrainTile` (224 B) carries the" (`terrain_sample.glsl:20`); "bringing it to its current 224 B, pinned by `gpu_terrain_tile_is_224_bytes`" (`exal-groundcover.md`). Contradiction: `fn gpu_terrain_tile_is_240_bytes` at `scene_buffer/gpu_instance_layout_tests.rs:424` asserts 240; no 224 test exists. The #7390 guard `comments_name_the_tile_size_test_by_its_live_size` reads only `terrain_tile.glsl` and `upload.rs`, and checks only the test name.
- **Impact**: A reader of the host struct or the shader include learns the wrong stride. No runtime effect.
- **Related**: #7390, #6352, #7271
- **Suggested Fix**: State 240 B and the live test name. Add `gpu_types.rs`, `terrain_sample.glsl` and `exal-groundcover.md` to the guard's list.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
