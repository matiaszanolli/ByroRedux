# #7917 — TD1-2026-12-07-03: `byroredux/src/app_frame.rs` crossed 2000 production lines (1966 to 2072)

Labels: low, renderer, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `byroredux/src/app_frame.rs`
- **Effort**: medium
- **Description**: `render_one_frame` sits beside three separable groups of helpers: ground-cover preparation (`prepare_groundcover_models`, `collect_and_prepare_groundcover`, the bench drivers), UI overlay ticking (`tick_ui_overlay`, `tick_hud_overlay`), and menu presentation (`present_*`).
- **Evidence**: `prod_loc` gives 2072; 1966 at a8ee65d44.
- **Impact**: Each new menu edits the frame driver file.
- **Suggested Fix**: Create `app_frame/groundcover.rs` and `app_frame/ui_overlay.rs`. Several source-scan tests `include_str!` this file and must follow the moved code.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
