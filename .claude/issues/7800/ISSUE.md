# #7800: SpeedTree wind parameters not persisted across saves

Labels: low, tech-debt, speedtree, bug

- **Severity**: LOW
- **Dimension**: 3 wind parameter persistence
- **Location**: `crates/spt/src/generate.rs` — wind speed and direction parameters
- **Status**: NEW
- **Effort**: small

## Problem Statement
SpeedTree wind parameters (wind speed, wind direction, wind oscillation) are generated at tree creation time but are not persisted across save/load cycles. When a save game is loaded, trees revert to default wind settings (wind speed 0, direction undefined), losing the artistic wind configuration established during world creation.

## Affected Files
- `crates/spt/src/generate.rs` — wind parameter generation
- `crates/spt/src/import.rs` — .spt import/export
- `byroredux/src/save/` — save/load of SpeedTree wind parameters

## Acceptance Criteria
- [ ] Wind speed (0.0–10.0 m/s) is saved and restored across save/load cycles
- [ ] Wind direction (0–360 degrees) is saved and restored across save/load cycles
- [ ] Wind oscillation frequency is preserved across save/load cycles
- [ ] Default wind parameters are applied when no explicit values were saved
- [ ] A test verifies wind parameters survive a full save/load round-trip

## Related
- #7715 (parent — Memory Residency)
- #7799 (sibling — generator audit dimension)
- #7979 (SpeedTree example consolidation)

## Notes
Wind is a key artistic parameter for tree movement and atmosphere. Losing wind settings on save/load breaks the artist's intent and creates inconsistent behavior between editor-time preview and in-game experience.

## Suggested Fix
Add wind parameters to the SpeedTree save format and ensure the save/load subsystem (`crates/save/`) includes wind data when serializing/deserializing tree records. Update the import/export to map wind parameters between .spt and save formats.
