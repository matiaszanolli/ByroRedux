# #7962: PERF-2026-12-09-D7-03: `unload_cells` runs the full newcomer registration and query refresh on every unload batch, outside `UnloadPhaseTimings`

**Labels**: low,performance,physics,bug
**Report**: docs/audits/AUDIT_PERFORMANCE_2026-12-09.md

From `docs/audits/AUDIT_PERFORMANCE_2026-12-09.md` (audited HEAD `724642b5e`; code re-checked at `05c83883c`).

- **Severity**: LOW
- **Dimension**: Streaming & Cells
- **Location**: `byroredux/src/cell_loader/unload.rs:325-326` (the call precedes `phase_started`); `crates/physics/src/sync.rs:220-239`; `crates/physics/src/world/queries.rs:138-144` (`update_query_pipeline`)
- **Status**: NEW. The cost of the #6632 fix (`dcef344e6`), which is itself correct.
- **Description**: the call runs before the first timing bracket, on every boundary unload, even when it registers nothing. It does three things:
  - a second full transform propagation;
  - `collect_newcomers`;
  - `update_query_pipeline`, which re-leafs every enabled collider through `set_query_leaf`. That is the whole-set pass #2864 removed from per-frame registration.
  - None of it appears in `UnloadPhaseTimings` or the `unload:` line.
- **Evidence**: *measured* probe, flat hierarchy, idle second call registering 0, static trimesh bodies:
  - 3,000 bodies: 0.16 ms;
  - 9,000 bodies: 0.73-1.10 ms;
  - 16,000 bodies: 0.87-1.17 ms.
  - Deeper hierarchies make the propagation term larger, so these are floors.
- **Impact**: about 1 ms per crossing at the FO4 exterior body count. It buys the 17-body leak fix, so this asks for a timer and a trim, not a revert.
- **Related**: #6632, #2864.
- **Suggested Fix**: move the call inside the `ownership_index` bracket, or add a `physics_register` field to `UnloadPhaseTimings`. Skip `update_query_pipeline` here, since releasing the victims needs no query.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (the other calls that run ahead of `phase_started` in `unload_cells`)
- [ ] **TESTS**: A regression test pins this specific fix
