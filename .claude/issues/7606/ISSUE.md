# #7606: MODS-D2-10: The report never says why a mechanism is D2, D3, D4 or D5

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

mod_catalog.rs RawMechanism has no reason field and preflight.rs report_lines/report_json emit only id, disposition, name, count and examples; no replacement or tracker field is printed. The PRD DX-001 note declares only 'redundancy against the built-in fix catalog' (the D2 replacement list) as not yet built.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `crates/plugin/src/mod_catalog.rs:33-47` (`reason` is not deserialized); `byroredux/src/preflight.rs:496-499,623-633,681-684`
- **Mechanism**: every non-D1 row (LMC-CLS-004, PRD §3 "Reported as")
- **Game**: all
- **Status**: NEW (CONFIRMED; related unchecked boxes in #6671 and #6673 cover activation behaviour, notes and N2 replacements)
- **Description**: Text and JSON give only the id, disposition code, mechanism name, count and examples. They give no reason, replacement, service name, porting guide or tracking id. PRD §3 specifies "redundant: replaced by …", "not applicable: <reason>", "requires port: <guide>" and "unsupported: <reason>, tracked <id>". "Ignored with a note" (A4, R11) has no note. Activation itself continues, because the preflight is read-only and runs after activation.
- **Suggested Fix**: Load `reason` (and a per-game reason or tracker) into `Mechanism` and print it for non-D1 rows.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
