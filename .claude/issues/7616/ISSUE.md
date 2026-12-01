# #7616: MODS-D2-23: Some D1 rows have no consumer or were never attempted

Labels: medium, legacy-compat, documentation, doc-rot

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

No honoured-INI table or mod-INI-to-registry import exists (game_ini.rs reads only the install's default INI for a few keys); T12's own reason says 'not attempted'; nothing reads dyndolod_data. T7.registered and T12 have no patterns, so only the A10 line shows in preflight. LMC-SET-001 boxes in #6671/#6669 track the table, not the D1 claim.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:736,827,300`
- **Mechanism**: T7.registered, T12, A10.assets
- **Game**: all (T7, T12); skyrim, fo4 (A10)
- **Status**: NEW (CONFIRMED; the honoured table is an unchecked LMC-SET-001 box in #6671)
- **Description**:
  - T7.registered is D1 "An honoured key maps to a registry entry". There is no honoured-INI table or INI-to-registry import; its own `verify` item is the table.
  - T12 is D1 although its reason says "not attempted".
  - A10 files `skse/plugins/dyndolod_data/**` as D1, but only the never-loaded DynDOLOD DLL and its scripts would use that data, and no engine code reads it.
- **Impact**: These inflate PRD §8 mechanism coverage (D1 over applicable).
- **Suggested Fix**: Make them D5 (target D1), and move `dyndolod_data` to the D2 DLL row.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
