# #7615: MODS-D2-22: T4.necessity says forced REFR-first covers precombine repair, but there is no override check

Labels: medium, legacy-compat, bug, game:fo4

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

precombined.rs effective_absorbed_refs suppresses every XCRI ref whose bake drew, gated only on the winning CELL's precombine hashes; merge_cell_override takes XCRI from the winning CELL as parsed and nothing inspects which plugins override the REFRs, contrary to LMC-REC-012 and the T4.necessity reason. No phase issue box names REC-012. Visible effect not run.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:701`; `byroredux/src/cell_loader/precombined.rs:124-137,191-235`; `crates/plugin/src/esm/cell/index.rs:405-466`
- **Mechanism**: T4.necessity
- **Game**: fo4
- **Status**: NEW (CONFIRMED that no check exists. The visible effect needs a FO4 run)
- **Description**: LMC-REC-012 requires that when any plugin overrides a cell's references, the cell renders from placed references. The only gate on precombines is whether the winning CELL record has `precombined_mesh_hashes`, and XCRI-absorbed refs are suppressed whenever their bake draws. Nothing compares the plugins that override REFRs against the bake. A mod that moves, disables or deletes an absorbed ref while its CELL record keeps XCRI would still show the baked object. The reason "Forced REFR-first on override covers the case" is false. T4.data's fallback when a bake is absent is real. No phase issue box names REC-012.
- **Suggested Fix**: Implement the override test, or make T4.necessity D5 (target D2).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
