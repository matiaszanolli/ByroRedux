# #8074: TD3-2026-12-23-04: In-range `triangle.frag` line references now point at unrelated code (the out-of-range guard cannot see them)

Labels: low, renderer, shaders, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/shadow-pipeline-tradeoffs.md:21,91` (`triangle.frag:2225`, `:2221` and `#L2225` / `#L2221` anchors); `crates/core/src/ecs/components/material.rs:1367` (`triangle.frag:2652`); `crates/renderer/src/shader_constants_data.rs:277-279` (`triangle.frag:1092,1723,2712`, `:2037`, `:2025`); `docs/engine/radiance-cache.md:13` (`triangle.frag` L1140/L4912 for the `rtLOD < RT_LOD_GI` gate)
- **Status**: NEW
- **Age**: `shadow-pipeline-tradeoffs.md` last touched ea979a6f7 (2026-11-18); `triangle.frag` has grown to 5 440 lines since
- **Effort**: trivial
- **Description**: `RESERVOIR_W_CLAMP` is at `triangle.frag:3604`, not 2225; line 2652 is a "Fallback-texture detection" comment, the `roughness < 0.6` gate is at `:3238/:3257`; `REFRACT_MAX_REACH` is at `:2589`, not 2037; line 1140 is `float rtLodScale = ...` and 4912 is an `#endif`, and `RT_LOD_GI` no longer exists in the fragment shader (`shader_contract_tests.rs:4621` asserts its removal, RCG-COV-002), so the `radiance-cache.md` §1 sentence cites line numbers for a gate that is deleted. `stale_line_references.rs` only fails a line past the end of the file, so these pass.
- **Evidence**: `grep -n "RESERVOIR_W_CLAMP\|REFRACT_MAX_REACH" crates/renderer/shaders/triangle.frag`; `sed -n 2225p`, `sed -n 2652p`.
- **Impact**: The doc's "Where:" anchors send a reader to the wrong shader lines; the remedy the repo already prescribes (name the symbol) was not applied.
- **Suggested Fix**: Replace each line number with the symbol name and file; in `radiance-cache.md` §1 say the gate was removed by RCG-COV-002.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
