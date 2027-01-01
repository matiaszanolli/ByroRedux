**HEAD**: b0debaa2a · **Baseline**: [AUDIT_RENDERER_2026-12-30.md](AUDIT_RENDERER_2026-12-30.md) (`286d4574f`) · **Audited**: 2, 3, 4, 7, 8, 10, 12 · **Unchanged since baseline (skimmed)**: 1, 5, 6, 9, 11

# Renderer audit, 2026-12-31

## Executive Summary

**One new finding at HEAD, MEDIUM.** The embedded fire injector still fades out the coarse fog over eight cells. The composite shader fades in the local simulation over 16. Eight cells inside the box, equal input fields receive only half their intended combined weight. Regenerate `volumetrics_inject.comp.spv` from the current shared header.

**Four additional findings in local work, one HIGH and three MEDIUM.** The highest-impact change can remove an unoccluded point light from a freshly shaded surface. The other three concern the cache debug view, the benchmark test build and a standalone shader. Only D8-01 applies to the committed revision. Recheck local findings against the eventual commits before publishing.

| Scope | Critical | High | Medium | Low | Findings |
|---|---:|---:|---:|---:|---|
| Committed delta | 0 | 0 | 1 | 0 | D8-01 |
| Modified files | 0 | 1 | 2 | 0 | D10-01, D2-01, D12-01 |
| Untracked experiment | 0 | 0 | 1 | 0 | D3-01 |

### Scope and verification

All twelve date-filtered path logs were compared with the exact commit range. Only D2 and D7's broad shader paths caught `7a48bd724`. Following the shared constant into both consumers extended the review to D3 and D8. The other deep checks cover the local triangle shaders, SVGF split, timestamps and their readers. The checkout changed during the audit. I tested the committed tree separately and held the GPU build fixed at the local state around 22:32 UTC−03, before subsequent denoiser capture edits. The local source identifiers below are Git blob prefixes.

I checked 213 open issue titles, targeted closed issues and earlier reports. The [previous audit](AUDIT_RENDERER_2026-12-30.md) already covers the sky-cube artifact (D10-01) and two SSAO safety-comment errors (D5-01). Rebuilding the composite shader now matches its checked-in binary. The sky cube still differs. The previous ReSTIR claim flag and the new scoring issue are independent.

### Guard results

Using Rust 1.100.0 on an archive of HEAD, `cargo test -p byroredux-renderer --lib` passed **1,846** tests, with eight ignored cloud and sky GPU tests. **38** selected binary tests passed there. The frozen local renderer suite also passed 1,846 after the early-test triangle shader was rebuilt. The local binary test build failed at D12-01. The counts below overlap.

**Later checkout, outside the counts.** At 22:39 UTC−03 the renderer tests, Clippy and binary tests all stopped at E0609 in [linear_capture.rs](../../crates/renderer/src/vulkan/context/linear_capture.rs) (`linear_capture_record_copy_denoiser`). The new capture path read `self.gbuffer` where the compiler identified `self.post.gbuffer`. This work was still changing and did not run in the GPU checks.

| Dimension | Guard checks and limits |
|---|---|
| 1 | Unchanged. 158 acceleration and recovery tests plus the binary restore guard. Checked the production access masks because the order scan only checks the position and gate. |
| 2 | 169 shader contracts and nine glass and light-history tests. The cache view scan misses the short circuit before its first match. |
| 3 | 333 scene and material tests plus three explicit uniform and header checks. Byte layout does not identify the semantic use of a vector component. |
| 4 | 17 recording, synchronization and reflection checks plus two binary rollback tests. Inspected the actual split and the query read and reset ranges. |
| 5 | Unchanged. 21 compaction, cleanup, staging, format and device checks. Allow-listed paths in source scans remain outside their coverage. |
| 6 | Unchanged. The spawner check passed at HEAD. Core PBR and glass checks ran with `inspect`. Explicitly ran the ignored `cross_game_translation_completeness` and verified all eight games passed their fill-rate floors. |
| 7 | Ten resolve tests. The temporal pass publishes both outputs before the three spatial passes. The composite branch-count pin checks one module. |
| 8 | Fourteen water, caustic, local-grid and composite checks. None compares the two compiled fade widths. |
| 9 | Unchanged. 26 renderer checks plus binary palette and rollback guards and core pool hashing with `inspect`. Checked residency before skin dispatch and the vertex stride assertion. |
| 10 | Shader contracts plus ten history and upload tests. Directional and animation checks passed at HEAD. The fresh-estimator fixture uses luminance alone. |
| 11 | Unchanged. 80 post, exposure and upscaler checks, eight FSR SDK checks and the binary default guard. Exercised the default selection with fresh settings. |
| 12 | 25 renderer timer and debug checks. At HEAD the benchmark order, printed keys, reader aliases, material commands and workspace source-scan guard passed. |

