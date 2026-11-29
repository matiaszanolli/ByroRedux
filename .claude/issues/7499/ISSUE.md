# #7499: TD2-2026-11-28-08: `PGRD` pathing added a third A* loop and a third reversed-order heap node

https://github.com/matiaszanolli/ByroRedux/issues/7499
labels: low, ai, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 2
- **Location**: `byroredux/src/systems/pathgrid_path.rs:54-127` (`Scored`, `astar`); `byroredux/src/systems/navmesh_path.rs:365-487` (`ScoredCrossTileNode`, `astar_cross_tile_path`), `:523-620` (`ScoredNode`, `astar_triangle_path`)
- **Description**: all three run the same open heap, g-score, came-from, relax, and path reconstruction; only the neighbour source and node position differ. The second navmesh copy records that it was kept separate to avoid touching the tested first one. The new grid copy also differs in bookkeeping: stale-cost skip instead of a closed set, and no node tie-break in `Ord` (the navmesh nodes break ties by node "for deterministic tests").
- **Divergent history**: none found beyond those differences.
- **Suggested Fix**: `astar<N: Copy + Ord + Hash>(start, goal, position: impl Fn(N) -> Option<Vec3>, neighbours: impl FnMut(N, &mut Vec<N>)) -> Option<Vec<N>>` in a new `systems/astar.rs`, with one node type; the three become adapters. The existing route tests in both files cover it.
- **Age**: 0580afe57 (2026-11-18) for the third copy. **Effort**: small.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
