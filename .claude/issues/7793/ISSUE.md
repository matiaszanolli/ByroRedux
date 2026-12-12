# #7793: SpeedTree generator lacks LOD transition validation

Labels: low, tech-debt, speedtree, bug

- **Severity**: LOW
- **Dimension**: 3 LOD transitions
- **Location**: `crates/spt/src/generate.rs` — `grow_tree()` function, LOD levels 0–3
- **Status**: NEW
- **Effort**: medium

## Problem Statement
The SpeedTree generator produces 4 LOD levels (from full geometry at LOD0 to billboard at LOD3), but there is no validation that the transition between LOD levels occurs at appropriate distance thresholds. This can cause visible popping or missing geometry when the camera moves through LOD boundaries.

## Affected Files
- `crates/spt/src/generate.rs` — `grow_tree()` and LOD selection logic
- `crates/spt/examples/common/corpus.rs` — any LOD-related checks

## Acceptance Criteria
- [ ] LOD0→LOD1 transition distance is ≥ 5× the tree base width
- [ ] LOD1→LOD2 transition distance is ≥ 3× the tree base width  
- [ ] LOD2→LOD3 (billboard) transition distance is ≥ 2× the tree base width
- [ ] All transition distances are configurable via `render.tree_lod_thresholds` setting
- [ ] A regression test exists in `crates/spt/tests/` that verifies LOD transitions at specific camera distances

## Related
- #7715 (parent — Memory Residency)
- #7799 (sibling — generator audit dimension)
- #7979 (SpeedTree example consolidation)

## Notes
The generator currently hardcodes LOD transition distances internally. Adding a config-driven approach with validation would make the behavior predictable across different tree models and scales.

## Suggested Fix
Add `tree_lod_thresholds` setting (MiB or world units) and a validation function `validate_lod_transitions()` that checks transitions against the configured thresholds during `grow_tree()`.
