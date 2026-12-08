**HEAD**: 325a9f05f · **Baseline**: AUDIT_RENDERER_2026-11-23.md (`3a114fc8f`) · **Audited**: 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12 · **Unchanged since baseline (skimmed)**: 11

# Renderer Audit, 2026-12-07

## Executive Summary

0 CRITICAL, 1 HIGH, 0 MEDIUM, 2 LOW.

- The one defect that changes the picture is in today's GI coverage commit (`a6d9cd83f`). A bounded path that returns black is now treated as "not traced", so on exteriors the unoccluded sky is added back where the rays found occlusion (REN-2026-12-07-D2-01).
- The radiance cache that landed in the same series is a scaffold. Its cost and its same-frame eviction are already reported as `PERF-2026-12-07-D5-01` and are not repeated here. The defects that will remain after that gate are in REN-2026-12-07-D2-02.
- The rest of the window (acceleration-structure helpers, material maps, lit-blend coverage, bone-palette copy, texture slot reuse, water drift, local-grid gating, composite specialisation) was read and no defect was found.

Guards run at HEAD: `byroredux-renderer --lib` 1784 passed, 0 failed, 1 ignored; 44 selected `byroredux` bin renderer guards passed; `scripts/check-shader-artifacts.sh` matched all 44 shaders and the early-test variant. No engine run and no GPU capture was made.

Dimension 11: `crates/fsr3-sys`, `frame_upscaler.rs`, `upscaling.rs`, `presentation.rs` and `presentation.frag` have no commit since the baseline.

## RT Pipeline Assessment

