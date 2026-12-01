# #7607: MODS-D2-11: A3 says archive-list INI semantics are imported and reproduced; nothing reads them

Labels: medium, legacy-compat, documentation, doc-rot

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

git grep finds the INI list keys only in the catalog, generated PRD table and PRD text; load_order_import.rs uses .ccc only as a plugin list and game_ini.rs reads no archive list. preflight.rs:499 prints the mechanism name, not its reason.

### Correction (this overrides the finding text below where they differ)

One detail is wrong. The preflight does not print the reason "Order semantics are imported into the profile and reproduced by profile order" (it prints no reasons at all, see MODS-D2-10). For a mod INI key `[Archive] sResourceArchiveList2` the line is `A3 D1 Archive list order (sResourceArchiveList, sArchiveList, .ccc): ...`, which still counts as D1 "works". The quoted sentence is the catalog row's `reason`, repeated in the generated PRD section 3.1 table. The `.ccc` plugin list is imported; the INI archive lists are not. LMC-AST-003 is still unchecked in #6671.

## Finding

- **Severity**: MEDIUM
- **Re-rated**: the first pass rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:189`; `crates/plugin/src/load_order_import.rs`
- **Mechanism**: A3
- **Game**: all six
- **Status**: NEW (CONFIRMED; LMC-AST-003 is unchecked in #6671)
- **Description**: `rg -i 'sresourcearchivelist|sarchivelist'` finds the strings only in the catalog. The importer uses `.ccc` only as a plugin list. `ini_keys` makes a mod's plugin INI key `[Archive] sResourceArchiveList2` print **A3 D1** "Order semantics are imported into the profile and reproduced by profile order".
- **Impact**: An archive loaded only through that key never opens, and its content is missing, while the preflight reports that it works. The same report says the archive "does not open" and still counts it A2 D1.
- **Suggested Fix**: Make A3 D5 (target D1) until the import exists.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
