# #7526: TD7-2026-11-28-03: the three-value interior sky mode crosses the CPU/GPU boundary as bare floats with thresholds typed in four files

https://github.com/matiaszanolli/ByroRedux/issues/7526
labels: low, renderer, shaders, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 7 (magic numbers; CPU/GPU lockstep)
- **Location**: producer `crates/renderer/src/vulkan/context/sky_apertures.rs:68-77` (`0.0` / `1.0` / `2.0`); consumers `sky_apertures.rs:32` (`< 1.5`), `crates/renderer/shaders/composite.frag:1045-1050` (`> 1.5`, `> 0.5 && < 1.5`), `crates/renderer/shaders/include/lighting.glsl:645-646` (`interiorSky.x > 0.5`, `< 1.5`), `crates/renderer/shaders/include/sky.glsl:100` (`<= 0.5`)
- **Age**: composite thresholds `0572bfd5a` (2026-09-23); `interior_sky_mode`, the GPU camera lane and the GI-escape consumers `84104564e` (2026-11-21)
- **Effort**: trivial
- **Description**: `interior_sky_mode` was added so that "the two cannot disagree" (composite and GI), but only the producer is shared. The meanings (0 none, 1 Show Sky, 2 bounded apertures) live in prose, and no `INTERIOR_SKY_*` constant exists in `shader_constants_data.rs`. This window added the second GPU copy of the decoding.
- **Evidence**: `if (exteriorSkyTint.w > 0.5 && interiorSky.x > 0.5 && (interiorSky.x < 1.5 || pathCrossesSkyAperture(...)))`.
- **Impact**: `interior_sky_mode_matches_the_composite_lanes` pins only the CPU values, and `sky_dome.rs:222` pins one GLSL line (`sky_lower.w <= 0.5`). Inserting or renumbering a mode, with the CPU test updated, leaves the composite, the GI escape and the aperture upload able to classify a room differently: sky leaking into a sealed or bounded interior, or a GI path that disagrees with the painted pixel.
- **Suggested Fix**: add `INTERIOR_SKY_NONE` / `_SHOW_SKY` / `_BOUNDED` to the constants table and compare against named midpoints (or a small shared GLSL predicate) at all consumers.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
