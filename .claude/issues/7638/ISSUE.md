# #7638: MODS-D1-10: The unmanaged root is the first listed master's directory, not the base master's

Labels: low, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

activate_plugin_args takes `unmanaged` from the parent of the first --master/--esm value that is a file, in argv order before activation; discover() then drops a --mod-root equal to it as 'the same directory', so Data is neither a root nor in --loose-root.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / mod-root resolution
- **Location**: `byroredux/src/plugin_activation.rs:140-146`
- **Status**: NEW
- **Mechanism**: LMC-ID-012
- **Game**: all
- **Description**: The choice is made before activation from argv order. With `--mod-root M --master M/Patch.esp --master <Data>/FalloutNV.esm ...` (a profile activation would hoist and accept), `Data` is not found as a root. `M` becomes "unmanaged" (never disabled, not classified by preflight), and the real `--mod-root M` is dropped as "the same directory". With roots given, the `--loose-root` list then lacks `Data`, so its loose files leave the session. A bare first name that happens to be a file in the cwd makes the cwd unmanaged.
- **Impact**: Only for misordered, path-qualified profiles.
- **Suggested Fix**: Take the directory from the first plugin of the activated order (or the master with no masters), after activation, and re-run ownership.
- **Test to run**: the command above with `--plugin-report`; check which root is labelled unmanaged.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
