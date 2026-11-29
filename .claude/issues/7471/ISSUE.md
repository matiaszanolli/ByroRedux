# #7471: ECS-2026-11-28-D1-05: VM natives run under the quest guards read resources whose holders take `QuestStageState`

**Labels**: high,ecs,concurrency,scripting,bug

Audit finding **ECS-D1-05** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: HIGH
- **Dimension**: 1 Lock Ordering
- **Location**: three instances, below.
- **Status**: NEW. (a) and (b) are in the delta; (c) is older.
- **Confirmation**: read.
- **Description**: the VM runs while `apply_effects` holds the `QuestStageState` and `QuestObjectiveState` writes. The doc comment in `crates/scripting/src/fragment/effects.rs` requires that no code in that crate take the quest resources while holding another lock, and says the #3949 scan does not follow a native.
  - **(a)** `byroredux/src/asset_provider/script.rs` `check_quest_own_scripts` holds `QuestScriptInstances` and `QuestOwnScripts`, then reads `QuestStageState`, even when nothing is unchecked. In reverse, the `McmHost.register` native (`vm/natives/mcm.rs`) reads `QuestOwnScripts` under the quest guards.
  - **(b)** The new `GetTemplate` native (`vm/natives/actor.rs`) reads `PackageRegistry` under the guards. `byroredux/src/npc_spawn/ai_package.rs` holds `registry` across `select_active_package`, whose condition evaluation reads `QuestStageState`.
  - **(c)** `crates/scripting/src/trigger.rs` holds the `TriggerOccupancyState` write and reads `QuestStageState`. `GetTriggerObjectCount` (`vm/natives/reference.rs`) reads occupancy under the guards.
- **Impact**: a detector abort in an MCM session, on `GetTemplate` beside quest-conditioned packages, or on a trigger-count script. (a) and (b) have their two sides in different test binaries (scripting and engine), so no lane records both.
- **Suggested Fix**: in (a), collect the pending list before taking `QuestStageState`. For (b) and (c), snapshot into `DeferredFragmentEffects` before the quest guards, or release the outer guard before evaluating conditions. Extend the #3949 scan to the VM natives.

_Context: apart from ECS-D1-01, every inverting site checked runs on the main thread (exclusive system, render or console), so none is known to deadlock today; this was not checked for every site's scheduler lane. A lock-order cycle aborts a debug build under `BYRO_LOCK_ORDER_CHECK=1`._

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
