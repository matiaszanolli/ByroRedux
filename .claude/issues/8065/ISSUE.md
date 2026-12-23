# #8065: TD2-2026-12-23-03: two byte-identical Rust copies of the shader's `alphaComparePass` in the bin

Labels: low, shaders, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/cell_loader/spawn/alpha_cutout.rs:50` (`alpha_test_passes`) and `byroredux/src/cornell/mitsuba_export.rs:715` (`alpha_compare_pass`); the GLSL is `crates/renderer/shaders/include/alpha_compare.glsl`
- **Status**: NEW
- **Age**: mitsuba copy 316be73db (2026-11-02); alpha_cutout copy 48087b313 (2026-12-22)
- **Effort**: trivial
- **Description**: Both functions are the same 13 lines (the `threshold <= 0 || func == 0` shortcut, then the six compare arms with the `1/255` tolerance arms for EQUAL and NOTEQUAL, then `_ => false`); the function-body hash is identical. Each doc comment says the shader is the one definition and the arms must be "kept in step" with it, so a change to the shader now has three places to follow. The newer copy cites `alpha_compare.glsl`, the older `include/ray_hit.glsl`.
- **Suggested Fix**: one `pub(crate) fn alpha_test_passes(alpha, threshold, func) -> bool` in `byroredux/src/helpers.rs` (beside `lerp_f32`), or in core's material component module if the renderer should share it; both call sites and `mitsuba_export.rs:1281`'s test move to it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
