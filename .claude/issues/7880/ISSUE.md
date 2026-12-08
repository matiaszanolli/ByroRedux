# #7880 — GP-D1-2026-12-07-01: Crafting module docs still say Fallout 4 recipes and armor weight edits are not modelled

Labels: low, gameplay, inventory, game:fo4, documentation, doc-rot

**Source**: `docs/audits/AUDIT_GAMEPLAY_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 1 (inventory and equipment model)
- **Location**: `byroredux/src/crafting.rs:39-40`; `byroredux/src/crafting/modify.rs:15-17`
- **Trigger**: none (documentation).
- **Description**: `crafting.rs` says Fallout 4's component-based `COBJ` (`FVPA`) "reads as no ingredients and so offers nothing". `parse_cobj` now decodes `FVPA` (`crates/plugin/src/esm/records/misc/equipment.rs:468`) and the recipe catalog turns those rows into ingredients. `modify.rs` lists an armor's weight among the properties not modelled, while `armor_weight` in the same file models it (6b689accf, #7658) and `inventory/catalog.rs` consumes it.
- **Evidence**: the two doc comments against `crafting.rs:369-389` and `modify.rs:70-81`.
- **Impact**: A reader would treat shipped behaviour as a declared gap, and an audit could skip it on that basis.
- **Related**: #7658. The module's first line also names only Skyrim `COBJ`.
- **Suggested Fix**: Rewrite both "Not modelled" sentences to match what shipped.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
