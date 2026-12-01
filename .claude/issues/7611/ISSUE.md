# #7611: MODS-D2-15: N2, T1 and N1.facilities are catalogued as redundant (D2) although their replacements are not built

Labels: medium, legacy-compat, documentation, doc-rot

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

builtin-fixes.md is PROPOSED with nothing built and there is no patch-skip or stand-in code. But N1.facilities and T1 have no paths/game_dir_paths/ini_keys, so preflight never emits either; only N2 has patterns. Coverage numbers match coverage_counts_are_the_published_ones.

### Correction (this overrides the finding text below where they differ)

Of the three rows only N2 reaches the preflight report (its engine-fix DLL paths print `N2 D2`). `N1.facilities` and `T1` have no patterns, so the preflight never prints them: their claims live only in `mechanisms.toml` and the generated PRD section 3.1 table (an extender loader prints `N1.binary D3`, and an unofficial patch prints `R1 D1`). PRD section 3 defines D2 as covering an engine defect Redux does not have, so some listed fix plugins (for example pure crash or memory fixes) may need no re-derivation; the false part is N2's reason that each fix is re-derived into a built-in fix catalog that does not exist. The unchecked LMC-FIX-001 and LMC-EXT-002 boxes in #6673 track building these.

## Finding

- **Severity**: MEDIUM
- **Re-rated**: the first pass rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:465,635,442`; `docs/engine/builtin-fixes.md:3`
- **Mechanism**: N2, T1, N1.facilities
- **Game**: all six
- **Status**: NEW (CONFIRMED; the build is #6673, every box unchecked)
- **Description**:
  - N2: "Each fix is re-derived into the built-in fix catalog". The design says "PROPOSED … none of it is built yet". The engine-fix DLLs print **N2 D2**, with no replaced or pending entries (LMC-EXT-002).
  - T1: "A known patch is not loaded; the engine stands in for dependents". No skip or stand-in code exists, so an unofficial patch loads like any plugin. T1 has no patterns, so preflight calls YUP or USSEP R1 D1 and never mentions T1. The catalog and the generated PRD table still state the behaviour.
  - N1.facilities: D2 "nothing of the binary is needed". Measured facility coverage is skse64 99/804, f4se 22/227, xnvse 4/565, obse 5/644 (`coverage_counts_are_the_published_ones`), and the ObScript VM runs none generally.
- **Impact**: Users are told to drop fix plugins and extenders whose behaviour the engine does not supply.
- **Suggested Fix**: Make N2 D5 (target D2) until fixes exist, mark T1 as not yet the current disposition, and give N1.facilities a disposition that defers to S4.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