`scripts/check-shader-artifacts.sh` with glslang `11:16.4.0` exited 1 on HEAD and again on the tracked local snapshot. Both reported only `sky_cube.comp.spv` and `volumetrics_inject.comp.spv` under `crates/renderer/shaders/`. Scanning the whole checkout exited 2 earlier in the loop at D3-01. All 45 committed modules passed `spirv-val --target-env vulkan1.3 --scalar-block-layout`. Validation of a module alone cannot detect disagreement with its source.

### Hardware checks

I built the local debug executable and verified that it contained the 45 tracked local shader binaries byte for byte. Four isolated Xvfb runs used an RTX 4070 Ti, 1280×720 output and `BYRO_VALIDATION=1`. All four exited cleanly with RT integrity PASS and no reported synchronization hazard, VUID or validation error. Each logged the same unused vertex outputs at locations 6, 7, 20, 21 and 22. These checks establish no performance claim.

| Scene | Observed |
|---|---|
| Combustion lab, 48 stepped frames, pan, TAA, tier 1 | One live box, 2,756 local cells, 6/6 eligible TLAS instances and 4/4 lights uploaded. The oversized-reach warning recurred under #6537. The spatial timer was active and the benchmark named the à-trous stage. |
| Cornell, static, tier 2, cache view with telemetry off and on | Both captures had state hash `3067b77ecec52685`, 31/31 instances and 2/2 lights. The update and resolve timers were inactive only in the off run. D2-01 records the pixel comparison. |
| Cornell, ten static frames, tier 2, telemetry on | Fresh settings selected FSR 3.1.4 Quality, FP16, 853×480 to 1280×720. The sample had 31/31 instances and 2/2 lights. |

## RT Pipeline Assessment

- **AS and indexing.** No change to TLAS membership, instance numbering or hit geometry. `build_instance_map` caps the compacted indices, and `clamp_batches_to_instance_capacity` removes empty draws. The AS write-to-read dependency still precedes `build_tlas`. The four runs reported no missing rigid, skinned or instance-buffer entries.
- **Ray queries.** The changed light score acts before visibility. The selection can survive while its final weight becomes zero. The cache observation concerns whether a query ran. Neither path changes ray origin, direction, hit indexing or coordinate space.
- **Denoising.** In the local build `record_svgf_pass` brackets `dispatch_atrous` separately inside the overall SVGF measurement. The shadow filter stays inside that parent. The Studio sum excludes both children when the parent ran. History promotion still follows successful submission. No reprojection change surfaced.

## GPU-Struct & Memory Assessment

The [shader pipeline](../engine/shader-pipeline.md) and [memory budget](../engine/memory-budget.md) agree with the live host layouts and allocation sizes checked here. The new local timer uses slots 72–73 and active bit 36. Creation, readback and reset use the same 74-query count. The SVGF split retains the existing 80 bytes per render pixel across both slots. The live combustion readback still uses 256 eight-word records per slot. No runtime buffer or pipeline consumes the untracked candidate output. No new allocation, lifetime or descriptor failure was demonstrated in the audited delta.

## Findings

### REN-2026-12-31-D10-01: A fresh ReSTIR selection can drop a visible point light

- **Severity**: HIGH
- **Dimension**: Ray Queries
- **Location**: [triangle.frag](../../crates/renderer/shaders/triangle.frag) (`shade_fragment`, `w_i`, `restirPHat`, `restirW`), [lights.rs](../../byroredux/src/render/lights.rs) (`gpu_light_from_emitter`), [combustion.rs](../../crates/renderer/src/vulkan/volumetrics/combustion.rs) (`combustion_light_from_moment`)
- **Status**: NEW · modified file only, `triangle.frag` blob `3c515c572`
- **Description**: The new solid-angle weight squares the legacy falloff exponent as a length. The source radius is in `params.y`. Both compiled triangle variants load component zero of member three for this calculation. The multiplication happens after the luminance floor and can put a positive selection below the final rejection threshold.
- **Evidence**: Take a fresh interior pixel with no history or substrate and one visible shadow-casting point light that passed the contribution gate. For `params.xy = (1, 10)`, distance 200 world units and unshadowed RGB (0.01, 0.01, 0.01), the new score is 0.01π/200² ≈ 7.85×10⁻⁷. It fails `restirPHat > 1e-6`. The direct add was skipped, W stays zero, the visibility block is skipped and the new ratio contributes zero. The previous single-light estimate was 0.01. Radius 10 gives 7.85×10⁻⁵ in this example. The temporal and spatial re-evaluations still use plain luminance.
- **Impact**: A newly visible surface can lose direct light even without an occluder. The branch applies to authored and combustion point lights. This is an arithmetic counterexample. Its prevalence in game scenes remains unmeasured.
- **Related**: #6537, #3575, #4940. The soft-shadow guard checks only the two `lightDiskRadius` definitions. `fresh_estimate` omits distance and the final threshold.
- **Suggested Fix**: Use the canonical source radius and preserve valid low-weight selections through normalization. Test a single light across distances and a mixed cluster with reuse and the normal weight clamp. Rebuild both variants.

