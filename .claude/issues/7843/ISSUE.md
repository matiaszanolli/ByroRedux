# #7843 — OBL-D4-2026-12-07-01: An interior flagged Has Water with no `XCLW` renders dry, although the omitted height means 0.0

Labels: medium, water, esm-plugin, legacy-compat, game:oblivion, bug

**Source**: `docs/audits/AUDIT_OBLIVION_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 4 (water data; mechanism `/audit-exterior`)
- **Location**: `byroredux/src/cell_loader/load.rs:648`, `byroredux/src/cell_loader/water.rs:119` (`interior_water_height`), the `CELL` walkers in `crates/plugin/src/esm/cell/` (the `DATA` Has Water bit is not kept)
- **History**: NEW. Residual of #397 (closed, "flooded Ayleid ruins render dry").
- **Description**: The engine spawns interior water only from an authored, non-zero `XCLW`, and never reads `CELL.DATA` bit `0x02`. UESP *Oblivion Mod:Mod File Format/CELL* documents `XCLW` as "Water height (if not 0.00)", so a flooded cell whose surface is at 0 omits the sub-record. This is also why the `interior_water_height` table finds no Oblivion `XCLW` equal to 0.0.
- **Evidence**: 20 `Oblivion.esm` interiors set Has Water and omit `XCLW`; `parse_esm` gives `water_height = None` for all of them. Every one places references below z = 0: `UndertowCavern02` 106 of 121 (down to -456), `QuickwaterCave02` 102 of 113, also `BravilWizardsGrotto`, `ImperialSewerSystemSW`, `OblivionRD004SubmergedTower` and `Welke02`.
- **Impact**: Flooded passages are dry: no surface, swimming or underwater audio.
- **Suggested Fix**: Keep the Has Water bit on `CellData` and, for an Oblivion interior that sets it with no `XCLW`, use height 0.0. The zero-height filter for Skyrim / FO4 stays as it is.

Other Dim 4 checks, no finding: placement and tree LOD censuses, LTEX and default land textures, child-worldspace LAND inheritance, sunlight dimmer, the `__MAX_Default_Light` gate and falloff pins. `m-exteriors.sh` was not run (suite rule); #7800 (soak `audio_active_sounds`) is open.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
