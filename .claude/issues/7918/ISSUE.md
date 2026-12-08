# #7918 — TD1-2026-12-07-04: `core/src/ecs/resources/mod.rs` crossed 2000 production lines (1881 to 2007)

Labels: low, ecs, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `crates/core/src/ecs/resources/mod.rs`
- **Effort**: small
- **Description**: Most of the file is diagnostic payloads (`DebugStats` through `TerrainSeamStats`, `GiCacheStats`, `ShadowMaskCensus`), plus the screenshot and depth capture bridges, next to the few engine resources (`DeltaTime`, `EngineConfig`, `ItemInstancePool`).
- **Evidence**: `prod_loc` gives 2007; 1881 at a8ee65d44.
- **Impact**: Each new telemetry counter grows the file every ECS user opens.
- **Suggested Fix**: Split into `resources/telemetry.rs` and `resources/capture.rs` and re-export from `mod.rs`, so no caller changes.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
