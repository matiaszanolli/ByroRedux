# #7854 — RT-6: All five telemetry baselines predate intended behaviour changes

Labels: medium, renderer, bug, test-gap

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: MEDIUM
- **Dimension**: Telemetry baseline
- **Location**: `.claude/audit-baselines/runtime/`
- **Game / Cell**: all five, baseline cells
- **Baseline / Current**: regenerated 10-28 / table above
- **Description**: `entities_total` is outside ±2% on every game; FO3 and FO4 draws and FO4 lights fell sharply.
- **Evidence**: `entities_total` = "Scene ready" count plus the XCT-LOC-005 logical identities (`7af55a0df`), residual 0 on all five: 6923+2014, 1727+1226, 967+1670, 9336+1100, 10389+506. FO3 and FO4 drops: `bf0c70bfb` applies the enable-parent table before interior expansion (737 and 561 references withheld). Skyrim `skin_copy_bytes` 156672 to 7936: #7675. Skyrim's scene count also moved 9775 (10-31) to 9336, which is **not attributed**.
- **Impact**: The telemetry diff cannot detect a new regression until regenerated. Logical identities (up to 63% of the Oblivion total) also dilute the ±2% band.
- **Related**: none
- **Suggested Fix**: Attribute the Skyrim delta, then regenerate. Gate scene entities and logical identities as separate rows.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
