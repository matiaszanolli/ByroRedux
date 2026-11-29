# #7468: ECS-2026-11-28-D1-02: The scripting detector lane is red: `worn_form` holds `EquipmentSlots` while it takes `Inventory`

**Labels**: high,ecs,concurrency,scripting,bug

Audit finding **ECS-D1-02** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: HIGH
- **Dimension**: 1 Lock Ordering
- **Location**: `crates/scripting/src/fragment/vm/natives/skse_actor.rs:88-89` `worn_form`; the other side is the fragment `EquipItem` arm in `crates/scripting/src/fragment/effects/inventory.rs:247` (`query_2_mut_mut::<Inventory, EquipmentSlots>`).
- **Status**: NEW. Introduced by `f683f374f` (11-24). It is the class #3580 fixed in `condition/eval/actor.rs` `get_equipped`.
- **Confirmation**: **reproduced**. The full lane failed 5 of 5 times. `skse_actor_equipment_reads_answer_from_the_worn_slots` passes alone, and fails when run with `fragment::tests::dispatch_tethers_cart_and_equips_carried_armor`.
- **Description**: `query_2_mut_mut` locks in `TypeId` order. In the `-p byroredux-scripting` build that order is `Inventory` first. `worn_form` hard-codes the reverse.
- **Evidence**: `attempted acquisition of Inventory while holding EquipmentSlots ... Inventory → EquipmentSlots → Inventory`.
- **Impact**: a documented lane is red, so it can hide the next cycle. CI is green: its log shows the same test passing under `--workspace`. The likely reason is that `TypeId` order moves with the unified feature set (#6101); the two builds' `TypeId`s were not printed.
- **Related**: #3580, #6101.
- **Suggested Fix**: copy the selected slot index and drop the `EquipmentSlots` guard before reading `Inventory`, as `get_equipped` does. Add the pair to `docs/engine/ecs.md` § Settled pairs as "never overlap by hand".

_Context: apart from ECS-D1-01, every inverting site checked runs on the main thread (exclusive system, render or console), so none is known to deadlock today; this was not checked for every site's scheduler lane. A lock-order cycle aborts a debug build under `BYRO_LOCK_ORDER_CHECK=1`._

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
