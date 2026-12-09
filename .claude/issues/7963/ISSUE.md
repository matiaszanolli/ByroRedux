# #7963: PERF-2026-12-09-D5-01: #7948's pane through-ray runs on every blended architectural-glass pixel in every scene, not only where a daylight backdrop exists

**Labels**: low,performance,shaders,renderer,bug
**Report**: docs/audits/AUDIT_PERFORMANCE_2026-12-09.md

From `docs/audits/AUDIT_PERFORMANCE_2026-12-09.md` (audited HEAD `724642b5e`; code re-checked at `05c83883c`).

- **Severity**: LOW
- **Dimension**: GPU Pipeline
- **Location**: `crates/renderer/shaders/triangle.frag:1963-1980`
- **Status**: NEW
- **Description**: `93c214510` traces `traceClosestCoveredHit` from every fragment that passes `isGlass && isArchitecturalGlass && isAlphaBlend && rtEnabled`.
  - Each trace is up to `MAX_ALPHA_SKIP_LAYERS` (8) closest-hit queries with a coverage fetch, 4 × `WINDOW_CARD_PANE_DEPTH_BU` along `-V`.
  - It looks for a `MAT_FLAG_DAYLIGHT_BACKDROP` surface behind the pane. That flag exists only on interior FO3/FNV window cards and the Nellis shell.
  - Exteriors, other games' interiors and every other pane pay for the trace, and the answer is always "no".
  - The CPU already knows the answer each frame: `StaticMeshSummary::saw_daylight_backdrop` → `SkyParams::interior_daylight_backdrop` (`c119c39c8`). No uniform bit carries it to the fragment shader.
  - The ray sits above the `aaRoughness` hoist, so helper lanes also trace it. That is consistent with the other glass rays, and the helper-lane guard holds.
- **Evidence**:
  ```glsl
  if (isGlass && isArchitecturalGlass && isAlphaBlend && rtEnabled) {
      CoveredHit behind;
      traceClosestCoveredHit(offsetRayOriginForDirection(fragWorldPos, N_bias, -V),
          -V, 4.0 * WINDOW_CARD_PANE_DEPTH_BU, fragInstanceIndex, behind);
  ```
- **Impact**: one extra ray walk per blended pane pixel at every ray tier; the gate is `rtEnabled`. Panes are a small share of the screen, and they already trace reflection and refraction rays. The cost is **unmeasured**.
- **Related**: #7948, `c119c39c8`, #7261.
- **Suggested Fix**: carry `interior_daylight_backdrop` in a spare bit of an existing per-frame uniform and test it first. Measure with a `main_render_ms` A/B on a window-heavy FNV interior: pinned ray tier, same seed, null control first.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (the other `rtEnabled`-only rays added for #7948 / `c119c39c8`, e.g. the volumetrics backdrop arm)
- [ ] **TESTS**: A regression test pins this specific fix
- [ ] **SHADERS**: `triangle.frag.spv` and `triangle_early.frag.spv` are rebuilt (`scripts/check-shader-artifacts.sh` passes)
