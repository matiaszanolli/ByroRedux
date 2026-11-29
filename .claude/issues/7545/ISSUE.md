# #7545: FO4-2026-11-29-D5-02: The feature matrix still lists `.btr` terrain normal maps as deferred

Labels: low,terrain-exterior,legacy-compat,game:fo4,doc-rot,documentation

From the Fallout 4 audit of 2026-11-29 (`docs/audits/AUDIT_FO4_2026-11-29.md`, not committed yet). Audited at 042bdf374.

- **Severity**: LOW
- **Dimension**: Archives + Real-Data Validation (doc claims)
- **Location**: `docs/feature-matrix.md:58`, `:411`
- **Status**: NEW (no issue found; not among #7502-#7506. `AUDIT_TECH_DEBT_2026-08-30` TD3-2026-08-30-01 asked for
  this row to be flipped; the lines now blame to 560e9d85a, which still says normal maps are deferred)
- **Description**: Both lines say distant-terrain normal maps are missing on Skyrim SE and FO4. They are implemented.
- **Evidence**: `byroredux/src/cell_loader/terrain_lod_btr.rs` resolves per-quad normal maps (`:127-162`; FO4 tries
  `_msn`, then `_n`) and forwards the model-space flag (`:494-525`). Wiring: d96110ebd (2026-08-12). Model-space
  shading: 7ddc1b03c (#4632, 2026-09-24). Tests exist for the FO4 candidate order and the forwarding; they were read,
  not run.
- **Impact**: A shipped FO4 distant-terrain feature is reported as an M35 gap and could be re-planned. Line 58's
  "Partial" rating may rest partly on it.
- **Related**: #4632, #2371, #3508
- **Suggested Fix**: Remove "`.btr` normal maps deferred" and the gap-table row, then re-judge the row's rating.

**Checked before filing (042bdf374):** `terrain_lod_btr.rs` resolves per-quad normal maps at this commit.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
