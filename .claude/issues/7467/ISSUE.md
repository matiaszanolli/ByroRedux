# #7467: ECS-2026-11-28-D1-01: `hit_event_system` holds `EquippedWeapon` while `OnHit` runs; removing the last of a stack panics

**Labels**: critical,ecs,concurrency,scripting,bug

Audit finding **ECS-D1-01** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: CRITICAL. The engine panics in debug and release builds, and system panics are fail-fast (#1412). There is no setting that avoids it; the script content decides it.
- **Dimension**: 1 Lock Ordering (same-thread read, then write)
- **Location**: `crates/scripting/src/fragment/hits.rs` `hit_event_system` (the `let weapons = world.query::<EquippedWeapon>()` binding, still live at the `run_papyrus_call` on line 276); `crates/scripting/src/fragment/effects/inventory.rs` `remove_items`.
- **Status**: NEW. Present before the baseline (the handler path dates from `dcf9ae361`).
- **Confirmation**: **reproduced** in a throwaway worktree, with the detector off, in debug and in `--release`.
- **Description**: `weapons` is a function-scope read guard, used to pass `akSource` to each delivery. `run_papyrus_call` runs the handler synchronously. When any row empties (`take == stack.count`), `remove_items` calls `world.query_mut::<EquippedWeapon>()`, whether or not anything was equipped and whichever container it is. The engine registers that storage at boot (`byroredux/src/boot/world.rs:321`).
- **Evidence**: an `OnHit` of `Game.GetPlayer().RemoveItem(Thing, 1)` with one `Thing` held:
  ```
  panicked at crates/core/src/ecs/lock_tracker.rs:253:21:
  ECS deadlock detected: attempted write lock on `...inventory::EquippedWeapon`
  while 1 read lock(s) are held on the same thread.
  ```
  The control run with two held passes (`held 2, left 1`). The existing hit tests never remove an item.
- **Trigger Conditions**: a script the Papyrus VM runs, registered with `RegisterForHitEvent`, whose `OnHit` removes the last item of any stack. This audit did not search vanilla or mod scripts for that shape.
- **Impact**: process crash with loss of unsaved progress. The same guard also records `EquippedWeapon → PapyrusReferenceScripts` and `EquippedWeapon → QuestStageState` order edges (read, not run).
- **Related**: none found. The other production callers of `run_papyrus_call` and `apply_fragment_guard_free` scope or drop their guards before the call (acquisitions checked by pattern search, plus `ScriptOwners`, which holds only clones).
- **Suggested Fix**: copy each hit's aggressor weapon FormID into `fired` and drop `weapons` before the delivery loop. Add a test whose `OnHit` removes a whole stack with `EquippedWeapon` registered.

## Reproducer

A temporary test in `crates/scripting/src/fragment/vm/tests.rs`, adapted from `hit_events_are_registered_single_shot_and_filtered` (it was not committed). The changes to that test:

```papyrus
ScriptName VmHitRemove extends ReferenceAlias
MiscObject Property Thing Auto
Int Property Hits Auto
Event OnAliasInit()
  RegisterForHitEvent(Self as ScriptObject, None, None, None, -1, -1, -1, -1, True)
EndEvent
Event OnHit(ObjectReference akTarget, ObjectReference akAggressor, Form akSource, Projectile akProjectile, Bool abPowerAttack, Bool abSneakAttack, Bool abBashAttack, Bool abHitBlocked, String apMaterial)
  Hits += 1
  Game.GetPlayer().RemoveItem(Thing, 1)
EndEvent
```

- `world.register::<EquippedWeapon>()`, as engine boot does.
- Give the player an `Inventory` holding one `Thing`, and bind the `Thing` property in the VMAD.
- Run `alias_script_event_system`, insert a `HitEvent` on the filled alias, then call `hit_event_system`.

With one `Thing` it panics (debug and `--release`, `BYRO_LOCK_ORDER_CHECK` unset). With two it passes.


## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition and the settled pairs in `docs/engine/ecs.md` are preserved
- [ ] **TESTS**: A regression test pins this specific fix
