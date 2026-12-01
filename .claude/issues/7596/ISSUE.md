# #7596: MODS-D1-05: The import writes the last active plugin as `--esm`, so one unmet master there refuses the whole imported profile

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

push_mods gives --esm to the last load_order entry; session_report bails if that entry is disabled or not last, and boot activates before --plugin-report/--preflight dispatch. load_order_import.rs never reads masters or runs activation; passing --master with --boot would also suppress the whole request load order.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / import to activation
- **Location**: `crates/boot-request/src/args.rs:153-161`; `byroredux/src/load_order_import.rs:31-60`; `byroredux/src/plugin_activation.rs:187-217` (`session_report`)
- **Status**: NEW. The `--esm`-must-activate rule is documented for a hand-typed session plugin. Its effect on an imported order is not.
- **Mechanism**: T10.outputs / LMC-ID-011
- **Game**: all
- **Description**: The importer never runs activation and reads no masters. `push_mods` assigns `--esm` to whatever is last in the list. If that plugin has a missing or inactive master (a stray patch, which LMC-ID-011 says to disable and continue past), or an earlier plugin lists it as a master, `activate_plugin_args` bails. The same defect anywhere else in the list is only a warning.
- **Impact**: The import reports success and writes the request, then `--boot` exits. `--plugin-report` and `--preflight` on that profile fail the same way, so preflight cannot report it either. The user must hand-edit `boot.toml`. The suggested "pass `--master X`" does not apply to a boot request.
- **Suggested Fix**: Activate the imported list during import: report the disabled set and write an order whose last entry is an activatable leaf. Or mark an imported session so a disabled tail plugin degrades to the last activatable one.
- **Test to run**: leg 8 of lmc-activation with a last-listed `Patch.esp` whose master is absent: import with `--write`, then `--boot boot.toml --plugin-report`; non-zero exit expected.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
