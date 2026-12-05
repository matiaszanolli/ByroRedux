# #7756 — INC-01: a tree-growth thread panic is retried unguarded on the main thread

URL: https://github.com/matiaszanolli/ByroRedux/issues/7756
Labels: medium,speedtree,bug

**Severity**: MEDIUM (the audit route's floor for this file; on its own merits closer to LOW)
**Dimension**: SpeedTree, TREE → billboard wiring
**Location**: `byroredux/src/cell_loader/references/tree_geometry.rs`, `GrowingTrees::stage` and `grow_jobs`
**Source**: `docs/audits/AUDIT_INCREMENTAL_2026-12-05.md`, INC-01. The code landed in a1342ae19.

## Description
When the `spt-grow` thread panics, `stage` stages nothing and logs "growing inline". Each placement then misses `take_staged`, and `import_spt_placement` grows the same definition and seed on the main thread with no `catch_unwind`. Growth is deterministic (TREE-GEN-015), so a panic would repeat there. One panicking variant also discards every other variant grown in the same batch.

## Evidence
`Err(_) => log::warn!("SPT: the growth thread panicked, growing inline")`. Release builds use `panic = "unwind"` (`Cargo.toml`), so the join does return `Err`.

## Impact
Only if the generator panics. TREE-GEN-012 forbids that, and no such input is known. Interior loads grew inline before this change, so a panicking definition would have crashed then too: this is not a regression. The fallback cannot do what its message says.

## Suggested fix
`catch_unwind` around each job in `grow_jobs`, staging that key as `Err` so the placement keeps the placeholder (TREE-GEN-010). That also stops the exterior worker losing a whole cell payload to one variant.

## Completeness Checks
- [ ] **SIBLING**: The exterior worker path (`grow_cell_variants`) and the loose `--tree` route checked
- [ ] **TESTS**: A regression test pins this specific fix
