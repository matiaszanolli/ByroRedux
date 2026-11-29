# #7470: ECS-2026-11-28-D1-04: `named_descendant` takes `StringPool → Name → Children`, the reverse of existing orders

**Labels**: high,ecs,concurrency,scripting,bug

Audit finding **ECS-D1-04** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: HIGH
- **Dimension**: 1 Lock Ordering
- **Location**: `crates/scripting/src/fragment/effects/placement.rs:162-184`
- **Status**: NEW. Introduced by `d349856b2` (11-23, `MoveToNode`).
- **Confirmation**: read.
- **Description**: the function acquires the `StringPool`, then `Name`, then `Children`, and holds all three through the walk. The reverse orders already exist: `Children → Name` in `byroredux/src/anim_convert.rs` `build_subtree_name_map` (reached from the animation system), `Name → StringPool` in `byroredux/src/commands/shared.rs` `resolve_entity_name`, and `Children → StringPool` in `crates/debug-server/src/evaluator.rs`. The call also runs under the quest guards.
- **Impact**: a `MoveToNode` fragment in a session that has built a subtree name map aborts the detector. It also breaks the rule that `StringPool` is taken last (#3446).
- **Related**: ECS-D3-01 (same function).
- **Suggested Fix**: acquire `Children`, then `Name`, then `StringPool`. Add a fixture that also runs `build_subtree_name_map`.

_Context: apart from ECS-D1-01, every inverting site checked runs on the main thread (exclusive system, render or console), so none is known to deadlock today; this was not checked for every site's scheduler lane. A lock-order cycle aborts a debug build under `BYRO_LOCK_ORDER_CHECK=1`._

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
