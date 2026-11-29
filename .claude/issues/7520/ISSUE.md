# #7520: TD5-2026-11-28-03: cell-streaming comments still name closed EX-series issues as pending work

https://github.com/matiaszanolli/ByroRedux/issues/7520
labels: low, terrain-exterior, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 5 - Stale Markers
- **Location**: `byroredux/src/cell_loader/navm_boundary_soak_tests.rs:11-27`; `crates/plugin/src/esm/records/misc/world/navigation.rs:437-443`; `byroredux/src/cell_loader/transition.rs:33-36`; contradicting doc at `byroredux/src/systems/navmesh_path.rs:15-20`
- **Age**: 2026-08-22 (transition.rs, e3c956b6ba), 2026-09-07 (soak header, bf3105f6af); the navigation.rs text moved in 11a20095b. **Effort**: small
- **Description**:
  1. The soak-harness header says #3299 "is still open", that actor suspend / resume is "*Not landed*", that `unload_cell_inner` despawns actors with nothing to observe, and that resume-side tests belong in this file "when #3299 lands". #3299 closed 2026-09-09; `StreamStateSnapshots` shipped, with its tests in `cell_loader/stream_snapshot.rs`.
  2. `navigation.rs:441` says the FormID remap is "Latent until #2372 / EX-16 consumes the cross-tile joins". #2372 is CLOSED, and `systems/navmesh_path.rs` now reads `external_connections` in production (`external_links`, called from `CrossTileGraph::build`, line 302). The same module's doc at line 15 still says `external_connections` "is still not walked" (added by 1d4251590, 2026-11-11, without updating the doc).
  3. `transition.rs:36` says "EX-15/#2369 tracks closing that gap". #2369 was closed as "superseded/split" into #3807-#3810, plus #3299 for temporary-ref state; its closing comment names no successor for persistent refs across a worldspace crossing. Whether that gap still exists was not verified.
- **Evidence**: `gh issue view` for 3299, 2372, 2369 (all CLOSED); the quoted lines.
- **Impact**: An auditor reads two shipped behaviours as blocked. Item 2 also understates the remap: it is live, not latent.
- **Related**: #3806, #3802, #3300. navmesh_path.rs:15 is plain doc rot and can merge with Dim 3.
- **Suggested Fix**: Rewrite the soak header to point at the `stream_snapshot.rs` tests; delete "Latent until"; correct navmesh_path.rs's cross-tile paragraph; for transition.rs, check the gap and either file it or delete the sentence.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
