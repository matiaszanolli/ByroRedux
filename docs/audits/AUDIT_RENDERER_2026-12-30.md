**HEAD**: 286d4574f · **Baseline**: AUDIT_RENDERER_2026-12-27.md (`37779e405`) · **Audited**: 1–8, 10, 12 · **Unchanged since baseline (skimmed)**: 9, 11

# Renderer audit, 2026-12-30

## Executive Summary

**Nine findings, 0 critical, 3 high, 5 medium and 1 low.** The highest priorities are the undefined ReSTIR claim flag, continuing to draw without a valid ambient occlusion descriptor after two failures, and the second application of conductor tint during BGSM import. Two repository checks failed independently of the unit tests. Two embedded shaders lack the anvil change, and two new SSAO cleanup closures fail Clippy.

The audit used the 2026-12-27 path logs and the exact commit range above, including changes to callers outside the initial path filters. D10 changed through the sky upload and shader consumers. The three D11 hits in `byroredux/src/main.rs` concern gameplay modules and the HUD. The checks ran sequentially using the shared target and Rust 1.100.0. Deduplication used the suite's 208 open titles, closed issue searches and previous audits. Existing #8129 owns the general water energy and game review, and #8154 owns the idle accumulator. D8-01 isolates an additional error in how emitted light is treated.

### Guard results

The counts below are passing tests per invocation and overlap. `cargo test -p byroredux-renderer --lib` passed **1,846** tests with eight ignored GPU probes for clouds and the sky filter. Filters covered the binary and other crates separately. Core runs enabled `inspect`.

| Dimension | Checks and observations |
|---|---|
| 1 | Acceleration 157, ordering 4, binary 1. Checked the build-to-read barrier directly in production code. The order scan cuts at a named module after two earlier test modules. Its first matches are genuine. |
| 2 | Shader contracts 169, RT/cache/history 77. Inspected both triangle binaries for the claim path. |
| 3 | Scene/material 333, explicit layout and offset filters 16. Confirmed the new counter offset in SPIR-V. |
| 4 | Sync, pipelines and recording 49, binary rollback 2. Verified the pixel interlock extension and feature are required and enabled. |
| 5 | Memory and lifetime 58, SSAO/device 14. The unsafe-block lint failed at exactly two sites. |
| 6 | Material and hair 5, core 2, additional binary filters 107 with one unrelated Starfield survey ignored. Explicitly ran the ignored `cross_game_translation_completeness` under the data lock. All eight games passed their fill-rate floors. |
| 7 | Resolve, temporal signals, SVGF and budget 50. Checked history and spatial storage separately. |
| 8 | Water, caustics and volumetrics 245, fog 4. Followed the refraction hit, miss, underwater and total-internal-reflection paths. |
| 9 | Unchanged. Skin/palette 26, binary 7, core 1. `collect_skin_dispatches` coalesces duplicate entity IDs and checks residency. The binary's map type assertion is compile-time only. |
| 10 | Shader contracts 169, light history/uploads 11, binary 13 including two weather tests. The artifact gate failed twice on the same pair. |
| 11 | Unchanged. Post-processing and presentation 80, FSR SDK/ABI 8, binary default 1. Exercised Quality and forced dispatch failure. |
| 12 | Timers and debug 41, binary 68 including benchmark key order, material commands, Cornell and the weak source-scan cut guard. No dedicated hair counter test matched. |

Source checks establish text and ordering only. I checked the changed production paths behind the ReSTIR, SSAO, geometry readback, hair and shader guards. The guard gaps relevant to each defect appear below. The per-dimension logs, disassembly, hash comparisons and captures are retained in /tmp/audit/renderer/.

### GPU checks

I used the existing release executable under the suite locks with Xvfb and `BYRO_VALIDATION=1` on an RTX 4070 Ti. All 45 current committed SPIR-V blobs were present byte-for-byte in that executable. Its exact Rust build revision is unverified. All four processes exited cleanly with no logged VUID, validation error or synchronization hazard. Each run logged the same five unused vertex outputs at locations 6, 7, 20, 21 and 22. These runs provide no frame-time comparison.

