# #7876 — ESM-2026-12-07-D5-03: `REFR XTNM` is the teleport message box, but it is decoded as a land texture override

Labels: low, esm-plugin, bug

**Source**: `docs/audits/AUDIT_ESM_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: CELL/WRLD Walkers
- **Record / Sub-record**: `REFR` / `XTNM`
- **Location**: `crates/plugin/src/esm/cell/walkers.rs:833-840`; `crates/plugin/src/esm/cell/placed_ref.rs:148`; consumer `byroredux/src/cell_loader/refr.rs:555`; `docs/engine/esm-records.md:315`
- **History**: NEW (present since #584; the neighbouring `XATO` arm was touched in this window)
- **Description**: xEdit defines `XTNM` as a `MESG` reference: "Teleport Message Box" (`wbDefinitionsTES5.pas:9725`), "Teleport Loc Name" (`wbDefinitionsFO4.pas:11562`), "Teleport Name" (`wbDefinitionsSF1.pas:8768`). The parser stores it as `land_texture_ref`, a TXST override.
- **Evidence**: `Fallout4.esm` has 42 `XTNM` and `Skyrim.esm` 30, and every target is a `MESG`. `XATO` and `XTXR`, the other two inputs of the same overlay, have no occurrence in either; xEdit defines no `XTXR`, and `XATO` only for FNV, as an activation prompt string.
- **Impact**: inert. `texture_sets.get` misses for a `MESG` id, so an empty overlay is built and nothing changes on screen. The door's authored location name is lost, and the comments and docs describe a field that does not exist.
- **Related**: #1887, #4242 (closed)
- **Suggested Fix**: stop feeding `XTNM` into the texture overlay (rename it to a teleport-message field if the prompt will use it) and correct the comments and `esm-records.md`. Check the `XATO` / `XTXR` arms against raw data in the same change.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
