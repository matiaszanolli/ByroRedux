# #7639: MODS-D1-11: A UTF-8 BOM is not stripped from `plugins.txt`, `loadorder.txt`, `.ccc` or `modlist.txt`

Labels: low, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

parse_plugin_list and parse_modlist feed decode_entry output (which keeps U+FEFF; str::trim does not remove it) straight into the '#', '*', '+' tests. Upstream libloadorder c9ea87f9ce mutable.rs does decode without BOM handling, as the finding says.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / load-order import
- **Location**: `crates/plugin/src/load_order_import.rs:153-201`
- **Status**: NEW (the INI half was handled by closed #7498)
- **Mechanism**: A3 / T10.outputs
- **Game**: all
- **Description**: `decode_entry` keeps U+FEFF and `trim` does not remove it. A BOM before `*Mod.esp` defeats `strip_prefix('*')`, so on asterisk games the first plugin is only counted in "N inactive plugin(s) left out". Before a `#` header it becomes a phantom entry. libloadorder at the cited commit decodes `plugins.txt` "without_bom_handling" too, so this is robustness rather than a departure from the cited tool. The game's own behaviour was not verified. The observed effect is an unnamed drop.
- **Suggested Fix**: Strip a leading BOM in both parsers.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
