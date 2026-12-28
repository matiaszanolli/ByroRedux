# #8125 — ECS-2026-12-27-D9-01: An archetype change replaces a seated actor's held pose

https://github.com/matiaszanolli/ByroRedux/issues/8125
Labels: medium,animation,ecs,game:fo4,bug

Found by the ecs audit of 2026-12-27 at 37779e405. Confirmed by reading; not reproduced.

- **Severity**: MEDIUM
- **Dimension**: Animation runtime
- **Location**: `byroredux/src/systems/archetype_idle.rs:133-186`
- **Status**: NEW. Same symptom as #8117, through a writer that fix did not touch.
- **Description**: `archetype_idle_system` skips the player and `Dead` actors but not `Seated` ones. When a script changes an actor's archetype, it takes every actor carrying an `ArchetypeIdle` marker whose clip differs, inserts a new playing `AnimationPlayer`, and queues a new graph.
- **Evidence**: `if (animated && marker.is_none()) || (marker.is_some() && !changed) { continue; }` is the only gate on an animated actor. Seating keeps the marker (`apply_seat_assignments` only rewrites the player's clip). After `players.insert`, `owners_held_by_a_seat` no longer matches, so the parked graph starts again, and `attach_graph` installs the queued one unparked.
- **Impact**: Fallout 4, `ChangeAnimArchetype` on a seated actor: it plays a standing idle while still `Seated` on its furniture. When the seat is released, `clear_ambient_behavior` restores the pre-seat clip (the old archetype's) while the marker records the new one, so the new idle is not applied again.
- **Related**: #8117, #6660, ECS-D9-02
- **Suggested Fix**: For a seated actor, write the new idle into `Seated::animation_restore` and leave the held player alone (or defer the actor until the seat lets go), with a fixture that changes the archetype of a seated actor.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related sites
- [ ] **LOCK_ORDER**: If a RwLock scope changes, the documented acquisition order is preserved
- [ ] **TESTS**: A regression test pins this specific fix
