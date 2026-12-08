# #7806 — ECS-D1-02: `SpeechTarget::bind` holds `Name` and `StringPool` while it walks `Children`

Labels: high, ecs, concurrency, bug

**Source**: `docs/audits/AUDIT_ECS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: 1 Lock Ordering
- **Location**: `byroredux/src/npc_spawn/resumable/prebaked.rs:123-135` `SpeechTarget::bind`, called from both head-spawn arms in the same file.
- **History**: NEW (`c511a0f83` and `6432f6348` / #7549, both after the baseline).
- **Confirmation**: read. `bind` needs a `VulkanContext`, so no unit test was run.
- **Description**: `bind` takes the `Name` query, then the `StringPool`, then calls `collect_subtree`, which takes `Children`. `build_subtree_name_map` (`byroredux/src/anim_convert.rs:39-40`) holds `Children` while it takes `Name`, and runs from the animation system and actor spawn. This is the direction #7470 settled (`Children`, `Name`, pool) and the rule that the collector is called before any other guard (#5954).
- **Evidence**:
  ```rust
  let Some(names) = world.query::<Name>() else { return };
  let pool = world.resource::<StringPool>();
  byroredux_core::ecs::hierarchy::collect_subtree(world, root).into_iter().find(|&entity| {
  ```
- **Trigger Conditions**: a debug build with `BYRO_LOCK_ORDER_CHECK=1` that spawns an NPC whose face head part carries speech morphs, after or before any subtree name map is built.
- **Impact**: a detector abort in an ordinary actor cell. No live deadlock: `bind` runs with `&mut World`.
- **Suggested Fix**: collect the subtree into a `Vec` first, then take `Name` and the pool. `Children`-first walks are not seen by `no_production_code_hand_rolls_a_children_walk`, so pin this with a fixture or a source-order test.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
