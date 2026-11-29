# #7492: TD1-2026-11-28-05: `setup_reference_scene` grew from 232 to 339 code lines, one inline match arm per new Cornell rung

https://github.com/matiaszanolli/ByroRedux/issues/7492
labels: low, renderer, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity (fn >200)
- **Location**: `byroredux/src/cornell/reference.rs:739-1105`
- **Age**: M-LIGHT Phase 4 entry, 11-18 to 11-23: ea979a6f7, d079fd404, 6d6c56ee8, b7f1268b1, 5f51748d5, e7cea8685.
- **Effort**: small
- **Description**: `match rung` (`:765`) builds each scene inline. The largest arms are `Penumbra*` (`:913-986`) and `LambertBox | ReservoirClamp` (`:847-912`). The file already has the right pattern: `setup_contact_rung` and `setup_contact_sky_rung` (`:610`) back one-line arms at `:1018-1020`.
- **Evidence**: scanner 339 code lines (232 at base). `git show 995ed089b:byroredux/src/cornell/reference.rs` lacks the CalibrationSky, SkyEnvironment, SkyProbe, SkySunPlane, FarSun and MaterialsSpecular arms.
- **Impact**: Each new measured rung grows the function, and an edit to one rung's geometry is reviewed inside the others'.
- **Suggested Fix**: One `setup_<rung>_rung(world, builder, neutral, view) -> (Vec3, Vec3)` per multi-line arm, matching the contact pair; the match becomes a dispatch table. Keep mesh and entity spawn order unchanged so recorded sources and baselines do not move.
- **Related**: #6604, #7387.

**Checked before filing:** Sizes and line ranges were re-measured at b6449ff48. The proposed split has not been compiled.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
