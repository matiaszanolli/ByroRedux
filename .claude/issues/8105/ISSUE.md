# #8105 — REN-2026-12-24-D7-02: `svgf.rs` comments still describe the R11G11B10 history

**Labels**: low,renderer,doc-rot,documentation

- **Severity**: LOW
- **Dimension**: 7 (doc drift)
- **Location**: `crates/renderer/src/vulkan/svgf.rs` (module doc, binding table, `INDIRECT_HIST_FORMAT` doc)
- **Status**: NEW
- **Description**: The comments name `B10G11R11` / `r11f_g11f_b10f` above an RGBA16F constant.
- **Impact**: The next reader may revert the format.
- **Suggested Fix**: Update with D7-01.

From `docs/audits/AUDIT_RENDERER_2026-12-24.md`, audited at `54a74f89a`. Static reading only unless the evidence says otherwise.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (GLSL/Rust mirrors, sibling passes and parsers)
