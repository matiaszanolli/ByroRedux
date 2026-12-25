# #8096 — REN-2026-12-24-D2-01: The radiance-cache key hash gives different voxels the same 32-bit key

**Labels**: medium,renderer,shaders,bug

- **Severity**: MEDIUM (gated behind `--rt-test-lod-telemetry`; HIGH-class once that gate is lifted)
- **Dimension**: 2 (Ray queries)
- **Location**: `crates/renderer/shaders/include/radiance_cache.glsl` (`radianceCacheHash`); `crates/renderer/src/radiance_cache.rs` (`radiance_cache_hash`)
- **Status**: NEW (related: #7893, closed)
- **Description**: #7893 made the stored key the full hash so that a collision would degrade to a miss. That only covers two different keys sharing a slot. The hash is a `hash_combine` over small integers with a weak multiplier and no final avalanche, so distinct voxels often produce an identical key. The query then hits, the update overwrites, and resolve folds both voxels into one running average.
- **Evidence**:
  ```glsl
  uint h = level * 40503u;
  h ^= uint(qpos.x) + 40503u + (h << 6u) + (h >> 2u);   // same for y, z
  return h;
  ```
  A standalone re-implementation gives about 18 % of the surface voxels of a 120×34×120 voxel room sharing a full key, at three origins, against under 0.2 % for 40×17×40. Changing only the multiplier to `0x9E3779B9` did not help; a nested PCG mix gave none.
- **Impact**: With the cache on, surfaces read and average radiance from unrelated places. The published Phase 1 miss-share and occupancy figures count aliased lookups as hits. RCG-MEM-002 says a collision is a miss by construction; it is not. The effect on the image was not measured.
- **Suggested Fix**: Avalanche-mix each component, or derive slot and stored checksum from two independent hashes, in GLSL and the mirror. Add a test that counts duplicate keys over a surface-voxel corpus.

From `docs/audits/AUDIT_RENDERER_2026-12-24.md`, audited at `54a74f89a`. Static reading only unless the evidence says otherwise.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (GLSL/Rust mirrors, sibling passes and parsers)
- [ ] **TESTS**: A regression test pins this specific fix
