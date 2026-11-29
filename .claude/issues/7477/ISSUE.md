# #7477: ECS-2026-11-28-D3-01: `named_descendant` is a hand-written hierarchy walk that the #6577 guard does not see

**Labels**: low,ecs,scripting,test-gap,bug

Audit finding **ECS-D3-01** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `crates/scripting/src/fragment/effects/placement.rs:167-183`; the guard is `no_production_code_hand_rolls_a_children_walk` in `byroredux/src/workspace_hygiene_tests.rs`.
- **Status**: NEW (`d349856b2`)
- **Description**: the walk has no visited set and no `HierarchyTraversalGuard`. The guard searches for the text `.extend(children.0`; this walk names the variable `kids`, so the guard passes. A fixed limit of 4096 visits means a cyclic graph cannot hang it, but a larger subtree returns `None` silently.
- **Impact**: no hang today. The guard can be bypassed by renaming a variable.
- **Suggested Fix**: use `collect_subtree`, taken before the other guards (this also helps ECS-D1-04 (#7470)). Check that its sibling order is acceptable, since the current walk is breadth-first and returns the first name match. Widen the guard so it does not depend on the variable name.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
