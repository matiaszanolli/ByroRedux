# #7882 — MODS-2026-12-07-D2-01: Preflight does not say when a menu or font replacement is one the engine never reads

Labels: low, legacy-compat, bug

**Source**: `docs/audits/AUDIT_MODS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs` (`report_lines`, `explained_mechanisms`); `assets/legacy_mod_compat/mechanisms.toml` (U1, U3, U5)
- **History**: Residual of #7613 (closed with this part not done; its last comment says no follow-up was filed)
- **Mechanism**: U1, U3, U5
- **Game**: skyrim, fo4 (U1, U5); oblivion, fo3, fnv (U3)
- **Description**: The catalog reasons now state the limit: only menus the engine opens run a replacement, U3 says an unopened menu XML "gets no diagnostic yet", and FO4 text-field font classes are unmapped. Preflight does not check a file against the menu registry, and it prints catalog reasons only for rows that are not D1.
- **Evidence**: `explained_mechanisms` filters on `disposition_for(game) != "D1"`. A `menus/**/*.xml` or `interface/**/*.swf` file for an unopened menu prints as `D1 (unmeasured)` with no further line.
- **Impact**: A user cannot learn from preflight that an installed UI mod will have no effect. The "unmeasured" label (#7632) and the catalog text reduce this from the MEDIUM of the original finding.
- **Related**: #7613, #7042, #6668
- **Suggested Fix**: Check each classified menu file against the menu documents and surfaces the engine opens, and list the others under "not loaded" as preflight already does for unpaired archives.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
