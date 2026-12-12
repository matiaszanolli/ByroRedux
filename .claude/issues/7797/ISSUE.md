# #7797: SpeedTree material LOD selects wrong texture stage

Labels: low, tech-debt, speedtree, bug

- **Severity**: LOW
- **Dimension**: 3 LOD material
- **Location**: `crates/spt/src/generate.rs` — material stage selection for LOD levels
- **Status**: NEW
- **Effort**: small

## Problem Statement
When generating SpeedTree LOD levels, the material system selects texture stages based on the full-detail model's texture coordinates. However, LOD levels use simplified geometry with different UV ranges, causing the wrong texture stage to be selected at intermediate LODs. This results in textures appearing stretched, tiled incorrectly, or disappearing entirely at certain LOD transitions.

## Affected Files
- `crates/spt/src/generate.rs` — LOD material stage selection
- `crates/spt/src/import.rs` — SpeedTree .spt material import

## Acceptance Criteria
- [ ] LOD0 uses the primary texture stage (first BA2 DX10 texture)
- [ ] LOD1 uses the secondary texture stage (detail map or blended)
- [ ] LOD2 and LOD3 use the billboard texture stage (last in list)
- [ ] Texture stage selection is based on the LOD level's geometry complexity, not the full model
- [ ] A regression test verifies texture assignment at each LOD level

## Related
- #7715 (parent — Memory Residency)
- #7799 (sibling — generator audit dimension)
- #7979 (SpeedTree example consolidation)

## Notes
The current implementation promotes textures from the full model down to LODs without considering that LOD geometry samples different UV regions. A proper LOD material system would track which texture stage is appropriate for each LOD based on the geometry's detail level.

## Suggested Fix
Add LOD-aware material stage selection that considers the tree's growth stage and LOD level when assigning texture coordinates and stages during generation.
