# #7708 AI-5-05: A finished Find (`FindProgress.done`, `taken`) is lost on every respawn and load, so it takes its count again and a Must Complete hold never releases

**Labels**: low,ai,gameplay,save-load,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 5 (a finished state that is lost re-runs its package)
- **Location**: `crates/core/src/ecs/components/find_package.rs:102-114` (`FindProgress`); `byroredux/src/systems/find_package.rs:316-326, 393-397, 401-428`; `byroredux/src/npc_spawn/package_flags.rs:164-169` (`procedure_done` reads `FindProgress.done`); `byroredux/src/save_io/registry_completeness_tests.rs:688` (the reason)
- **Status**: NEW (`#7453` is a different Find fixture issue)
- **Trigger**: FNV (81 Find packages), FO3 (78), Skyrim tree Find leaves where installed. A Find that finished (took its count, greeted the player, attacked, activated, or sat) and then the actor's tile is evicted and respawned, or the game is saved and loaded. A Take/Find-kind package in an area with more matching items than its count is the clean case.
- **Description**: the NOT_SAVED reason says "a load restarts the hunt, and what was already taken stays taken through the tombstones". The tombstone covers the one item, not the count: a restarted hunt takes `count` more items from the same area (world items are consumed). `Arrival::Greet` stamps a new `ForceGreetDirective` and `Arrival::Attack` re-arms combat. For a Must Complete Find, `procedure_done` now reads "not done", so the hold that should end keeps the package winning past its window until the hunt completes again. Stream respawn carries `Traveled` and `Escorted` (#6294) for the same reason; Find's completion was left out of `ActorStreamSnapshot`. (A UseWeapon package's volleys re-fire the same way after a stream respawn; the skill-listed reason covers only a load.)
- **Evidence**: `drive_find_packages` starts `FindProgress::default()` when the component is absent (`find_package.rs:316-317`).
- **Impact**: bounded world mutation (items taken twice, a repeat greeting, a Must Complete hold that outlives its job). Low reach: most Find packages are Furniture (re-sit is idempotent) or single-item.
- **Related**: #6294 (same shape for Escort), AI-5-02.
- **Suggested Fix**: carry `FindProgress.done` and `taken` in `ActorStreamSnapshot` (they hold an `EntityId` only in `target`, which is dropped) and as a saved delta column; or correct the reason.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
