# #7947 — FNV: the Nellis window converter replaces solid hangar walls with an invisible aperture marker

Labels: high, bug, renderer, nifal, game:fnv

`fnv_nellis_hangar_window_volumes_from_mesh` (`byroredux/src/fog.rs`, added in 5aa4e9c55) is meant to find the Nellis hangar's window glass. On the shipped meshes it matches large solid wall panels, and a match replaces the submesh, so those walls are no longer drawn or ray traced.

## Evidence

The converter run over all 8 `meshes\architecture\nellis afb\nvnellishangarinterior*.nif` files in `Fallout - Meshes.bsa` matches submesh 1 of four of them:

| Mesh | Size X × Y × Z (game units) | Triangles |
|---|---|---|
| `nvnellishangarinteriorleft.nif` | 11 × 967 × 1067 | 6 |
| `nvnellishangarinteriorcenter.nif` | 11 × 967 × 1024 | 6 |
| `nvnellishangarinteriorright.nif` | 11 × 967 × 1067 | 8 |
| `nvnellishangarinteriorrightexr01.nif` | 11 × 574 × 1067 | 8 |

All four use `textures\architecture\citadel\citadelwall01.dds`, a wall atlas whose alpha is 1.0 on every texel. `alpha_test` is set, but it can never discard a pixel. The size thresholds (thin ≤ 20, tall ≥ 200, wide ≥ 100) accept any big flat wall.

## Impact

1. **Missing walls.** `prepare_mesh_upload_range` turns a converted submesh into `PreparedMeshUpload::FogGroup`: no raster entity and no BLAS. The panel disappears, and rays that it should block (sun, shadow, GI) pass through.
2. **Aperture on the wrong plane.** The emitted `FogVolume` has an identity rotation, and these panels are thin along local X. `localSkyAperture` (`include/combustion_sources.glsl`) tests a box aperture as the local Z = 0 plane with `half_extents.xy`, so here it tests an 11-unit sliver across the wall instead of the wall's face. Whatever the intended opening is, this marker does not describe it.

Found by reading the code and running the converter on the shipped meshes. Not checked in a running engine.

## Suggested fix

Remove the converter and put `beam_volumes` back to one converter per submesh. The hangar already gets its marked apertures from `fnv_nellis_hangar_beam_volumes_from_mesh`. The zero-density `SkyAperture` upload from the same commit is a separate change and does not depend on this. If panes are converted later, identify them from data that really is glass, and orient the volume so that its local Z is the pane normal.

Removing it also means taking the eighth converter out of the `docs/engine/nifal.md` bullet and lowering the count in `the_doc_names_every_beam_converter_the_chain_runs`.

Related: the commit's message reports 5 aperture volumes "from window glass" in `NellisHangar1`.

## Completeness Checks
- [ ] **SIBLING**: Other mesh → `FogVolume` converters checked for matching by size alone
- [ ] **CANONICAL-BOUNDARY**: The replacement stays at the NIFAL import boundary, not in the renderer
- [ ] **TESTS**: A real-data test asserts that no hangar architecture submesh is replaced
