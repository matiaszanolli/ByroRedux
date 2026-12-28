# Vulkan Renderer

The renderer is a Vulkan 1.3 implementation built on `ash` (raw Vulkan
bindings), `ash-window` (surface creation), and `gpu-allocator` (GPU
memory). It supports `VK_KHR_ray_query` for hardware ray-traced shadows,
reflections, and bounded material-aware path-traced GI on RTX-class hardware
and falls back to non-RT rendering on devices without the extension. The Vulkan 1.3
`Synchronization2` device feature is enabled.

Source: `crates/renderer/src/vulkan/`

> **Status note (2026-08-15).** Reconciled through the RT-lighting/material
> recovery work after Session 64: deterministic anchor comparison, persistent
> TLAS/cluster integrity telemetry, the physical XCLL directional path,
> scale-aware secondary-ray origins, generated material flags, and material /
> light provenance commands. Per-frame benchmark numbers are tracked in
> [ROADMAP.md](../../ROADMAP.md), not duplicated here. The detailed recovery
> gates and remaining Cornell/RT-LOD work live in
> [RT Lighting and Material Correctness Recovery](rt-lighting-material-recovery.md).

## High-level capabilities

- **Full Vulkan init chain** with validation layers in debug builds
- **RT acceleration structures**: BLAS per mesh + per-skinned-entity BLAS
  refit + TLAS rebuilt per frame in `DEVICE_LOCAL` memory, gated by an
  `AS_BUILD → ray-query-consumer` memory barrier, LRU eviction (budget =
  `blas_budget_for_heap`: `(device_local − reserved) / 3`, clamped to
  256 MB…1 GiB), `ALLOW_COMPACTION` + async occupancy query + compacted copy
  (M36: 20–50% BLAS memory reduction), batched build submission
- **Multi-light SSBO**: up to `MAX_LIGHTS = 1023` point / spot / directional
  lights consumed by the fragment shader, with reservoir-selected
  `VK_KHR_ray_query` visibility and a per-light `falloff_exponent`
  attenuation contract
- **Streaming RIS direct lighting** (M31.5): 16 independent weighted reservoirs
  per fragment (`NUM_RESERVOIRS = 16`), each sampled from the full cluster
  proportional to luminance;
  unbiased W = resWSum / (K · w_sel) clamped at 64×
- **G-buffer** (7 auxiliary attachments + the HDR color target): octahedral
  normal, motion vector, mesh ID, raw indirect, albedo, FSR reactive, and FSR
  transparency/composition
- **SVGF temporal denoiser** for indirect lighting — motion-vector reprojection,
  mesh-id disocclusion, albedo-demodulated accumulation
