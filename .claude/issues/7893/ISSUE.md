# #7893 — REN-2026-12-07-D2-02: The radiance cache scaffold would return wrong radiance once its update pass is real

Labels: low, renderer, shaders, bug

**Source**: `docs/audits/AUDIT_RENDERER_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW (latent: no entry survives to be read after session frame 5, see `PERF-2026-12-07-D5-01`)
- **Dimension**: 2 (Ray-query shading)
- **Location**: `crates/renderer/shaders/include/radiance_cache.glsl` (`radianceCacheHash`, `radianceCacheQuery`, `radianceCacheLevel`); `crates/renderer/shaders/radiance_cache_resolve.comp`; `crates/renderer/shaders/triangle.frag` (the lookup); `crates/renderer/src/radiance_cache.rs`; `crates/renderer/src/vulkan/radiance_cache.rs`
- **History**: NEW (scaffold under #7072)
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

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- PERF-2026-12-07-D5-01: #7849
