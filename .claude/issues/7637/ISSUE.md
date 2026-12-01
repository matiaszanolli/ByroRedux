# #7637: MODS-D1-09: Relative import sources find the wrong MO2 base and persist relative roots

Labels: low, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

ImportSource::detect keeps paths as typed; import_mo2 takes profile.parent().parent().unwrap_or(profile), which for `Default` or `.` is the profile itself, and a bare modlist.txt yields dir "" that read_dir cannot list; write_request stores root.path unabsolutised (the launcher's remember_root absolutises).

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / load-order import
- **Location**: `crates/plugin/src/load_order_import.rs:343-369, 452`; `byroredux/src/load_order_import.rs:104`
- **Status**: NEW
- **Mechanism**: T10.outputs
- **Game**: all
- **Description**: `base = profile.parent().and_then(Path::parent).unwrap_or(profile)`. For `Default` (cwd `profiles/`) or `.` (cwd the profile) the second `parent()` is `None`, so the base is the profile itself and every enabled mod is "no directory; left out". `modlist.txt` passed bare gives parent `""`, which `read_dir` cannot list. A source such as `../mo2/profiles/Default` works, but `--write` stores relative root paths, which resolve against whatever cwd `--boot` runs from.
- **Impact**: A profile that imports without mods, or a request that loses its roots from another directory. Both are reported, neither is prevented. The launcher absolutises paths for this reason (`remember_root`).
- **Suggested Fix**: Absolutise each source (and the resulting roots) in `ImportSource::detect`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
