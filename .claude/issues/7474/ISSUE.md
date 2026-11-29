# #7474: ECS-2026-11-28-D1-07: Diagnostic commands invert per-frame orders

**Labels**: medium,ecs,concurrency,physics,bug

Audit finding **ECS-D1-07** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: MEDIUM
- **Dimension**: 1 Lock Ordering
- **Location and evidence**:
  - `crates/physics/src/sync.rs` (the census gather) holds `RenderLayer`, `FormIdComponent` and `PhysicsSourceForm`, then takes `GlobalTransform`. The static-mesh collector takes `GlobalTransform` before `RenderLayer` every frame.
  - `byroredux/src/commands/view.rs` holds `DoorTeleport`, `Transform` and `GlobalTransform` while it takes `FormIdComponent` and `PhysicsSourceForm`.
  - `byroredux/src/commands/physics.rs` `reference_point` holds `GlobalTransform` and reads `ActiveCamera` when no player transform resolves. `app_step.rs` takes `ActiveCamera → Transform`, and propagation takes `Transform → GlobalTransform`.
  - `byroredux/src/commands/scene.rs` `actor_where_state` keeps the `ActorRelocations` guard across `world.get::<CrossSpaceHop>`. `systems/travel.rs` holds the `CrossSpaceHop` query while `route_toward` reaches `current_placement`, which reads `ActorRelocations`.
- **Status**: NEW (all older than the baseline). #3266 fixed only the census's `FormIdPool` nesting.
- **Confirmation**: read.
- **Impact**: a detector abort after running one of these commands. The census also runs at boot when every door floor probe misses (`scene/character_spawn.rs`).
- **Suggested Fix**: collect one storage at a time in each gather.

_Context: apart from ECS-D1-01, every inverting site checked runs on the main thread (exclusive system, render or console), so none is known to deadlock today; this was not checked for every site's scheduler lane. A lock-order cycle aborts a debug build under `BYRO_LOCK_ORDER_CHECK=1`._

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
