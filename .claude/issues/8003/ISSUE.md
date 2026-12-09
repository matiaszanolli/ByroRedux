# #8003: TD8-2026-12-09-03: `TextureRegistry::recreate_descriptor_sets` still takes the dead `_new_swapchain_image_count`

Labels: low, renderer, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (`_`-prefixed param that survived a refactor)
- **Location**: `crates/renderer/src/texture_registry/descriptors.rs:437-442`; sole caller `crates/renderer/src/vulkan/context/resize.rs:464-468`
- **Status**: NEW (sibling of closed #6396, which removed five such parameters and did not list this one)
- **Age**: introduced as `_new_swapchain_image_count` in 4d5569fac (2026-04-09), moved by f3cc4499c (Fix #7916, 2026-12-08)
- **Effort**: trivial
- **Description**: The body never reads the parameter: pool sizes come from `bindless_pool_sizes(self.max_textures)`, and the set
  count is `MAX_FRAMES_IN_FLIGHT`-derived. The caller computes `self.swapchain.state.images.len() as u32` for it, and its comment
  still says "new swapchain image count".
- **Evidence**: `grep -rn "recreate_descriptor_sets(" crates byroredux`: the definition, the one caller, and a source-scan test
  (`texture_registry_tests.rs:817`) that searches for the text `pub fn recreate_descriptor_sets(` only, not the parameter list.
- **Impact**: A caller reads the signature as "the registry resizes with the swapchain". It does not.
- **Suggested Fix**: Delete the parameter and the caller's argument, and fix the caller's comment.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
