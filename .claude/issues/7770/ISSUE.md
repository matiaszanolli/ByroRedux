# #7770 A package row on a despawned form-less entity refuses every later save

Checked at `00e5411b3`.

- **Severity**: MEDIUM
- **Dimension**: saved state (native extension host)
- **Location**: `byroredux/src/extensions/persist.rs` (`retain_departed_rows`, `capture_saved_state`)

## Description
A save is refused while a package holds a component row on an entity with no `FormIdComponent`. That part is deliberate and pinned by `transient_entity_rows_abort_instead_of_producing_a_lossy_save`.

The refusal also outlives the entity. `retain_departed_rows` walks only `handles.forms`, the handles bound with a form. A form-less handle is never in that map, so despawning its entity neither releases the handle nor drops its row. `capture_saved_state` then counts the row as unpersistable on every later save.

#7593 fixed the same shape for references that have a form. Its close comment records the form-less case as "still open by design", and no issue tracks it.

## Evidence
A temporary test (not committed) activated a form-less entity through a package that writes a row, despawned the entity, and captured twice. Both captures returned:

```
1 extension row(s) target transient entities without stable form identity; refusing a lossy save
```

`extensions/tests.rs` already notes the cause: "A form-less entity stays bound: only a handle bound with a form is retained when its entity departs."

## Impact
Once it happens, every save is refused until the handle registry is reset by loading a save, or the process restarts. The row protected by the refusal belongs to an entity that no longer exists, so there is nothing left to lose.

It needs an installed native package, and none ships with the engine. **Not established:** which entity ordinary play delivers to a package without a form. The player body has one (#1846).

## Suggested fix
When retaining departed rows, also release form-less handles whose entity no longer exists, dropping their rows with a log line. This needs a liveness check: the current `current_form` closure answers `None` both for a despawned entity and for a live form-less one. Keep the refusal for live form-less entities. Consider rejecting writes through a released handle at the same time (also noted on #7593).

## Completeness Checks
- [ ] **SIBLING**: other per-handle state that can outlive a form-less entity
- [ ] **LOCK_ORDER**: if the liveness check reads the world while the host mutex is held, the lock order is preserved
- [ ] **TESTS**: a despawned form-less entity no longer blocks a save; a live one still does

