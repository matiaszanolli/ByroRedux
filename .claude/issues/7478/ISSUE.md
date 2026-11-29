# #7478: ECS-2026-11-28-D5-01: The fragment-effect scan omits 8 of the 19 effect files

**Labels**: low,ecs,concurrency,scripting,test-gap,bug

Audit finding **ECS-D5-01** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: LOW
- **Dimension**: 5
- **Location**: `byroredux/src/boot/schedule/mod.rs` `FRAGMENT_EFFECTS_SRC`; `byroredux/src/acquisition_scan.rs` `MAX_DEPTH = 3`; the row in `boot/schedule/late/npc_dialogue.rs`.
- **Status**: NEW (predates the delta)
- **Description**: the concat has `effects.rs` and 11 of the 19 files under `effects/`. Missing: `actor_lists`, `actor_values`, `guards`, `location_alias`, `messages`, `player_stats`, `quest_vars`, `reference_state`. The depth limit also stops before helpers called by a family applier. The row has no declaration of `ActorValueNames`, `ItemInstancePool`, `LeveledItemLists`, `EquipmentEventBatch`, `ItemEventBatch`, `StringPool` or `Children`, and declares `ActorValues`, `Inventory` and `Globals` as reads although the effects write them.
- **Impact**: `sys.accesses` shows the row as safer than the body, and its guard stays green. The list of omitted types may not be complete.
- **Suggested Fix**: add the files and a directory-coverage test like `condition_src_covers_every_condition_file`, list the deeper helpers explicitly, then complete the row.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