- **Composite pass**: direct + denoised indirect reassembly (multiplies
  indirect by local albedo per #268's invariant) + water/glass caustic
  accumulators + sky, emitting **linear HDR** — tone mapping moved to the
  presentation pass when the render/output resolution split landed (#4202).
  Bloom's own pyramid dispatches AFTER this pass and adds itself back onto
  composite's output in place (#2796 / REN-D16-01) — see the Bloom bullet
  below.
- **TAA** (M37.5): `taa.comp` with Halton(2,3) projection jitter (period 16
  per #1093), motion-vector reprojection, Catmull-Rom 9-tap history resample,
  3×3 YCoCg neighborhood variance clip (mean ± 1.5σ, #1108), mesh-id and
  octahedral-normal history rejection, luma-weighted α = 0.1 blend
- **Clustered lighting** (`cluster_cull.comp`) — 16×9×24 froxel grid
  (`CLUSTER_TILES_X/Y` × `CLUSTER_SLICES_Z`), up to 512 lights per cluster,
  frustum assignment for direct shading candidates plus fence-lagged overflow,
  drop-count, and high-water telemetry
- **SSAO** (`ssao.comp`) compute pass with noise texture + kernel samples
- **Disney BSDF** (#1248–#1257): per-material IOR → Fresnel F0, Burley
  retro-reflective diffuse + Hanrahan-Krueger fake-SSS subsurface + Fresnel
  sheen, anisotropic GGX (`ax`/`ay` from perceptual roughness + anisotropy);
  gated on the game-agnostic `MAT_FLAG_PBR_BSDF` material flag. Reference
  impl + canonical values from knightcrawler25's GLSL-PathTracer (MIT)
- **Water** (M38): `water.vert`/`water.frag` surface pipeline sharing the
  main render pass; RT reflection/refraction + sun-driven caustic synthesis
  (#1210), underwater tint
- **Bloom** (M58): separable down/up pyramid (`bloom_downsample.comp` +
  `bloom_upsample.comp`, `BLOOM_MIP_COUNT = 5`) applied to scene HDR by a
  third compute shader, `bloom_apply.comp`, **after** composite (#2796)
- **Volumetric lighting** (M55): froxel 3D-texture pipeline
  (`volumetrics_inject.comp` + `volumetrics_integrate.comp`); TLAS shadow
  raymarch + Henyey-Greenstein phase injection and ray-march integration
  are live, and the scattering output is consumed by composite
  (`VOLUMETRIC_OUTPUT_CONSUMED = true`)
- **egui debug overlay**: dedicated `LOAD`-op render pass over the swapchain,
  driven by `egui-ash-renderer` (shares the engine allocator)
- **Per-pass GPU timers** (#1194): one `VkQueryPool` per frame-in-flight slot
  bracketing every major GPU pass for measured (not guessed) per-pass cost
- **Pipeline cache** persisted to disk (10–50 ms cold init → <1 ms warm)
- **Shared `VkSampler`** across all textures, 16× anisotropic filtering
  when the device exposes it
- **Per-image semaphore synchronization** with 2 frames in flight
- **Atomic swapchain handoff** during resize (no dropped frames, no torn submits)
- **Deferred texture/mesh destruction** (two-frame countdown) so dynamic UI
  texture updates don't stall the graphics queue
- **Depth format autodetect** with fallback chain D32→D32S8→D24S8→D16
- **Backface culling** with confirmed NIF/D3D clockwise winding convention
- **DDS texture loading**: BC1 / BC3 / BC5 + DX10 with mipmaps
- **Global geometry SSBO** (#294): per-draw vertex/index buffer rebinds
  eliminated — one SSBO indexed by `mesh_handle` for all meshes
- **Multi-draw indirect**: identical meshes collapse into one
  `cmd_draw_indexed_indirect` per batch (#309), instead of per-batch
  per-instance `cmd_draw_indexed`

### Historical changelog (date-stamped)

- **Session 11 sync/cache hardening** (#313, #316, #317, #392, #415, #416,
  #420, #422, #426): `VkPipelineCache` threaded through every pipeline
  create site, per-(src, dst, two_sided) blend pipeline cache, TLAS build
  barrier widened to COMPUTE_SHADER, `TRIANGLE_FACING_CULL_DISABLE` on
  TLAS instances gated on the `two_sided` flag, `gl_RayFlagsTerminateOnFirstHitEXT`
  on reflection + glass rays, SVGF history age as a weighted average
  (Schied 2017 §4.2), BLAS compaction leak fixed on partial OOM,
  empty-TLAS `VUID-VkBufferCopy-size-01988` / `-size-01188` suppression
  via size=0 guard, and an opt-in global lock-order graph for cross-thread
  ABBA detection.
- **Session 12 material plumbing + RT correctness** (2026-04 sweep):
  BSShaderTextureSet slots 3/4/5 (parallax / env cube / env mask)
  routed to the per-instance shader struct with `parallaxHeightScale` /
  `parallaxMaxPasses` (#452 + #453), parallax-occlusion fragment branch
  guarded on a non-zero parallax index using screen-space derivatives,
  window portal ray fires along `-N` not `-V` with a grazing-angle gate
  so oblique windows actually transmit (#421). SPIR-V reflection via
  `rspirv` cross-checks every descriptor layout against the shader's
  declared bindings at pipeline create time (#427); mismatch = hard fail
  instead of silent undefined behaviour at dispatch.
- **POM material-hit parity** (2026-07-29): primary POM now prefers the
  authored/synthesized vertex tangent (with the render-origin-relative
  derivative frame retained as a zero-tangent fallback) and spends the
  authored layer budget adaptively toward grazing angles. Reflection, GI,
  refraction-terminus, water, and material-aware shadow hits reconstruct a
  view-facing tangent frame from committed-hit barycentrics and resolve the
  same height-displaced material UV before sampling albedo, alpha, or glow.
  The acceleration structure remains the authored triangle mesh, so POM
  changes material detail but does not claim displaced silhouettes.
- **GPU skinning** (M29 Phase 1+2, sessions 18–20; bone-palette M29.5/M29.6):
  see the [GPU skinning](#gpu-skinning) section below.
- **Caustic scatter** (M22 / #321 Option A): `caustic_splat.comp` projects
  refracted-light splat per refractive-source pixel into a scalar
  R32_UINT accumulator; composite samples and adds it to direct lighting.
  RT-enabled gates land in #640 — both shader-side (`sceneFlags.x < 0.5`
  early-out) and CPU-side (skip dispatch when no TLAS handle for the
  frame), plus `OPAQUE | TerminateOnFirstHit` ray flags.
- **Material-table R1 refactor** (#785, post-Session-12): the per-material
  fields that previously lived on every per-instance struct were collapsed
  into a deduped per-frame `MaterialTable` SSBO indexed by
  `material_id: u32`. `GpuInstance` shrank to 112 bytes at R1 (160 bytes
  today — 128 B as of #2219, then 160 B as of #3231's morph-target fields);
  `GpuMaterial` was 300 bytes at R1 (448 bytes today,
  since `1d94eb24`'s cross-game texture-role unification). See
  [Material table](#material-table-r1).
- **Disney BSDF** (#1248–#1257, 2026-05): IOR-derived Fresnel F0, Burley +
  HK + sheen diffuse lobe, anisotropic GGX, input-domain clamps.
- **Water + water-side caustics** (M38 / #1210 Phases A–E, 2026-05-22/23):
  `water_caustic_accum` per-FIF image cleared before the main render pass,
  written by `water.frag`'s `imageAtomicAdd`, sampled by composite.
- **Material-feature flag rename** (Stage 3, `ae364e29`): the per-material
  feature bits dropped their `BGSM_` prefix; the shader reads game-agnostic
  `MAT_FLAG_*` names. All shader-visible material flags now come from the
  build-generated shader include and are pinned bit-for-bit against Rust;
  `BGSM_AUTHORED` remains intentionally host-only provenance.

## Module map

```
crates/renderer/src/vulkan/
├── mod.rs              Re-exports
├── instance.rs         Create VkInstance with extensions + validation layer
├── debug.rs            VK_EXT_debug_utils → log crate
├── surface.rs          ash_window::create_surface wrapper
├── device.rs           Physical + logical device selection (queue families,
│                       extensions, RT + Synchronization2 capability detection)
├── swapchain.rs        Format / present mode / extent selection, image views
│                       (FIFO/MAILBOX with a `present_mode` override)
├── sync.rs             Per-frame semaphores + fences (2 frames in flight)
├── allocator.rs        gpu-allocator wrapper for VkBuffer / VkImage
├── buffer.rs           Vertex / index / uniform buffer creation, staging
├── pipeline.rs         Graphics pipeline + pipeline cache persistence
├── descriptors.rs      Descriptor set layouts (UBO, SSBO, samplers, AS)
├── compute.rs          Compute pipeline utilities (shared by SSAO/SVGF/TAA/
│                       cluster_cull/skin/bloom/volumetrics)
├── material.rs         GpuMaterial + MaterialTable::intern (R1 dedup), the
│                       MAT_FLAG_* / MATERIAL_KIND_* feature-flag constants
├── scene_buffer/       Per-frame scene SSBO/UBO (Session 35 split into:
│                       constants / gpu_types / buffers / upload / descriptors)
├── acceleration/       BLAS + TLAS lifecycle (Session 35 split into:
│                       constants / types / predicates / blas_static /
│                       blas_skinned / tlas / memory). Per-skinned-entity
│                       BLAS refit, scratch buffer reuse + serialise barrier,
│                       LRU eviction, compaction (ALLOW_COMPACTION + query + copy)
├── skin_compute.rs     M29 GPU pre-skinning + M29.5/M29.6 bone-palette
│                       compute pipelines, per-entity SkinSlot output SSBO,
│                       persistent bind-inverses SSBO + slot pool
├── gbuffer.rs          G-buffer attachments: octahedral normal, motion
│                       vector, mesh ID, raw indirect, albedo
├── svgf.rs             SvgfPipeline — temporal accumulation denoiser for
│                       indirect lighting (motion reprojection + mesh-id
│                       disocclusion + albedo-demodulated history)
├── taa.rs              TaaPipeline — Halton jitter, Catmull-Rom resample,
│                       YCoCg variance clamp, per-FIF ping-pong history
├── caustic.rs          CausticPipeline — refracted-light splat compute
│                       pass driving the glass/MultiLayerParallax accumulator (#321)
├── water.rs            WaterPipeline — water-surface draw variant of the
│                       main render pass (M38), RT reflection/refraction
├── water_caustic.rs    Per-FIF R32_UINT accumulator for water-side caustics
│                       (#1255 / Phase C of #1210), cleared before the render pass
├── composite.rs        CompositePipeline — direct + denoised indirect +
│                       caustic + volumetrics reassembly into render-res
│                       linear HDR; no tone map here (presentation.rs owns
│                       it) and no bloom (bloom_apply.comp adds it AFTER,
│                       see bloom.rs)
├── ssao.rs             SSAO compute pipeline (noise texture, kernel)
├── bloom.rs            Bloom pyramid (M58) — separable down/up compute
│                       passes plus bloom_apply.comp, which adds the result
│                       to composite's HDR output in place, after composite
├── exposure_meter.rs   Stage-1 auto-exposure meter — EV100 average of the
│                       post-bloom scene, per-FIF adaptation, writes the
│                       1×1 exposure texel FSR and presentation sample
├── presentation.rs     Output-resolution presentation pass —
│                       exposure multiply → IMGS/IMAD grade (§5482) →
│                       chroma compress (§5154) → `tonemap(compressed)`
│                       (ACES|AgX switch), underwater extinction,
│                       swapchain write
├── volumetrics.rs      Froxel volumetric pipeline (M55) — 3D-texture
│                       allocation + inject/integrate dispatch, output
│                       consumed by composite
├── egui_pass.rs        egui debug overlay render pass (LOAD-op over swapchain)
├── gpu_timers.rs       Per-pass VkQueryPool timestamp brackets (#1194)
├── reflect.rs          SPIR-V reflection cross-check (`rspirv`) — every
│                       descriptor layout validated against shader bindings
│                       at pipeline create time (#427)
├── texture.rs          DDS upload (RGBA + BC*), staging, layout transitions
├── dds.rs              DDS header parser (BC1/BC3/BC5 + DX10 extended, mips)
└── context/
    ├── mod.rs          VulkanContext struct definition + new() / Drop
    ├── draw.rs         draw_frame() — per-frame command recording + submission
    ├── resize.rs       recreate_swapchain() — atomic handoff on window resize
    ├── resources.rs    register_ui_quad, log_memory_usage,
    │                   swapchain_extent
    ├── helpers.rs      find_depth_format, create_render_pass, create_framebuffers
    └── screenshot.rs   ScreenshotBridge / readback copy for debug captures
```

The split between `vulkan/*.rs` (low-level building blocks and per-pass
pipelines) and `vulkan/context/*.rs` (the orchestration layer that owns all
of them) keeps each file manageable. `VulkanContext::new()` walks the init
chain; `VulkanContext::draw_frame()` records and submits a frame.

## Initialization Chain

`VulkanContext::new()` performs the full init chain. Each step is in its
own module so the call sequence reads as a recipe:

| Step | Module | What |
|---|---|---|
| 1 | — | Load Vulkan entry points via `ash::Entry::load()` |
| 2 | `instance.rs` | Create `VkInstance` (API 1.3, platform extensions, validation layer if debug) |
| 3 | `debug.rs` | Set up `VK_EXT_debug_utils` messenger routing to the `log` crate |
| 4 | `surface.rs` | Create `VkSurfaceKHR` from raw window handles via `ash-window` |
| 5 | `device.rs` | Pick physical device — checks swapchain extension, queue families, `VK_KHR_ray_query`, and `Synchronization2` |
| 6 | `device.rs` | Create logical device with graphics + present queues + RT extensions when available |
| 7 | `allocator.rs` | Create the `gpu-allocator` instance (Vulkan backend) |
| 8 | `swapchain.rs` | Create the swapchain (sRGB B8G8R8A8, present mode chosen with a `present_mode` override, clamped extent) |
| 9 | `context::helpers` | Pick depth format (D32→D32S8→D24S8→D16) and create the depth image |
| 10 | `context::helpers` | Create the render pass (color + depth, CLEAR load op, PRESENT_SRC final layout) |
| 11 | `context::helpers` | Create framebuffers per frame-in-flight slot (HDR + G-buffer + depth attachments) |
| 12 | `pipeline.rs` | Load the pipeline cache from disk (if present) and create the graphics pipeline |
| 13 | `descriptors.rs` | Create descriptor set layouts for the UBO/SSBO/sampler/AS bindings |
| 14 | `context::mod` | Create the command pool (per-buffer reset) and command buffers |
| 15 | `sync.rs` | Create per-frame sync objects (2 frames in flight, fences signaled) |

The `VulkanContext` struct holds the device, queues, swapchain images,
framebuffers, descriptor sets, pipelines, sync objects, mesh registry,
texture registry, scene SSBOs, RT acceleration manager, and all the
per-pass pipelines (SVGF, TAA, caustic, water, bloom, volumetrics, SSAO,
composite, egui). [`Drop`](../../crates/renderer/src/vulkan/context/mod.rs)
tears everything down in reverse order under `device_wait_idle()`, with a
panic-unwind guard (#1128) so the teardown `debug_assert`s don't fire
during a panic. **Important ordering constraint (#1406):** `AllocatorResource`
must be removed from the ECS `World` *before* `VulkanContext::drop()` is
reached — the allocator's own `Drop` holds a live `Arc<Device>` and will
call into the Vulkan driver; if the `World` outlives the `VulkanContext`
the allocator fires after the logical device has already been destroyed.

## Per-frame draw

`VulkanContext::draw_frame(world, ...)` in [`vulkan/context/draw.rs`](../../crates/renderer/src/vulkan/context/draw.rs) does (roughly, in order):

1. Wait for the in-flight fence for this frame slot **and** the previous
   slot (cross-slot wait — the shared scratch / SSBO invariant).
2. Read back any pending screenshot from the prior frame.
3. Acquire the next swapchain image (handle `ERROR_OUT_OF_DATE_KHR` → swap).
   `vkAcquireNextImageKHR` is host-side, so there is no GPU timer here: the
   wait is timed on the CPU (`CpuFrameTimings.acquire_ms`), which is what makes
   a FIFO-present block attributable (#4981).
4. Reset the fence and command buffer; run the deferred-destroy tick
   (after the wait, so freed handles are guaranteed GPU-idle — #418).
5. Walk the ECS via `build_render_data` to collect visible mesh handles,
   transforms, the per-frame `MaterialTable`, light sources, decals, and
   skinned-mesh bone palettes.
6. Update the camera UBO (`GpuCamera`, 384 bytes) — view + prev-view-proj
   + inverse(viewProj) + **Halton jitter** for TAA + `rt_flag` (1.0 only
   when ray_query is supported AND the TLAS is written for this frame;
   `patch_camera_rt_flag` flips it in-place after `write_tlas` succeeds,
   killing the cell-load warmup flash — #1227). The motion-vector
   attachment is computed from **un-jittered** positions.
7. Update the scene SSBO with the per-frame `GpuLight` array (point/spot/dir,
   capped at 1023 with submitted/uploaded counts retained) and upload the
   `MaterialTable` SSBO (binding 13).
8. **Bone-palette skin chain** (M29.5/M29.6) — dispatch `skin_palette.comp`
   to write per-entity bone-world matrices into the persistent palette SSBO,
   then `skin_vertices.comp` (M29) to write pre-skinned vertices into each
   entity's `SkinSlot` output SSBO. Gated per-entity on `pose_dirty`
   (#1195/#1196) — idle NPCs skip both dispatch and the BLAS refit.
9. **Skinned BLAS refit** — for every dirty skinned entity, refit its BLAS
   (`mode = UPDATE`, `src == dst`) against the new vertex data, with
   `record_scratch_serialize_barrier` between iterations so actors don't
   race the shared scratch buffer (#642). Barrier chain:
   `COMPUTE_WRITE → AS_BUILD_INPUT_READ`, then `AS_BUILD_WRITE → AS_BUILD_INPUT_READ`.
10. Rebuild/refit the TLAS over visible BLASes — `build_tlas` overrides the
    per-mesh BLAS lookup with `skinned_blas[entity_id]` whenever
    `DrawCommand.bone_offset != 0`. `ACCELERATION_STRUCTURE_BUILD_KHR |
    ACCELERATION_STRUCTURE_WRITE_KHR → FRAGMENT_SHADER | COMPUTE_SHADER |
    ACCELERATION_STRUCTURE_READ_KHR` memory barrier gates the ray-query
    consumers — the frame's only AS_WRITE→AS_READ barrier, publishing both
    the skinned BLAS refits and the TLAS build (#2931). There is no
    HOST-source barrier on this path; the TLAS instance staging buffer's
    `HOST_WRITE → TRANSFER_READ` barrier is a separate, earlier step that
    orders the host write against its own staging→device-local copy.
11. Dispatch `cluster_cull.comp` to assign lights to froxel clusters.
12. Clear the `water_caustic_accum` image **before** the main render pass
    (so `water.frag`'s in-pass `imageAtomicAdd` accumulates) with a
    TRANSFER→FRAGMENT_SHADER barrier.
13. Begin the main render pass into the HDR + G-buffer attachments. Instanced
    draw batching merges identical `mesh_handle` draws sharing pipeline /
    two-sided / layer state; the global geometry SSBO means no per-draw VB/IB
    rebind, and there are no per-draw push constants — `triangle.vert` reads
    each draw's model matrix, bone offset and material index from the
    instance SSBO through `gl_InstanceIndex`. After opaque + alpha-blend draws but before
    `cmd_end_render_pass`, the `WaterPipeline` records water-surface draws
    (depth write off, G-buffer attachments masked off so water never
    pollutes SVGF inputs).
14. End the main render pass.
15. Dispatch `svgf_temporal.comp` for indirect-light denoise.
16. Dispatch `caustic_splat.comp` to project refracted-light splats for
    glass / MultiLayerParallax into the scalar caustic accumulator (skipped
    when no TLAS handle is available — #640).
17. Dispatch the volumetric inject + integrate passes (M55 — live:
    `VOLUMETRIC_OUTPUT_CONSUMED` is true, composite applies the froxel
    transmittance + in-scatter unconditionally, #3573).
18. Dispatch `ssao.comp` for screen-space ambient occlusion.
19. Dispatch the **scene-composition** pass to assemble
    `direct + indirect * albedo + caustics + volumetrics + sky` into a
    **render-resolution linear-HDR** image. This pass no longer tone-maps and
    no longer writes the swapchain — both moved downstream when the
    render/output resolution split landed.
20. Dispatch the bloom down/up pyramid over composite's HDR output; `bloom_
    apply.comp` adds `up_mips[0]` back in place (#2796).
21. Dispatch `exposure_meter.comp` (Stage 1): meters the post-bloom scene
    and adapts the per-FIF 1×1 exposure texel FSR and presentation read.
22. Dispatch `taa.comp` for temporal AA; resolves the post-bloom scene
    (#3572). **Skipped entirely under `--upscaler fsr3`** — FSR owns
    temporal reconstruction and the two are mutually exclusive (the TAA
    pipeline is not even created).
23. Record the **frame upscale**: the FSR 3.1 dispatch, or a native blit
    under `--upscaler taa` (where render and output extents are equal). Either
    way the result is an output-resolution HDR image, which gives FSR one
    explicit frame-graph slot instead of letting a later pass silently
    bilinear-scale its inputs.
24. Dispatch the **presentation** pass, in this order: `exposed = scene ×
    exposureTex` (the meter's per-FIF exposure), the #5482 IMGS/IMAD grade
    on the exposed radiance (saturation → contrast with the shadow toe →
    brightness → cinematic tint), the #5154 luma-preserving chroma compress
    — `compressed = mix(luma(graded), graded, 2^(-0.25·lift))`, lift in stops
    above the meter's neutral — and finally `tonemap(compressed)` (ACES|AgX
    switch), from that output-resolution HDR image into the swapchain image. This is the first
    pass that runs at output resolution, and the part of the frame an FSR
    preset does *not* shrink.
25. If the egui overlay is active, record its LOAD-op render pass over the
    swapchain image.
26. Record the optional screenshot copy.
27. End command buffer, submit to the graphics queue with semaphore sync
    (`reset_fences` moved to immediately-before-submit per #952), present
    to the swapchain.

Every fallible Vulkan call propagates as a Rust `Result` and aborts the
submit cleanly so the swapchain stays consistent. Each major pass is
bracketed with a `gpu_timers` timestamp pair when the timer pool is active.

The timestamp pool has 60 slots (30 pairs). Five pairs subdivide the inclusive
main-render bracket into opaque/alpha-tested geometry, blended geometry,
water, authored groundcover model draws, and procedural groundcover blade
draws. `BYRO_PROFILE=1` emits `gpu_geometry phases:` with each duration and an
active flag; a skipped phase is inactive and reports zero. The model-draw pair
is distinct from the existing `groundcover_models_ms` compute-generation timer.
Both ends of these internal pairs use `BOTTOM_OF_PIPE`. They measure completion
intervals under normal GPU overlap, not isolated shader instruction costs;
setup, clears and attachment stores are not all inside the child intervals.
Do not add the children to their inclusive main-render parent. The same holds
for `volumetrics_inject` / `volumetrics_integrate`, which are recorded inside
the `volumetrics` bracket, for `shadow_filter`, recorded inside `svgf`
(#5959), and for `cloud_shadow`, recorded inside `sky_cube` (#6316): the
debug overlay lists them but leaves them out of its GPU Σ while
the parent ran (#4977).

## GPU skinning

The skinned-mesh path from ECS to the pixel. [Per-frame draw](#per-frame-draw)
steps 5, 8, 9 and 10 call into it; this section owns what they share, the
bone palette. State at HEAD on 2026-12-01. The
[bone-palette packing PRD](../prd/bone-palette-packing.md) changes the
fixed-stride rows below, and the table is updated in the same change.

**Chain.** A skinned entity carries a `SkinnedMesh` (bone entities plus
`bind_inverses`, at most `MAX_BONES_PER_MESH` of them). Each frame:

1. `build_skinned_palettes` (`byroredux/src/render/skinned.rs`) writes every
   resident entity's bone world matrices into the CPU `bone_world` array and
   hashes them; entities whose pose changed are marked `pose_dirty`.
2. `upload_bone_worlds` copies the dirty spans of `bone_world` through a
   staging buffer into the frame's device `bone_world` buffer.
3. First-sight entities also get their `bind_inverses` copied once into the
   persistent `bind_inverses` buffer (`drain_skin_slot_uploads`).
4. `skin_palette.comp` writes `palette[i] = bone_world[i] × bind_inverses[i]`
   over the first-sight and dirty ranges into the palette buffer.
5. `skin_vertices.comp` skins each dirty entity's bind-pose vertices with the
   palette into its `SkinSlot` output buffer; the skinned BLAS is refit
   against that buffer.
6. `triangle.vert` skins the same vertices again for the raster path, from the
   palette and the previous frame's palette (motion vectors). Ray-hit shading
   skins the hit's normal and tangent from the palette (`include/ray_hit.glsl`).

**The palette is a fixed-stride array.** `bone_world`, `bind_inverses` and the
palette are each `MAX_TOTAL_BONES` mat4 long, and an entity's range of them is
`MAX_BONES_PER_MESH` long whatever it binds. Everything that assumes that
length:

| # | Site | Role | At HEAD |
|---|---|---|---|
| 1 | `MAX_BONES_PER_MESH` | Per-mesh ceiling and stride | 144 (`crates/core/src/ecs/components/skinned_mesh.rs`). A mesh that binds more is imported without skinning and draws in bind pose |
| 2 | `MAX_TOTAL_BONES`, `MAX_SKIN_SLOTS` | Bone budget; pool capacity in slots | 196 608 and `196608 / 144 − 1` = 1 364 (`vulkan/scene_buffer/constants.rs`) |
| 3 | `SkinSlotPool` | Assigns each entity a slot | Slot IDs from a LIFO free list; slot 0 is the identity palette that rigid vertices and unresolved bones read; capacity in slots; a full pool is a spill, and the entity draws in bind pose (`crates/core/src/ecs/resources/skin_slot_pool.rs`) |
| 4 | `build_skinned_palettes` | Writes `bone_world` | Offset `slot × 144`; the array is resized to `(max_used_slot + 1) × 144` (`byroredux/src/render/skinned.rs`) |
| 5 | `drain_skin_slot_uploads` | First-sight `bind_inverses` | Each entity's bound bones only; the renderer seeds the rest of the slot with identity from slot 0 of `bind_inverses_persistent`, on the device (`byroredux/src/app_frame.rs`, `scene_buffer/upload.rs`) |
| 6 | `bind_inverse_upload_staging` | First-sight staging | `MAX_SKIN_SLOTS × 144 × 64 B` ≈ 12.6 MB (`scene_buffer/buffers.rs`) |
| 7 | `upload_bone_worlds` | Staging copy of `bone_world` | Each dirty slot's bound bones (`SkinSlotPool::slot_bound_bones`, via `FrameInputs::skin_slot_bound_bones`), slot 0 its full stride. A slot's padding is seeded with identity in every frame-in-flight device buffer once per assignment (`queue_bone_world_padding_seeds`, `record_bone_world_copy`) (`scene_buffer/upload.rs`) |
| 8 | Palette dispatch planning | Ranges `skin_palette.comp` recomputes | First-sight ranges are `slot × 144 … slot × 144 + bound`; steady-state ranges are the bound-bone copy regions (`vulkan/context/dispatch_skin_and_cluster.rs`). The palette padding is not recomputed per entity |
| 9 | Shader bone-index clamp | Keeps a bad index inside the entity's range | `min(index, MAX_BONES_PER_MESH − 1)` in `triangle.vert`, `skin_vertices.comp` and `include/ray_hit.glsl`. It stays inside the entity's own range only because every range is 144 long |
| 10 | Per-draw palette base | Tells shaders where the range starts | `GpuInstance::bone_offset` (160 B struct, free lanes `_reserved2a..c`) and the 32 B skin push-constant block (`scene_buffer/gpu_types.rs`, `skin_vertices.comp`) |
| 11 | Telemetry | What a run reports | `skin=L/M+S` and `skin_pool_live/max/overflow_attempts` count slots. The `bench:` line also carries `skin_bones_live=bound/reserved` and `skin_bones_dirty=bound/reserved` (padding is `1 − bound/reserved`; *dirty* is the spans the frame's staging copy moved), `skin_spill_budget` / `skin_spill_no_span` (the spills by cause) and `skin_copy_bytes` (the sum of the staging copy's regions, not the flush envelope `bone_input_upload_bytes`). `DebugStats` holds the same figures |
| 12 | Mitsuba export | Offline palette clamp | `MAX_BONES_PER_MESH − 1` (`byroredux/src/cornell/mitsuba_export.rs`) |

**Memory.** Eight bone-sized allocations of ≈ 12.6 MB each, ≈ 100.6 MB in
all; the breakdown is in
[Memory Budget § Scene Buffers](memory-budget.md#scene-buffers-per-frame-ssbos--ubos).
The per-entity `SkinSlot` output buffers are separate and scale with vertex
count, not bones.

**How many bones meshes bind.** The padding a fixed stride leaves depends on
the bound-bone distribution of each game's meshes, which is checked in at
[Bone-palette distribution](bone-palette-distribution.md).

**Diagnostics.** `skin.coverage` reports whether every skinned draw has a
resident slot and a refit BLAS
([Debug CLI](debug-cli.md#skincoverage--skinned-blas-refit-coverage-m293-closure)).

## Resize

`recreate_swapchain(size)` in [`vulkan/context/resize.rs`](../../crates/renderer/src/vulkan/context/resize.rs):

1. `device_wait_idle()` so no in-flight frames touch the old swapchain
2. Destroy framebuffers, depth image, render pass, swapchain image views, swapchain
3. Create new swapchain (new extent), depth image, render pass, framebuffers,
   and resize all per-pass per-FIF images (G-buffer, HDR, SVGF/TAA history,
   caustic accumulators, bloom mips, volumetric froxels)
4. Reallocate command buffers if the image count changed

The handoff is atomic from the application's point of view: the old
swapchain is fully torn down before the new one is created. `draw_frame`
guards against an empty-framebuffer state if a recreate failed mid-way
(#1211). Pending fences get reset; the next `draw_frame` runs through the
standard acquire path.

## RT acceleration structures

Located in [`vulkan/acceleration/`](../../crates/renderer/src/vulkan/acceleration/). Split across `mod.rs` (struct + lifecycle), `blas_static.rs` (mesh-keyed BLAS builds + eviction), `blas_skinned.rs` (per-entity BLAS refits), `tlas.rs` (TLAS rebuild), `memory.rs` (`shrink_*_to_fit` + telemetry), `predicates.rs` (pure decision fns), `constants.rs` (slack margins + eviction thresholds), and `types.rs` (`BlasEntry`, `TlasState`).

AS flag composition is hoisted to three module-level constants —
`STATIC_BLAS_FLAGS`, `SKINNED_BLAS_FLAGS`, `UPDATABLE_AS_FLAGS` — with
deliberate per-tier choices (rigid + TLAS prefer `FAST_TRACE`; skinned
prefers `FAST_BUILD`). `built_flags` is recorded on every `BlasEntry` to
guard `VUID-03667` at refit time (#1144 / #1145).

- **BLAS per mesh**: built by `build_blas_batched` at cell or NIF load
  (not at mesh upload), owned by the
  `AccelerationManager` keyed by `MeshHandle`. Builds use
  `PREFER_FAST_TRACE | ALLOW_COMPACTION`. Builds are **batched** into a
  single submission per cell load (one fence, one scratch buffer shared
  across the batch) rather than fencing per mesh. An entry evicted by the
  LRU is transparently restored by
  `restore_missing_static_blas_for_draws` when a later frame draws its
  mesh again.
- **BLAS compaction (M36)**: after each batched build, an async occupancy
  query reports the compacted size; a compact copy is allocated at that
  exact size and the original BLAS is queued for `deferred_destroy`. 20–50%
  memory reduction on typical cells.
- **BLAS LRU eviction**: budget is `blas_budget_for_heap(heap, reserved)`
  = `((heap − reserved) / 3).clamp(MIN_BLAS_BUDGET_BYTES,
  MAX_BLAS_BUDGET_BYTES)` — the DEVICE_LOCAL heap minus
  `screen_scaled_reservation_bytes` (the render-target + volumetrics +
  upscaler reservation, which reaches ~2.3 GB at native 4K and *grows when
  the window does*), one third of the remainder, clamped to
  `MIN_BLAS_BUDGET_BYTES = 256 MB` … `MAX_BLAS_BUDGET_BYTES = 1 GiB`.
  `recompute_blas_budget_for_current_state` re-derives it on resize.
  Subtracting the reservation first is #3839's fix: on a 6 GB card at
  1080p the old `device_local / 3` handed BLAS 2 GB while ~1.1 GB was
  already committed elsewhere, so nothing evicted until the allocator
  failed. The 1 GiB ceiling exists because some drivers expose system RAM
  as a huge DEVICE_LOCAL heap where the OOM killer wins before eviction
  helps. Ledger: `memory-budget.md` §Acceleration Structures. When a new
  build would exceed budget,
  the LRU entries are evicted and their instances drop out of the next TLAS
  rebuild. `missing_blas` is counted split by cause — skinned / rigid /
  ssbo_evicted (#1228). The latest complete membership snapshot is persisted
  in `RtIntegrityStats`; `rt.integrity` prints the RT publication flag,
  eligible/emitted/missing instances, the cause split, light upload counts,
  and GPU cluster overflow telemetry in one machine-readable line.
- **Per-skinned-entity BLAS** (M29): keyed by `EntityId`, built on the
  per-frame command buffer at first sight with `ALLOW_UPDATE |
  PREFER_FAST_BUILD` (batched — `build_skinned_blas_batched_on_cmd` is the
  sole entry point; the earlier synchronous per-NPC builder was deleted
  under #1141), then refit per frame via `mode = UPDATE` (`src == dst`)
  against the skin-compute output. The TLAS-build path looks up
  `skinned_blas[entity_id]` whenever `DrawCommand.bone_offset != 0`, so
  static draws keep the per-mesh `blas_entries` lookup unchanged.
- **TLAS per frame**: rebuilt every frame from the visible mesh handles and
  their world transforms. The only eligibility gate
  (`draw_command_eligible_for_tlas`) has no frustum term — per #516,
  off-screen occluders deliberately stay in the TLAS so on-screen
  fragments' shadow / reflection / GI rays still hit them; frustum culling
  gates `in_raster` only, not TLAS membership. Scratch memory is amortized
  across frames; `tlas_scratch_should_shrink` is a TLAS-calibrated
  predicate distinct from the BLAS `scratch_should_shrink` (#1226).
  Instance data is staged through a **device-local instance buffer** (#289)
  with a two-stage barrier chain (HOST_WRITE→TRANSFER_READ→SHADER_READ @
  AS_BUILD) — the second barrier's destination is `SHADER_READ`, not
  `ACCELERATION_STRUCTURE_READ_KHR`, because AS-build INPUT buffers (this
  instance buffer, and vertex/index elsewhere) are read with `SHADER_READ`
  at the `AS_BUILD` stage per the Vulkan spec; the latter access mask is
  for reading an acceleration STRUCTURE itself and trips sync validation
  as a copy→build RAW hazard (#1436). `MAX_INSTANCES = 0x40000` (262144);
  `MAX_INDIRECT_DRAWS` is sized identically.
- **Shared TLAS consumers**: reservoir-selected direct visibility,
  reflection, bounded path-traced GI, window portals, material-aware/POM
  shadow hits, glass/MultiLayerParallax caustic splats, water reflection /
  refraction, and water-side sun/floor caustic rays all query the same TLAS.
  Reflection rays get exponential distance falloff + roughness-driven angular
  jitter (#320). GI samples an initial cosine-weighted hemisphere direction,
  then transports an energy-conserving diffuse/GGX BSDF through up to two
  diffuse events and bounded glass/specular segments. Environment misses are
  directional and secondary direct light uses material-aware next-event
  evaluation. Numerical self-intersection avoidance uses the shared
  representable-float `offsetRayOriginForDirection` contract and `tMin = 0.0`;
  named non-zero distances are physical/range policy, not a global epsilon.
  Far hits retain a smoothed fade across the `rtLOD` boundary (#9873add6), and
  `DBG_VIZ_RT_LOD` exposes the selected tier. Every consumer is gated on
  `sceneFlags.x > 0.5` (rt_flag = ray_query supported AND TLAS written this
  frame).

The `VK_KHR_ray_query` extension is queried at device-pick time. When it's
not present, the fragment shader falls back to non-shadowed multi-light.

## G-buffer

Located in [`vulkan/gbuffer.rs`](../../crates/renderer/src/vulkan/gbuffer.rs).

Seven auxiliary render targets plus the HDR color image written by the main geometry
pass (`triangle.frag`). One image per frame-in-flight slot for each
attachment:

| Attachment | Format | Purpose |
|------------|--------|---------|
| HDR color | R16G16B16A16_SFLOAT | Direct lighting + emissive + sky |
| Normal | R16G16_SNORM | Octahedral-encoded world-space normal (#275) |
| Motion vector | R16G16_SFLOAT | Screen-space delta for reprojection |
| Mesh ID | R32_UINT | Disocclusion detection (SVGF + TAA); bit 31 = alpha-blend marker |
| Raw indirect | B10G11R11_UFLOAT_PACK32 | Albedo-demodulated indirect (#268) |
| Albedo | B10G11R11_UFLOAT_PACK32 | Re-modulation target in composite |
| Reactive | R8_UNORM | FSR reactive mask for transparent/dynamic coverage |
| Transparency | R8_UNORM | FSR transparency-and-composition mask |

The normal attachment was narrowed from RGBA16 to RG16_SNORM via octahedral
encoding (#275); the raw-indirect + albedo attachments use the packed
`B10G11R11` format to save bandwidth.

The albedo demodulation invariant (#268): the main shader writes indirect
lighting with the local albedo factored out so SVGF accumulates energy
across neighbors with different albedos; composite re-multiplies by the
local albedo. The metal/glossy reflection path routes through the direct
target (#315) specifically because its contribution already carries the hit
surface's albedo.

## SVGF temporal denoiser

Located in [`vulkan/svgf.rs`](../../crates/renderer/src/vulkan/svgf.rs)
with `shaders/svgf_temporal.comp`.

Temporal accumulation pass for the noisy 1-SPP indirect-light target.
Reprojects the previous frame's history via the motion vector attachment,
rejects samples where the reprojected mesh ID disagrees with the current
sample's mesh ID (disocclusion; the nearest-tap fallback masks bit 31 the
same way the bilinear loop does — #1159), and blends into ping-pong history
images with an α schedule that tightens after a few stable frames. History
age is tracked as a weighted average (Schied 2017 §4.2). Moments data
(first + second raw moments) is written for the spatial à-trous pass
(`svgf_atrous.comp`, `ATROUS_ITERATIONS` ping-pong passes after the temporal
dispatch), which reads them for its variance-guided edge stopping and whose
final slot feeds composite.

## TAA (M37.5)

Located in [`vulkan/taa.rs`](../../crates/renderer/src/vulkan/taa.rs)
with `shaders/taa.comp`.

Structure mirrors `SvgfPipeline`: per-frame-in-flight RGBA16F history
images, ping-pong descriptor sets, first-frame guard, resize hooks.

Per-frame flow:

1. The vertex shader applies a Halton(2,3) sub-pixel projection jitter
   driven by `CameraUbo.jitter` (period 16 — #1093; motivation open — the
   original "LCM-6 period" rationale was retracted because Halton sequences
   are aperiodic; see `taa_jitter` in `context/frame_params.rs`). The
   motion-vector attachment
   is computed from **un-jittered** positions so reprojection stays correct.
2. `taa.comp` samples current HDR color, reprojects history through the
   motion vector via a Catmull-Rom 9-tap resample, clips it against the
   current-frame 3×3 YCoCg neighbourhood window mean ± γ·σ (γ = 1.5, #1108;
   collapsed to 0 on a sky-to-surface disocclusion, #2760), rejects it
   outright when mesh IDs disagree or the reprojected octahedral normal
   disagrees with the current one (`dot < 0.85`), and blends with α = 0.1 weighted by luma
   to damp bright-pixel ghosting. The FSR reactive mask (G-buffer attachment
   6) raises that α to the mask value and bypasses history where it is 1.0
   (#4944): water keeps the bed's mesh ID, normal and motion underneath it,
   so without the mask TAA reprojected animated water as the lake bed.
3. TAA writes its resolve into its own history image; the upscale and
   presentation passes consume that output when TAA is active
   (`scene_color_layout = GENERAL`), or composite's HDR directly otherwise
   (`SHADER_READ_ONLY_OPTIMAL`). The retired
   *`CompositePipeline::rebind_hdr_views`* / *`fall_back_to_raw_hdr`*
   pair no longer exists — #4524 swept the code-comment sites.

## Composite pass

Located in [`vulkan/composite.rs`](../../crates/renderer/src/vulkan/composite.rs)
with `shaders/composite.vert` + `shaders/composite.frag`.

Fullscreen scene-composition pass. Reads the direct HDR, the SVGF-denoised
indirect, the albedo attachment, and the glass and water caustic accumulators;
computes `direct + indirect * albedo + caustics` (re-applying the #268
demodulation invariant) into a render-resolution linear-HDR image. Bloom is
not part of that sum — since #2796 the pyramid runs after composite and
`bloom_apply.comp` adds `up_mips[0]` back in place (see
[Bloom](#bloom-m58)). Upscaling/native resolve and the output-resolution
presentation pass run afterward; presentation owns the exposure tap, ACES|AgX
tone mapping, and the swapchain write. The volumetric term is folded in via
`combined = combined * vol.a + vol.rgb` (`VOLUMETRIC_OUTPUT_CONSUMED = true`):
the M55 inject/integrate passes produce real scattering and composite
consumes it every frame.

## Material table (R1)

Located in [`vulkan/material.rs`](../../crates/renderer/src/vulkan/material.rs)
(`GpuMaterial`, `MaterialTable`, the `MAT_FLAG_*` / `MATERIAL_KIND_*`
feature flags) with the per-frame upload in
[`scene_buffer/upload.rs`](../../crates/renderer/src/vulkan/scene_buffer/upload.rs).

Before R1 (#785), every per-material field — texture indices, PBR scalars,
alpha state, Skyrim+ shader-variant payloads, BSEffect falloff, BGSM UV
transform, NiMaterialProperty diffuse/ambient — was duplicated onto every
per-instance struct, so a cell that places one material 10–30 times carried
the same ~35 fields that many times. R1 factored them into a deduped
**`GpuMaterial`** (300 bytes at R1, 448 bytes today — see
[`shader-pipeline.md`](shader-pipeline.md) for the current field layout)
and a per-frame **`MaterialTable`** SSBO
(binding 13, `MAX_MATERIALS = 16384`). `GpuInstance` (160 bytes as of
#3231; 128 bytes at #2219; 112 bytes at R1) references its material via `material_id: u32`,
and identical materials
collapse to the same id via `MaterialTable::intern`. `triangle.frag` reads
`materials[inst.materialId].foo` for every per-material field.

The material **feature flags** are game-agnostic: the parser→Material
boundary resolves all per-game shader-property differences into a small
flag set, and the shader reads only those flags. The full set lives in
[`material.rs`](../../crates/renderer/src/vulkan/material.rs). Every
shader-visible flag—including the effect, PBR/Disney, translucency,
model-space-normal, thin-glass, and soft/rim/back-lighting families—is generated into
`shaders/include/shader_constants.glsl` from `shader_constants_data.rs` and
tested bit-for-bit against the Rust constants. `material_flag::BGSM_AUTHORED`
is host-side provenance only and is intentionally not mirrored:

| Flag | Meaning |
|------|---------|
| `MAT_FLAG_VERTEX_COLOR_EMISSIVE` | Vertex color drives emissive |
| `MAT_FLAG_EFFECT_SOFT` / `_PALETTE_COLOR` / `_PALETTE_ALPHA` / `_LIT` | BSEffectShaderProperty soft-particle / greyscale-to-palette / lit-effect paths |
| `MAT_FLAG_PBR_BSDF` | Material authors Disney-style PBR fields → Disney BSDF path |
| `MAT_FLAG_TRANSLUCENCY` (+ `_THICK_OBJECT` / `_MIX_ALBEDO`) | Subsurface translucency |
| `MAT_FLAG_MODEL_SPACE_NORMALS` | Model-space (vs tangent-space) normal map |
| `MAT_FLAG_MSN_HAS_AUTHORED_Z` | Model-space normal carries authored Z rather than reconstructed Z |
| `MAT_FLAG_SOFT_LIGHTING` / `_RIM_LIGHTING` / `_BACK_LIGHTING` | Source-normalized Bethesda lighting-response lobes |
| `material_flag::BGSM_AUTHORED` | Host-side only (NOT mirrored to the shader): material came from a BGSM/BGEM file (drives spec-glossiness → metallic-roughness translation) |

The operator-facing material oracle is `mat.dump <entity|.>`. It prints the
material kind, flag word, selected BRDF lobe, scalar inputs, and each canonical
texture role with its resolved path, captured source, bindless handle,
descriptor binding, dimensionality, and sRGB/linear interpretation. In
particular, environment maps are pinned to set 0/binding 1 as cubes; ordinary
2D roles use binding 0. `material_lobe` renders the active lobe as a stable
false colour without involving the final composite. `material_role`
independently reports the translated map role: model/tangent normal,
height/POM, environment, tint, or base. Both views are source-format agnostic.

`material_kind` carries the special-case render path selector
(`MATERIAL_KIND_GLASS = 100`, `MATERIAL_KIND_EFFECT_SHADER = 101`,
`MATERIAL_KIND_NO_LIGHTING = 102`). Per-instance bits (geometry-level, not
material-level) stay on `GpuInstance.flags`:
`INSTANCE_FLAG_NON_UNIFORM_SCALE`, `_ALPHA_BLEND`, `_CAUSTIC_SOURCE`,
`_TERRAIN_SPLAT`, `_PRESKINNED`, `_FLAT_SHADING`.
`_LOD_BLOCK`, `_DIFFUSE_ALPHA`.

> **Shader Struct Sync (CRITICAL).** `GpuInstance` is declared once, in the
> struct-only `include/gpu_instance.glsl`, which `bindings.glsl` (shared by
> `triangle.frag` and `water.frag`), `triangle.vert`, `ui.vert`,
> `caustic_splat.comp`, `water.vert` and `groundcover_models.comp` all
> include (#6681). The `CameraUBO` member list is declared once too, in
> `include/camera_ubo_members.glsl`; each of its five blocks
> (`bindings.glsl`, `triangle.vert`, `water.vert`, `cluster_cull.comp`,
> `caustic_splat.comp`) states only its set/binding and includes the list
> (#6682). Post-R1 the contract narrowed so only `triangle.frag` mirrors the
> full `GpuMaterial`. The `gpu_instance_is_160_bytes_std430_compatible`,
> `gpu_camera_is_384_bytes` (the live 384-byte `GpuCamera` layout), and
> `GpuMaterial`-size tests pin the byte layout; the
> `feedback_shader_struct_sync` note records the update protocol.

## Disney BSDF

The PBR shading lobe in `triangle.frag` is a port of knightcrawler25's
GLSL-PathTracer (MIT) Disney implementation, gated on `MAT_FLAG_PBR_BSDF`
(#1248–#1257):

- **Fresnel F0 from IOR** (`dielectricF0FromIor`, #1248) — dielectric F0 is
  derived from the per-material `ior` field rather than a hardcoded 0.04.
- **Disney diffuse lobe** (#1249) — Burley retro-reflection + Hanrahan-Krueger
  fake-SSS subsurface + Fresnel-weighted sheen, returned as a struct so the
  diffuse term is `/PI`'d (Lambertian) while sheen is NOT (Disney 2012
  layered-material convention). #1252 split the helper to stop per-light
  sheen × π over-amplification.
- **Anisotropic GGX** (#1250) — `deriveAxAy(roughness, anisotropic)` maps
  perceptual roughness + an `anisotropic` strength into `ax`/`ay`;
  `distributionGGXAniso` reduces exactly to the isotropic `distributionGGX`
  when `ax == ay` (anisotropic = 0). `aspect = sqrt(1 - anisotropic * 0.9)`
  caps the lobe stretch so anisotropic = 1 doesn't produce a degenerate
  needle.
- **Input-domain clamps** (#1253/#1254) — defensive clamps on the IOR and
  anisotropy inputs so out-of-range authored values can't produce
  black/undefined fragments.
- A documented Disney material reference table (#1251, a comment in
  `vulkan/material.rs`) records canonical values for common surface classes.
  It is reference data only — no runtime path selects a preset (#6191).

These follow the project's no-guessing rule: the math + canonical values
come from the GLSL-PathTracer reference, not invented constants.

## Water (M38) and water-side caustics

`WaterPipeline` ([`vulkan/water.rs`](../../crates/renderer/src/vulkan/water.rs))
is a draw variant of the main scene render pass:

- shares subpass 0 so it draws into the same HDR + G-buffer attachments;
- reuses the bindless-texture descriptor set (set 0), the scene set (set 1),
  and the engine `Vertex` layout (so water meshes travel through the global
  vertex/index SSBOs);
- `water.vert` + `water.frag` shaders, a 128-byte push-constant block
  (`WaterPush`) carrying time + flow + per-plane material params;
- SRC_ALPHA / ONE_MINUS_SRC_ALPHA blend on HDR attachment 0; attachments 1–5
  (normal, motion, mesh_id, raw_indirect, albedo) are masked off so water
  never pollutes the SVGF / motion-vector inputs;
- depth test on, depth write off; cull NONE (seen from both sides).

Water flow class is one of `WATER_CALM` / `WATER_RIVER` / `WATER_RAPIDS` /
`WATER_WATERFALL`.

Water-side caustics (#1210, Phases A–E) use a dedicated per-FIF R32_UINT
accumulator in [`vulkan/water_caustic.rs`](../../crates/renderer/src/vulkan/water_caustic.rs)
— cleared **before** the main render pass (the inverse ordering of the
glass-caustic pipeline) so `water.frag`'s `imageAtomicAdd` accumulates
in-pass; composite then samples it alongside the glass `causticTex`. The sun
direction + intensity is plumbed through `CameraUBO` so `water.frag` can
shoot a shadow ray to the sun and synthesize caustics on a miss.
**The deposit is switched off (#6844, `WATER_CAUSTIC_DEPOSIT`):** it added light
instead of moving it. #8129 rebuilds it; the accumulator and composite read stay.

## Bloom (M58)

[`vulkan/bloom.rs`](../../crates/renderer/src/vulkan/bloom.rs) with
`shaders/bloom_downsample.comp` + `shaders/bloom_upsample.comp` +
`shaders/bloom_apply.comp`.

Separable compute pyramid: a down-pyramid of `BLOOM_MIP_COUNT = 5` half-res
levels (4-tap bilinear box filter), then an up-pyramid of `BLOOM_MIP_COUNT - 1`
levels that sum each upsampled level with the same-resolution down-mip. Since
#2796, composite does **not** add bloom — it runs first and its `bloomTex`
binding is unused. The bloom chain runs **after** composite
(`post_passes.rs::record_bloom_pass`, ordered after `record_composite_pass`),
and a third shader, `bloom_apply.comp`, reads composite's HDR output back as
a storage image and adds `up_mips[0]` in place
(`scene.rgb + bloom * BLOOM_INTENSITY`, `BLOOM_INTENSITY = 0.15`) before
upscaling/tone-mapping. Plain box filters were chosen over Jimenez's
13-tap/9-tap weights deliberately — lifting those weights verbatim from the
talk slides would be required to avoid violating the no-guessing rule, and
the box filter lands ~80% of the visual win unambiguously.

`BloomPipeline` owns **one complete pyramid per frame-in-flight**. That is
load-bearing, not incidental: `dispatch()` rewrites `down_descriptor_sets[0]`
binding 0 each frame and writes every mip with no pre-barrier, which is sound
only because each slot's images are exclusive to that slot and gated by the
frame fence (#931). See [memory-budget.md](memory-budget.md#bloom) for the
resulting footprint.

## Volumetric lighting (M55)

[`vulkan/volumetrics.rs`](../../crates/renderer/src/vulkan/volumetrics.rs)
with `shaders/volumetrics_inject.comp` + `shaders/volumetrics_integrate.comp`.

Frostbite-style froxel volumetrics: a 3D texture indexed by
`(screenUV.x, screenUV.y, sliceZ)` with denser slices near the camera
(`VOLUME_FAR = 8960.0` world units — the pre-retune `200` was a units bug:
200 world units is ~2.86 m, far too near; see `shader_constants_data.rs`'s
growth history). Allocation, layout, and dispatch plumbing are live, and so
is Phase 2: `volumetrics_inject.comp` performs the TLAS shadow raymarch and
Henyey-Greenstein phase injection, `volumetrics_integrate.comp` ray-marches
the result, and composite consumes the output every frame
(`VOLUMETRIC_OUTPUT_CONSUMED = true`).

## Multi-light SSBO

Located in [`vulkan/scene_buffer/`](../../crates/renderer/src/vulkan/scene_buffer/). Split across `mod.rs` (re-exports), `constants.rs` (capacity ceilings + flag bits), `gpu_types.rs` (`#[repr(C)]` shader-contract structs), `buffers.rs` (`SceneBuffers` struct + `new()` + accessors), `upload.rs` (per-SSBO upload-and-flush), and `descriptors.rs` (descriptor-set writes for AO / GBuffer / cluster / TLAS).

The renderer uses an SSBO (not a UBO) so the shader can iterate a variable
number of lights without recompiling the pipeline (`MAX_LIGHTS = 1023`). The
ceiling leaves packed ReSTIR index `0x3ff` reserved as "no selection". Each
`GpuLight` is a 64-byte struct of four `vec4`s: `position_radius`
(xyz = world position, w = radius), `color_type` (rgb = color, w = type:
0 point / 1 spot / 2 directional), `direction_angle` (xyz = direction,
w = spot outer-angle cosine), and `params` (x = `falloff_exponent` from the
LIGH DATA record, y = finite source radius, z = explicit `VisibilityMask`
bits, w = `AttenuationModel`). The producer identity `history_id` used to
ride a fifth `uvec4` lane on the GPU struct; since #5055 it stays CPU-side
in `FrameInputs.light_ids` (`gpu_types.rs` says: do not re-add identity
data there), so light animation and priority reordering resolve the same
producer without paying the lane. A
4096-byte previous-index-to-current-index table follows the SSBO's 16-byte
count prefix, so temporal and spatial ReSTIR candidates still name the same
light after sorting. The fragment shader evaluates the current
cluster's candidates with the standardized attenuation contract
(`fc338d90`), then the ReSTIR-DI reservoir path selects and validates the
shadowed sample against the TLAS. It is not an unconditional ray-per-light
loop. Cluster assignment is capped at `MAX_LIGHTS_PER_CLUSTER = 512`; the
compute pass atomically records overflowed clusters, dropped references, and
the observed high-water count into a per-frame readback buffer. Together with
the SSBO submitted/uploaded counts and TLAS membership snapshot, this is the
`rt.integrity` precondition gate for interpreting a shadow result.

The SSBO is double-buffered between frames-in-flight and updated on the host
with `HOST_VISIBLE` memory.

Cell interior lighting (the `XCLL` sub-record from CELL records) has two
separate consumers: flat/six-axis ambient irradiance is carried by the camera
ambient and `GpuDalcCube`, while the authored rotation/color/fade emits one
ordinary type-2 directional key with full structural visibility. It therefore
uses N.L, BRDF evaluation, the ReSTIR selection path, and TLAS visibility like
the exterior directional source. LIGH records become point/spot/directional
lights with their translated range, color, cone and visibility policy. See
[Cell Lighting](lighting-from-cells.md) for the full pipeline.

`light.dump` complements the GPU integrity line with authored provenance. It
prints the current cell/sky/time sources and every live `LightSource` emitter's
kind, ancestor FormID (when present), position/direction, radiance, range,
cone, attenuation, visibility, and legacy flags. `DBG_VIZ_SELECTED_LIGHT`
hashes the final reservoir-selected light index to a stable false colour, with
reserved colours for no candidate and invalid indices.
`DBG_VIZ_SHADOW_VISIBILITY` shows the corresponding pre-BRDF transmittance as
greyscale (black blocked, white visible, intermediate glass transmission) and
uses magenta for no valid selected sample, so missing selection cannot be
mistaken for an occluder hit.

The operator-facing path is `render.debug <mode>` rather than a compound flag
word. Modes are `final`, `shadow_visibility`, `selected_light`, `direct_only`,
`indirect_only`, `material_lobe`, `composite_term`, `rt_lod`, `material_role`,
`volumetric_term` (froxel radiance floored by opacity, so a dense unlit medium reads as bright),
`volumetric_radiance` (the froxel radiance alone, no opacity floor, #6727), `water_term`, `water_normal`, `terrain_lod`, `water_refl`,
`facing_ratio`, `restir_light`, `traced_share` (the traced GI share as it
enters `indirectLight`, M-LIGHT RLT-GI-009), `filtered_direct` (`direct_only`
with the shadow filter's correction, RLT-SHD-009), `shadow_filter_radius`
(the shadow filter reach from blue at one pixel to red at the tier maximum,
PAF-011), `radiance_cache` (the radiance cache's level and hit per pixel, RCG-DBG-001; magenta is "no sample", which is every fragment until the cache's lookup exists), `material_opacity` (SMM-OBS-003: the visible surface's coverage value, grey from a Starfield opacity map or constant and blue where it is the colour texture's alpha), `gi_eligible` (the eligible-pixel mask coverage is measured over, RCG-VAL-002: white where the primary surface meets the material conditions of GI eligibility), and `restir_history` (the direct-light
shadow-ratio history: grey = length over the active cap, green tint = the deep
scene-static tail, red = rejected this frame, blue = a blended decal borrowing
its surface's history); the legacy
bitmask remains for orthogonal feature ablations. Appending `<x> <y>` (render
pixels, upper-left origin), or using `render.debug probe <x> <y>`, arms one
bounded selected-ray record. A later no-argument `render.debug` prints whether
the fragment/ray existed, the selected GPU index and exact four-vec4 light
record, origin/direction/tMin/tMax, decoded visibility mask, averaged RGB
transmission, and the first committed instance/distance. The committed
instance resolves to an entity through the SSBO→entity map captured when the
probe was armed, i.e. the frame the ray was traced in (#4978).

These categorical/scalar views, plus `DBG_VIZ_DIRECT` and
`DBG_VIZ_RAW_INDIRECT`, are raw frame-graph oracles, not graded looks.
Main-pass surfaces that do not implement the active view paint flat 0.08
grey: non-water surfaces under the water views, and water plus procedural
grass blades under every other raw view (`include/render_debug_view.glsl`,
#4979).
Composite returns the direct attachment before fog, caustics, bloom and
dither; the upscaler uses deterministic native linear blit instead of temporal
FSR; presentation returns the clamped raw value before lens effects, colour
grade, exposure, ACES, underwater extinction and fades. This is required for
term isolation: automatic exposure must not turn a zero-light plane grey. The
debug selector is carried through both push-constant layouts, and a
source-contract test pins the bypass at all three stages.

For synthetic isolation, `--cornell-oracle l0|l1|l2|l3|l4|l5` builds a
data-driven ladder. L0–L2 cover dark-plane → analytic directional → opaque
blocker; L3/L4 compare an open point-lit fog volume against the same volume
with one opaque partition; L5 adds dielectric, metal, glass, and normal-role
probes and defaults to the categorical material-lobe view. The manifest owns
camera, source, raw view, and tolerance. CPU tests pin each one-variable
progression, while hardware-gated captures assert direct visibility,
volumetric non-leakage, and stable material populations.

## Pipeline cache

The graphics pipeline is created with a `VkPipelineCache` object that
persists to disk across runs. On a cold start the cache file is missing and
`vkCreateGraphicsPipelines` takes 10–50 ms; on subsequent runs the cache
hits and the same call drops to <1 ms. The cache is written back to disk on
clean shutdown. The cache is threaded through every pipeline create site,
including the lazily-created per-(src, dst, two_sided) blend pipeline cache
and the water pipeline.

## Sync model

Per-frame:

- `image_available` semaphore — signaled by `vkAcquireNextImageKHR`,
  consumed by the queue submit
- `render_finished` semaphore — **per swapchain image** (flipped back from
  per-frame to resolve `VUID-vkQueueSubmit-pSignalSemaphores-00067` across
  both FIFO and MAILBOX — `548c1b69`), signaled by the queue submit,
  consumed by `vkQueuePresentKHR`
- `in_flight` fence — CPU-side wait, created `SIGNALED` so the first frame
  doesn't deadlock; `reset_fences` is placed immediately before the submit
  (#952) so a mid-frame `?` error can't leave the fence unsignaled with no
  pending submit

Two frames in flight: while frame N is being presented, frame N+1 is being
recorded on a separate command buffer with a separate fence. `draw_frame`
waits on both this slot's fence **and** the previous slot's, because the
shared scratch buffer and persistent SSBOs are touched across slots.

For the Havok / RT path there's an additional **`HOST_WRITE → TRANSFER_READ`**
memory barrier that fences the TLAS instance staging buffer's host write
before its staging→device-local copy (not a HOST→AS_BUILD stage pair — no
such barrier exists), and the skinned-refit barrier chain
(`COMPUTE → AS_BUILD → AS_BUILD → FRAGMENT`) described in the per-frame
draw section.

## Backface culling and winding order

Backface culling is enabled. NIF files use D3D-style **clockwise** winding,
which matches Vulkan's `VK_FRONT_FACE_CLOCKWISE`. After M17's coordinate
system fix this is consistent end-to-end:

```
Gamebryo Z-up CW         → Y-up CCW            → Vulkan CW
(NIF source data)        → (engine internal)   → (renderer winding)
```

See [Coordinate System](coordinate-system.md) for the Z-up→Y-up conversion
and the SVD repair for degenerate NIF rotation matrices.

## Texture upload

[`vulkan/texture.rs`](../../crates/renderer/src/vulkan/texture.rs) handles
DDS textures end-to-end:

1. Parse the DDS header in [`vulkan/dds.rs`](../../crates/renderer/src/vulkan/dds.rs)
   (handles the FourCC layout, the DX10 extended header, BC1/BC3/BC5)
2. Allocate a destination `VkImage` in `DEVICE_LOCAL` memory via `gpu-allocator`
3. Allocate a host-visible staging buffer of the right size
4. Memcpy the DDS pixel data into the staging buffer
5. Record a command buffer that:
   a. Transitions the image to `TRANSFER_DST_OPTIMAL`
   b. Copies the staging buffer into the image, mip by mip
   c. Transitions the image to `SHADER_READ_ONLY_OPTIMAL`
6. Submit on the graphics queue and wait
7. Insert into the texture registry, return the handle

The texture registry caches by path so the same DDS isn't uploaded twice
across cell loads, and exposes a bindless descriptor array (set 0). Deferred
destruction queues the old `VkImage` until two frames have elapsed before
actually freeing the GPU memory, so dynamic UI texture updates (Ruffle SWF
rendering, egui textures) don't need a `device_wait_idle`.

## Asset reading helpers

The renderer's mesh registry exposes a small `upload(...)` API used by both
the cell loader and the loose-NIF demo path. It takes vertex and index
slices, hands off the GPU upload to a one-time command buffer, queues the
BLAS build, and returns a `MeshHandle`. See the [Asset Pipeline](asset-pipeline.md)
doc for the full NIF→ECS→GPU upload flow.

## Dependencies

| Crate             | Version | Purpose                                    |
|-------------------|---------|--------------------------------------------|
| ash               | 0.38    | Raw Vulkan bindings                        |
| ash-window        | 0.13    | Surface creation from window handles       |
| gpu-allocator     | 0.28    | Vulkan memory allocator                    |
| rspirv            | 0.12    | SPIR-V reflection (descriptor cross-check) |
| winit             | 0.30    | Window handle types                        |
| raw-window-handle | 0.6     | Platform-agnostic handle traits            |
| image             | 0.24    | PNG fallback for non-DDS textures          |
| egui              | 0.33    | Debug-overlay UI (CPU side)                |
| egui-ash-renderer | 0.11    | Debug-overlay GPU pipeline (shares allocator) |

The shaders are compiled offline with `glslangValidator` (16.2.0 / 16.4.0 —
the two versions whose SPIR-V output is proven byte-identical over the full
artifact set, in both directions) and embedded
into the binary via `include_bytes!` from `crates/renderer/shaders/`. Run
`scripts/check-shader-artifacts.sh` after shader edits; it recompiles every
first-party shader and rejects source/binary drift byte-for-byte. CI runs the
same check in an Ubuntu 26.04 container, whose `glslang-tools` package provides
one of the accepted compilers. The full set:
`triangle.vert/frag` (main geometry + PBR + RT ray queries),
`composite.vert/frag`, `ui.vert/frag`, `water.vert/frag`, plus the compute
shaders `cluster_cull`, `ssao`, `svgf_temporal`, `taa`, `caustic_splat`,
`skin_vertices`, `skin_palette`, `bloom_downsample`, `bloom_upsample`,
`volumetrics_inject`, `volumetrics_integrate`. Shared `#define`s
(workgroup sizes, `MAT_FLAG_*`, cluster dims, etc.) are generated by
`crates/renderer/build.rs` into `shaders/include/shader_constants.glsl` from
`shader_constants_data.rs`, so the GLSL and Rust constants can never drift.