### REN-2026-12-31-D8-01: The embedded fire passes use different fade widths

- **Severity**: MEDIUM
- **Dimension**: Volumetrics
- **Location**: [local_grid_params.glsl](../../crates/renderer/shaders/include/local_grid_params.glsl) (`localBoxFade`), [volumetrics_inject.comp](../../crates/renderer/shaders/volumetrics_inject.comp) (`main`, `keep`), [composite.frag](../../crates/renderer/shaders/composite.frag) (`localFireMarch`), [volumetrics.rs](../../crates/renderer/src/vulkan/volumetrics.rs) (`VOLUMETRICS_INJECT_COMP_SPV`)
- **Status**: NEW · committed in `7a48bd724`
- **Description**: The shared `LOCAL_GRID_FADE_CELLS` changed from 8 to 16. Only the composite module was regenerated. The embedded injector still removes the coarse share over eight cells.
- **Evidence**: Substituting only the baseline generated header reproduced the embedded injector byte for byte (SHA-256 prefix `423307159a51`). The HEAD build yields `efe91e336cd2`. In the disassembly `localBoxFade` multiplies cell width by 8 in the embedded module and 16 in the rebuild. Composite uses 16. At depth eight cells, the coarse weight is 1 − smoothstep(0, 8, 8) = 0 and the local weight is smoothstep(0, 16, 8) = 0.5. Matching widths give 0.5 each.
- **Impact**: Equal input fields at that position contribute only half the intended extinction and scattering weight. The separate local emission scale of 0.5 is intentional. The weight calculation alone does not predict pixel brightness or prove a visible seam.
- **Related**: #6533 and the [fire handoff design](../engine/fire-volumetrics-plan.md). This mismatch is independent of the pre-existing sky artifact and earlier reports of flat box faces.
- **Suggested Fix**: Regenerate the injector from the current header and check the full artifact set. Compare gas crossing a box face at a fixed pose and simulation step.

### REN-2026-12-31-D2-01: The cache view labels skipped lookups as misses

- **Severity**: MEDIUM
- **Dimension**: Debug/Telemetry
- **Location**: [triangle.frag](../../crates/renderer/shaders/triangle.frag) (`shade_fragment`, `cacheResolved`, `cacheViewState`), [render_debug.rs](../../crates/renderer/src/vulkan/render_debug.rs) (`the_radiance_cache_view_reports_the_lookups_level_and_hit`)
- **Status**: NEW · modified file only, blob `3c515c572`
- **Description**: With telemetry off, the short circuit prevents `radianceCacheQuery` from running. The false arm still increments `rtCacheMisses`. For a path with a surface, the debug view sets state 1, the miss colour, despite [RCG-DBG-001](../engine/radiance-cache.md) reserving magenta for no lookup.
- **Evidence**: The guard starts its slice at the query call, excluding the predicate to its left. I ran `--cornell --bench-mode renderer-static --bench-frames 10 --upscaler taa --rt-test-ray-quality-tier 2 --render-debug-mode radiance_cache` with screenshots, toggling only `--rt-test-lod-telemetry`. Exactly 535,900 pixels went from black (level-zero miss colour) to blue (level-zero hit), including (640, 360). The same 259,184 pixels stayed magenta. The disabled query and the incorrect state assignment are confirmed in the shader.
- **Impact**: The view confuses disabled work with a failed lookup. The host reads the counters only under telemetry, so the comparison does not imply a bogus default `gi.cache` fraction.
- **Related**: #7849 already tracks the atomic cost. This finding concerns the newly misleading diagnostic.
- **Suggested Fix**: Base both the counter update and view state on whether a lookup ran. Check disabled, no-surface, miss and hit cases and repeat the paired capture.

