# #7649: MODS-D4-12: README says the MCM host "runs SkyUI, MCM Helper and Fallout 4 MCM menus"; no real mod has been run

Labels: low, legacy-compat, documentation, doc-rot, game:skyrim, game:fo4

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD README.md says the MCM host 'runs SkyUI, MCM Helper and Fallout 4 MCM menus' unqualified, while ROADMAP M46, feature-matrix.md:203 and mcm-host.md all record no live run against a real mod. #7503 (closed) covered feature-matrix only.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Checked: README says the host runs SkyUI, MCM Helper and Fallout 4 MCM menus; `docs/feature-matrix.md:203` says there has been no live run against a real mod.
- **Dimension**: Conformance Corpus & Gates (published claim)
- **Location**: `README.md:44`
- **Status**: NEW
- **Description**: ROADMAP's M46 row says "No live run against a real MCM mod yet"; `docs/feature-matrix.md:203` says "no live run against a real mod yet"; `docs/engine/mcm-host.md` records "No live run" for each slice; sky-skyui and sky-mcm-helper are unmeasured corpus candidates. README states the capability with no qualifier.
- **Suggested Fix**: say the host is built for the three front ends and tested on generated scripts, not yet run against a real mod.
- **Mechanism**: U2. **Game**: Skyrim SE, FO4
- **Confidence**: high

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
