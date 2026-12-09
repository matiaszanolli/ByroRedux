# #7996: TD7-2026-12-09-01: The far-sun shadow pass keeps its whole tuning set as bare literals in two shaders, and the doc restates two of them

Labels: low, shaders, renderer, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/shaders/far_sun_shadow.comp:30,31,42,59-65` and `crates/renderer/shaders/triangle.frag:3807`
- **Status**: NEW
- **Age**: ea979a6f7, 2026-11-18 (the pass); not in any earlier Dim 7 sweep
- **Effort**: small
- **Description**: `far_sun_shadow.comp` is the RLT-CON-004 screen-space sun occlusion pass. It has no named tunables:
  - search reach `8000.0` and eye-plane clamp `-0.95 / ray.w`
  - tap range `tap = 2; tap <= 48` and the end-of-search fade `smoothstep(40.0, 48.0, float(tap))`, where the 48 is typed twice
  - self-hit bias `clamp(0.0015 * rayDepth, 4.0, 80.0)`
  - slab thickness `clamp(0.025 * rayDepth, 60.0, 420.0)`
  - screen-edge fade `smoothstep(0.0, 6.0, …)`

  The other half of the same contract is in `triangle.frag:3807`: `smoothstep(SHADOW_FADE_END, SHADOW_FADE_END + 600.0, worldDist)`. That `600.0` is the width over which the screen term is ramped in. `docs/engine/shadow-pipeline-tradeoffs.md` (§ Far-field sun shadows) repeats "up to 47 pixel positions" and "over 600 world units" as prose. Neighbouring passes (`shadow_filter.comp`, the ReSTIR shadow fade) take every tunable from `shader_constants_data.rs`.
- **Evidence**: `float reach = 8000.0;`, `for (int tap = 2; tap <= 48; ++tap)`, `hit *= 1.0 - smoothstep(40.0, 48.0, float(tap));`. `SHADOW_FADE_START` is also `8_000.0`, so the reach may be meant to equal it, and nothing says either way.
- **Impact**: Changing the tap bound without the fade edges (40/48), or the ramp width without the shader that consumes it, silently changes where the correction cuts off or doubles up. No test or generated header connects the two shaders or the doc. Nothing is wrong today.
- **Related**: #4378 and #6734 (the same class for the ground-cover blade shaders, both closed)
- **Suggested Fix**: Add `FAR_SUN_REACH`, `FAR_SUN_MAX_TAPS` (derive the fade edges from it), `FAR_SUN_RAMP_WIDTH` and the bias/thickness fractions and clamps to `shader_constants_data.rs`. Use them in both shaders and note the 8000 / `SHADOW_FADE_START` relation.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
