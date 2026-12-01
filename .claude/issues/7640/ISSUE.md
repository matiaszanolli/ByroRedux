# #7640: MODS-D1-12: Two script-facing plugin-name lookups still use ASCII-only folding

Labels: low, legacy-compat, bug, game:skyrim, game:fo4

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

ContentCatalog::find (used by GetModByName via plugin_index, and directly by IsPluginInstalled) uses eq_ignore_ascii_case, the VM's GetFormFromFile uses PluginId::from_filename, and McmHelperStore folds pluginRequirements with to_ascii_lowercase.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / identity
- **Location**: `crates/sdk/src/content.rs:234-238` (`ContentCatalog::find`); `crates/scripting/src/mcm/helper.rs:136, 190, 390`
- **Status**: NEW
- **Mechanism**: LMC-ID-009
- **Game**: Skyrim, FO4
- **Description**: `GetModByName` and `IsPluginInstalled` go through `plugin_index` to `find`, which uses `eq_ignore_ascii_case`. `GetFormFromFile` uses `PluginId::from_filename` (Unicode fold, basename). For `Ünï.esp` queried as `ünï.esp`, the first says absent and the second resolves the form. Neither lookup strips a path. MCM Helper's `pluginRequirements` has the same ASCII fold.
- **Impact**: Non-ASCII names only.
- **Suggested Fix**: Compare `plugin_key` on both sides.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
