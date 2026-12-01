# #7642: MODS-D2-08: Unclassified loose files are left out of the asset-conflict section

Labels: low, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

preflight.rs:330-332 adds a loose file to `sources` only when it classified to a mechanism (and is not .dll/.ini), while scan_archive adds every entry at :407; LMC-DX-001 requires every multiply claimed asset path.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:330-332` against `407`
- **Mechanism**: A1
- **Game**: all, mostly fo4 and starfield
- **Status**: NEW (CONFIRMED)
- **Description**: A loose file enters `sources` only if it classified to a mechanism, while every archive entry enters. FO4 `materials/**/*.bgsm|bgem`, `.tri`, and Starfield `geometries/**` or `.mat` have no pattern. A loose one that shadows another root's archive or loose copy is never listed. LMC-DX-001 requires every multiply claimed path.
- **Suggested Fix**: Decide conflict membership by being a loose-indexed asset path, not by catalog classification.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
