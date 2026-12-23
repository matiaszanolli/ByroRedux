# #8073: TD3-2026-12-23-03: `shader-pipeline.md` says `cacheUpdateStride` is "read by no shader yet"; `radiance_cache_update.comp` reads it

Labels: low, renderer, shaders, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/shader-pipeline.md:938` (descriptor-set row, set 1 binding 11, `GpuRayBudget`)
- **Status**: NEW for this claim; the same row's word-name defect is Existing #7986 (OPEN)
- **Age**: `3212c17c1` (2026-12-13, "Enhance Radiance Cache System with Update Pass") made `radiance_cache_update.comp:70` read `rayBudget.cacheUpdateStride`; the "read by no shader yet" text came with `e482410ad` (2026-11-19)
- **Effort**: trivial
- **Description**: The row says `cacheUpdateStride` is "CPU-written per tier from `CACHE_UPDATE_STRIDE_BY_TIER`, read by no shader yet" and lists `triangle` as the only consuming stage. The update pass reads it (`uint stride = rayBudget.cacheUpdateStride; if (stride == 0u ...) return;`) and `docs/engine/radiance-cache.md:199-202` documents it as the update pass's block size. The table row's consumer column omits the compute pass.
- **Evidence**: `grep -n cacheUpdateStride crates/renderer/shaders/radiance_cache_update.comp`; `git log -S"rayBudget.cacheUpdateStride"`.
- **Impact**: The binding table is the reference for who reads set 1 binding 11; a reader checking pipeline hazards on that SSBO misses the compute reader.
- **Suggested Fix**: Edit the row together with #7986's word-name fix: drop "read by no shader yet" and add `radiance_cache_update` (and the resolve pass if it reads the buffer) to the consumer column.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
