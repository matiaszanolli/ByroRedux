# #7967: PERF-2026-12-09-D3-03: the physics shape cache outlives a cell unload but has no row in "What can grow"

**Labels**: low,performance,documentation,doc-rot
**Report**: docs/audits/AUDIT_PERFORMANCE_2026-12-09.md

From `docs/audits/AUDIT_PERFORMANCE_2026-12-09.md` (audited HEAD `724642b5e`; code re-checked at `05c83883c`).

- **Severity**: LOW
- **Dimension**: GPU Memory Pressure (host RAM, MRS-GRW-004)
- **Location**: `docs/engine/memory-budget.md` § What can grow (MRS-GRW-004); the structure is `crates/physics/src/world/shape_cache.rs`
- **Status**: NEW. Confirmed at `329f9fd1e`: #7721's edits to that doc add no such row.
- **Description**: MRS-GRW-004, and the skill's Dim 3 host-RAM rule, require every structure that outlives a cell unload to have a row there: "a new such structure with no row there ... is the finding". `ShapeCache` (`PhysicsWorld.shape_cache`, `70251a454`) is one.
  - Its map persists across unloads.
  - A dead entry keeps its shape's `Arc` allocation header until the next `sweep()`, which runs only at the head of `register_newcomers`.
  - The bound is real: live keys plus the dead ones since the last registration batch.
  - But the table's "Physics world" row names only bodies and `collision_mib`, and no `mem:` field counts the entries.
- **Impact**: documentation gap. A future change that dropped the sweep would pass the soak gate unnoticed.
- **Related**: #7718, #7720.
- **Suggested Fix**: add a "Physics shape cache" row (weak entries, swept each registration batch, bounded by distinct live keys plus one batch). Optionally add a `shape_cache_entries` field to `mem.caches:`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (every other structure added by Memory Residency Phases 4-5 that outlives a cell unload)
- [ ] **TESTS**: A regression test pins this specific fix
