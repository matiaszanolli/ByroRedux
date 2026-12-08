# #7909 — SPT-2026-12-07-D3-02: Published SpeedTree figures and status lines lag the code

Labels: low, speedtree, documentation, doc-rot

**Source**: `docs/audits/AUDIT_SPEEDTREE_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: TREE→Billboard Wiring
- **Location**: `crates/spt/docs/tree-record-census.md:31-41`, `ROADMAP.md:229-237` (§SpeedTree trees), `docs/engine/index.md:47`
- **Description**:
  - `tree-record-census.md` was generated before `ff7af190c` (#7452) recovered Oblivion cells without XCLC. It reports 90 tree references the cell walker drops; regeneration reports 0, direct references 141,612 (not 141,522), and a different densest 3×3 block.
  - ROADMAP §SpeedTree trees (dated 2026-11-29) says "nothing in the engine calls" the generator, which has had an engine route since `f7e819506`. Its generation coverage (Oblivion 60 of 77 · 48 of 62; FO3 3 of 6; NV 2 of 3) is behind `coverage.md` (76 of 77 · 58 of 62; 6 of 6; 3 of 3), and its "2 of 6 pass the per-tree checks" is 4 of 6 in `comparison.md`.
  - `index.md` still says of `exal-trees.md`: "no generator code yet".
- **Evidence**: Regenerate-and-diff above; the checked-in `coverage.md` and `comparison.md` regenerate identically, so they are the current figures.
- **Impact**: The roadmap, which the PRD publishes its measures through, understates the state, and the record census overstates a parser gap that is fixed.
- **Related**: #7452, #7448
- **Suggested Fix**: Regenerate the record census with `dump_tree_stats`, copy the current totals into ROADMAP and update the index row.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
