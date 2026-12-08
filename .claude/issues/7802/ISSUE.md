# #7802 — ECS-D1-01: An `IsEssential()` fragment guard panics the engine

Labels: critical, ecs, scripting, concurrency, bug

**Source**: `docs/audits/AUDIT_ECS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: CRITICAL. A panic in debug and release builds, and system panics are fail-fast (#1412). The script content decides whether it happens.
- **Dimension**: 1 Lock Ordering (same-thread write, then read)
- **Location**: `crates/scripting/src/fragment/effects/guards.rs:127` (`FragmentGuard::ActorEssential`); `crates/scripting/src/bleedout.rs` `is_essential`; `crates/scripting/src/scene/quest_alias.rs:1646` `running_alias_flags_of_entity`. The write guards are the `resource_2_mut::<QuestStageState, QuestObjectiveState>()` calls in `crates/scripting/src/fragment/effects/deferred.rs:582` and `:1298`.
- **History**: NEW. Older than the baseline (`dd843f9e6`, 10-13); earlier ECS audits missed it.
- **Confirmation**: **reproduced** with the opt-in detector off.
- **Description**: a fragment's `If actor.IsEssential()` lowers to `FragmentGuard::ActorEssential`, which `apply_effects` evaluates under the two quest write guards. `is_essential` returns early only when the actor's base record is essential. Otherwise `running_alias_flags_of_entity` reads `QuestStageState` through `world.try_resource`, although the evaluator already has `stages` in hand. The read happens whenever any installed quest alias carries the Essential flag, whether or not it binds this actor. The VM's guard path (`fragment/vm/interp.rs`) reaches the same evaluator.
- **Evidence**: a temporary test in a throwaway source copy applied one `Effect::Conditional` guarded by `ActorEssential { actor: Player, expected: false }`, with one Essential-flagged alias installed:
  ```
  panicked at crates/core/src/ecs/lock_tracker.rs:114:21:
  ECS deadlock detected: attempted read lock on `byroredux_scripting::quest_stages::QuestStageState`
  while a write lock is already held on the same thread.
  ```
  The same test with the alias flag cleared passes.
- **Trigger Conditions**: any fragment or VM script that tests `IsEssential()` on an actor whose base is not essential, in a load order with at least one Essential quest alias. This audit did not search vanilla or mod scripts for that call.
- **Impact**: process crash with loss of unsaved progress.
- **Related**: the same path also reads `SceneQuestAliasRegistry` under the quest guards, and `story_manager_dispatch_system` (`crates/scripting/src/story_manager.rs`) holds that registry while it reads `QuestStageState`. Removing only the stage read would leave that inverted pair. The ObScript route (`evaluate_guard_guard_free`) holds read guards, so there it only warns.
- **Suggested Fix**: give the alias-flag lookup the caller's `&QuestStageState`, and copy the flagged alias list out before the quest guards are taken (or add the registry and bindings to the documented settled pairs and fix the story-manager side). Add the reproducer as a test.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
