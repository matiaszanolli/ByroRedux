# #7610: MODS-D2-14: S5 and U2 say "served" for libraries and games that have no service

Labels: medium, legacy-compat, documentation, doc-rot

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

No po3/ConsoleUtil/UIExtensions code in crates, byroredux/src or tools; replica matcher gives po3 DLL = S5 D4 and mcm/config on FNV/Oblivion = U2 D4; mcm-host.md says New Vegas' MCM is designed, not built, and no GetMCMFloat-family code exists.

## Finding

- **Severity**: MEDIUM
- **Re-rated**: the first pass rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:394,573`; `docs/engine/mcm-host.md:285,582`; `byroredux/src/mcm_files.rs:118-173`
- **Mechanism**: S5, U2
- **Game**: skyrim, fo4, starfield (S5); oblivion, fo3, fnv, starfield (U2)
- **Status**: NEW (CONFIRMED)
- **Description**:
  - S5 names powerofthree's Papyrus Extender, ConsoleUtil and UIExtensions as "Served by engine-owned compatibility services", and `skse/plugins/po3_papyrusextender.dll` prints **S5 D4**. `rg -i 'po3|powerofthree|consoleutil|uiextensions'` over `crates/` and `byroredux/src` finds nothing. Their calls are also silent (MODS-D2-02).
  - U2 is D4 "Served by an engine-owned MCM host" on all six games, and its name includes "FNV MCM via UIO". `mcm-host.md` says "New Vegas' MCM (§5.3): designed, not built". No Oblivion, FO3 or Starfield front end exists; the built ones are SkyUI, MCM Helper and FO4 MCM. `mcm/config/**` on any game prints U2 D4.
- **Suggested Fix**: Split both rows per component and game, with D5 for what has no service.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
