# #7525: TD7-2026-11-28-02: the SMM-OBS-007 mirror debug view traces 6000 units where the production reflection it reports on traces `RT_REFLECTION_MAX_DIST` (5000), and two more sky-visibility rays repeat the bare 6000

https://github.com/matiaszanolli/ByroRedux/issues/7525
labels: low, renderer, shaders, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 7 (magic numbers; budget bypassing `shader_constants_data.rs`)
- **Location**: `crates/renderer/shaders/triangle.frag:2044` (debug mirror `traceClosestCoveredHit(..., 6000.0, ...)`), `:3382` (RLT-IBL-004 sky-lobe occlusion ray), `:4976` (GI path `rayQueryInitializeEXT` tmax), beside `:4873` (`smoothstep(4000.0, 6000.0, giDist)`, a camera-distance fade, a different quantity)
- **Age**: `:4976` `5f970baef` (2026-08-15); `:3382` `5f51748d5` / `481b84689` (2026-11-22/23); `:2044` `bfc894f89` (2026-11-26)
- **Effort**: trivial
- **Description**: `docs/prd/starfield-material-maps.md` SMM-OBS-007 says a mirror in the roughness/metalness view MUST show the value the traced-hit path sampled "at its reflection hit". The only production environment reflection for such a surface is the `traceReflection` call at `:3310-3313` with `RT_REFLECTION_MAX_DIST` = 5000. The view re-traces with a hand-typed 6000. Separately, the sky-lobe occlusion ray and the GI path ray both use a bare 6000 to decide when a direction has reached the sky; nothing says whether they are meant to match.
- **Evidence**: `mirrorDir, 6000.0, fragInstanceIndex, hit);` against `R, RT_REFLECTION_MAX_DIST, // #3745`.
- **Impact**: for a hit between 5000 and 6000 units the view shows a material value that the rendered mirror never sampled (the production ray misses and takes the sky), so the view overstates traced-hit coverage. For the other two, retuning one reach silently leaves sky occlusion and the GI escape answering "does this direction see sky" at different distances.
- **Suggested Fix**: use `RT_REFLECTION_MAX_DIST` at `:2044`; add one named sky-escape / GI path reach to the constants table for `:3382` and `:4976`, or two if they are deliberately independent. (A third reflection reach, the bare `3000.0` glass reflection at `:2404`, dates from 2026-09-14 and would fit the same table.)

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
