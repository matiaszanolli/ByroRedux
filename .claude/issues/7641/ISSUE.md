# #7641: MODS-D1-13: A disabled Vortex-imported root's deployed copies keep loading from `Data`

Labels: low, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

import_vortex adds staging folders as roots, the unmanaged root is the deployment target Data, and loose_root_paths drops only disabled non-unmanaged roots (apply_activation never disables unmanaged), so deployed copies stay layered. Code-only; not run.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / mod roots
- **Location**: `crates/plugin/src/load_order_import.rs:500-542`; `byroredux/src/mod_roots.rs:196-199`
- **Status**: NEW. Code confirmed; the runtime effect is PLAUSIBLE (not run).
- **Mechanism**: T10.outputs / LMC-ID-011
- **Game**: all
- **Description**: Vortex deploys hardlinks or copies into `Data`. The import makes the staging folders roots, but `Data` stays the never-disabled unmanaged root and still holds every deployed file. Disabling a staged root removes only its duplicate tier, so the same loose files (scripts included) stay served, while the report says they "leave the session".
- **Impact**: LMC-ID-011's root half has no effect on Vortex profiles.
- **Suggested Fix**: Note it at import, or exclude manifest-listed paths of disabled mods from the unmanaged tier.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
