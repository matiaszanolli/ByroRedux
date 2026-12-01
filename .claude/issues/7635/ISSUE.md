# #7635: MODS-D5-04: A setting write to an unregistered key drops every principal's setting batch, and a normal grant set produces one

Labels: medium, tech-debt, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD install.rs registers settings only under SETTINGS_REGISTER_CAPABILITY, context.rs queue_own_setting requires only write-own, service.rs check_grants links neither, and systems.rs extension_setting_write_apply_system takes all writes then returns on the first SettingsRegistry::set error with only log::error.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Checked in code: the apply system drains every package's setting writes and returns on the first rejected key.
- **Dimension**: 5 (two-stage commit)
- **Location**: `byroredux/src/extensions/systems.rs` (`extension_setting_write_apply_system`); `byroredux/src/extensions/install.rs` (`load_requested_extensions`, registers only under `SETTINGS_REGISTER_CAPABILITY`); `crates/mod-runtime/src/runtime/host/context.rs:47-90` (`queue_own_setting` requires only `SETTINGS_WRITE_OWN_CAPABILITY`)
- **Status**: NEW
- **Confidence**: CONFIRMED from code (not run)
- **Mechanism**: native host
- **Game**: all
- **Description**: A manifest may declare settings and request `byro.settings.write-own` while `byro.settings.register` is optional, absent or not granted. Neither `ExtensionManifest::validate` nor `ServiceCatalog::check_grants` links the two. The declarations are then never registered, but `queue_own_setting` accepts writes against them, and the rest of the guest's batch commits. At apply time the host has already taken all pending writes; the first `staged.set` that fails (`SettingsError::Unknown`) does `log::error!` and `return`, so all writes from all principals this frame are gone, with no `ExtensionDiagnostic`, no attribution and no quarantine. The same shared-drop applies to any other `set` or snapshot error.
- **Evidence**: `let writes = { std::mem::take(&mut host.pending_setting_writes) }; ... if let Err(error) = staged.set(&write.key, value) { log::error!("rejected validated extension setting batch: {error}"); return; }`.
- **Impact**: Another package's saved preference silently does not change although its callback committed. A guest repeating the write blocks others whenever they share a frame.
- **Confirming test**: `SettingsRegistry` with only B's `ext.org.example.b.x` registered; push `SettingWriteCommand` for `ext.org.example.a.y` then for B's key onto `host.pending_setting_writes`; run `extension_setting_write_apply_system`. Expected: B's value changes. Predicted: unchanged and the queue empty.
- **Related**: MODS-D5-03.
- **Suggested Fix**: Refuse `queue_own_setting` without the register grant (or refuse the grant set at load), and apply writes one at a time or per principal with an attributed fault.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
