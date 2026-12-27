# #8126 — ECS-2026-12-27-D9-02: A marked actor is never re-asked once its new archetype clip finishes building

https://github.com/matiaszanolli/ByroRedux/issues/8126
Labels: medium,animation,ecs,game:fo4,bug

Found by the ecs audit of 2026-12-27 at 37779e405. Confirmed by reading; not reproduced.

- **Severity**: MEDIUM
- **Dimension**: Animation runtime
- **Location**: `byroredux/src/systems/archetype_idle.rs:93-163`
- **Status**: NEW (the lazy-clip path came in with #7720)
- **Description**: `changed` is true only on the pass that first sees new overrides. If the new clip is `IdleClip::NotBuilt` on that pass, the system requests it and moves on. When the build lands, the clips generation reopens the pass, but `changed` is false, so `marker.is_some() && !changed` skips the actor.
- **Evidence**: line 93 (`seen.overrides != overrides`), line 141 (the skip), lines 154-159 (`request` then `continue`, with a comment saying the actor is asked again). Only actors with no marker get that second ask.
- **Impact**: Fallout 4: the first actor switched to an archetype whose idle has not been built keeps its old idle and old graph until some other archetype override changes. A save load also clears it.
- **Related**: #7720, #6334
- **Suggested Fix**: Keep the actors waiting on a build in `ArchetypeIdleSeen` and let them past the marker gate, or compare the marker's clip with the selected one instead of relying on `changed`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related sites
- [ ] **LOCK_ORDER**: If a RwLock scope changes, the documented acquisition order is preserved
- [ ] **TESTS**: A regression test pins this specific fix
