# #8103 — REN-2026-12-24-D5-02: A half-failed geometry build leaves RT on with scene sets naming retired buffers

**Labels**: low,renderer,memory,bug

- **Severity**: LOW (needs an allocation failure)
- **Dimension**: 5 / 4
- **Location**: `crates/renderer/src/mesh/geometry_ssbo.rs` (`build_geometry_ssbo`); `crates/renderer/src/vulkan/context/dispatch_skin_and_cluster.rs` (`geometry_dead`)
- **Status**: NEW (predates the delta)
- **Description**: The vertex buffer is published before the index buffer is created, and `geometry_dead` tests only the vertex buffer.
- **Impact**: If the index allocation fails in the reclaim arm, set bindings 8/9 keep destroyed handles. Scene meshes leave the TLAS then, so a fetch is unlikely.
- **Suggested Fix**: Test both buffers, or publish both only after both exist.

From `docs/audits/AUDIT_RENDERER_2026-12-24.md`, audited at `54a74f89a`. Static reading only unless the evidence says otherwise.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (GLSL/Rust mirrors, sibling passes and parsers)
- [ ] **DROP**: If Vulkan objects change, teardown is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
