# #7997: TD7-2026-12-09-02: The Worley-fBm weights 0.625 / 0.25 / 0.125 are the host's noise recipe and are re-typed at three shader sites with no shared constant

Labels: low, shaders, renderer, terrain-exterior, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/src/vulkan/cloud_noise/generate.rs:31-35` (`billow_fbm`), `crates/renderer/shaders/include/clouds.glsl:356,373,425`
- **Status**: NEW
- **Age**: 3592dd30c, 2026-12-08
- **Effort**: small
- **Description**: The host bakes `billow_fbm = billow(cells)*0.625 + billow(2*cells)*0.25 + billow(4*cells)*0.125` into the detail volume's R channel. The base volume stores the three Worley frequencies (8/16/32 cells) unweighted in G/B/A. `cloud_base_shape` (l.356, the web) and `cloud_density` (l.425, the crease) recombine G/B/A with `dot(…, vec3(0.625, 0.25, 0.125))`. l.373 does the same for the sheet mass. The shader's weights are the host's weights applied to the cell counts the host chose. The sheet cell scale and `CLOUD_LUMP_FREQUENCY`'s "cells of about 260, 130 and 65 m" also depend on those counts. None of it is in `shader_constants_data.rs`. The same commit promoted about 25 other cloud tunables there, so these are the stragglers.
- **Evidence**: `generate.rs:32` `billow(uvw, cells, seed) * 0.625`; `clouds.glsl:356` `float web = 1.0 - dot(low.gba, vec3(0.625, 0.25, 0.125));`. A grep for `0.625` finds no test pinning the two.
- **Impact**: Retuning the host weights, or the 8/16/32 cell counts, leaves the shader's recombination on the old recipe. The cloud shape shifts with no failure. This is a lockstep risk, and the shader weights are not mere appearance knobs.
- **Related**: TD7-2026-12-07-01 (same shape of problem, now fixed)
- **Suggested Fix**: Add `CLOUD_WORLEY_FBM_WEIGHTS` (a `Vec3` define) to `shader_constants_data.rs`. Have `billow_fbm` use its components, and use the define at the three shader sites.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
