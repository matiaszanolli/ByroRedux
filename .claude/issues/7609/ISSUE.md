# #7609: MODS-D2-13: N7, N8 and T8 claim engine services or routes that have no code

Labels: medium, legacy-compat, documentation, doc-rot

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

No consumer of DAR/OAR folders and no head-override table anywhere at HEAD; host.wit has no file or content-read interface (content-catalog serves plugins and records only) and no SEC-018 implementation exists. The catalog header says `disposition` is the current one.

## Finding

- **Severity**: MEDIUM
- **Re-rated**: the first pass rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:526,538,759`; `crates/mod-runtime/wit/host.wit`
- **Mechanism**: N7, N8, T8
- **Game**: skyrim (N7); oblivion (N8); all (T8)
- **Status**: NEW (CONFIRMED; the builds are #6674 and #6675, all boxes unchecked)
- **Description**:
  - N7: "Read natively by the engine (engine-native service), no DLL". Searching `_CustomConditions`, `OpenAnimationReplacer` and `DynamicAnimationReplacer` finds no consumer.
  - N8: "Replaced by a profile-level override table keyed by stable form identity". No such table exists.
  - T8: "Readable by a ported extension through scoped content read (SEC-018)". The WIT has no file or content-read interface (`content-catalog` serves plugins and records).
- **Impact**: An OAR or DAR animation mod is shown "N7 D4" under a name ending in "conventions" with nothing saying it is unsupported, and the catalog says it is served.
- **Suggested Fix**: Make N7 and N8 D5 (target D4). Reword T8 as a planned route.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
