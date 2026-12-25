# #8098 — REN-2026-12-24-D6-01: The FO3/FNV "No Specular" texture-set flag never reaches any content

**Labels**: medium,renderer,esm-plugin,game:fnv,game:fo3,bug

- **Severity**: MEDIUM
- **Dimension**: 6 (Material translation consumption)
- **Location**: `crates/plugin/src/esm/cell/placed_decode.rs` (`b"XATR"` arm); `byroredux/src/cell_loader/refr.rs` (`build_refr_texture_overlay_over`); `byroredux/src/material_translate/core.rs` (`TEXSET_NO_SPECULAR`)
- **Status**: NEW (related: #7786, open)
- **Description**: The texture-set link is read from a REFR `XATR` sub-record. That sub-record does not occur in the data.
- **Evidence**: A record walk of every REFR / ACHR / ACRE / PGRE / PMIS in `FalloutNV.esm`, `Fallout3.esm`, the five FNV DLC masters scanned and the five FO3 DLC masters found zero `XATR` sub-records (none of those records is compressed). The reviewer also reports that the local xEdit FNV and FO3 definitions have no `XATR`.
- **Impact**: `texture_set_flags` is always 0, so the shader branch added for #7786 (`d271e8fb6`) is inert, and the comments assert a sub-record meaning with no source.
- **Suggested Fix**: Establish from xEdit how a TXST with DNAM bit 0 reaches a shape in FO3/FNV, and wire that or remove the `XATR` path. Fix D6-02 first or together.

From `docs/audits/AUDIT_RENDERER_2026-12-24.md`, audited at `54a74f89a`. Static reading only unless the evidence says otherwise.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (GLSL/Rust mirrors, sibling passes and parsers)
- [ ] **CANONICAL-BOUNDARY**: Per-game logic stays at the parser to `Material` boundary, not in the shader or renderer (see `/audit-nifal`)
- [ ] **TESTS**: A regression test pins this specific fix
