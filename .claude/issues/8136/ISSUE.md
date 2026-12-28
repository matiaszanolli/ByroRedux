# #8136 — MODS-2026-12-28-D3-01: ObScript load-order queries fold plugin names with ASCII rules against Unicode-folded names

Labels: low,legacy-compat,scripting,bug

- **Severity**: LOW
- **Dimension**: Handoffs (load order to script VM)
- **Location**: `crates/sdk/src/virtual_legacy_index.rs` (its local `plugin_key`)
- **Status**: Regression of #7640 (introduced by `e7ae0d915`)
- **Mechanism**: S4 load-order queries (LMC-ID-009, -005) · **Game**: Oblivion, FO3, FNV
- **Description**: The local `plugin_key` uses `to_ascii_lowercase`, although its doc says it matches `byroredux_core::form_id::plugin_key`, which uses `to_lowercase`. The stored names are already Unicode-folded.
- **Impact**: For `Éclairage.esp`, `IsModLoaded` with the file's exact spelling answers false and `GetModIndex` answers 255. Non-ASCII names only; a cp1252 script source may already fail earlier in the lossy decode.
- **Suggested Fix**: Delete the local function, use the core one, add a non-ASCII test.

Report: `docs/audits/AUDIT_MODS_2026-12-28.md` (audited at f73e48e36). Static finding, not reproduced at runtime.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
