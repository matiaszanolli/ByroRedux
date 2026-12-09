# #8004: TD8-2026-12-09-04: `TaaPipeline::output_view` and `BloomPipeline::output_view` have no caller

Labels: low, renderer, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (zero-caller `pub fn` in a library crate)
- **Location**: `crates/renderer/src/vulkan/taa.rs:507`, `crates/renderer/src/vulkan/bloom.rs:762`
- **Status**: NEW
- **Age**: bloom's since 33f48b56e (2026-05-09); taa's doc was rewritten for the presentation tap in 33d6a18ec (2026-07-23)
- **Effort**: trivial
- **Description**: Both return one frame's output `vk::ImageView`. Consumers use the plural `output_views()` (resize.rs:1112,
  1371) and, for TAA, `output_image(frame)`. rustc does not report unused `pub` items in a library, so they stay.
- **Evidence**: `grep -rnw output_view crates byroredux tools --include='*.rs'` returns the two definitions and one doc line
  (`bloom.rs:555`) only. No test calls either.
- **Impact**: Two dead accessors, one with a doc that argues for a consumer ("the upscale/presentation tap") that now uses a
  different call.
- **Suggested Fix**: Delete both; reword `bloom.rs:555` to name `output_views()`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
