# #7999: TD7-2026-12-09-04: The window-pane through-ray reach is "four times" `WINDOW_CARD_PANE_DEPTH_BU`, written as a bare `4.0`

Labels: low, shaders, renderer, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/shaders/triangle.frag:1972`, `crates/renderer/src/shader_constants_data.rs:2429-2434`
- **Status**: NEW
- **Age**: 93c214510, 2026-12-08 (#7948)
- **Effort**: trivial
- **Description**: `WINDOW_CARD_PANE_DEPTH_BU` is the new shared pane-to-card distance (64 units). Its doc comment says the spawn-time card match (`byroredux/src/fog.rs:1448`) and "the pane's through-ray in `triangle.frag` (four times this, for oblique views)" both read it. The shader does the multiply with a bare `4.0`, so the ray reach exists only as prose in the constants file. The CPU match tolerance cannot follow it.
- **Evidence**: `-V, 4.0 * WINDOW_CARD_PANE_DEPTH_BU, fragInstanceIndex, behind);`
- **Impact**: If the oblique factor is retuned or the CPU tolerance widened, the two reaches drift apart: a card matched at spawn can fall outside the pane's ray. No test connects them.
- **Suggested Fix**: Add `WINDOW_CARD_RAY_REACH_BU = 4.0 * WINDOW_CARD_PANE_DEPTH_BU` as a shared define and use it in the shader.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
