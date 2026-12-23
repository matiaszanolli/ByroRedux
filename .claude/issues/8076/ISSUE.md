# #8076: TD3-2026-12-23-06: History-narrating comments (#6719 rule): `dispatch.rs` still carries 32 after #7990, and the delta added 42 fresh lines in 19 files

Labels: low, nif-parser, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `crates/nif/src/blocks/dispatch.rs` (32 comment lines: `Pre-#713`, `Pre-#717`, `Pre-#550`, `Pre-fix 2,961 instances` at `:290,296,309,323,338,409,415,433,441,475,483,718,735,751,777,913,1097`); of the 175 production files changed in the window, the heaviest by the same match are `crates/bsa/src/ba2.rs` (22), `crates/renderer/src/shader_constants_data.rs` (21), `crates/core/src/ecs/components/material.rs` (21), `crates/physics/src/world/mod.rs` (18), `crates/plugin/src/esm/records/index.rs` (17), `byroredux/src/cell_loader/spawn/mesh_instance.rs` (17), `byroredux/src/asset_provider/material/merge.rs` (17); fresh lines added in the window: `byroredux/src/combat/tests.rs` (6), `crates/plugin/src/esm/cell/placed_decode.rs` (6, `Pre-#412`), `byroredux/src/material_translate/translate_tests.rs` (5), `completeness_tests.rs` (4)
- **Status**: Regression of #7990 for `dispatch.rs` only (CLOSED 2026-12-12 by 0e778651a / 54d675f7d; `dispatch.rs` went 37 -> 32 lines, the other three files named there are down to 2, 8 and 3); the rest NEW
- **Age**: dispatch.rs lines cite #431, #455, #550, #553, #713, #717 (old issue numbers; not blamed); the fresh lines were added 2026-12-13..21
- **Effort**: small per file, comment-only diffs, one file per commit
- **Description**: Match used: comment lines containing `used to`, `Pre-fix`, `Pre-#N`, `previously`, `formerly`, `the first fix`, `before this fix`. `dispatch.rs` is the largest single file by the rule; the first-pass model is `skinned_blas_refit.rs`. Fresh lines in `combat/tests.rs` and `placed_decode.rs` are new-file comments moved or written during the window, so they never had the rule applied.
- **Evidence**: `python3 -I` scan of the 436 changed `.rs` (scratch `/tmp/audit/tech-debt/scratch_3/hist2.py`); counts at `b83efe25f` vs HEAD for the four #7990 files: water.rs 9 -> 2, weather.rs 21 -> 8, geometry_ssbo.rs 10 -> 3, dispatch.rs 37 -> 32.
- **Impact**: Issue history `git log` already holds; the live rule is harder to find in the NIF block dispatcher, the file every parser change touches.
- **Suggested Fix**: One commit per file, starting with `dispatch.rs`; rewrite to the current rule plus the issue number, after searching for tests that pin comment text. Not a bulk sweep.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
