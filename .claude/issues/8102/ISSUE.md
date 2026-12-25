# #8102 — REN-2026-12-24-D3-01: The update pass's set 1 stage flags are a hand list with no reflection test

**Labels**: low,renderer,vulkan,test-gap,bug

- **Severity**: LOW (test gap; correct today)
- **Dimension**: 3
- **Location**: `crates/renderer/src/vulkan/scene_buffer/buffers.rs` (`PATH_WALK_BINDINGS`)
- **Status**: NEW
- **Description**: Set 2 and the resolve set are reflected against SPIR-V; set 1 is not checked against `radiance_cache_update.comp.spv`.
- **Impact**: A new binding reached by the shared walk fails only at pipeline creation or validation.
- **Suggested Fix**: Reflect the update SPIR-V and assert each used set 1 binding has `COMPUTE`.

From `docs/audits/AUDIT_RENDERER_2026-12-24.md`, audited at `54a74f89a`. Static reading only unless the evidence says otherwise.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (GLSL/Rust mirrors, sibling passes and parsers)
- [ ] **TESTS**: A regression test pins this specific fix
