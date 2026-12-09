# #6771: Volumetric Lighting Phase 0 leftover: FO4 height-fog layer semantics by matched captures (VLM-HF-003)

Labels: enhancement, renderer, game:fo4

Left open by Phase 0 (#6724); part of the Volumetric Lighting PRD (https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/volumetric-lighting.md, VLM-HF-003). It gates the FO4 height-fog layers reaching `FogMedium` in Phase 1 (#6725).

## What is known
`fog_godray_census` on `Fallout4.esm` (2026-11-07): 63 of 71 weathers carry the height layer, in 16 distinct day tuples. The commonest (24 weathers, e.g. `FXNukeWeather`) is the neutral default (near mid 0 / range 10000, density scale 1.00, far mid 0 / range 10000). Authored spread: near mid 0 to 1004, near range 1000 to 25000, high density scale 0.90 to 1.00, far mid -6400 to 12000, far range 10000 or 15000. The record fields are decoded (`WeatherHeightFog`); xEdit names them and documents no semantics.

## What is not known
Whether the near / far layers are two stacked exponentials, a near-to-far distance blend, or a density multiplier above the mid height, and what the high density scale scales.

## Acceptance Criteria
- [ ] Matched in-game captures of two FO4 weathers that differ only in these fields (for example `CommonwealthClear` against a weather with the same near / far / power and a different tuple), pinned camera and clock
- [ ] The semantics recorded in VLM-HF-003 and the fog design's corpus findings, or the fields listed under VLM-HF-009 with the reason if they cannot be settled

