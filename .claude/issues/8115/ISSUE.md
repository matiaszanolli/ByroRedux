# #8115 — ECS-2026-12-26-D1-01: The object-graph seat check takes `Seated` before `AnimationPlayer`

https://github.com/matiaszanolli/ByroRedux/issues/8115
Labels: high,ecs,concurrency,animation,bug

Found by the ECS audit of 2026-12-26 at c80175595, by reading the code; not reproduced at runtime.

- **Severity**: HIGH (lock-order rule; both systems are exclusive, so nothing can deadlock today)
- **Dimension**: Lock ordering
- **Location**: `crates/scripting/src/animation_graph.rs:1610-1621`
- **Status**: NEW (added by 3746079639)
- **Description**: `owners_held_by_a_seat` holds the `Seated` query while acquiring `AnimationPlayer`. `npc_walk_animation_system` (`byroredux/src/systems/walk_anim.rs:142-144`) holds `AnimationPlayer` while acquiring `Seated`.
- **Impact**: A debug run with the detector on should panic once an actor with a behaviour graph is seated and both systems have run.
- **Suggested Fix**: Acquire `AnimationPlayer` first, and add a fixture that runs both systems over a seated actor.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related sites
- [ ] **LOCK_ORDER**: If a RwLock scope changes, the documented acquisition order is preserved
- [ ] **TESTS**: A regression test pins this specific fix
