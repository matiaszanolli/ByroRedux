# #7519: TD5-2026-11-28-02: `#2440 tracks that gap` names an issue closed by documentation only; the cell-path `SkinnedMesh` gap is still open with no tracker

https://github.com/matiaszanolli/ByroRedux/issues/7519
labels: low, nifal, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 5 - Stale Markers
- **Location**: `byroredux/src/cell_loader/spawn/mesh_instance.rs:1198-1208` (also `:1455-1458`, `:1565-1577`, assert text near `:1604`); `byroredux/src/scene/nif_loader.rs:1437-1442`; `docs/engine/nifal.md:208-248`
- **Age**: d689e0c04d (2026-09-20), written six weeks after #2440 closed (2026-08-09). **Effort**: trivial for the marker; the gap itself is large
- **Description**: The comment says "This cell path attaches no `SkinnedMesh` (#2440 tracks that gap) ... when #2440 lands a cell-path `SkinnedMesh`, call it there too." #2440 is CLOSED. Its fix (dc4d738e) only documented the gap in nifal.md ("Not fixed inline"). The gap is still real at HEAD: the only production `SkinnedMesh` construction with bones is `scene/nif_loader.rs:1820`. The other `new_with_global` hits in `render/skinned.rs`, `systems/bounds.rs` and `npc_spawn/resumable/runtime.rs:453` are under `#[cfg(test)]`. nifal.md says cell-placed skinned REFRs (Skyrim / FO4 banners, chains, hanging statics) render frozen in bind pose.
- **Evidence**: `grep -rn 'SkinnedMesh::new\|insert(.*SkinnedMesh' byroredux/src`; `git log -1 dc4d738e` ("documented the gap explicitly in nifal.md ... rather than attempting a rushed cell-loader architecture change"); open-issue searches for "SkinnedMesh cell loader" and "bind pose cell-placed skinned" return nothing.
- **Impact**: A visible content gap has no open owner, and the source says it has one.
- **Related**: #2440, #4399, #3231. nifal correctness itself belongs to /audit-nifal.
- **Suggested Fix**: Open a new issue for the cell-path skinning gap and re-point the comments and nifal.md at it.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
