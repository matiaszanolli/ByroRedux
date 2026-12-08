# #7945: Cinematic re-adoption walks `Children` while it holds `Transform`, `CellRoot` and `Parent`

Labels: low, ecs, tech-debt, bug

- **Severity**: LOW (lock-scope hygiene; no cycle exists today)
- **Location**: `byroredux/src/systems/cinematic.rs`, `retry_cinematic_readoption`
- **Found while**: checking siblings of #7806 (at `52211ce66`)

## Description
`retry_cinematic_readoption` takes the `Transform`, `CellRoot` and `Parent` read guards (and still holds the `CinematicReAdoption` resource guard), then calls `collect_subtree` twice inside that scope: once for the player, and once per adopted root inside the loop. `collect_subtree` reads `Children`, so the walk adds `held → Children` edges that none of the callers' code shows.

## Why it is only LOW
- `Transform → Parent → Children` is the documented canonical order (`docs/engine/ecs.md`, Lock-ordering policy), so those two edges are correct.
- `CellRoot → Children` is not covered by that order. I found no path that takes `CellRoot` while holding `Children`, so there is no cycle.
- The function takes `&mut World` (called from `byroredux/src/app_step.rs`), so nothing runs beside it.

The risk is a later site that takes `Children` and then `CellRoot`: the lock-order detector would abort on the pair, far from either change. #7806, #7475 and #5954 were this walk-under-a-guard shape (those did, or could, close a cycle).

The other walk in the same file, in `release_finished_tethers`, already collects before it takes any storage guard.

## Suggested Fix
Collect the player subtree before the guards are taken. In the loop, record `(entity, cell_root)` only, and walk each adopted root's subtree after the guard block closes.

## Completeness Checks
- [ ] **SIBLING**: Other `collect_subtree` calls made under a storage guard checked
- [ ] **LOCK_ORDER**: `Transform → Parent → Children` preserved
- [ ] **TESTS**: Existing re-adoption tests still pass, including under `BYRO_LOCK_ORDER_CHECK=1`
