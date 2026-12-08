# #7894 — REN-2026-12-07-D5-01: Documentation still describes the radiance cache as absent, and one doc block moved to the wrong function

Labels: low, renderer, documentation, doc-rot

**Source**: `docs/audits/AUDIT_RENDERER_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 5 (GPU memory and lifecycle)
- **Location**: `docs/engine/memory-budget.md` (section "Radiance Cache (RCG-MEM-001, not allocated yet)" and its VRAM table row); `docs/engine/shader-pipeline.md`; `crates/renderer/src/vulkan/gpu_timers.rs` (`Q_CACHE_UPDATE_START` doc); `crates/renderer/src/mesh.rs` (`MeshRegistry::is_cached`)
- **Description**: The cache is allocated and dispatched every frame. The budget says nothing is allocated, the shader-pipeline doc has no set 2 and no cache passes, and the timer comment says nothing records the two brackets. Separately, the doc block for `acquire_cached` now sits on `is_cached`, leaving `acquire_cached` undocumented.
- **Evidence**: "Nothing records them until the cache's passes exist" against `timers.cmd_start(super::gpu_timers::TimerPass::CacheUpdate, ...)` in `vulkan/radiance_cache.rs`.
- **Impact**: The VRAM budget is short by about 64 MiB, and a reader of `acquire_cached` is not told that it takes a reference.
- **Related**: #7501 (same doc-block class), #7072.
- **Suggested Fix**: Update the three cache passages and split the `mesh.rs` doc block.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
