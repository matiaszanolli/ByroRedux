# #7221: TSD-4.2: terrain displacement patches in the TLAS — one multi-geometry BLAS, per-frame refit

Labels: enhancement, renderer, terrain-exterior

Stage 4.2 of the TSD-4 terrain displacement design (`docs/engine/terrain-displacement.md`, reviewed #6198). Stage 4.1 (#7152) is approved and closed: the patch pool, the compute pass, raster, the two-level lattice, the hidden-quadrant rule and the seam readback are all shipped.

## Goal
The displaced patches enter the acceleration structure, so RT shadows, reflections and GI see the relief. This is what parallax cannot give (§9.5).

## Scope
- **One BLAS, many geometries.** Build one BLAS whose geometries are the 48 reserved patch meshes (24 slots × fine/coarse), as §8.1 recommends. It costs ≈ 0.13 ms (one refit, one barrier), against ≈ 0.40 ms for 24 separate BLASes. Inactive slots and the unused level of each slot must not contribute triangles; how (degenerate ranges, a per-geometry primitive count of 0 on refit, or a rebuild on assignment change) is part of the work.
- **Refit every frame** after `terrain_patch.comp`, reading the same vertex bytes raster reads (§3.5.2: one source of truth). Rebuild instead of refit when the slot set or level assignment changes, within §3.5's ≤ 2 builds/frame budget and never inside the cell-apply span. Also rebuild after N refits, like skinned BLASes.
- **TLAS entry.** Patch draws currently go out with `in_tlas = false`. Either one TLAS instance carries the whole patch BLAS, or the per-draw instances keep their material/tile so hit shading resolves the right terrain material; the hit-shading path decides which.
- **Base terrain under a patch.** The base BLAS stays in the TLAS. A ray grazing the 1 mm lip can hit the base just under the patch; decide whether that is acceptable or needs a mask or offset.
- **Sync.** Barriers cover compute write → vertex fetch → AS build read, plus the global-SSBO generation rebuild (risk 4). Prove them with `BYRO_VALIDATION=1` and, if anything looks off, RenderDoc, not reasoning.

## Measurement (same harness as 4.1)
- `gpu_skin_blas_refit_ms`-style bracket for the patch refit, plus the TLAS delta, at the five TSD positions. Bar: refit ≤ 0.5 ms, total added ≤ 1.0 ms (§8). Compare only interleaved on/off rounds inside one engine run; FNV eye level showed 0.9–1.9 ms swings across runs (§8.2).
- Screenshots of RT shadows on the relief at grass height. Use `cam.fly on` + `cam.pos` (the Character-mode body snapped the camera back before, 32597c6a9).
- Risk 3: a still-camera noise measurement (SVGF/ReSTIR history rejection) on and off.
- A `BYRO_VALIDATION=1` run at the tundra and FNV positions.

## Not in scope (4.3)
- The §3.6 parallax residual. Patches currently keep the full parallax march by default (`terrain.patches parallax on`, a3075fe29).
- Settings/UI.

Each stage ends with a review before the next.

