# #7469: ECS-2026-11-28-D1-03: `live_body` and `mines_in_player_cell` take `CellRoot` and the FormID pair in opposite orders

**Labels**: high,ecs,concurrency,scripting,bug

Audit finding **ECS-D1-03** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: HIGH
- **Dimension**: 1 Lock Ordering
- **Location**: `byroredux/src/cell_loader/relocated.rs` `live_body`; `crates/scripting/src/obscript_more/extras.rs` `mines_in_player_cell`.
- **Status**: NEW (older than the baseline)
- **Confirmation**: read.
- **Description**: `live_body` holds `FormIdComponent` and `FormIdPool` and calls `world.has::<CellRoot>`. `mines_in_player_cell` holds `roots = world.query::<CellRoot>()` while its lazy `filter_map` calls `reference_form`, which reaches `entity_global_form_id` (`FormIdComponent`, then `FormIdPool`).
- **Impact**: an ObScript `DisableAllMines` with a candidate in the cell, plus any relocation `live_body` call, aborts the detector.
- **Suggested Fix**: collect the mine entities, drop the guards, then resolve FormIDs.

_Context: apart from ECS-D1-01, every inverting site checked runs on the main thread (exclusive system, render or console), so none is known to deadlock today; this was not checked for every site's scheduler lane. A lock-order cycle aborts a debug build under `BYRO_LOCK_ORDER_CHECK=1`._

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
