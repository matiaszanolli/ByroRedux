# #7475: ECS-2026-11-28-D1-08: `collect_stage_mesh_handles` holds `MeshHandle` across `collect_subtree`

**Labels**: medium,ecs,concurrency,bug

Audit finding **ECS-D1-08** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: MEDIUM (the reverse side is a debug-server walk)
- **Dimension**: 1 Lock Ordering
- **Location**: `byroredux/src/loading_screen.rs` `collect_stage_mesh_handles`; the reverse is `crates/debug-server/src/evaluator.rs` (`Children`, then `MeshHandle`).
- **Status**: NEW (older than the baseline). It is the #5535 / #5954 shape at another site.
- **Confirmation**: read.
- **Suggested Fix**: call `collect_subtree` before querying `MeshHandle`.

_Context: apart from ECS-D1-01, every inverting site checked runs on the main thread (exclusive system, render or console), so none is known to deadlock today; this was not checked for every site's scheduler lane. A lock-order cycle aborts a debug build under `BYRO_LOCK_ORDER_CHECK=1`._

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
