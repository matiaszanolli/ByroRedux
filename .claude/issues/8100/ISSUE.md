# #8100 — REN-2026-12-24-D2-02: Two same-frame writers can pair one voxel's key with another's radiance

**Labels**: low,renderer,shaders,sync,bug

- **Severity**: LOW
- **Dimension**: 2
- **Location**: `crates/renderer/shaders/include/radiance_cache.glsl` (`radianceCacheUpdateHit`)
- **Status**: NEW
- **Description**: `radiance`, `key` and `age` are plain stores with no claim, so two invocations hitting one slot in a dispatch can interleave.
- **Impact**: An occasional wrong sample under a valid key. Frequency unmeasured; occupancy under 4 % suggests rare.
- **Suggested Fix**: Claim the slot per frame with an `atomicExchange` on a frame-stamp word.

From `docs/audits/AUDIT_RENDERER_2026-12-24.md`, audited at `54a74f89a`. Static reading only unless the evidence says otherwise.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (GLSL/Rust mirrors, sibling passes and parsers)
- [ ] **TESTS**: A regression test pins this specific fix
