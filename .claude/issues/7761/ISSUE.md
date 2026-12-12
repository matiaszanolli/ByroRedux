# #7761: Memory residency Phase 8: shader compile cache

Part of #7715. PRD [§9 Phase 8](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/memory-residency.md#9-delivery-sequence).

Configure shader compile cache to reduce compilation overhead during iterative development and long-running sessions.

## Acceptance Criteria
- [ ] MRS-CMP-001: `BYROREDUX_SHADER_CACHE=1` must reduce total shader compilation time by at least 30% during a 30-minute soak on FNV `WastelandNV` default radius
- [ ] MRS-CMP-002: Frame times with shader caching enabled must stay within 1 ms of the clean control range on at least three consecutive boot sequences
- [ ] MRS-G-010: `--bench-frames 100` with caching enabled must complete within 10% of the caching disabled baseline

**Exit (PRD §9):** A21 and A22's bench scenes are run and their numbers published, passing or not.

## Related
- #7715 (parent)
- #7723 (Phase 7: Starfield wave 2)
- #7724 (Phase 5: bindless texture slot fix)

## Notes
Shader compilation was observed to add jitter during development iterations. This Phase 8 work enables and measures the benefit of a persistent cache, following the pattern established in #7718 where some features were turned off after measurement.

## Suggested Fix
Enable `BYROREDUX_SHADER_CACHE=1` by default or add it as a command-line configurable option. Track compile times via the existing `mem:` line infrastructure and ensure cache invalidation is correct when shaders are recompiled.
