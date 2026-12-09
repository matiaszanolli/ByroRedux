# #8011: TD9-2026-12-09-02: `a_non_playable_item_is_not_listed_and_stays_on_its_source` holds an `Inventory` guard while reading `EquipmentSlots`, which the lock-order detector aborts

Labels: low, concurrency, inventory, tech-debt, bug, test-gap

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `byroredux/src/inventory/tests.rs:911-916`
- **Age**: 86e8a2f8b (2026-12-09, Fix #7837)
- **Status**: NEW (the detector abort is the test's own guard order; the failure is test-side, not a production deadlock)
- **Effort**: trivial
- **Description**: The test binds `carried = world.get::<Inventory>(player)` (line 911) and `source = world.get::<Inventory>(corpse)` (line 914) and keeps both alive to the end of the function. Line 916 then calls `world.get::<EquipmentSlots>(corpse)`, an `Inventory` -> `EquipmentSlots` acquisition. The process-wide graph under `BYRO_LOCK_ORDER_CHECK=1` already holds the reverse edge (`EquipmentSlots` -> `Inventory`, taken by the loot and action paths), so the detector panics at `crates/core/src/ecs/lock_tracker.rs:516`.
- **Evidence**: CI log lines 21206-21241: "attempted acquisition of `EquipmentSlots` while holding `Inventory` ... `EquipmentSlots` -> `Inventory` -> `EquipmentSlots`", backtrace frame 9 `tests.rs:916:19`. The same test passes in the first `cargo test` step. Single-threaded, a read guard cannot deadlock here, so this is the detector working as designed on a test that does not follow invariant #4.
- **Impact**: The `Test + lock-order detector` second step is red, and the CI wrapper reports "a real lock-order cycle" for what is a test-ordering slip, which trains readers to dismiss the message (#4603 made it distinguishable on purpose). It also masks any real cycle in later crates of that run.
- **Related**: TD4-2026-12-09-02 (the audit skill that still calls the lane clean), #7837 (closed), #4603, #4982 (the class: a hoisted guard inverting a settled order)
- **Suggested Fix**: End the `carried` and `source` guards before the `EquipmentSlots` read (read `source.items` into a local clone, `drop(source)`, or scope each in a block), as the neighbouring tests do. Run `BYRO_LOCK_ORDER_CHECK=1 cargo test -p byroredux --bin byroredux inventory::` before pushing a test that holds two ECS guards.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
