# #8135 — MODS-2026-12-28-D2-02: The T3 catalog reasons describe a ceiling and a failure that no longer exist

Labels: low,legacy-compat,documentation,doc-rot

- **Severity**: LOW
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `assets/legacy_mod_compat/mechanisms.toml` (T3.plugin, T3.necessity); the generated table in `docs/prd/legacy-mod-compatibility.md`
- **Status**: NEW (same commit as D1-01)
- **Mechanism**: T3.plugin, T3.necessity · **Game**: all
- **Description**: The text gives 252 regular plugins, `0xFC` as the alias-owner range, and says the next plugin stops the fold with an error. The code allows 254, aliases use `0xFF`, and the load continues.
- **Impact**: Preflight's "why these are not D1" states a safe failure where D1-01 is silent corruption.
- **Suggested Fix**: Rewrite both reasons with the D1-01 decision and regenerate the PRD table.

Related: #7612 (closed) corrected this text once; `e7ae0d915` has made it stale again.

Report: `docs/audits/AUDIT_MODS_2026-12-28.md` (audited at f73e48e36). Static finding, not reproduced at runtime.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
