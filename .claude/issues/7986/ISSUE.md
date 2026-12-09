# #7986: TD3-2026-12-09-07: Two docs name `GpuRayBudget` through a stale anchor and non-GLSL word names

Labels: low, renderer, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/radiance-cache.md:35`; `docs/engine/shader-pipeline.md:932` (descriptor-set table, binding 1/11)
- **Status**: NEW
- **Age**: radiance-cache.md written 2026-12-07 (fe132e7cd)
- **Effort**: trivial
- **Description**:
  - `radiance-cache.md:35` links "Shader Pipeline § GpuRayBudget" to `shader-pipeline.md#gpumaterial--444-bytes-ssbo-set-1-binding-13`.
    That anchor is the `GpuMaterial` heading, which is now "448 bytes" (`shader-pipeline.md:696`), so the link is dead and
    it never pointed at `GpuRayBudget`. A stale struct size inside an anchor that the size guard (which scans prose) does not see.
  - `shader-pipeline.md:932` lists the RT-LOD telemetry words as `lodFragments`, `lodBin0..3`, `reflectionTraced`,
    `reflectionLodCulled`, `giTraced`, `giLodCulled`, `cacheResolved`, `cacheMisses`. The shader block
    (`include/bindings.glsl:411-433`) names them `rtLodFragments`, `rtLodBin0..3`, `rtReflectionTraced`, `rtReflectionLodCulled`,
    `rtGiTraced`, `rtGiLodCulled`, `rtCacheResolved`, `rtCacheMisses` (the first nine words use the GLSL names, the last eleven the Rust field names).
  - The count (20 u32, 80 B) and the word order are right.
- **Evidence**: `grep -n "444-bytes" docs/engine/*.md`; `bindings.glsl:421-432`; `ray_budget.rs:41-71`.
- **Impact**: Anyone searching the shader for the documented word names finds nothing.
- **Suggested Fix**: Add a `### GpuRayBudget` heading (or link the table row) and use the `rt`-prefixed names in the row.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