- **Acceleration structures.** The shared `triangle_geometry` / `create_blas_storage` helpers (#7496) keep the previous formats, flags and unwind order at all three call sites. The terrain-patch stage is now handed back when unsettled (#7373). Boxing the BLAS and mesh slots does not change handle stability.
- **SSBO indexing and ray queries.** No change to instance indexing. Partial coverage for lit blends (#7767) goes through one `rayHitHasCoverage`; shadow, GI, reflection, water and froxel rays each apply their own documented rule to it. Roughness and metalness maps reach both traced hits that shade with them.
- **GI.** See D2-01. This is the only finding on the ray-query side.
- **Denoiser.** The SVGF no-history firefly clamp, the shadow-filter deadband, the composite precipitation motion and the grass TAA reactive value showed no reprojection or history defect.
- **Sync.** The new cache passes have an entry barrier and a compute-to-fragment barrier, and `sync.rs` lists the buffer under the all-slots fence wait. Barrier correctness was read, not captured.

## GPU-Struct & Memory Assessment

- `GpuMaterial` grew 432 to 448 B with four map lanes; size and offset pins pass and the SPIR-V matches source. `MAT_FLAG_HAIR` (bit 25) does not collide with the effect-lighting-influence byte.
- Bone-palette bound-bone copy regions, identity padding seeds and their post-submit settlement are consistent.
- Texture slot reuse per key (#7724) keeps retired images on `pending_destroy` and purges queued uploads on release.
- The radiance cache allocates a device-local table of about 64 MiB at init that the memory budget says does not exist (D5-01).

## Findings

### REN-2026-12-07-D2-01: A black GI path is treated as untraced, so exteriors add the full unoccluded sky where rays are occluded
- **Severity**: HIGH
- **Dimension**: 2 (Ray-query shading)
- **Location**: `crates/renderer/shaders/triangle.frag` (the `radianceCacheQuery` miss arm, and the exterior arm of `indirectLight`); `crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs` (`phase2_gi_energy_contracts`)
- **Status**: NEW (introduced by `a6d9cd83f`)
- **Description**: On a cache miss, which is every query after session frame 5, the traced weight now depends on the value of the sample, not on whether a path was traced. The exterior composition uses that weight to cross-fade between the unoccluded SH sky and the traced result. A path that found only occlusion returns exactly zero and therefore receives the whole sky term.
- **Evidence**:
  ```glsl
  indirect = boundedPathSample;
  tracedDiffuseWeight = pathLuminance(boundedPathSample) > 0.0 ? 1.0 : 0.0;
  ```
  ```glsl
  indirectLight = skyDiffuse * (1.0 - tracedDiffuseWeight) * combinedAO + indirect;
  ```
  Before `a6d9cd83f` the weight was `giFade * giLodFade`, independent of the sample. The expected output is now `E[L] + P(L = 0) * skyDiffuse * AO` where it should be `E[L]`. Zero samples are ordinary: `pathHitRadiance` sums only visible lights and has no ambient term, tier 1 allows 3 segments and 1 shaded hit, and a path also ends black on a rejected BSDF sample or low throughput.
- **Impact**: Exterior light leak that grows with occlusion: under overhangs, bridges, doorways and canopy, and in crevices. These surfaces are lifted toward open-sky brightness, limited only by SSAO. The term also switches per frame between zero and the full sky, which adds variance for SVGF. Interiors are not affected, because the DALC and flat-ambient arms ignore the weight. The magnitude was not measured on a GPU.
- **Related**: #7073 (RCG Phase 2), #7759 (interior cross-fade), RLT-GI-004 ("the traced share already resolved its own occlusion"). RCG-COV-003 asks for the untraced share on a *cache* miss; a bounded path that completed and returned black is not that case.
- **Suggested Fix**: Set `tracedDiffuseWeight = 1.0` whenever a path was traced, whatever it returned, until the cache can tell a real miss from darkness. Pin that in `phase2_gi_energy_contracts`, which today only matches strings and passed this change. To confirm on screen: at a parked exterior camera with one seed, `indirect_only` minus `traced_share` is the sky share and should be zero on GI-eligible pixels.

### REN-2026-12-07-D2-02: The radiance cache scaffold would return wrong radiance once its update pass is real
- **Severity**: LOW (latent: no entry survives to be read after session frame 5, see `PERF-2026-12-07-D5-01`)
- **Dimension**: 2 (Ray-query shading)
- **Location**: `crates/renderer/shaders/include/radiance_cache.glsl` (`radianceCacheHash`, `radianceCacheQuery`, `radianceCacheLevel`); `crates/renderer/shaders/radiance_cache_resolve.comp`; `crates/renderer/shaders/triangle.frag` (the lookup); `crates/renderer/src/radiance_cache.rs`; `crates/renderer/src/vulkan/radiance_cache.rs`
- **Status**: NEW (scaffold under #7072)
- **Description**:
  1. The stored key is the slot index. `radianceCacheHash` returns `h & (entryCount - 1)`, and that value is both the address and the key, so every voxel that collides in a slot "matches". RCG-MEM-002 requires a collision to degrade to a miss. Slot 0 can never hit.
  2. Stale eviction cannot fire. For an entry not written this frame, `age` rises by one per resolve while `cacheFrame` also rises by one, so `cacheFrame - newAge` is constant.
  3. The level formula saturates almost at once. With the current constants the level is 4 (256 BU voxels) at 10 BU from the camera and 7, the maximum (2048 BU voxels), from 24 BU outward. The CPU mirror has the same formula, and its tests check bounds and determinism, not voxel size on screen.
  4. The lookup passes `fragWorldPos`, the primary surface, and uses the result as the pixel's incoming indirect light. The include's own contract is a lookup at the first bounce hit.
  5. The GLSL entry is 48 B under std430 while the host and the comments say 64 B. The set-2 layout that `triangle.frag` binds is not checked by reflection. The `radiance_cache` debug view is still hard-coded magenta.
- **Evidence**: `uint key = radianceCacheHash(level, qpos); RadianceCacheEntry entry = radianceCache.entries[key]; if (entry.key == key && entry.key != 0u)`. Resolve: `uint newAge = e.age + 1u; ... if (radianceCache.cacheFrame - newAge > radianceCache.cacheStaleFrames)`.
- **Impact**: None on the image today. If only the update pass is replaced, GI will read other voxels' radiance, never retire stale light, and quantise nearly the whole scene to voxels tens of metres wide.
- **Related**: #7069, #7072, `PERF-2026-12-07-D5-01` (dispatch cost, per-pixel update, ungated counters, same-frame eviction). Publish should keep the two together.
- **Suggested Fix**: Store a second, independent hash as the key; compare ages as `cacheFrame - age > staleFrames` without incrementing; refit the level constants against RCG-LOD-001 and test voxel footprint by distance; move the lookup to the bounce hit.

### REN-2026-12-07-D5-01: Documentation still describes the radiance cache as absent, and one doc block moved to the wrong function
- **Severity**: LOW
- **Dimension**: 5 (GPU memory and lifecycle)
- **Location**: `docs/engine/memory-budget.md` (section "Radiance Cache (RCG-MEM-001, not allocated yet)" and its VRAM table row); `docs/engine/shader-pipeline.md`; `crates/renderer/src/vulkan/gpu_timers.rs` (`Q_CACHE_UPDATE_START` doc); `crates/renderer/src/mesh.rs` (`MeshRegistry::is_cached`)
- **Status**: NEW
- **Description**: The cache is allocated and dispatched every frame. The budget says nothing is allocated, the shader-pipeline doc has no set 2 and no cache passes, and the timer comment says nothing records the two brackets. Separately, the doc block for `acquire_cached` now sits on `is_cached`, leaving `acquire_cached` undocumented.
- **Evidence**: "Nothing records them until the cache's passes exist" against `timers.cmd_start(super::gpu_timers::TimerPass::CacheUpdate, ...)` in `vulkan/radiance_cache.rs`.
- **Impact**: The VRAM budget is short by about 64 MiB, and a reader of `acquire_cached` is not told that it takes a reference.
- **Related**: #7501 (same doc-block class), #7072.
- **Suggested Fix**: Update the three cache passages and split the `mesh.rs` doc block.

## Prioritized Fix Order

1. **D2-01**. A one-line correctness fix on the default exterior path.
2. `PERF-2026-12-07-D5-01` (gate the scaffold off), then **D2-02** before the real update pass lands.
3. **D5-01**.

## Needs-RenderDoc

- D2-01 magnitude: an exterior A/B under an overhang at a pinned ray tier and seed, with a same-setting control.
- The radiance cache barriers and set-2 binding under `BYRO_VALIDATION=1` with synchronisation validation.
- The standing skill item for the streaming promotion/demotion race (#6738) was not re-run.

## Stale skill premises

- Dimension 2 says every GI-eligible fragment with budget traces, but does not state the rule D2-01 breaks: a traced path owns its whole share whatever it returns. Add it to the checklist.
- Dimension 2 should note that the radiance cache lookup is still at the primary surface.
