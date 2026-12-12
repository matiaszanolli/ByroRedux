# #8029: INC-02: SVGF writes indirect light through mismatched image formats

Labels: high, renderer, shaders, vulkan, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-02.

- **Severity**: HIGH
- **Dimension**: renderer
- **Location**: `crates/renderer/shaders/svgf_temporal.comp.spv`, `crates/renderer/shaders/svgf_atrous.comp:53`, `crates/renderer/src/vulkan/svgf.rs:131-149`
- **Status**: NEW; #8014 (open) is not fixed by these commits
- **Changed in**: 3bb9f9f60, d5e77e983
- **Description**: `INDIRECT_HIST_FORMAT` became `R16G16B16A16_SFLOAT`. The temporal GLSL was edited but its SPIR-V was not rebuilt. `svgf_atrous.comp` was not edited, and its ping-pong images are created with the same constant.
- **Evidence**: `spirv-dis` shows `R11fG11fB10f` in the committed temporal module; `svgf_atrous.comp:53` declares `r11f_g11f_b10f`. A lavapipe run with the validation layer (worktree build) reports the mismatch at `vkCmdDispatch` for both `outIndirect` (binding 6) and `outColor` (binding 4): "will produce undefined values to the whole image". It is a warning, so CI's error-only filter would not fail on it.
- **Impact**: both passes write storage images whose SPIR-V format does not match the view, so the written values are undefined by the Vulkan spec. The claimed ~17% darkening fix never reaches the GPU. `SVGF_BYTES_PER_PIXEL` still bills the à-trous images at 4 B (they are 8 B), so the VRAM budget is 16 B/px low (33 MB at 1080p, 133 MB at 4K), and `memory-budget.md:974` and the `svgf.rs` module doc still name the old format.
- **Suggested Fix**: either revert the format and solve #8014 again, or declare `rgba16f` in both shaders, rebuild both `.spv`, and correct the byte count and docs.

## Notes
- Related: #8014.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
