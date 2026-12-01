# #7612: MODS-D2-16: T3 says there is no slot ceiling, but the load fails at the 253rd full plugin

Labels: medium, legacy-compat, documentation, doc-rot

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

load_order.rs allocate_global_slot caps regular slots at 0xFB (252), light at 4096 and medium at 256; commands/plugins.rs:172 runs that fold and propagates the error; mechanisms.toml T3 rows claim no ceiling / not needed. #6670 leaves LMC-ID-004 unchecked pending an owner decision, which tracks the feature, not the claim.

## Finding

- **Severity**: MEDIUM
- **Re-rated**: the first pass rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification (audit)**: **Reproduced** in the release engine: 252 full plugins load; 253 exit with `Load order exceeds the 252 regular-plugin slot limit`.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/cell_loader/load_order.rs:1251-1306`; `mechanisms.toml:668,679`
- **Mechanism**: T3.plugin, T3.necessity
- **Game**: all six
- **Status**: NEW as a claim defect (CONFIRMED; LMC-ID-004 is unchecked in #6670)
- **Description**: T3.plugin says "there is no slot ceiling in the design". T3.necessity is D2 "Plugin-count workarounds are not needed", citing LMC-ID-004. `allocate_global_slot` stops regular slots at `0xFB`, so 252 plugins load and the next returns "Load order exceeds the … regular-plugin slot limit". `allocate_global_slot_partitions_medium_light_and_regular` pins this, and the code comment notes it is below the originals' limit. Light plugins stop at 4,096 and medium at 256. `--preflight` runs the same fold through the plugin report, so such a profile gets an error.
- **Impact**: A large list that relies on merging needs it as much as before, or slightly more.
- **Suggested Fix**: Make T3.necessity D5 (target D2) and correct the T3.plugin reason until ID-004 is built.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
