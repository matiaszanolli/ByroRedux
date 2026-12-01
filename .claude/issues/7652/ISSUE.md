# #7652: MODS-D5-07: A package update that removes a component schema or its principal-storage schema makes older saves unloadable, and restore's "retain unknown schema" branches are unreachable

Labels: low, tech-debt, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD validate_saved_state sends every active principal's rows to replace_rows (UnknownSchema) and storage to replace_active (UndeclaredPrincipal); restore_saved_state calls it first, so its retain-on-missing-schema branches cannot run for an active principal. Design doc 6.1 'active-schema mismatches' leaves intent open, as the finding says.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: 5 (preflight)
- **Location**: `byroredux/src/extensions/persist.rs:69-111` (`validate_saved_state`) against `:222-255` (`restore_saved_state`)
- **Status**: NEW
- **Confidence**: behaviour CONFIRMED from code; whether refusal is intended is PLAUSIBLE either way (§6.1 says preflight rejects "active-schema mismatches"; restore's branches say retain)
- **Mechanism**: native host
- **Game**: all
- **Description**: Validation rebinds every row of an active principal into `replace_rows`, which returns `UnknownSchema` for a schema the installed version no longer declares; `replace_active` returns `UndeclaredPrincipal` for saved storage when the new version declares no `principal_storage_schema`. Restore has explicit branches that would retain both (`|| self.state.schema(..).is_none()`, `&& self.principal_storage.schema_version(..).is_some()`), but it calls `validate_saved_state` first, so they never run. The load is aborted before teardown (safe), but uninstalling the package entirely lets the same save load with the data retained, while updating it does not.
- **Impact**: A save is refused after an ordinary package update. No data loss.
- **Confirming test**: capture with `host_with_package(id)`; build a target host from `manifest(id)` with `component_schemas` cleared; `preflight_extension_state`. Expected (matching restore): Ok, row retained. Predicted: Err "has no schema".
- **Suggested Fix**: Let validation skip (retain) unknown schemas and undeclared storage, keeping the version-mismatch rejection; or delete the dead branches and document the refusal.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
