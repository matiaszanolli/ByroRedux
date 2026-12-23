# #8062: TD1-2026-12-23-01: `asset_provider/material/merge.rs` is 1983 production lines, 17 under the line, and grew again; its three sidecar arms are the seam

Labels: low, import-pipeline, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 1 Complexity (file size, within 2 % of the line)
- **Location**: `byroredux/src/asset_provider/material/merge.rs:1-1967` (production body, 1952 lines by `prod_loc` once the test-only `impl MergeOutcome` at `:53` is removed; tests follow from `:1968`, file total 2600; the recipe's 1983 also counts 31 blank and comment lines that sit between the test modules)
- **Status**: NEW (searched closed issues: #5735 split `merge_bgsm_arm` itself in October, #6385 only re-counted the watch list; no file-level finding exists for this file)
- **Age**: 1982 at b83efe25f, 1983 now, two commits in the window: 329f9fd1e (2026-12-09, #7721) and d271e8fb6 (2026-12-13, +26 -16, the No-Specular texture-set flag). It was a watch-list row at 1982 and is the closest file to the line.
- **Effort**: medium
- **Description**: The file is one pipeline entry point plus three per-sidecar-kind arms, in this order: shared helpers and `MergeOutcome` (`:54-282`, `fill` `:204` is used by all three arms), the Starfield CDB arm (`fill_database_map` `:236`, `apply_cdb_material` `:282`, 110 code lines, and `apply_loose_mat` `:1944`), the dispatcher `merge_external_material` (`:545`, 126 code lines), the BGSM arm (three state structs and `apply_bgsm_texture_slots` / `apply_bgsm_scalars` / `apply_bgsm_alpha_and_addressing` / `merge_bgsm_arm`, `:813-1659`, about 850 lines), and the BGEM arm (`merge_bgem_arm` `:1659`, 152 code lines, about 285 lines). Seventeen lines of headroom is one more material flag.
- **Evidence**: `prod_loc` = 1983 (1982 at b83efe25f). Call graph: only `merge_external_material` (`:545`) calls the arms (`merge_bgsm_arm` `:715`, `merge_bgem_arm` `:727`, `apply_loose_mat` `:652`); the BGSM and BGEM arms share nothing with each other except `fill` and `resolve_through_cdb` (`:204`, `:108`), so the arms are siblings with one shared helper layer.
- **Impact**: Every material-flag feature (Starfield CDB, FO4 BGSM, effect shaders) edits this file; at 17 lines of room the next one crosses 2000 and pays a forced split.
- **Suggested Fix**: split by sidecar kind into `material/merge/`: `mod.rs` hub (about 600: `MergeOutcome`, `trace_merge_outcome`, `fill`, `resolve_through_cdb`, `record_external_texture_sources`, `merge_external_material`), `cdb.rs` (about 480: `fill_database_map`, `apply_cdb_material`, `apply_loose_mat`), `bgsm.rs` (about 850) and `bgem.rs` (about 285), arms `pub(super)` so `merge_external_material` stays the one `pub(crate)` entry (the module doc's #2412 invariant). Hazards: `include_str!("merge.rs")` at `material/mod.rs:67` (the shared source list) needs the children, and the `merge_bgsm_arm` pin test at `merge.rs:2540` reads `include_str!("merge.rs")` so it moves to `bgsm.rs`. The module doc at the top says the arms must stay private to this entry; keep that wording on the hub.
- **Related**: #5735, #3857 (the original `material.rs` split).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
