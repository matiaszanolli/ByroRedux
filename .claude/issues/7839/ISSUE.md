# #7839 — NIFAL-2026-12-07-02: The legacy specular-mask pass overwrites canonical glass (and would overwrite a forced mirror) with roughness 0.45 to 0.85

Labels: medium, nifal, renderer, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_NIFAL_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: `d20818e7c` touched a cited file. The cited code was re-checked and the reported condition is still present; line numbers may have shifted.

- **Severity**: MEDIUM
- **Dimension**: Material
- **Tier Violated**: single-boundary
- **Game Affected**: FO3, FNV
- **Location**: `byroredux/src/legacy_mask.rs:240-258` (`bind_legacy_mask_maps` gate); `byroredux/src/material_dump.rs:33-52` (`material_route`); `byroredux/src/scene/mesh_entity.rs:204` (call site, `mirror_pane_forced` not passed); `crates/renderer/shaders/include/material_pbr.glsl`
- **Description**: The gate asks `material_route`, which re-runs the keyword classifier over the finished `Material` and never looks at `material_kind` or the mirror provenance. The classifier's words are glass, crystal, ice and gem; the glass classifier also accepts window, bottle, jar, vial, the mesh name and the window environment-mapping bit. A material promoted to glass by any of the latter is still reported `legacy_no_signal`, so the pass binds the derived maps. A bound map replaces the scalar in both the visible shader and traced hits. The sibling pass excludes these on purpose (`normal_alpha_spec_applies` requires `material_kind < 100`), and the #3905 pass is handed `mirror_pane_forced`; this one has neither guard.
- **Evidence**: Probe: **68** FNV and **111** FO3 shapes that translate to glass also pass the mask gate. 14 and 35 of them name glass in the texture path (whiskey bottles, `windowbank04broken`). The derivation's range is 0.45 to 0.85 for every texel, so none keeps glass roughness 0.10. In `triangle.frag`, `glassOpticalRoughness = clamp(roughness * blurFactor, 0.02, 0.95)` reads the mapped value. Mirror panes: the three per game that the probe found are all outside the route, so that half is latent.
- **Impact**: Clear bottles and panes refract as frosted glass and gain up to 0.30 metalness. The PRD's rule that only a material with no signal of its own changes (RLT-IBL-012 / 014) is not met for these, and `--material-dump` reports them as `legacy_mask_map`.
- **Related**: NIFAL-2026-12-07-01 (about half of the counted shapes are that finding's misclassified walls). PERF-2026-12-07-D7-01 covers the same function's main-thread read and is a separate matter.
- **Suggested Fix**: Return early for `material.material_kind >= 100` and for a forced mirror pane, ideally through one shared "post-texture passes may touch this material" predicate, with a test that drives a glass material with a masked normal map.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **CANONICAL-BOUNDARY**: Per-game logic stays at the NIFAL parser to `Material` boundary, never in shaders or re-derived at render time (see `/audit-nifal`)
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- NIFAL-2026-12-07-01: #7810
- PERF-2026-12-07-D7-01: #7848
