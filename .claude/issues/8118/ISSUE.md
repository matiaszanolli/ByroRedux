# #8118 — ECS-2026-12-26-D7-02: The kill-experience damage share is lost when a wounded actor is unloaded

https://github.com/matiaszanolli/ByroRedux/issues/8118
Labels: low,ecs,gameplay,combat,game:fnv,game:fo3,bug

Found by the ECS audit of 2026-12-26 at c80175595, by reading the code; not reproduced at runtime.

- **Severity**: LOW
- **Dimension**: Component lifecycles
- **Location**: `byroredux/src/combat/experience.rs:12-26,144-155`
- **Status**: NEW
- **Description**: `PlayerDamageDealt` is keyed by `EntityId` and nothing carries it across unload. The actor's damaged health is parked and restored onto a new entity.
- **Impact**: FO3 / FNV. Wound an actor, leave, return and finish it: the earlier damage does not count, so the kill can award no experience. Stale rows also stay for the session.
- **Suggested Fix**: Park the share with the reference state, or key it by reference FormID.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related sites
- [ ] **TESTS**: A regression test pins this specific fix
