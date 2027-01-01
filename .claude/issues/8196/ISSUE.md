# REN-2026-12-31-D3-01: [untracked experiment] The standalone combustion candidate shader blocks the artifact check

[GitHub issue #8196](https://github.com/matiaszanolli/ByroRedux/issues/8196) · medium, renderer, bug, shaders

**Scope** Local snapshot based on `b0debaa2a`, untracked experiment only, source blob `192498744`. This change is absent from that commit.

The artifact script discovers the file and stops at compilation. The shader includes the local-grid block without defining `LOCAL_GRID_PARAMS_BINDING` and relies on host-only constants including `COMBUSTION_SURFACE_LIGHT_BOOST`. Its adjacent binary still declares a `colour_lut` tail starting at byte 144, where the current block ends.

**Location** Untracked crates/renderer/shaders/combustion_light_candidates.comp (`main`), `crates/renderer/shaders/include/local_grid_params.glsl` (`LocalGridParams`), `crates/renderer/shaders/volumetrics_inject.comp` (`accumulateCombustionLightMoment`)

## Evidence

Running glslang directly exposed the errors hidden by the script's stdout redirection. Supplying the binding and five host constants in scratch allowed compilation. The producer bins relative to the camera and stores cubic metres at scale 65,536. The candidate uses the render origin and divides by 4,096 and 70³. A one-cubic-metre sample gives a radius of 0.022 m versus 0.620 m in `combustion_light_from_moment`. The candidate also writes radius and range where `GpuLight` expects falloff and source radius.

## Impact

The local check stops before it reports the tracked mismatches. The experimental output is disconnected. The running renderer still decodes on the CPU through `append_combustion_surface_lights`.

## Suggested fix

Make the shader reproducible with the standard build and compare a known moment with the host decoder, including a camera displaced from the render origin. Verify the packed lanes before connecting the output.

**Related** #6537. The struct census deduplicates by name and cannot check the meaning of four raw vectors.

## Completeness Checks
- [ ] **SIBLING** Check the candidate against the moment producer and CPU decoder.
- [ ] **TESTS** Compile through the artifact script and verify a known volume with a displaced camera.

Source audit `docs/audits/AUDIT_RENDERER_2026-12-31.md` · REN-2026-12-31-D3-01 · GPU-Struct Layout