### REN-2026-12-31-D12-01: The new timer key stops the binary tests from compiling

- **Severity**: MEDIUM
- **Dimension**: Debug/Telemetry
- **Location**: [main.rs](../../byroredux/src/main.rs) (`BENCH_GPU_KEYS`, `every_bench_gpu_bracket_reaches_the_overlay_rows_and_the_hitch_line`, `bench_gpu_keys_match_the_reported_bracket_order`)
- **Status**: NEW · modified file only, blob `408d470c2`
- **Description**: Production gained a 31st key and sample. The independent reader table, active-value fixture and expected count still cover 30.
- **Evidence**: Two filtered binary test builds failed with E0277 comparing the 30-element result of `READERS.map` with the 31 keys. The fixture ends at terrain patch BLAS. The order test separately asserts 30. The 38 selected tests pass at HEAD.
- **Impact**: All binary tests are blocked before execution in that snapshot. The normal executable built and emitted the new timer.
- **Related**: #8024 owns the spatial measurement. #7386 and #6337 introduced the reader and order guards.
- **Suggested Fix**: Add the spatial alias and a distinct active measurement to the fixture, update the expected count and rerun all three benchmark guards.

### REN-2026-12-31-D3-01: The standalone combustion candidate shader blocks the artifact check

- **Severity**: MEDIUM
- **Dimension**: GPU-Struct Layout
- **Location**: Untracked crates/renderer/shaders/combustion_light_candidates.comp (`main`), [local_grid_params.glsl](../../crates/renderer/shaders/include/local_grid_params.glsl) (`LocalGridParams`), [volumetrics_inject.comp](../../crates/renderer/shaders/volumetrics_inject.comp) (`accumulateCombustionLightMoment`)
- **Status**: NEW · untracked experiment only, source blob `192498744`
- **Description**: The artifact script discovers the file and stops at compilation. The shader includes the local-grid block without defining `LOCAL_GRID_PARAMS_BINDING` and relies on host-only constants including `COMBUSTION_SURFACE_LIGHT_BOOST`. Its adjacent binary still declares a `colour_lut` tail starting at byte 144, where the current block ends.
- **Evidence**: Running glslang directly exposed the errors hidden by the script's stdout redirection. Supplying the binding and five host constants in scratch allowed compilation. The producer bins relative to the camera and stores cubic metres at scale 65,536. The candidate uses the render origin and divides by 4,096 and 70³. A one-cubic-metre sample gives a radius of 0.022 m versus 0.620 m in `combustion_light_from_moment`. The candidate also writes radius and range where `GpuLight` expects falloff and source radius.
- **Impact**: The local check stops before it reports the tracked mismatches. The experimental output is disconnected. The running renderer still decodes on the CPU through `append_combustion_surface_lights`.
- **Related**: #6537. The struct census deduplicates by name and cannot check the meaning of four raw vectors.
- **Suggested Fix**: Make the shader reproducible with the standard build and compare a known moment with the host decoder, including a camera displaced from the render origin. Verify the packed lanes before connecting the output.

## Prioritized Fix Order

1. Correct the local point-light estimator before integrating it. Regenerate the committed injector and verify both fade weights.
2. Restore the benchmark test build and the full artifact check. Verify the detached decoder before enabling it.
3. Make skipped queries distinguishable in the cache view and repeat the Cornell comparison.

## Needs-RenderDoc

- Inspect a newly visible one-light receiver before and after the ReSTIR score change. Compare selected weight, visibility, ratio and direct radiance. Sample the fine and coarse fields at a shared box face with matched simulation state.
- The validation runs cover the exercised passes. Terrain patch rewrites and refits across a live boundary, animated skin and morph reuse, resize, failure recovery, persisted preset switching and the FP32 FSR path remain untested here. Later denoiser capture and transfer changes were outside the GPU build.

## Stale skill premises

- D7 still describes half-float history and 181 composite branches. `INDIRECT_HIST_FORMAT` is RGBA32F, `ATROUS_COLOR_FORMAT` is RGBA16F and `composite_frag_spv_matches_recompiled_branch_count` now pins 182.
- D12 has 29 user modes through `WaterCaustic` = 28. Its 72-query count matches HEAD. The local spatial split raises it to 74.
- D6 names a CDB test removed with the sidecar split. Its name survives in a source comment. See the previous report's D6-03. The shader reference's water atomic-add description remains stale under #8154.
