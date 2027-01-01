# REN-2026-12-31-D8-01: The embedded fire passes use different fade widths

[GitHub issue #8192](https://github.com/matiaszanolli/ByroRedux/issues/8192) · medium, renderer, bug, shaders

**Scope** Committed in `7a48bd724` and reproduced at `b0debaa2a`.

The shared `LOCAL_GRID_FADE_CELLS` changed from 8 to 16. Only the composite module was regenerated. The embedded injector still removes the coarse share over eight cells.

**Location** `crates/renderer/shaders/include/local_grid_params.glsl` (`localBoxFade`), `crates/renderer/shaders/volumetrics_inject.comp` (`main`, `keep`), `crates/renderer/shaders/composite.frag` (`localFireMarch`), `crates/renderer/src/vulkan/volumetrics.rs` (`VOLUMETRICS_INJECT_COMP_SPV`)

## Evidence

Substituting only the baseline generated header reproduced the embedded injector byte for byte (SHA-256 prefix `423307159a51`). The HEAD build yields `efe91e336cd2`. In the disassembly `localBoxFade` multiplies cell width by 8 in the embedded module and 16 in the rebuild. Composite uses 16. At depth eight cells, the coarse weight is 1 − smoothstep(0, 8, 8) = 0 and the local weight is smoothstep(0, 16, 8) = 0.5. Matching widths give 0.5 each.

## Impact

Equal input fields at that position contribute only half the intended extinction and scattering weight. The separate local emission scale of 0.5 is intentional. The weight calculation alone does not predict pixel brightness or prove a visible seam.

## Suggested fix

Regenerate the injector from the current header and check the full artifact set. Compare gas crossing a box face at a fixed pose and simulation step.

**Related** #6533 and the fire handoff design (`docs/engine/fire-volumetrics-plan.md`). This mismatch is independent of the pre-existing sky artifact and earlier reports of flat box faces.

## Completeness Checks
- [ ] **SIBLING** Rebuild both fade consumers with the shared header.
- [ ] **TESTS** Check the embedded weights at 0, 8 and 16 cells and run the shader artifact check.

Source audit `docs/audits/AUDIT_RENDERER_2026-12-31.md` · REN-2026-12-31-D8-01 · Volumetrics