| Scene | Result |
|---|---|
| FNV GSProspectorSaloonInterior, 16 static frames | Default FSR 3.1.4 Quality, FP16, 853×480 to 1280×720. The sampled frame emitted 803 of 803 eligible instances with zero missing rigid, skinned or SSBO entries. |
| Cornell, 8 static frames | With explicit Quality and `BYRO_FSR_FORCE_DISPATCH_FAIL=1`, the expected dispatch error announced the native HDR blit. The sample emitted 31 of 31. The benchmark preset field still names Quality. |
| Cornell hair stack, 30 TAA frames per pose | Manually replayed `cornell_hair_card_stack_matches_analytic_visibility` with `l2-hair-stack` and debug value 0x84000000 at the origin and offset (900, 0, 0). Each emitted 17 instances and uploaded one light. All 12 red-channel probes passed after sRGB decoding. The largest absolute error was 0.00485 against 0.01, on the card 0.03 units above the receiver. |

## RT Pipeline Assessment

- **Acceleration and SSBO indexing.** The hair fringe is raster-only. `split_hair_draw` clears `in_tlas` on the extra draw. `build_instance_map` and `build_and_upload_instances` both count resolved draws up to capacity. TLAS eligibility drops the fringe while retaining the mapped SSBO index for the next draw. The pre-TLAS acceleration build write-to-read dependency remains before the build. No new index shift or second hair caster was found.
- **Queries and reuse.** The surface shadow walk retains the per-card transmittance. The volumetric path also takes the hair coverage exception. The Cornell check measured the surface path only. The #8096 avalanche mix mirrors the host sequence across all three coordinates. The ordered interlock serializes claims, but D2-01 affects whether a fragment can claim at all.
- **Denoising.** The temporal output and next-frame history agree on RGBA32F. The first spatial pass reads current history and the later passes alternate separate RGBA16F outputs. The history format change supersedes the earlier description corrected by #8105. No new reprojection mismatch was found in this delta.

## GPU-Struct & Memory Assessment

- `GpuRayBudget` now has 21 words. Word 20 is at byte 80 in the shader and host, within the unchanged 256-byte stride. Upload and descriptor range follow the 84-byte struct. The readback invalidates before copying. D12-01 concerns the age of the sample. The radiance-cache header checks compare both layouts, with occupancy at 16 and entries at 32. Hair's bit 27 is outside the lighting byte.
- The SVGF reservation now bills **80 bytes per render pixel** across two slots, from 16 bytes of history, 8 of moments and two 8-byte spatial images per slot. The allocation formats, `SVGF_BYTES_PER_PIXEL` and [memory ledger](../engine/memory-budget.md) agree.
- In `read_runs_back`, #8097 moved failed copies through `release_after_failed_submit`. The success path releases staging. The error policy retains potentially pending resources. The geometry guard's positive helper check is stronger than its negative spelling check. The SSAO changes use the same failure policy. D4-01 concerns the descriptor left for the next draw.

## Findings

### REN-2026-12-30-D2-01: Fragments can enter the ReSTIR claim path with an undefined flag

