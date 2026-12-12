# #8039: INC-12: the newly registered gait system would panic once it had data (latent)

Labels: high, ecs, concurrency, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-12.

- **Severity**: HIGH (deadlock rule; unreachable at HEAD)
- **Dimension**: ecs
- **Location**: `byroredux/src/systems/gait.rs:54-66`
- **Status**: NEW; noted in `AUDIT_PERFORMANCE_2026-12-09.md`
- **Changed in**: 8f082597c
- **Description**: it takes `query_mut::<WalkAnimation>()` while holding a read query on the same component, and compares per-tick displacement with per-second thresholds.
- **Evidence**: nothing inserts `LocomotionSet` today (`resolve_locomotion_set` has no caller).
- **Impact**: the lock tracker panics the first time the movement work wires it up.
- **Suggested Fix**: collect, drop the read, then write; divide by `dt`; or leave it unregistered until wired.

## Notes
- Related: #7438.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
