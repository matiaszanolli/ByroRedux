# #7816 — REN-2026-12-07-D2-01: A black GI path is treated as untraced, so exteriors add the full unoccluded sky where rays are occluded

Labels: high, renderer, shaders, bug

**Source**: `docs/audits/AUDIT_RENDERER_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: 2 (Ray-query shading)
- **Location**: `crates/renderer/shaders/triangle.frag` (the `radianceCacheQuery` miss arm, and the exterior arm of `indirectLight`); `crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs` (`phase2_gi_energy_contracts`)
- **History**: NEW (introduced by `a6d9cd83f`)
- **Description**: On a cache miss, which is every query after session frame 5, the traced weight now depends on the value of the sample, not on whether a path was traced. The exterior composition uses that weight to cross-fade between the unoccluded SH sky and the traced result. A path that found only occlusion returns exactly zero and therefore receives the whole sky term.
- **Evidence**:
  ```glsl
  indirect = boundedPathSample;
  tracedDiffuseWeight = pathLuminance(boundedPathSample) > 0.0 ? 1.0 : 0.0;
  ```
  ```glsl
  indirectLight = skyDiffuse * (1.0 - tracedDiffuseWeight) * combinedAO + indirect;
  ```
  Before `a6d9cd83f` the weight was `giFade * giLodFade`, independent of the sample. The expected output is now `E[L] + P(L = 0) * skyDiffuse * AO` where it should be `E[L]`. Zero samples are ordinary: `pathHitRadiance` sums only visible lights and has no ambient term, tier 1 allows 3 segments and 1 shaded hit, and a path also ends black on a rejected BSDF sample or low throughput.
- **Impact**: Exterior light leak that grows with occlusion: under overhangs, bridges, doorways and canopy, and in crevices. These surfaces are lifted toward open-sky brightness, limited only by SSAO. The term also switches per frame between zero and the full sky, which adds variance for SVGF. Interiors are not affected, because the DALC and flat-ambient arms ignore the weight. The magnitude was not measured on a GPU.
- **Related**: #7073 (RCG Phase 2), #7759 (interior cross-fade), RLT-GI-004 ("the traced share already resolved its own occlusion"). RCG-COV-003 asks for the untraced share on a *cache* miss; a bounded path that completed and returned black is not that case.
- **Suggested Fix**: Set `tracedDiffuseWeight = 1.0` whenever a path was traced, whatever it returned, until the cache can tell a real miss from darkness. Pin that in `phase2_gi_energy_contracts`, which today only matches strings and passed this change. To confirm on screen: at a parked exterior camera with one seed, `indirect_only` minus `traced_share` is the sky share and should be zero on GI-eligible pixels.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
