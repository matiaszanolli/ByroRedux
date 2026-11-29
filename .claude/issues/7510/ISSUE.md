# #7510: TD3-2026-11-28-12: Comments name a renamed function, a replaced diagnostic and a closed deferral

https://github.com/matiaszanolli/ByroRedux/issues/7510
labels: low, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `byroredux/src/cell_loader/references/synth_child.rs:927`; `byroredux/src/boot/schedule/update/interaction_and_crime/container_loot.rs:24`; `byroredux/src/asset_provider/tests/archive_precedence.rs:3`; `byroredux/src/cell_loader/refr.rs:253-255`
- **Age**: 250a5ba67 (11-20), ae0a768f7 (11-23); the refr.rs text dates from 593ab134bc (08-13). **Effort**: trivial
- **Evidence**:
  - `inventory::theft_owner` (two sites): the function is `foreign_owner` (`inventory/loot.rs`).
  - "`count_shadowed_entries` (the shadow-count diagnostic) is exercised directly": the test of that name calls `ArchiveSet::count_shadowed`.
  - "`.mat` arm (`is_pbr`-only today, pending #2359 Phase 2)": #2359 is closed, and `asset_provider/material/merge.rs:290-387` forwards CDB roughness, metalness and opacity. The surrounding claim that the REFR path lacks the arm was not re-checked.
- **Suggested Fix**: Rename the references; restate the refr.rs parity gap against today's merge arm.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