- **Severity**: HIGH
- **Dimension**: Ray Queries
- **Location**: `crates/renderer/shaders/triangle.frag:196-202`, lines 1372–1385, 3983, 4733–4749 and 5471–5488 (`shade_fragment`, `main`)
- **Status**: NEW
- **Description**: The interlock change in `e8b5212f8` moved the claim into main. The private global `g_rs_claimValid` has no initializer. Only a participating surface assigns it, and that assignment writes true. [GLSL storage qualifiers](https://docs.vulkan.org/glsl/latest/chapters/variables.html#storage-qualifiers) leave such globals undefined until written.
- **Evidence**: A visible FX card returns from `shade_fragment` after the mask writes. A blended surface also fails `stableTemporalSurface`. Both can reach the conditional in main without assigning the flag. In both committed triangle variants the private Boolean has no initializer, the call precedes the interlock and load, and the sole store is `OpStore %g_rs_claimValid %true`. The passing `restir_only_stores_visible_opaque_surface_reservoirs` pins where the store occurs and misses this path.
- **Impact**: A non-claiming fragment could execute the atomic and reservoir writes with an unset pixel index, key and payload. This can affect other pixels' direct-light history.
- **Confidence**: High for the missing initialization in both binaries. No incorrect write or driver fault was observed.
- **Related**: #7958 fixed the overlapping-writer race. This is a separate initialization error in the new path.
- **Suggested Fix**: Initialize the flag to false before shading and set it only after publishing the claim data. Rebuild both variants and check early-return, blended and opaque invocations against a known reservoir.

### REN-2026-12-30-D4-01: SSAO initialization can resume rendering without a valid AO texture

- **Severity**: HIGH
- **Dimension**: Pipeline/RenderPass
- **Location**: `crates/renderer/src/vulkan/context/init_stages.rs:410-423` and 529–597 (`create_water_passes`, `create_ssao`), `crates/renderer/src/vulkan/context/resize.rs:455-548` (`recreate_texture_ssao_bindings`), `crates/renderer/shaders/triangle.frag:5108`
- **Status**: NEW
- **Description**: Failure to create the white AO placeholder is nonfatal. If `initialize_ao_images` also fails, the new recovery branches in `af6a30cb4` retire the failed pipeline and continue even when no fallback descriptor can be written.
- **Evidence**: Startup returns None with binding 7 unwritten. On resize after a successful initial SSAO creation, the old view has already been destroyed. The missing-placeholder arm logs the stale view and returns success. `ssao_init_failure_retires_pipeline_and_binds_placeholder` checks cleanup and return text without requiring `write_ao_texture` on a continuing path. The lit shader samples `aoTexture` at set 1, binding 7 (`crates/renderer/shaders/include/bindings.glsl:275`). The layout in `crates/renderer/src/vulkan/scene_buffer/buffers.rs:887-898` sets PARTIALLY_BOUND for bindings 5 and above. [Partially bound descriptors](https://docs.vulkan.org/spec/latest/chapters/descriptorsets.html) still require validity when dynamically used, as in [draw VUID 08114](https://docs.vulkan.org/refpages/latest/refpages/source/vkCmdDrawIndexed.html#VUID-vkCmdDrawIndexed-None-08114).
- **Impact**: A subsequent lit draw can use an unwritten descriptor or one referencing a destroyed view. This requires the placeholder failure plus an SSAO failure.
- **Confidence**: High for the control flow and descriptor requirement. The double failure was not injected. No in-flight destruction or device loss was observed.
- **Related**: #2141 covers a creation failure with a live placeholder. #8124 adds the image-initialization failure arms. The sampled-image exception suggested in the 2026-08-20 safety audit does not apply to this dynamic read.
- **Suggested Fix**: Require a valid AO binding before startup or recreation reports success. Propagate failure when both providers are absent and validate both failure sequences before changing Vulkan state.

### REN-2026-12-30-D6-01: BGSM import applies conductor tint twice

- **Severity**: HIGH
- **Dimension**: NIFAL Material
- **Location**: `byroredux/src/asset_provider/material/merge/bgsm.rs:634-659` and 858–873 (`merge_bgsm_arm`), `byroredux/src/asset_provider/material/mod.rs:192-211` (`conductor_diffuse_tint`), `byroredux/src/material_translate/core.rs:148`
- **Status**: NEW
- **Description**: The sidecar split in `0a0bab8d3` added a second enabled-specular block. Both blocks tint the same diffuse colour when derived metalness exceeds 0.5. No intervening operation restores the input.
- **Evidence**: The baseline arm called the helper once. With the existing white-specular fixture in `byroredux/src/asset_provider/tests/bgsm_merge.rs:1813-1835`, input [0.2, 0.4, 0.6] gives [0.6, 0.7, 0.8] after one half blend and [0.8, 0.85, 0.9] after two. The passing test asserts only that the tint changed. `translate_material_with_provenance` forwards that colour and `crates/renderer/shaders/triangle.frag:1588` multiplies albedo by it.
- **Impact**: Affected materials receive 75% of the authored specular colour where the documented weight is 50%. This changes albedo and conductor reflectance throughout the affected BGSM draws.
- **Confidence**: High from the branch diff and arithmetic. These values are derived from the fixture, without an image measurement.
- **Related**: #8062 split the module. #1591 governs the multiplier-free tint. D6-03 covers lost tests.
- **Suggested Fix**: Keep one computation of the leaf scalars and tint, preserving the later near-mirror adjustment. Assert the translated RGB values for both enabled and disabled specular input.

### REN-2026-12-30-D5-01: Two SSAO cleanup closures fail the renderer unsafe-block lint

- **Severity**: MEDIUM
- **Dimension**: Memory/Lifecycle
- **Location**: `crates/renderer/src/vulkan/context/init_stages.rs:568-570` (`create_ssao`), `crates/renderer/src/vulkan/context/resize.rs:526-528` (`recreate_texture_ssao_bindings`)
- **Status**: Regression of #1904
- **Description**: Both new destroy closures passed to `release_after_failed_submit` lack a safety explanation for destruction.
- **Evidence**: `cargo clippy -p byroredux-renderer --no-deps -- -D clippy::undocumented_unsafe_blocks` exited 101 with exactly these two diagnostics. The library-only invocation agreed. `crates/renderer/src/lib.rs:21` denies the lint.
- **Impact**: The renderer CI gate fails. The missing explanation concerns when the helper permits destruction after a failed submission.
- **Confidence**: Confirmed by Clippy. The diagnostics do not establish premature destruction.
- **Related**: #8124, D4-01.
- **Suggested Fix**: Document the device and allocator lifetime, ownership and completion guarantee at each unsafe closure. Rerun the CI invocation.

### REN-2026-12-30-D6-02: Fading test-only hair still selects the opaque pipeline

- **Severity**: MEDIUM
- **Dimension**: Material Table
- **Location**: `byroredux/src/render/hair_edges.rs:37-45` and 137–141 (`split_hair_draw`), `byroredux/src/render/static_meshes.rs:783-787` and 1278–1283 (`build_static_draw_command`), `crates/renderer/src/vulkan/context/build_and_upload_instances.rs:1126-1146` (`push_or_extend_batch`)
- **Status**: NEW
- **Description**: [HAIR-EDGE-007](../prd/hair-shading.md) requires a blended fade. Returning early when material alpha falls below one preserves the existing blend flag. A non-decal fibre with alpha testing alone has no blend marker.
- **Evidence**: `attach_blend_and_facing_markers` in `byroredux/src/material_translate/blend.rs:34-55` skips that case. `door_fade_system` writes `AnimatedAlpha` independently. The batch key remains opaque. With unit texture and vertex alpha, GREATER and a 0.302 threshold, 0.5 passes as solid and 0.25 discards. See `crates/renderer/shaders/triangle.frag:493-495` and 572–588. The passing fade test starts with `blended_draw`.
- **Impact**: A fading actor can retain solid strands until they disappear abruptly. The [hair census](../engine/hair-shading.md) lists 3,400 authored test-only Skyrim SE shapes. This is an input census, not an affected-draw count.
- **Confidence**: High for the stated draw state. The threshold example comes from `docs/data/hair-baseline/skyrim_se/phase2-hair-materials.txt:47-54`. That dump alone does not establish the example's blend marker. No live actor fade was captured.
- **Related**: #7776. The Cornell shadow test exercises a different property.
- **Suggested Fix**: Route faded test-only fibres through a single blended draw and test the transition above and below the authored threshold, including depth and coverage.

### REN-2026-12-30-D8-01: Water caustics modulate submerged surfaces' own emission

- **Severity**: MEDIUM
- **Dimension**: Water
- **Location**: `crates/renderer/shaders/water.frag:542-552` and 1217–1246 (`traceWaterRay`, `waterCausticFactor`), `crates/renderer/shaders/include/ray_hit.glsl:633-644` (`rayHitEmission`)
- **Status**: NEW
- **Description**: The new refraction path intends to redistribute sunlight. It applies the caustic factor after adding the material's own glow to the reflected colour proxy.
- **Evidence**: An above-water camera with a sunlit refraction hit receives albedo plus emission. A separate glow map can produce emission E even with black base colour. Before column absorption the excess term is E × (focus − 1) × sunShare. It varies with the wave slope even when no diffuse light is returned. The debug view compares total luminance and cannot isolate this term.
- **Impact**: Authored glow under shallow sunlit water can brighten and darken with the wave pattern. A passing mean-luminance check would still allow this.
- **Confidence**: High for the expression. The frequency and visual magnitude in shipped scenes are unmeasured.
- **Related**: `e38d80145`, [water design](../engine/watal.md), #8129 and #8154. Neither issue identifies the emissive-only case.
- **Suggested Fix**: Keep emission separate until after the sunlight adjustment and attenuate the combined result through the column. Compare a glow-only receiver and a diffuse control under moving waves.

### REN-2026-12-30-D10-01: The two embedded sky consumers omit the cloud anvil change

- **Severity**: MEDIUM
- **Dimension**: Sky/Weather
- **Location**: `crates/renderer/src/vulkan/context/frame_params.rs:1208-1211` (`pack_sky_dome`), `crates/renderer/shaders/include/clouds.glsl:669-680` (`cloud_march`), `crates/renderer/src/vulkan/composite.rs:84` and `crates/renderer/src/vulkan/sky_cube.rs:41`
- **Status**: NEW
- **Description**: The host uploads anvil strength in the second cloud-state lane. The source uses it to widen the top of the cloud layer. The committed composite and sky-cube modules embedded by `COMPOSITE_FRAG_SPV` and `SKY_CUBE_COMP_SPV` omit that operation.
- **Evidence**: `scripts/check-shader-artifacts.sh` exited 1, reporting only `crates/renderer/shaders/composite.frag.spv` and `crates/renderer/shaders/sky_cube.comp.spv`. Using glslang 11:16.4.0, both committed files exactly matched local builds of the parent of `7d32b1d64`. Their SHA-256 prefixes were 8b0eb83a and 241734bd. HEAD rebuilds produced 39ead4dd and be067146. The added lane read, smoothstep, power and coverage store are present only in the rebuilt sequence.
- **Impact**: Both sky consumers miss the new coverage adjustment for nonzero anvil. The repository reproducibility check fails even while the host transition tests pass.
- **Confidence**: Confirmed by the exact historical reconstruction and disassembly. No appearance judgment.
- **Related**: #7941 added the source feature. #7938 tracks cloud styles. This finding concerns the artifacts shipped by the renderer.
- **Suggested Fix**: Regenerate both affected modules using the repository compiler settings and rerun the full artifact gate. Verify a nonzero anvil with the rebuilt executable.

### REN-2026-12-30-D12-01: Hair walk telemetry marks an unused frame slot as sampled

- **Severity**: MEDIUM
- **Dimension**: Debug/Telemetry
- **Location**: `crates/renderer/src/vulkan/context/sync_and_acquire_frame.rs:80-110` (`sync_and_acquire_frame`), `crates/renderer/src/vulkan/scene_buffer/descriptors.rs:299-311` (`collect_hair_walk_exhausted`), `crates/renderer/src/vulkan/context/telemetry.rs:640-643` (`fill_hair_walk_stats`)
- **Status**: NEW
- **Description**: The hair counter is read on every slot acquisition. `HairWalkStats` promises a retired frame's count. Its sampled flag tests only whether the global frame counter has advanced.
- **Evidence**: `crates/renderer/src/vulkan/scene_buffer/buffers.rs:781-786` allocates two strides without seeding the counter. In `crates/renderer/src/vulkan/context/draw.rs:147-219` the read precedes the upload that calls `reset_ray_budget` in `crates/renderer/src/vulkan/context/build_and_upload_instances.rs:1462`. The draw driver advances the slot and frame counter at lines 669–670. Both slots therefore have a first read with no previous submission. A readback error also leaves the old count in place. `byroredux/src/commands/world_info.rs:772-789` trusts the sampled flag.
- **Impact**: At startup, `hair.walk` can report an unsupported zero or an arbitrary count. After a failed read it can repeat a prior count as current. This affects the diagnostic used for the shadow walk exhaustion metric.
- **Confidence**: High for the invalid sample sequence. No spurious nonzero count was captured.
- **Related**: #7776, HAIR-SHD-008. The separate image-health counters explicitly handle first use in `crates/renderer/src/vulkan/context/init_stages.rs:1215-1228`.
- **Suggested Fix**: Track a completed submission per slot and publish a sample only after a successful read of such a slot. Test cold startup, the first reuse and a failed read.

### REN-2026-12-30-D6-03: The sidecar split removed 18 merge tests

- **Severity**: LOW
- **Dimension**: NIFAL Material
- **Location**: `byroredux/src/asset_provider/material/merge/mod.rs:1-25` and line 308 (`merge_external_material`), `byroredux/src/asset_provider/material/merge/bgsm.rs:449` (`merge_bgsm_arm`)
- **Status**: NEW
- **Description**: The move to separate sidecar modules dropped seven inline test modules from the former *asset_provider/material/merge.rs*.
- **Evidence**: At the baseline the retired file contained 18 tests starting in the module at line 1969. The replacement directory contains zero inline tests and none of those 18 function names were found elsewhere in tracked Rust. The list and arm comparison are preserved in the scratch logs. Cases include CDB opacity, missing colour textures, provenance, blend factors and the BGSM arm size limit.
- **Impact**: Green test runs no longer exercise those specific checks. Other material tests remain. This does not establish that each behaviour is otherwise untested, or that the deleted tests would have caught D6-01.
- **Confidence**: Confirmed deletion and name search. Equivalent coverage under different names was not exhaustively classified.
- **Related**: #8062, D6-01.
- **Suggested Fix**: Port the behavioural tests beside the relevant arms. Update the structural checks for the split and account explicitly for superseded cases.

## Prioritized Fix Order

1. Define the ReSTIR claim state and enforce a valid AO provider before continuing a draw (D2-01, D4-01). Cover the SSAO cleanup safety conditions in the same review (D5-01).
2. Restore the single conductor tint and the sidecar guard coverage (D6-01, D6-03). Regenerate both sky modules and require artifact parity (D10-01).
3. Verify fade coverage and emissive isolation on controlled geometry (D6-02, D8-01). Require a valid retired sample before using hair exhaustion numbers (D12-01).

## Needs-RenderDoc

- Inspect non-claiming FX and blended invocations alongside an opaque winner. Inject the missing placeholder plus AO initialization failure at startup and resize under validation. The successful GPU runs did not exercise those failures.
- Compare a test-only actor fade, a BGSM conductor, a submerged independent glow map and a nonzero-anvil sky. The Cornell probes cover shadow transmittance only. The four-game water review, parked SVGF convergence and a visual fallback comparison remain unmeasured.
- FP32 FSR, live preset switching, persisted-setting precedence and the eight ignored cloud/sky GPU tests were untested. The forced fallback log proves the recovery branch executed. It does not certify the pixels or history reset.

## Stale skill premises

- D7 describes history and the spatial pair as sharing RGBA16F. Since `e86b0e970`, `INDIRECT_HIST_FORMAT` is RGBA32F and `ATROUS_COLOR_FORMAT` remains RGBA16F.
- D12 lists 28 user modes and maximum 27. `RenderDebugMode::USER_MODES` now contains 29, ending at `WaterCaustic` = 28. The generated maximum agrees.
- The [shader pipeline reference](../engine/shader-pipeline.md) still attributes a caustic atomic add to water in the shader table at line 28. Its binding table at line 989 correctly describes the unused image. The surviving glass accumulation path is distinct. Track the wording with #8154.
